//! Search, the end of a file, and permissions and owners.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::time::{Duration, Instant};

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::db::{self, Activity};
use crate::error::{ApiError, ApiResult};
use crate::fsops::{blocking, modified, must_write, path};
use crate::jobs::{self, Job};
use crate::paths::{join, name_of, parent_of};
use crate::users::{accounts, names};
use crate::{config::DAY_MS, now_ms};

// ---- Search ---------------------------------------------------------------------------------------

const SKIP: [&str; 4] = ["/proc", "/sys", "/dev", "/run"];

pub struct SearchInput {
    pub path: Option<String>,
    pub query: String,
    pub extensions: Vec<String>,
    pub min_bytes: u64,
    pub days: f64,
    pub older_than: bool,
    /// any, file or directory.
    pub kind: String,
}

#[derive(Debug, Serialize)]
pub struct Found {
    pub path: String,
    pub name: String,
    pub kind: &'static str,
    pub size: u64,
    pub modified: f64,
    pub owner: String,
}

pub enum Matcher {
    Pattern(Regex),
    Text(String),
}

impl Matcher {
    pub fn new(query: &str) -> Option<Matcher> {
        let text = query.trim().to_lowercase();
        if text.is_empty() {
            return None;
        }
        if text.contains('*') || text.contains('?') {
            let mut re = String::from("^");
            for c in text.chars() {
                match c {
                    '*' => re.push_str(".*"),
                    '?' => re.push('.'),
                    c => re.push_str(&regex::escape(&c.to_string())),
                }
            }
            re.push('$');
            return Regex::new(&re).ok().map(Matcher::Pattern);
        }
        Some(Matcher::Text(text))
    }
    pub fn matches(&self, name: &str) -> bool {
        let lower = name.to_lowercase();
        match self {
            Matcher::Pattern(r) => r.is_match(&lower),
            Matcher::Text(t) => lower.contains(t.as_str()),
        }
    }
}

pub fn clean_extensions(raw: &[String]) -> ApiResult<Vec<String>> {
    let valid = Regex::new(r"^[a-z0-9][a-z0-9.+_-]{0,19}$").unwrap();
    let list: Vec<String> = raw
        .iter()
        .map(|e| e.trim().trim_start_matches(['*', '.']).to_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    if list.iter().any(|e| !valid.is_match(e)) {
        return Err(ApiError::bad("Extensions can only contain letters, digits, dots and dashes."));
    }
    Ok(list)
}

/// Walks a folder for matching files. Stops after 2000 results or two minutes, or when the browser stops waiting.
pub async fn search(input: SearchInput) -> ApiResult<Value> {
    let root = path(input.path.as_deref())?;
    let by_name = Matcher::new(&input.query);
    let extensions = clean_extensions(&input.extensions)?;
    if by_name.is_none() && extensions.is_empty() && input.min_bytes == 0 && input.days == 0.0 {
        return Err(ApiError::bad("Give a name, an extension, a size or a date to search for."));
    }
    let who = names().await;
    // Dropping the request (a new search, a closed page, the Stop button) cancels the token, and the walk stops.
    let token = CancellationToken::new();
    let _stop = token.clone().drop_guard();
    blocking(move || {
        let limit = if input.days != 0.0 {
            now_ms() as f64 - input.days * DAY_MS as f64
        } else {
            0.0
        };
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut results: Vec<Found> = Vec::new();
        let mut truncated = false;
        let mut scanned: u64 = 0;
        let mut queue = vec![root.clone()];
        'walk: while let Some(dir) = queue.pop() {
            if token.is_cancelled() {
                return Err(ApiError::cancelled());
            }
            if Instant::now() > deadline {
                truncated = true;
                break;
            }
            let Ok(read) = fs::read_dir(&dir) else { continue };
            for item in read.flatten() {
                let name = item.file_name().to_string_lossy().into_owned();
                let full = join(&dir, &name);
                scanned += 1;
                let Ok(ft) = item.file_type() else { continue };
                if ft.is_dir() && !SKIP.contains(&full.as_str()) {
                    queue.push(full.clone());
                }
                let kind = if ft.is_symlink() {
                    "link"
                } else if ft.is_dir() {
                    "directory"
                } else if ft.is_file() {
                    "file"
                } else {
                    "other"
                };
                if (input.kind == "file" && kind != "file") || (input.kind == "directory" && kind != "directory") {
                    continue;
                }
                if by_name.as_ref().is_some_and(|m| !m.matches(&name)) {
                    continue;
                }
                let lower = name.to_lowercase();
                if !extensions.is_empty() && !extensions.iter().any(|e| lower.ends_with(&format!(".{e}"))) {
                    continue;
                }
                let Ok(info) = fs::symlink_metadata(&full) else { continue };
                if input.min_bytes > 0 && (kind != "file" || info.len() < input.min_bytes) {
                    continue;
                }
                let m = modified(&info);
                if limit != 0.0 && (if input.older_than { m >= limit } else { m < limit }) {
                    continue;
                }
                results.push(Found {
                    path: full,
                    name,
                    kind,
                    size: if kind == "directory" { 0 } else { info.len() },
                    modified: m,
                    owner: who.user(info.uid()),
                });
                if results.len() >= 2000 {
                    truncated = true;
                    break 'walk;
                }
            }
        }
        Ok(json!({ "path": root, "results": results, "truncated": truncated, "scanned": scanned }))
    })
    .await
}

// ---- Viewing ---------------------------------------------------------------------------------------

/// The last lines of a file, read from its end, so huge logs open instantly.
pub async fn tail(input: Option<&str>, count: usize) -> ApiResult<Value> {
    let target = path(input)?;
    blocking(move || {
        use std::io::{Read, Seek, SeekFrom};
        let info = fs::metadata(&target)?;
        if !info.is_file() {
            return Err(ApiError::bad("Only files can be read."));
        }
        let want = if count == 0 { 500 } else { count.clamp(10, 5000) };
        let length = info.len().min(2 * 1024 * 1024);
        let mut f = fs::File::open(&target)?;
        f.seek(SeekFrom::Start(info.len() - length))?;
        let mut buf = Vec::with_capacity(length as usize);
        f.take(length).read_to_end(&mut buf)?;
        let text = String::from_utf8_lossy(&buf);
        let mut all: Vec<&str> = text.split('\n').collect();
        if length < info.len() {
            all.remove(0);
        }
        if all.last() == Some(&"") {
            all.pop();
        }
        let start = all.len().saturating_sub(want);
        Ok(json!({ "path": target, "size": info.len(), "modified": modified(&info), "lines": &all[start..] }))
    })
    .await
}

// ---- Permissions and owners ------------------------------------------------------------------------

pub fn valid_mode(mode: &str) -> bool {
    (3..=4).contains(&mode.len()) && mode.bytes().all(|b| (b'0'..=b'7').contains(&b))
}

pub struct PermissionsInput {
    pub paths: Vec<Value>,
    pub file_mode: Option<String>,
    pub folder_mode: Option<String>,
    pub user: Option<String>,
    pub group: Option<String>,
    pub recursive: bool,
}

fn walk(target: &str, visit: &mut dyn FnMut(&str, bool, bool) -> ApiResult<()>) -> ApiResult<()> {
    let info = fs::symlink_metadata(target)?;
    let (dir, link) = (info.is_dir(), info.file_type().is_symlink());
    visit(target, dir, link)?;
    if dir && !link {
        let mut children: Vec<String> = fs::read_dir(target)?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        children.sort();
        for name in children {
            walk(&join(target, &name), visit)?;
        }
    }
    Ok(())
}

pub async fn start_permissions(input: PermissionsInput) -> ApiResult<Job> {
    let targets: Vec<String> = input
        .paths
        .iter()
        .take(5000)
        .map(crate::fsops::path_value)
        .collect::<ApiResult<_>>()?;
    if targets.is_empty() {
        return Err(ApiError::bad("Nothing selected."));
    }
    for t in &targets {
        must_write(t)?;
    }
    let file_mode = input.file_mode.filter(|m| !m.is_empty());
    let folder_mode = input.folder_mode.filter(|m| !m.is_empty());
    if file_mode.as_deref().is_some_and(|m| !valid_mode(m)) || folder_mode.as_deref().is_some_and(|m| !valid_mode(m)) {
        return Err(ApiError::bad("Permissions are three or four digits from 0 to 7, like 755."));
    }
    let all = accounts().await;
    let wanted_user = input.user.filter(|u| !u.is_empty());
    let wanted_group = input.group.filter(|g| !g.is_empty());
    let user = wanted_user.as_ref().and_then(|n| all.users.iter().find(|a| &a.name == n).cloned());
    let group = wanted_group
        .as_ref()
        .and_then(|n| all.groups.iter().find(|a| &a.name == n).cloned());
    if wanted_user.is_some() && user.is_none() {
        return Err(ApiError::bad("That user does not exist on this server."));
    }
    if wanted_group.is_some() && group.is_none() {
        return Err(ApiError::bad("That group does not exist on this server."));
    }
    if file_mode.is_none() && folder_mode.is_none() && user.is_none() && group.is_none() {
        return Err(ApiError::bad("Nothing to change."));
    }
    let mut parts = Vec::new();
    if file_mode.is_some() || folder_mode.is_some() {
        let modes: Vec<String> = [
            file_mode.as_ref().map(|m| format!("files {m}")),
            folder_mode.as_ref().map(|m| format!("folders {m}")),
        ]
        .into_iter()
        .flatten()
        .collect();
        parts.push(format!("permissions {}", modes.join(", ")));
    }
    if user.is_some() || group.is_some() {
        parts.push(format!(
            "owner {}:{}",
            user.as_ref().map(|u| u.name.as_str()).unwrap_or("…"),
            group.as_ref().map(|g| g.name.as_str()).unwrap_or("…")
        ));
    }
    let changes = parts.join("; ");
    let title = if targets.len() == 1 {
        format!("Changing {}", name_of(&targets[0]))
    } else {
        format!("Changing {} items", targets.len())
    };
    let mut folders: Vec<String> = targets.iter().map(|t| parent_of(t)).collect();
    folders.dedup();
    let recursive = input.recursive;
    Ok(jobs::start(
        jobs::init("permissions", title, "items", folders),
        move |h| async move {
            let handle = h.clone();
            let targets2 = targets.clone();
            blocking(move || {
                let mut apply = |item: &str, dir: bool, link: bool| -> ApiResult<()> {
                    handle.check()?;
                    let result: std::io::Result<()> = (|| {
                        if user.is_some() || group.is_some() {
                            std::os::unix::fs::lchown(item, user.as_ref().map(|u| u.id), group.as_ref().map(|g| g.id))?;
                        }
                        // Links have no permissions of their own on Linux.
                        if !link && let Some(mode) = if dir { &folder_mode } else { &file_mode } {
                            fs::set_permissions(item, fs::Permissions::from_mode(u32::from_str_radix(mode, 8).unwrap_or(0o644)))?;
                        }
                        Ok(())
                    })();
                    if let Err(e) = result {
                        handle.error(format!("{item}: {}", crate::error::explain(&e)));
                    }
                    handle.add(1);
                    Ok(())
                };
                for t in &targets2 {
                    let r = if recursive {
                        walk(t, &mut apply)
                    } else {
                        match fs::symlink_metadata(t) {
                            Ok(info) => apply(t, info.is_dir(), info.file_type().is_symlink()),
                            Err(e) => Err(e.into()),
                        }
                    };
                    match r {
                        Err(e) if e.is_cancelled() => return Err(e),
                        Err(e) => handle.error(format!("{t}: {}", e.message)),
                        Ok(()) => {}
                    }
                }
                Ok(())
            })
            .await?;
            let errors = h.errors();
            let detail = format!(
                "{changes}{}\n{}",
                if recursive { ", including everything inside" } else { "" },
                errors.join("\n")
            );
            let target = if targets.len() == 1 {
                targets[0].clone()
            } else {
                parent_of(&targets[0])
            };
            db::log(Activity {
                area: "permissions",
                action: "Changed",
                target: &target,
                detail: detail.trim(),
                failed: !errors.is_empty(),
                ..Default::default()
            });
            let done = h.done();
            Ok(Some(format!("{done} {} changed.", if done == 1 { "item" } else { "items" })))
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_names() {
        let m = Matcher::new("*.LOG").unwrap();
        assert!(m.matches("error.log"));
        assert!(!m.matches("error.log.1"));
        let q = Matcher::new("a?c").unwrap();
        assert!(q.matches("ABC") && !q.matches("abbc"));
        let t = Matcher::new("conf").unwrap();
        assert!(t.matches("nginx.CONF.bak"));
        assert!(Matcher::new("  ").is_none());
        let dots = Matcher::new("a.b*").unwrap();
        assert!(dots.matches("a.bc") && !dots.matches("axbc"));
    }

    #[test]
    fn cleans_extensions_and_modes() {
        assert_eq!(
            clean_extensions(&["*.PHP".into(), " .log ".into(), "".into()]).unwrap(),
            vec!["php", "log"]
        );
        assert!(clean_extensions(&["a b".into()]).is_err());
        assert!(valid_mode("755") && valid_mode("0644") && !valid_mode("8") && !valid_mode("12345") && !valid_mode("abc"));
    }

    #[tokio::test]
    async fn reads_the_end_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log.txt");
        let text: String = (1..=100).map(|i| format!("line {i}\n")).collect();
        fs::write(&file, text).unwrap();
        let v = tail(Some(file.to_str().unwrap()), 10).await.unwrap();
        let lines = v["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 10);
        assert_eq!(lines[9], "line 100");
    }
}
