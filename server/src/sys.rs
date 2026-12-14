//! Running other programs. Nothing goes through a shell, so values from a request can never be read
//! as shell syntax. Each program starts in its own process group; when its job is cancelled, the
//! request that waits for it goes away, or its time limit passes, the whole group is killed at once.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::error::{ApiError, ApiResult};

#[derive(Debug, Clone, Default)]
pub struct Output {
    pub ok: bool,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone)]
pub struct Opts<'a> {
    /// None: no time limit.
    pub timeout: Option<Duration>,
    pub cwd: Option<&'a Path>,
    pub input: Option<Vec<u8>>,
    pub cancel: Option<CancellationToken>,
    pub env: Vec<(&'a str, &'a str)>,
}

impl Default for Opts<'_> {
    fn default() -> Self {
        Opts {
            timeout: Some(Duration::from_secs(15)),
            cwd: None,
            input: None,
            cancel: None,
            env: Vec::new(),
        }
    }
}

impl<'a> Opts<'a> {
    pub fn timeout(secs: u64) -> Self {
        Opts {
            timeout: (secs > 0).then(|| Duration::from_secs(secs)),
            ..Default::default()
        }
    }
    pub fn cancel(mut self, token: &CancellationToken) -> Self {
        self.cancel = Some(token.clone());
        self
    }
    pub fn cwd(mut self, dir: &'a Path) -> Self {
        self.cwd = Some(dir);
        self
    }
}

/// Kills a process group when dropped, unless it has already ended.
pub struct Group {
    pid: Option<i32>,
}

impl Group {
    pub fn kill(&mut self) {
        if let Some(pid) = self.pid.take() {
            // SAFETY: kill has no memory effects; a negative pid names the process group.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    pub fn disarm(&mut self) {
        self.pid = None;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

/// A running program and the guard that kills its group.
pub struct Proc {
    pub child: tokio::process::Child,
    pub group: Group,
}

/// Starts a program in a new process group, in the C locale, with its output piped.
pub fn spawn<S: AsRef<OsStr>>(program: &str, args: &[S], opts: &Opts) -> std::io::Result<Proc> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .stdin(if opts.input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    for (k, v) in &opts.env {
        cmd.env(k, v);
    }
    if let Some(dir) = opts.cwd {
        cmd.current_dir(dir);
    }
    let child = cmd.spawn()?;
    let pid = child.id().map(|p| p as i32);
    Ok(Proc {
        child,
        group: Group { pid },
    })
}

/// Runs a program to its end. Err only when it was cancelled: a program that could not start
/// or failed gives ok false and its error output.
pub async fn run<S: AsRef<OsStr>>(program: &str, args: &[S], opts: Opts<'_>) -> ApiResult<Output> {
    if opts.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
        return Err(ApiError::cancelled());
    }
    let mut proc = match spawn(program, args, &opts) {
        Ok(p) => p,
        Err(e) => {
            return Ok(Output {
                ok: false,
                code: -1,
                stdout: String::new(),
                stderr: format!("{program}: {e}"),
            });
        }
    };
    if let (Some(input), Some(mut stdin)) = (opts.input.clone(), proc.child.stdin.take()) {
        tokio::spawn(async move {
            let _ = stdin.write_all(&input).await;
        });
    }
    let cancel = opts.cancel.clone().unwrap_or_default();
    let limit = opts.timeout.unwrap_or(Duration::from_secs(u64::MAX / 4));
    let Proc { child, mut group } = proc;
    let waited = tokio::select! {
        out = child.wait_with_output() => Some(out),
        _ = tokio::time::sleep(limit) => None,
        _ = cancel.cancelled() => {
            group.kill();
            return Err(ApiError::cancelled());
        }
    };
    match waited {
        Some(Ok(out)) => {
            group.disarm();
            Ok(Output {
                ok: out.status.success(),
                code: out.status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            })
        }
        Some(Err(e)) => Ok(Output {
            ok: false,
            code: -1,
            stdout: String::new(),
            stderr: e.to_string(),
        }),
        None => {
            group.kill();
            Ok(Output {
                ok: false,
                code: -1,
                stdout: String::new(),
                stderr: format!("{program} took too long and was stopped."),
            })
        }
    }
}

/// Where a program is on PATH, if anywhere.
pub fn which(program: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into());
    std::env::split_paths(&path).map(|d| d.join(program)).find(|p| {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

pub fn has(program: &str) -> bool {
    which(program).is_some()
}

pub fn read_text(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Non-empty trimmed lines.
pub fn lines(text: &str) -> Vec<&str> {
    text.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect()
}

/// The last meaningful line of a program's error output, for showing to the user.
pub fn reason(out: &Output, fallback: &str) -> String {
    let mut all = lines(&out.stderr);
    all.extend(lines(&out.stdout));
    all.last().map(|s| s.to_string()).unwrap_or_else(|| fallback.to_string())
}

pub fn is_root() -> bool {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runs_and_reports() {
        let out = run("sh", &["-c", "echo out; echo err >&2; exit 3"], Opts::default()).await.unwrap();
        assert!(!out.ok);
        assert_eq!(out.code, 3);
        assert_eq!(out.stdout.trim(), "out");
        assert_eq!(reason(&out, "x"), "out");
        let missing = run("no-such-program-here", &[] as &[&str], Opts::default()).await.unwrap();
        assert!(!missing.ok);
    }

    #[tokio::test]
    async fn stops_at_the_time_limit_and_on_cancel() {
        let start = std::time::Instant::now();
        let out = run(
            "sleep",
            &["30"],
            Opts {
                timeout: Some(Duration::from_millis(200)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(!out.ok);
        assert!(start.elapsed() < Duration::from_secs(5));
        let token = CancellationToken::new();
        let t = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            t.cancel();
        });
        let err = run("sleep", &["30"], Opts::timeout(0).cancel(&token)).await.unwrap_err();
        assert!(err.is_cancelled());
    }
}
