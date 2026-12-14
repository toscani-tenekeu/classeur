//! Archives: look inside, extract, compress, and stream a selection as one zip.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::Duration;

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

use crate::db::{self, Activity};
use crate::error::{ApiError, ApiResult};
use crate::fsops::{must_write, path, path_value};
use crate::jobs::{self, Job};
use crate::paths::{join, name_of, parent_of};
use crate::sys::{self, Opts, Proc};
use crate::transfer::{free_name, remove_any, size_of};

const SUFFIXES: [(&str, &str); 18] = [
    (".tar.gz", "tar.gz"),
    (".tgz", "tar.gz"),
    (".tar.xz", "tar.xz"),
    (".txz", "tar.xz"),
    (".tar.bz2", "tar.bz2"),
    (".tbz2", "tar.bz2"),
    (".tbz", "tar.bz2"),
    (".tar.zst", "tar.zst"),
    (".tzst", "tar.zst"),
    (".tar", "tar"),
    (".zip", "zip"),
    (".jar", "zip"),
    (".war", "zip"),
    (".7z", "7z"),
    (".rar", "rar"),
    (".gz", "gz"),
    (".xz", "xz"),
    (".bz2", "bz2"),
];

/// The archive format of a file name, and the name without its suffix.
pub fn format_of(name: &str) -> Option<(&'static str, String)> {
    let lower = name.to_lowercase();
    SUFFIXES
        .iter()
        .find(|(suffix, _)| lower.ends_with(suffix) && lower.len() > suffix.len())
        .map(|(suffix, format)| (*format, name[..name.len() - suffix.len()].to_string()))
}

fn tar_flag(format: &str) -> Option<&'static [&'static str]> {
    match format {
        "tar" => Some(&[]),
        "tar.gz" => Some(&["-z"]),
        "tar.xz" => Some(&["-J"]),
        "tar.bz2" => Some(&["-j"]),
        "tar.zst" => Some(&["--zstd"]),
        _ => None,
    }
}

fn seven_zip() -> Option<String> {
    ["7z", "7zz", "7za"]
        .iter()
        .find_map(|p| sys::which(p))
        .map(|p| p.to_string_lossy().into_owned())
}

/// The program missing to handle a format, if any.
fn missing_tool(format: &str) -> Option<&'static str> {
    if format == "zip" {
        return (!sys::has("unzip")).then_some("unzip");
    }
    if tar_flag(format).is_some() {
        if !sys::has("tar") {
            return Some("tar");
        }
        return (format == "tar.zst" && !sys::has("zstd")).then_some("zstd");
    }
    if format == "7z" || format == "rar" {
        return seven_zip().is_none().then_some("7-Zip (7z)");
    }
    let program = match format {
        "gz" => "gzip",
        "xz" => "xz",
        _ => "bzip2",
    };
    (!sys::has(program)).then_some(match format {
        "gz" => "gz",
        "xz" => "xz",
        _ => "bz2",
    })
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ArchiveEntry {
    pub name: String,
    pub size: u64,
    pub directory: bool,
}

pub fn parse_unzip(out: &str) -> Vec<ArchiveEntry> {
    let line_re = Regex::new(r"^\s*(\d+)\s+\S+\s+\S+\s+(.+)$").unwrap();
    let dashes = Regex::new(r"^-+$").unwrap();
    out.lines()
        .filter_map(|l| {
            let c = line_re.captures(l)?;
            let name = c[2].to_string();
            if dashes.is_match(name.trim()) || name == "Name" {
                return None;
            }
            Some(ArchiveEntry {
                size: c[1].parse().unwrap_or(0),
                directory: name.ends_with('/'),
                name,
            })
        })
        .collect()
}

pub fn parse_tar(out: &str) -> Vec<ArchiveEntry> {
    // drwxr-xr-x user/group 0 2024-01-01 10:00 name
    let re = Regex::new(r"^(\S)\S*\s+\S+\s+(\d+)\s+\S+\s+\S+\s+(.+?)(?: -> .*)?$").unwrap();
    out.lines()
        .filter_map(|l| {
            let c = re.captures(l)?;
            Some(ArchiveEntry {
                name: c[3].to_string(),
                size: c[2].parse().unwrap_or(0),
                directory: &c[1] == "d",
            })
        })
        .collect()
}

pub fn parse_7z(out: &str) -> Vec<ArchiveEntry> {
    let blocks = Regex::new(r"\n\s*\n").unwrap();
    let path_re = Regex::new(r"(?m)^Path = (.+)$").unwrap();
    let size_re = Regex::new(r"(?m)^Size = (\d+)$").unwrap();
    let dir_re = Regex::new(r"(?m)^(Attributes = D|Folder = \+)").unwrap();
    blocks
        .split(out)
        .filter_map(|b| {
            let name = path_re.captures(b)?[1].trim_end_matches('\r').to_string();
            Some(ArchiveEntry {
                name,
                size: size_re.captures(b).and_then(|c| c[1].parse().ok()).unwrap_or(0),
                directory: dir_re.is_match(b),
            })
        })
        .collect()
}

/// What is inside an archive, without extracting it.
pub async fn list_archive(input: Option<&str>) -> ApiResult<Value> {
    let target = path(input)?;
    let (format, stem) = format_of(name_of(&target)).ok_or_else(|| ApiError::bad("This is not an archive Classeur knows."))?;
    if let Some(missing) = missing_tool(format) {
        return Err(ApiError::bad(format!("Install {missing} on the server to open this archive.")));
    }
    let fail = |out: &sys::Output| ApiError::bad(sys::reason(out, "The archive could not be read."));
    let entries = if format == "zip" {
        let out = sys::run("unzip", &["-l", "--", &target], Opts::timeout(60)).await?;
        if !out.ok {
            return Err(fail(&out));
        }
        parse_unzip(&out.stdout)
    } else if let Some(flag) = tar_flag(format) {
        let mut args: Vec<&str> = flag.to_vec();
        args.extend(["-tvf", &target]);
        let out = sys::run("tar", &args, Opts::timeout(120)).await?;
        if !out.ok {
            return Err(fail(&out));
        }
        parse_tar(&out.stdout)
    } else if format == "7z" || format == "rar" {
        let out = sys::run(
            &seven_zip().unwrap_or_default(),
            &["l", "-slt", "-ba", "--", &target],
            Opts::timeout(120),
        )
        .await?;
        if !out.ok {
            return Err(fail(&out));
        }
        parse_7z(&out.stdout)
    } else {
        vec![ArchiveEntry {
            name: stem,
            size: fs::metadata(&target)?.len(),
            directory: false,
        }]
    };
    let total: u64 = entries.iter().map(|e| e.size).sum();
    let count = entries.len();
    let shown: Vec<&ArchiveEntry> = entries.iter().take(2000).collect();
    Ok(json!({ "path": target, "format": format, "count": count, "total": total, "truncated": count > 2000, "entries": shown }))
}

/// Gives extracted files to the owner of the folder they land in, instead of root.
async fn adopt(target: &str, parent: &str) {
    let Ok(owner) = fs::metadata(parent) else { return };
    if owner.uid() == 0 {
        return;
    }
    let ids = format!("{}:{}", owner.uid(), owner.gid());
    let _ = sys::run("chown", &["-R", "-h", "--", &ids, target], Opts::timeout(300)).await;
}

/// Runs a program for a job, updating its progress with measure() every period, and stops with the job.
async fn run_with_progress<F, Fut>(
    h: &jobs::Handle,
    program: &str,
    args: &[String],
    cwd: Option<&std::path::Path>,
    period: Duration,
    measure: F,
) -> ApiResult<sys::Output>
where
    F: Fn() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = u64> + Send,
{
    let progress = {
        let h = h.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(period).await;
                let n = measure().await;
                h.set_done(n);
            }
        })
    };
    let mut opts = Opts::timeout(0).cancel(&h.token);
    opts.cwd = cwd;
    let out = sys::run(program, args, opts).await;
    progress.abort();
    out
}

fn last_line(out: &sys::Output, fallback: &str) -> String {
    out.stderr
        .trim()
        .lines()
        .last()
        .filter(|l| !l.trim().is_empty())
        .map(String::from)
        .unwrap_or_else(|| fallback.to_string())
}

pub async fn start_extract(input: Option<&str>, destination: Option<&str>) -> ApiResult<Job> {
    let archive = path(input)?;
    let (format, stem) = format_of(name_of(&archive)).ok_or_else(|| ApiError::bad("This is not an archive Classeur knows."))?;
    if let Some(missing) = missing_tool(format) {
        return Err(ApiError::bad(format!("Install {missing} on the server to extract this archive.")));
    }
    let parent = match destination.filter(|d| !d.is_empty()) {
        Some(d) => path(Some(d))?,
        None => parent_of(&archive),
    };
    must_write(&parent)?;
    let title = format!("Extracting {}", name_of(&archive));
    Ok(jobs::start(
        jobs::init("extract", title, "bytes", vec![parent.clone()]),
        move |h| async move {
            // Unpack into a hidden folder first, then put the result in place in one step.
            let work = join(&parent, &format!(".{stem}.classeur-extract-{}", crate::now_ms()));
            fs::create_dir(&work)?;
            let result: ApiResult<String> = async {
                let (program, args): (String, Vec<String>) = match format {
                    "gz" | "xz" | "bz2" => {
                        let p = match format {
                            "gz" => "gzip",
                            "xz" => "xz",
                            _ => "bzip2",
                        };
                        let script = format!("{p} -dc -- \"$1\" > \"$2\"");
                        (
                            "sh".into(),
                            vec!["-c".into(), script, "extract".into(), archive.clone(), join(&work, &stem)],
                        )
                    }
                    "zip" => (
                        "unzip".into(),
                        vec!["-q".into(), "-o".into(), archive.clone(), "-d".into(), work.clone()],
                    ),
                    f if tar_flag(f).is_some() => {
                        // GNU tar refuses names with ".." and strips leading slashes by default.
                        let mut a: Vec<String> = tar_flag(f).unwrap().iter().map(|s| s.to_string()).collect();
                        a.extend(["-xf".into(), archive.clone(), "-C".into(), work.clone(), "--no-same-owner".into()]);
                        ("tar".into(), a)
                    }
                    _ => (
                        seven_zip().unwrap_or_default(),
                        vec!["x".into(), "-y".into(), format!("-o{work}"), "--".into(), archive.clone()],
                    ),
                };
                let w = work.clone();
                let out = run_with_progress(&h, &program, &args, None, Duration::from_millis(1500), move || {
                    let w = w.clone();
                    async move { size_of(&w).await }
                })
                .await?;
                h.check()?;
                if !out.ok {
                    let message = last_line(&out, "The archive could not be extracted.");
                    db::log(Activity {
                        area: "archive",
                        action: "Extract failed",
                        target: &archive,
                        detail: &message,
                        failed: true,
                        ..Default::default()
                    });
                    return Err(ApiError::bad(message));
                }
                h.set_done(size_of(&work).await);
                // An archive holding one folder (or one file) lands as that item; anything else gets its own folder.
                let inside: Vec<String> = fs::read_dir(&work)?
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                let target = if inside.len() == 1 {
                    let name = &inside[0];
                    let mut target = join(&parent, name);
                    if fs::symlink_metadata(&target).is_ok() {
                        target = free_name(&parent, name)?;
                    }
                    fs::rename(join(&work, name), &target)?;
                    target
                } else {
                    let mut target = join(&parent, &stem);
                    if fs::symlink_metadata(&target).is_ok() {
                        target = free_name(&parent, &stem)?;
                    }
                    fs::rename(&work, &target)?;
                    target
                };
                adopt(&target, &parent).await;
                db::log(Activity {
                    area: "archive",
                    action: "Extracted",
                    target: &format!("{archive} → {target}"),
                    ..Default::default()
                });
                Ok(format!("Extracted to {target}."))
            }
            .await;
            let w = work.clone();
            let _ = tokio::task::spawn_blocking(move || remove_any(&w)).await;
            result.map(Some)
        },
    ))
}

pub async fn start_compress(inputs: &[Value], name: Option<&str>, format: Option<&str>) -> ApiResult<Job> {
    let sources: Vec<String> = inputs.iter().take(5000).map(path_value).collect::<ApiResult<_>>()?;
    if sources.is_empty() {
        return Err(ApiError::bad("Nothing selected."));
    }
    let parent = parent_of(&sources[0]);
    if sources.iter().any(|s| parent_of(s) != parent) {
        return Err(ApiError::bad("Pick items from one folder."));
    }
    let format = match format {
        Some(f @ ("zip" | "tar.gz" | "tar.xz")) => f.to_string(),
        _ => return Err(ApiError::bad("Unknown format.")),
    };
    if format == "zip" && !sys::has("zip") {
        return Err(ApiError::bad("Install zip on the server to make zip archives, or choose tar.gz."));
    }
    let base = name
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(String::from)
        .unwrap_or_else(|| name_of(&sources[0]).to_string());
    if base.contains('/') {
        return Err(ApiError::bad("A name cannot contain a slash."));
    }
    let file = if base.to_lowercase().ends_with(&format!(".{format}")) {
        base
    } else {
        format!("{base}.{format}")
    };
    let mut target = join(&parent, &file);
    if fs::symlink_metadata(&target).is_ok() {
        target = free_name(&parent, &file)?;
    }
    must_write(&target)?;
    let names: Vec<String> = sources.iter().map(|s| name_of(s).to_string()).collect();
    let mut args: Vec<String> = if format == "zip" {
        vec!["-r".into(), "-q".into(), "-y".into(), target.clone(), "--".into()]
    } else {
        vec![if format == "tar.gz" { "-czf" } else { "-cJf" }.into(), target.clone(), "--".into()]
    };
    args.extend(names.iter().cloned());
    let program = if format == "zip" { "zip" } else { "tar" };
    let mut total = 0;
    for s in &sources {
        total += size_of(s).await;
    }
    let title = format!(
        "Compressing {}",
        if names.len() == 1 {
            names[0].clone()
        } else {
            format!("{} items", names.len())
        }
    );
    let mut init = jobs::init("compress", title, "bytes", vec![parent.clone()]);
    init.total = total;
    Ok(jobs::start(init, move |h| async move {
        let t = target.clone();
        let out = run_with_progress(
            &h,
            program,
            &args,
            Some(std::path::Path::new(&parent)),
            Duration::from_secs(1),
            move || {
                let t = t.clone();
                async move { fs::metadata(&t).map(|m| m.len()).unwrap_or(0) }
            },
        )
        .await;
        if h.cancelled() || out.is_err() {
            let _ = fs::remove_file(&target);
            return Err(ApiError::cancelled());
        }
        let out = out?;
        if !out.ok {
            let _ = fs::remove_file(&target);
            let message = last_line(&out, "The archive could not be made.");
            db::log(Activity {
                area: "archive",
                action: "Compress failed",
                target: &target,
                detail: &message,
                failed: true,
                ..Default::default()
            });
            return Err(ApiError::bad(message));
        }
        adopt(&target, &parent).await;
        let size = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
        h.set_done(size);
        db::log(Activity {
            area: "archive",
            action: "Compressed",
            target: &target,
            detail: &names.join("\n"),
            ..Default::default()
        });
        Ok(Some(format!(
            "{} made: {:.1} MB from {:.1} MB.",
            name_of(&target),
            size as f64 / 1024.0 / 1024.0,
            total as f64 / 1024.0 / 1024.0
        )))
    }))
}

/// A selection streamed as one archive.
pub struct Stream {
    pub proc: Proc,
    pub name: String,
    pub content_type: &'static str,
}

/// Streams several items, or a folder, as one zip (or tar.gz without zip), without writing it to disk.
/// The program stops when the browser stops the download.
pub fn zip_stream(inputs: &[String]) -> ApiResult<Stream> {
    let sources: Vec<String> = inputs.iter().map(|s| path(Some(s))).collect::<ApiResult<_>>()?;
    let parent = parent_of(&sources[0]);
    if sources.iter().any(|s| parent_of(s) != parent) {
        return Err(ApiError::bad("Pick items from one folder."));
    }
    let names: Vec<String> = sources.iter().map(|s| name_of(s).to_string()).collect();
    let label = if names.len() == 1 {
        names[0].clone()
    } else {
        Some(name_of(&parent)).filter(|n| !n.is_empty()).unwrap_or("files").to_string()
    };
    let use_zip = sys::has("zip");
    let mut args: Vec<String> = if use_zip {
        vec!["-r".into(), "-q".into(), "-y".into(), "-".into(), "--".into()]
    } else {
        vec!["-czf".into(), "-".into(), "--".into()]
    };
    args.extend(names.iter().cloned());
    let mut opts = Opts::timeout(0);
    opts.cwd = Some(std::path::Path::new(&parent));
    let proc = sys::spawn(if use_zip { "zip" } else { "tar" }, &args, &opts).map_err(|e| ApiError::bad(e.to_string()))?;
    let target = if sources.len() == 1 { sources[0].clone() } else { parent.clone() };
    db::log(Activity {
        area: "files",
        action: "Downloaded as an archive",
        target: &target,
        detail: &names.join("\n"),
        ..Default::default()
    });
    Ok(Stream {
        proc,
        name: format!("{label}.{}", if use_zip { "zip" } else { "tar.gz" }),
        content_type: if use_zip { "application/zip" } else { "application/gzip" },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_formats() {
        assert_eq!(format_of("site.TAR.GZ"), Some(("tar.gz", "site".into())));
        assert_eq!(format_of("a.tgz"), Some(("tar.gz", "a".into())));
        assert_eq!(format_of("dump.sql.gz"), Some(("gz", "dump.sql".into())));
        assert_eq!(format_of("app.jar"), Some(("zip", "app".into())));
        assert_eq!(format_of(".zip"), None);
        assert_eq!(format_of("notes.txt"), None);
    }

    #[test]
    fn reads_listings() {
        let unzip = "Archive:  a.zip\n  Length      Date    Time    Name\n---------  ---------- -----   ----\n        0  2024-01-01 10:00   dir/\n       12  2024-01-01 10:00   dir/a b.txt\n---------                     -------\n       12                     2 files\n";
        assert_eq!(
            parse_unzip(unzip),
            vec![
                ArchiveEntry {
                    name: "dir/".into(),
                    size: 0,
                    directory: true
                },
                ArchiveEntry {
                    name: "dir/a b.txt".into(),
                    size: 12,
                    directory: false
                }
            ]
        );
        let tar = "drwxr-xr-x root/root         0 2024-01-01 10:00 site/\n-rw-r--r-- root/root       120 2024-01-01 10:00 site/index.html\nlrwxrwxrwx root/root         0 2024-01-01 10:00 site/l -> index.html\n";
        let t = parse_tar(tar);
        assert_eq!(t.len(), 3);
        assert!(t[0].directory && t[1].size == 120 && t[2].name == "site/l");
        let seven = "Path = a\nFolder = +\nSize = 0\n\nPath = a/b.txt\nFolder = -\nSize = 5\nAttributes = A\n";
        let s = parse_7z(seven);
        assert_eq!(
            s,
            vec![
                ArchiveEntry {
                    name: "a".into(),
                    size: 0,
                    directory: true
                },
                ArchiveEntry {
                    name: "a/b.txt".into(),
                    size: 5,
                    directory: false
                }
            ]
        );
    }
}
