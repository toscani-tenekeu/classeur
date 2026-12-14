//! Updating Classeur from its GitHub releases: check for newer versions, download the program for this
//! processor, check it against its published checksum and that it starts, then put it in place and exit
//! so the service manager starts the new version. A failed update changes nothing.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::config;
use crate::db::{self, Activity};
use crate::jobs;
use crate::sys::{self, Opts};

pub const REPO: &str = "toscani-tenekeu/classeur";

/// The commit this program was built from, when the build knew it.
pub const COMMIT: &str = match option_env!("CLASSEUR_COMMIT") {
    Some(c) => c,
    None => "",
};

#[derive(Debug, Clone, Serialize)]
pub struct Release {
    /// The version tag, such as v1.0.1, in the place the interface shows a commit hash.
    pub hash: String,
    pub subject: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    /// False when this copy was not installed by the installer, so it cannot update itself.
    pub managed: bool,
    pub version: &'static str,
    pub commit: &'static str,
    pub latest_version: Option<String>,
    pub available: bool,
    /// Newer releases, newest first.
    pub commits: Vec<Release>,
    pub checked_at: Option<i64>,
    pub error: Option<String>,
    pub installing: bool,
    pub auto: bool,
}

#[derive(Default)]
struct State {
    releases: Vec<Release>,
    latest: Option<String>,
    error: Option<String>,
    installing: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().unwrap_or_else(|p| p.into_inner());
    f(guard.get_or_insert_with(State::default))
}

/// Where the installer puts the program.
pub fn installed_binary() -> PathBuf {
    config::get().root.join("bin").join("classeur")
}

/// True when this program is the installed copy, run by a service manager that restarts it.
pub fn managed() -> bool {
    let exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    let installed = installed_binary().canonicalize().ok();
    exe.is_some() && exe == installed && sys::is_root()
}

pub fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let v = v.trim().strip_prefix('v').unwrap_or(v.trim());
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || p.len() > 6 || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some((parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?))
}

pub fn state() -> UpdateState {
    with(|s| UpdateState {
        managed: managed(),
        version: crate::VERSION,
        commit: COMMIT,
        latest_version: s.latest.clone(),
        available: !s.releases.is_empty(),
        commits: s.releases.clone(),
        checked_at: db::get_setting("update_checked_at").and_then(|v| v.parse().ok()),
        error: s.error.clone(),
        installing: s.installing,
        auto: db::get_setting("auto_update").as_deref() == Some("1"),
    })
}

pub fn set_auto(enabled: bool) {
    db::set_setting("auto_update", if enabled { "1" } else { "0" });
}

async fn curl(args: &[&str], timeout: u64) -> Result<Vec<u8>, String> {
    let mut all = vec!["-fsSL", "--proto", "=https", "--proto-redir", "=https", "--max-time"];
    let limit = timeout.to_string();
    all.push(&limit);
    all.extend(args);
    let out = sys::run("curl", &all, Opts::timeout(timeout + 10)).await.map_err(|e| e.message)?;
    if !out.ok {
        return Err(sys::reason(&out, "The update server could not be reached."));
    }
    Ok(out.stdout.into_bytes())
}

/// The releases newer than this one, newest first, from the GitHub API's answer.
pub fn newer_releases(list: &Value, current: &str) -> Vec<Release> {
    let now = parse_version(current).unwrap_or((0, 0, 0));
    let mut found: Vec<((u32, u32, u32), Release)> = list
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|r| r["draft"] != true && r["prerelease"] != true)
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            let v = parse_version(tag)?;
            (v > now).then(|| {
                let name = r["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(tag).to_string();
                let at = r["published_at"].as_str().and_then(parse_time).unwrap_or(0);
                (
                    v,
                    Release {
                        hash: tag.to_string(),
                        subject: name,
                        at,
                    },
                )
            })
        })
        .collect();
    found.sort_by_key(|r| std::cmp::Reverse(r.0));
    found.into_iter().map(|(_, r)| r).collect()
}

/// Milliseconds from an RFC 3339 time in UTC, as GitHub gives: 2026-12-14T08:41:25Z.
pub fn parse_time(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() < 20 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| text.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, mi, s) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(((days * 86_400) + h * 3600 + mi * 60 + s) * 1000)
}

pub async fn check() -> UpdateState {
    if !managed() || with(|s| s.installing) {
        return state();
    }
    let answer = curl(
        &[
            "-H",
            "Accept: application/vnd.github+json",
            &format!("https://api.github.com/repos/{REPO}/releases?per_page=30"),
        ],
        60,
    )
    .await;
    db::set_setting("update_checked_at", &crate::now_ms().to_string());
    match answer.and_then(|b| {
        serde_json::from_slice::<Value>(&b).map_err(|_| "The update server sent an answer Classeur could not read.".to_string())
    }) {
        Ok(list) => {
            let releases = newer_releases(&list, crate::VERSION);
            with(|s| {
                s.latest = Some(
                    releases
                        .first()
                        .map(|r| r.hash.trim_start_matches('v').to_string())
                        .unwrap_or_else(|| crate::VERSION.into()),
                );
                s.releases = releases;
                s.error = None;
            });
        }
        Err(e) => with(|s| s.error = Some(e)),
    }
    state()
}

fn asset_name() -> String {
    format!("classeur-{}-linux", std::env::consts::ARCH)
}

#[derive(Serialize)]
pub struct Applied {
    pub ok: bool,
    pub message: String,
}

fn fail(message: impl Into<String>) -> Applied {
    let message = message.into();
    db::log(Activity {
        area: "update",
        action: "Update failed",
        detail: &message,
        failed: true,
        ..Default::default()
    });
    with(|s| s.installing = false);
    Applied { ok: false, message }
}

/// Downloads the newest release, checks it, puts it in place and restarts.
pub async fn apply() -> Applied {
    if !managed() {
        return Applied {
            ok: false,
            message: "This copy was not installed with the installer and cannot update itself.".into(),
        };
    }
    if with(|s| std::mem::replace(&mut s.installing, true)) {
        return Applied {
            ok: false,
            message: "An update is already being installed.".into(),
        };
    }
    if jobs::list().iter().any(|j| j.state == "running") {
        with(|s| s.installing = false);
        return Applied {
            ok: false,
            message: "A file operation is running. Try again when it has finished.".into(),
        };
    }
    let Some(tag) = with(|s| s.releases.first().map(|r| r.hash.clone())) else {
        with(|s| s.installing = false);
        return Applied {
            ok: true,
            message: "Already up to date.".into(),
        };
    };
    let version = tag.trim_start_matches('v').to_string();
    let base = format!("https://github.com/{REPO}/releases/download/{tag}/{}", asset_name());
    let binary = match curl(&[&base], 600).await {
        Ok(b) => b,
        Err(e) => return fail(format!("The update could not be downloaded. {e}")),
    };
    let sum = match curl(&[&format!("{base}.sha256")], 60).await {
        Ok(b) => String::from_utf8_lossy(&b)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_lowercase(),
        Err(e) => return fail(format!("The update's checksum could not be downloaded. {e}")),
    };
    if sum.len() != 64 || crate::hex(&Sha256::digest(&binary)) != sum {
        return fail("The download did not match its checksum. Nothing was changed.");
    }
    let target = installed_binary();
    let next = target.with_file_name(".classeur-next");
    if let Err(e) = std::fs::write(&next, &binary).and_then(|_| std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755))) {
        return fail(format!("The update could not be saved: {e}"));
    }
    // The new program must start and say it is that version.
    let started = sys::run(&next.to_string_lossy(), &["version"], Opts::timeout(30)).await.ok();
    if !started.is_some_and(|o| o.ok && o.stdout.contains(&version)) {
        let _ = std::fs::remove_file(&next);
        return fail("The downloaded program did not start. Nothing was changed.");
    }
    if let Err(e) = std::fs::rename(&next, &target) {
        let _ = std::fs::remove_file(&next);
        return fail(format!("The update could not be put in place: {e}"));
    }
    db::log(Activity {
        area: "update",
        action: "Updated",
        target: &format!("{} → {version}", crate::VERSION),
        ..Default::default()
    });
    // The service manager starts the new version as soon as this one exits.
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        std::process::exit(0);
    });
    Applied {
        ok: true,
        message: "Update installed. Restarting…".into(),
    }
}

async fn scheduled() {
    let s = check().await;
    if s.available && s.auto {
        apply().await;
    }
}

/// Checks 30 seconds after start, then every six hours, installing when automatic updates are on.
pub fn start_checks() {
    if !managed() {
        return;
    }
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            scheduled().await;
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3;rm"), None);
        assert_eq!(parse_time("2026-12-14T08:41:25Z"), Some(1_797_237_685_000));
    }

    #[test]
    fn lists_newer_releases() {
        let list = json!([
            { "tag_name": "v1.0.0", "name": "Classeur 1.0.0", "published_at": "2026-12-14T08:00:00Z" },
            { "tag_name": "v1.2.0", "name": "Classeur 1.2.0", "published_at": "2026-12-20T08:00:00Z" },
            { "tag_name": "v1.1.0", "name": "", "published_at": "2026-12-16T08:00:00Z" },
            { "tag_name": "v2.0.0-rc1", "prerelease": true },
            { "tag_name": "v1.3.0", "draft": true }
        ]);
        let found = newer_releases(&list, "1.0.0");
        assert_eq!(found.iter().map(|r| r.hash.as_str()).collect::<Vec<_>>(), vec!["v1.2.0", "v1.1.0"]);
        assert_eq!(found[1].subject, "v1.1.0");
    }
}
