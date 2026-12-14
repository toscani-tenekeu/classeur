//! Copy, move, the trash and deleting for good.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::config::{self, DAY_MS, KEEP_TRASH_DAYS};
use crate::db::{self, Activity};
use crate::error::{ApiError, ApiResult};
use crate::fsops::{blocking, must_remove, must_write, path, path_value};
use crate::jobs::{self, Handle, Job};
use crate::paths::{contains_mount, join, mount_points, name_of, parent_of, within};
use crate::{now_ms, sys};

fn exists(target: &str) -> bool {
    fs::symlink_metadata(target).is_ok()
}

/// "report.pdf" becomes "report (2).pdf", the first name that is free.
pub fn free_name(dir: &str, name: &str) -> ApiResult<String> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..10_000)
        .map(|n| join(dir, &format!("{stem} ({n}){ext}")))
        .find(|c| !exists(c))
        .ok_or_else(|| ApiError::bad("No free name was found."))
}

/// Bytes used by a file or a whole folder.
pub async fn size_of(target: &str) -> u64 {
    let Ok(info) = fs::symlink_metadata(target) else { return 0 };
    if !info.is_dir() {
        return info.len();
    }
    let out = sys::run("du", &["-skx", "--", target], sys::Opts::timeout(60))
        .await
        .unwrap_or_default();
    sys::lines(&out.stdout)
        .last()
        .and_then(|l| l.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0)
        * 1024
}

fn dedup(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in list {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

// ---- Copy ---------------------------------------------------------------------------------------

fn count_bytes(target: &str, h: &Handle) -> ApiResult<u64> {
    h.check()?;
    let info = fs::symlink_metadata(target)?;
    if !info.is_dir() {
        return Ok(if info.is_file() { info.len() } else { 0 });
    }
    let mut total = 0;
    for e in fs::read_dir(target)?.flatten() {
        total += count_bytes(&join(target, &e.file_name().to_string_lossy()), h)?;
    }
    Ok(total)
}

fn copy_file(source: &str, target: &str, h: &Handle) -> ApiResult<()> {
    h.set_now(Some(source.to_string()));
    let mut input = fs::File::open(source)?;
    let mut output = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(target)?;
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    loop {
        h.check()?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n])?;
        h.add(n as u64);
    }
    Ok(())
}

fn set_times(target: &str, info: &fs::Metadata, follow: bool) {
    let times = [
        libc::timespec {
            tv_sec: info.atime(),
            tv_nsec: info.atime_nsec(),
        },
        libc::timespec {
            tv_sec: info.mtime(),
            tv_nsec: info.mtime_nsec(),
        },
    ];
    let Ok(c) = std::ffi::CString::new(target) else { return };
    // SAFETY: c and times are valid for the duration of the call.
    unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            c.as_ptr(),
            times.as_ptr(),
            if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW },
        );
    }
}

/// Copies a tree, keeping permissions, owners, times and links as they are.
pub fn copy_tree(source: &str, target: &str, h: &Handle) -> ApiResult<()> {
    h.check()?;
    let info = fs::symlink_metadata(source)?;
    let ft = info.file_type();
    if ft.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(source)?, target)?;
        let _ = std::os::unix::fs::lchown(target, Some(info.uid()), Some(info.gid()));
        set_times(target, &info, false);
        return Ok(());
    }
    if ft.is_dir() {
        fs::DirBuilder::new().mode(0o700).create(target)?;
        let mut names: Vec<String> = fs::read_dir(source)?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            if let Err(e) = copy_tree(&join(source, &name), &join(target, &name), h) {
                if h.cancelled() {
                    return Err(e);
                }
                h.error(format!("{}: {}", join(source, &name), e.message));
            }
        }
    } else if ft.is_file() {
        copy_file(source, target, h)?;
    } else {
        h.error(format!("{source}: special files such as sockets and devices are not copied."));
        return Ok(());
    }
    let _ = std::os::unix::fs::lchown(target, Some(info.uid()), Some(info.gid()));
    fs::set_permissions(target, fs::Permissions::from_mode(info.mode() & 0o7777))?;
    set_times(target, &info, true);
    Ok(())
}

// ---- Trash --------------------------------------------------------------------------------------

/// Items go to a trash folder on their own disk, so moving them there is instant and needs no space.
fn trash_root(target: &str, device: u64, data_device: u64) -> String {
    if device == data_device {
        return config::get().data_dir.join("trash").to_string_lossy().into_owned();
    }
    let mut mounts: Vec<String> = mount_points().into_iter().filter(|m| within(target, m)).collect();
    mounts.sort_by_key(|m| std::cmp::Reverse(m.len()));
    join(mounts.first().map(String::as_str).unwrap_or("/"), ".classeur-trash")
}

#[derive(Debug, Serialize, Clone)]
pub struct Failure {
    pub path: String,
    pub message: String,
}

pub async fn trash_items(inputs: &[Value]) -> ApiResult<Value> {
    let data_device = fs::metadata(&config::get().data_dir)?.dev();
    let mut moved: Vec<String> = Vec::new();
    let mut failed: Vec<Failure> = Vec::new();
    for input in inputs.iter().take(5000) {
        let mut target = String::new();
        let result: ApiResult<()> = async {
            target = path_value(input)?;
            must_remove(&target)?;
            if contains_mount(&target) {
                return Err(ApiError::bad("A disk is mounted inside this folder. Unmount it first."));
            }
            let info = fs::symlink_metadata(&target)?;
            let id = uuid::Uuid::new_v4().to_string();
            let folder = trash_root(&target, info.dev(), data_device);
            fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
            let stored = join(&folder, &id);
            let size = size_of(&target).await;
            fs::rename(&target, &stored)?;
            db::with(|c| {
                c.execute(
                    "INSERT INTO trash (id, original, stored, name, directory, size, deleted_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    params![id, target, stored, name_of(&target), info.is_dir() as i64, size as i64, now_ms()],
                )
            })?;
            Ok(())
        }
        .await;
        match result {
            Ok(()) => moved.push(target),
            Err(e) => failed.push(Failure {
                path: if target.is_empty() {
                    input.as_str().map(String::from).unwrap_or_else(|| input.to_string())
                } else {
                    target
                },
                message: e.message,
            }),
        }
    }
    if !moved.is_empty() {
        let action = if moved.len() == 1 {
            "Moved to trash".to_string()
        } else {
            format!("Moved {} items to trash", moved.len())
        };
        let target = if moved.len() == 1 { moved[0].clone() } else { parent_of(&moved[0]) };
        let detail = if moved.len() == 1 { String::new() } else { moved.join("\n") };
        db::log(Activity {
            area: "trash",
            action: &action,
            target: &target,
            detail: &detail,
            ..Default::default()
        });
    }
    failed.truncate(50);
    Ok(json!({ "ok": failed.is_empty(), "moved": moved.len(), "failed": failed }))
}

#[derive(Debug, Clone)]
pub struct TrashRow {
    pub id: String,
    pub original: String,
    pub stored: String,
    pub name: String,
    pub directory: bool,
    pub size: i64,
    pub deleted_at: i64,
}

fn rows(sql: &str, args: impl rusqlite::Params) -> ApiResult<Vec<TrashRow>> {
    Ok(db::with(|c| {
        c.prepare(sql)?
            .query_map(args, |r| {
                Ok(TrashRow {
                    id: r.get("id")?,
                    original: r.get("original")?,
                    stored: r.get("stored")?,
                    name: r.get("name")?,
                    directory: r.get::<_, i64>("directory")? == 1,
                    size: r.get("size")?,
                    deleted_at: r.get("deleted_at")?,
                })
            })?
            .collect()
    })?)
}

fn row(id: &str) -> Option<TrashRow> {
    rows("SELECT * FROM trash WHERE id = ?", [id]).ok()?.into_iter().next()
}

fn forget(id: &str) {
    let _ = db::with(|c| c.execute("DELETE FROM trash WHERE id = ?", [id]));
}

pub fn trash_list() -> ApiResult<Value> {
    let list: Vec<Value> = rows("SELECT * FROM trash ORDER BY deleted_at DESC", [])?
        .into_iter()
        .map(|r| json!({ "id": r.id, "original": r.original, "name": r.name, "directory": r.directory, "size": r.size, "deletedAt": r.deleted_at }))
        .collect();
    Ok(Value::Array(list))
}

pub async fn restore_items(ids: &[String]) -> ApiResult<Value> {
    let mut restored: Vec<String> = Vec::new();
    let mut failed: Vec<Failure> = Vec::new();
    for id in ids {
        let Some(row) = row(id) else { continue };
        let result: ApiResult<String> = (|| {
            if !exists(&row.stored) {
                forget(id);
                return Err(ApiError::bad("It is no longer in the trash."));
            }
            let dir = parent_of(&row.original);
            fs::create_dir_all(&dir)?;
            let target = if exists(&row.original) {
                free_name(&dir, &row.name)?
            } else {
                row.original.clone()
            };
            fs::rename(&row.stored, &target)?;
            forget(id);
            Ok(target)
        })();
        match result {
            Ok(t) => restored.push(t),
            Err(e) => failed.push(Failure {
                path: row.original.clone(),
                message: e.message,
            }),
        }
    }
    if !restored.is_empty() {
        let action = if restored.len() == 1 {
            "Restored".to_string()
        } else {
            format!("Restored {} items", restored.len())
        };
        db::log(Activity {
            area: "trash",
            action: &action,
            target: &restored.join("\n"),
            ..Default::default()
        });
    }
    Ok(json!({ "ok": failed.is_empty(), "restored": restored, "failed": failed }))
}

pub enum Purge<'a> {
    Ids(&'a [String]),
    All,
    Expired,
}

pub async fn purge_trash(which: Purge<'_>) -> ApiResult<Value> {
    let list = match which {
        Purge::All => rows("SELECT * FROM trash", [])?,
        Purge::Expired => rows("SELECT * FROM trash WHERE deleted_at < ?", [now_ms() - KEEP_TRASH_DAYS * DAY_MS])?,
        Purge::Ids(ids) => ids.iter().filter_map(|id| row(id)).collect(),
    };
    let mut freed: u64 = 0;
    let mut removed = 0;
    for r in list {
        let stored = r.stored.clone();
        let gone = blocking(move || {
            let result = match fs::symlink_metadata(&stored) {
                Ok(m) if m.is_dir() => fs::remove_dir_all(&stored),
                Ok(_) => fs::remove_file(&stored),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            };
            result.is_ok()
        })
        .await;
        if gone {
            forget(&r.id);
            freed += r.size.max(0) as u64;
            removed += 1;
        }
    }
    if removed > 0 {
        let action = match which {
            Purge::All => "Emptied the trash".to_string(),
            Purge::Ids(_) => format!("Deleted {removed} items for good"),
            Purge::Expired => format!("Removed {removed} items older than {KEEP_TRASH_DAYS} days"),
        };
        db::log(Activity {
            area: "trash",
            action: &action,
            freed,
            ..Default::default()
        });
    }
    Ok(json!({ "ok": true, "removed": removed, "freed": freed }))
}

/// Removes items older than 30 days from the trash, a minute after starting and then every hour.
pub fn start_trash_purge() {
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        loop {
            let _ = purge_trash(Purge::Expired).await;
            db::prune();
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    });
}

pub fn trash_row_exists(id: &str) -> bool {
    db::with(|c| c.query_row("SELECT 1 FROM trash WHERE id = ?", [id], |_| Ok(())).optional())
        .ok()
        .flatten()
        .is_some()
}

// ---- Jobs: copy, move, delete ---------------------------------------------------------------------

pub struct TransferInput {
    pub op: &'static str,
    pub sources: Vec<Value>,
    pub destination: Option<String>,
    /// rename, overwrite or skip.
    pub conflict: &'static str,
}

pub async fn start_transfer(input: TransferInput) -> ApiResult<Job> {
    let destination = path(input.destination.as_deref())?;
    if !fs::metadata(&destination).is_ok_and(|m| m.is_dir()) {
        return Err(ApiError::bad("The destination is not a folder."));
    }
    must_write(&destination)?;
    let sources: Vec<String> = input.sources.iter().take(5000).map(path_value).collect::<ApiResult<_>>()?;
    if sources.is_empty() {
        return Err(ApiError::bad("Nothing selected."));
    }
    let op = input.op;
    for s in &sources {
        if op == "move" {
            must_remove(s)?;
        }
        if within(&destination, s) {
            return Err(ApiError::bad(format!("A folder cannot be put inside itself: {}.", name_of(s))));
        }
    }
    let verb = if op == "copy" { "Copying" } else { "Moving" };
    let title = if sources.len() == 1 {
        format!("{verb} {} to {destination}", name_of(&sources[0]))
    } else {
        format!("{verb} {} items to {destination}", sources.len())
    };
    let mut folders = vec![destination.clone()];
    folders.extend(dedup(sources.iter().map(|s| parent_of(s)).collect()));
    let conflict = input.conflict;
    Ok(jobs::start(jobs::init(op, title, "bytes", dedup(folders)), move |h| async move {
        // Work out the size first, so the progress bar means something.
        h.set_now(Some("Measuring what to copy".into()));
        for s in &sources {
            let (s, h2) = (s.clone(), h.clone());
            match blocking(move || count_bytes(&s, &h2)).await {
                Ok(n) => {
                    let mut job = h.job();
                    job.total += n;
                }
                Err(e) if h.cancelled() => return Err(e),
                Err(_) => {}
            }
        }
        let mut done = 0;
        for source in &sources {
            h.check()?;
            let mut target = join(&destination, name_of(source));
            let result: ApiResult<bool> = async {
                if &target == source {
                    if op == "move" {
                        return Ok(false);
                    }
                    target = free_name(&destination, name_of(source))?;
                } else if exists(&target) {
                    match conflict {
                        "skip" => return Ok(false),
                        "rename" => target = free_name(&destination, name_of(source))?,
                        _ => {
                            must_remove(&target)?;
                            // A replaced item goes to the trash, never straight to oblivion.
                            let outcome = trash_items(&[Value::String(target.clone())]).await?;
                            if outcome["ok"] != true {
                                let msg = outcome["failed"][0]["message"]
                                    .as_str()
                                    .unwrap_or("The existing item could not be replaced.");
                                return Err(ApiError::bad(msg));
                            }
                        }
                    }
                }
                let (s, t, h2) = (source.clone(), target.clone(), h.clone());
                if op == "move" {
                    match fs::rename(&s, &t) {
                        Ok(()) => {
                            let n = blocking(move || count_bytes(&t, &h2).unwrap_or(0)).await;
                            h.add(n);
                        }
                        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
                            // Another disk: copy, then remove the original once the copy is complete.
                            if contains_mount(&s) {
                                return Err(ApiError::bad("A disk is mounted inside this folder. Unmount it first."));
                            }
                            let before = h.error_count();
                            blocking(move || copy_tree(&s, &t, &h2)).await?;
                            if h.error_count() == before {
                                let src = source.clone();
                                let _ = blocking(move || remove_any(&src)).await;
                            } else {
                                h.error(format!("{source}: kept in place because part of it could not be copied."));
                            }
                        }
                        Err(e) => return Err(e.into()),
                    }
                } else {
                    blocking(move || copy_tree(&s, &t, &h2)).await?;
                }
                Ok(true)
            }
            .await;
            match result {
                Ok(true) => done += 1,
                Ok(false) => {}
                Err(e) => {
                    if h.cancelled() {
                        // Leave no half-copied file behind. The job already shows as cancelled while this runs.
                        if op == "copy" || exists(source) {
                            h.job().message = Some("Cancelled. Removing the part already copied…".into());
                            let t = target.clone();
                            let _ = blocking(move || remove_any(&t)).await;
                            h.job().message = Some("Cancelled. The part already copied was removed.".into());
                        }
                        return Err(e);
                    }
                    h.error(format!("{source}: {}", e.message));
                }
            }
        }
        let items = if done == 1 { "1 item".to_string() } else { format!("{done} items") };
        let mut detail = sources.clone();
        detail.extend(h.errors());
        db::log(Activity {
            area: "files",
            action: &format!("{} {items}", if op == "copy" { "Copied" } else { "Moved" }),
            target: &destination,
            detail: &detail.join("\n"),
            failed: h.error_count() > 0,
            ..Default::default()
        });
        Ok(Some(format!("{items} {}.", if op == "copy" { "copied" } else { "moved" })))
    }))
}

/// Removes a file, a link or a whole folder.
pub fn remove_any(target: &str) -> std::io::Result<()> {
    match fs::symlink_metadata(target) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(target),
        Ok(_) => fs::remove_file(target),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

pub async fn start_delete(inputs: &[Value]) -> ApiResult<Job> {
    let targets: Vec<String> = inputs.iter().take(5000).map(path_value).collect::<ApiResult<_>>()?;
    if targets.is_empty() {
        return Err(ApiError::bad("Nothing selected."));
    }
    for t in &targets {
        must_remove(t)?;
        if contains_mount(t) {
            return Err(ApiError::bad(format!("A disk is mounted inside {t}. Unmount it first.")));
        }
    }
    let title = if targets.len() == 1 {
        format!("Deleting {}", name_of(&targets[0]))
    } else {
        format!("Deleting {} items", targets.len())
    };
    let mut init = jobs::init("delete", title, "items", dedup(targets.iter().map(|t| parent_of(t)).collect()));
    init.total = targets.len() as u64;
    Ok(jobs::start(init, move |h| async move {
        let mut freed: u64 = 0;
        let mut removed: Vec<String> = Vec::new();
        let place = if targets.len() == 1 {
            targets[0].clone()
        } else {
            parent_of(&targets[0])
        };
        for t in &targets {
            if h.cancelled() {
                break;
            }
            h.set_now(Some(t.clone()));
            let size = size_of(t).await;
            // A program, so cancelling stops it at once, even in the middle of a large folder.
            match sys::run("rm", &["-rf", "--one-file-system", "--", t], sys::Opts::timeout(0).cancel(&h.token)).await {
                Ok(out) if out.ok => {
                    removed.push(t.clone());
                    freed += size;
                }
                Ok(out) => h.error(format!("{t}: {}", sys::reason(&out, "It could not be deleted."))),
                Err(_) => break,
            }
            h.add(1);
        }
        if h.cancelled() {
            let detail = if removed.is_empty() {
                "Nothing was fully deleted; part of the current item may be gone.".to_string()
            } else {
                format!("Already deleted:\n{}", removed.join("\n"))
            };
            db::log(Activity {
                area: "files",
                action: "Deleting cancelled",
                target: &place,
                detail: &detail,
                failed: true,
                freed,
            });
            return Err(ApiError::cancelled());
        }
        let errors = h.errors();
        let mut detail: Vec<String> = if targets.len() > 1 { targets.clone() } else { Vec::new() };
        detail.extend(errors.iter().cloned());
        let action = if targets.len() == 1 {
            "Deleted for good".to_string()
        } else {
            format!("Deleted {} items for good", targets.len())
        };
        db::log(Activity {
            area: "files",
            action: &action,
            target: &place,
            detail: &detail.join("\n"),
            failed: !errors.is_empty(),
            freed,
        });
        Ok(Some(format!("{} deleted.", targets.len() - errors.len())))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_free_names() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_str().unwrap();
        fs::write(dir.path().join("report (2).pdf"), "").unwrap();
        assert_eq!(free_name(d, "report.pdf").unwrap(), format!("{d}/report (3).pdf"));
        assert_eq!(free_name(d, ".env").unwrap(), format!("{d}/.env (2)"));
        assert_eq!(free_name(d, "folder").unwrap(), format!("{d}/folder (2)"));
    }

    #[tokio::test]
    async fn copies_a_tree_with_links_and_modes() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("sub/a.txt"), "hello").unwrap();
        fs::set_permissions(src.join("sub/a.txt"), fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink("sub/a.txt", src.join("link")).unwrap();
        let (s, t) = (
            src.to_str().unwrap().to_string(),
            dir.path().join("dst").to_str().unwrap().to_string(),
        );
        let handle = test_handle();
        copy_tree(&s, &t, &handle).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("dst/sub/a.txt")).unwrap(), "hello");
        assert_eq!(fs::metadata(dir.path().join("dst/sub/a.txt")).unwrap().mode() & 0o777, 0o640);
        assert_eq!(fs::read_link(dir.path().join("dst/link")).unwrap().to_str(), Some("sub/a.txt"));
        assert_eq!(handle.done(), 5);
    }

    fn test_handle() -> Handle {
        jobs::test_handle()
    }
}
