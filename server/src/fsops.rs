//! Looking at folders and files, and the small changes: new folder, new file, rename, link, save.

use std::ffi::CString;
use std::fs::{self, Metadata};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use serde::Serialize;
use serde_json::{Value, json};

use crate::config::MAX_EDIT_BYTES;
use crate::db::{self, Activity};
use crate::error::{ApiError, ApiResult, explain};
use crate::paths::{self, clean, is_sensitive, join, name_of, parent_of, remove_block, write_block};
use crate::sys;
use crate::users::{Names, names};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub path: String,
    /// file, directory, link or other.
    pub kind: &'static str,
    /// For links: what the link points to, and what kind of thing that is.
    pub target: Option<String>,
    pub target_kind: Option<&'static str>,
    pub size: u64,
    pub modified: f64,
    pub mode: String,
    pub owner: String,
    pub group: String,
    pub hidden: bool,
}

pub fn kind_of(m: &Metadata) -> &'static str {
    let t = m.file_type();
    if t.is_symlink() {
        "link"
    } else if t.is_dir() {
        "directory"
    } else if t.is_file() {
        "file"
    } else {
        "other"
    }
}

/// Milliseconds, with the fraction, as JavaScript's mtimeMs.
pub fn ms(secs: i64, nsec: i64) -> f64 {
    secs as f64 * 1000.0 + nsec as f64 / 1_000_000.0
}

pub fn modified(m: &Metadata) -> f64 {
    ms(m.mtime(), m.mtime_nsec())
}

pub fn mode_string(mode: u32) -> String {
    format!("{:04o}", mode & 0o7777)
}

/// A clean absolute path from a request value, or 400 "Invalid path.".
pub fn path(input: Option<&str>) -> ApiResult<String> {
    input.and_then(clean).ok_or_else(|| ApiError::bad("Invalid path."))
}

pub fn path_value(v: &Value) -> ApiResult<String> {
    path(v.as_str())
}

/// A single file or folder name: no slashes, nothing hidden in it.
pub fn valid_name(input: Option<&str>) -> ApiResult<String> {
    let Some(input) = input else {
        return Err(ApiError::bad("Give a name."));
    };
    let name = input.trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err(ApiError::bad("Give a name."));
    }
    if name.contains('/') || name.contains('\0') {
        return Err(ApiError::bad("A name cannot contain a slash."));
    }
    if name.len() > 255 {
        return Err(ApiError::bad("The name is too long."));
    }
    Ok(name.to_string())
}

pub fn must_write(target: &str) -> ApiResult<()> {
    match write_block(target) {
        Some(b) => Err(ApiError::new(403, b)),
        None => Ok(()),
    }
}

pub fn must_remove(target: &str) -> ApiResult<()> {
    match remove_block(target) {
        Some(b) => Err(ApiError::new(403, b)),
        None => Ok(()),
    }
}

/// Runs blocking file system work off the async threads.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.expect("blocking task")
}

pub fn entry(dir: &str, name: &str, who: &Names) -> Option<Entry> {
    let full = join(dir, name);
    let info = fs::symlink_metadata(&full).ok()?;
    let kind = kind_of(&info);
    let mut target = None;
    let mut target_kind = None;
    let mut size = info.len();
    if kind == "link" {
        target = fs::read_link(&full).ok().map(|t| t.to_string_lossy().into_owned());
        if let Ok(pointed) = fs::metadata(&full) {
            target_kind = Some(kind_of(&pointed));
            if pointed.is_file() {
                size = pointed.len();
            }
        }
    }
    Some(Entry {
        name: name.to_string(),
        path: full,
        kind,
        target,
        target_kind,
        size: if kind == "directory" { 0 } else { size },
        modified: modified(&info),
        mode: mode_string(info.mode()),
        owner: who.user(info.uid()),
        group: who.group(info.gid()),
        hidden: name.starts_with('.'),
    })
}

pub fn access_writable(target: &str) -> bool {
    let Ok(c) = CString::new(target) else { return false };
    // SAFETY: c is a valid NUL-terminated string for the duration of the call.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

pub fn can_write(target: &str) -> bool {
    write_block(target).is_none() && access_writable(target)
}

pub async fn list(input: Option<&str>) -> ApiResult<Value> {
    let dir = path(input)?;
    let who = names().await;
    blocking(move || {
        let read = (|| {
            let info = fs::metadata(&dir)?;
            if !info.is_dir() {
                return Err(std::io::Error::from_raw_os_error(libc::ENOTDIR));
            }
            fs::read_dir(&dir)
        })();
        let read = match read {
            Ok(r) => r,
            Err(e) if e.raw_os_error() == Some(libc::ENOTDIR) => return Err(ApiError::new(404, "This is not a folder.")),
            Err(e) => return Err(ApiError::new(404, explain(&e))),
        };
        let entries: Vec<Entry> = read
            .flatten()
            .filter_map(|e| entry(&dir, &e.file_name().to_string_lossy(), &who))
            .collect();
        Ok(json!({
            "path": dir,
            "parent": if dir == "/" { None } else { Some(parent_of(&dir)) },
            "writable": can_write(&dir),
            "protected": write_block(&dir),
            "entries": entries,
        }))
    })
    .await
}

pub async fn details(input: Option<&str>) -> ApiResult<Value> {
    let target = path(input)?;
    let who = names().await;
    blocking(move || {
        let name = if target == "/" { "" } else { name_of(&target) };
        let parent = parent_of(&target);
        let item = if target == "/" {
            fs::symlink_metadata("/").ok().map(|m| Entry {
                name: "/".into(),
                path: "/".into(),
                kind: "directory",
                target: None,
                target_kind: None,
                size: 0,
                modified: modified(&m),
                mode: mode_string(m.mode()),
                owner: who.user(m.uid()),
                group: who.group(m.gid()),
                hidden: false,
            })
        } else {
            entry(&parent, name, &who)
        };
        let item = item.ok_or_else(|| ApiError::new(404, "It does not exist any more."))?;
        let info = fs::symlink_metadata(&target)?;
        let created = info
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64() * 1000.0);
        let mut v = serde_json::to_value(&item).unwrap();
        let o = v.as_object_mut().unwrap();
        o.insert("path".into(), json!(target));
        o.insert("accessed".into(), json!(ms(info.atime(), info.atime_nsec())));
        o.insert("changed".into(), json!(ms(info.ctime(), info.ctime_nsec())));
        o.insert("created".into(), json!(created));
        o.insert("inode".into(), json!(info.ino()));
        o.insert("links".into(), json!(info.nlink()));
        o.insert("uid".into(), json!(info.uid()));
        o.insert("gid".into(), json!(info.gid()));
        o.insert("writable".into(), json!(can_write(&target)));
        o.insert("removable".into(), json!(remove_block(&target).is_none()));
        o.insert("sensitive".into(), json!(is_sensitive(&target)));
        Ok(v)
    })
    .await
}

/// Disk space used by a folder, counted by du so huge trees stay fast.
pub async fn folder_size(input: Option<&str>) -> ApiResult<Value> {
    let target = path(input)?;
    // -x stays on one disk; -k is understood by GNU and BusyBox du alike.
    let out = sys::run("du", &["-skx", "--", &target], sys::Opts::timeout(300)).await?;
    let kb: Option<u64> = sys::lines(&out.stdout)
        .last()
        .and_then(|l| l.split_whitespace().next())
        .and_then(|n| n.parse().ok());
    let Some(kb) = kb else {
        return Err(ApiError::bad(sys::reason(&out, "The size could not be measured.")));
    };
    Ok(json!({ "path": target, "size": kb * 1024, "complete": out.ok }))
}

pub async fn make_folder(parent: Option<&str>, name: Option<&str>) -> ApiResult<Value> {
    let target = join(&path(parent)?, &valid_name(name)?);
    must_write(&target)?;
    fs::create_dir(&target).map_err(|e| ApiError::bad(explain(&e)))?;
    db::log(Activity {
        area: "files",
        action: "Created folder",
        target: &target,
        ..Default::default()
    });
    Ok(json!({ "ok": true, "path": target }))
}

pub async fn make_file(parent: Option<&str>, name: Option<&str>) -> ApiResult<Value> {
    let target = join(&path(parent)?, &valid_name(name)?);
    must_write(&target)?;
    {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&target)
            .map_err(|e| ApiError::bad(explain(&e)))?;
    }
    db::log(Activity {
        area: "files",
        action: "Created file",
        target: &target,
        ..Default::default()
    });
    Ok(json!({ "ok": true, "path": target }))
}

pub async fn rename_item(input: Option<&str>, name: Option<&str>) -> ApiResult<Value> {
    let source = path(input)?;
    let target = join(&parent_of(&source), &valid_name(name)?);
    if target == source {
        return Ok(json!({ "ok": true, "path": target }));
    }
    must_remove(&source)?;
    must_write(&target)?;
    if fs::symlink_metadata(&target).is_ok() {
        return Err(ApiError::bad("Something with that name already exists here."));
    }
    fs::rename(&source, &target).map_err(|e| ApiError::bad(explain(&e)))?;
    db::log(Activity {
        area: "files",
        action: "Renamed",
        target: &format!("{source} → {}", name_of(&target)),
        ..Default::default()
    });
    Ok(json!({ "ok": true, "path": target }))
}

pub async fn make_link(target: Option<&str>, parent: Option<&str>, name: Option<&str>) -> ApiResult<Value> {
    let points_to = path(target)?;
    let link = join(&path(parent)?, &valid_name(name)?);
    must_write(&link)?;
    std::os::unix::fs::symlink(&points_to, &link).map_err(|e| ApiError::bad(explain(&e)))?;
    db::log(Activity {
        area: "files",
        action: "Created link",
        target: &format!("{link} → {points_to}"),
        ..Default::default()
    });
    Ok(json!({ "ok": true, "path": link }))
}

// ---- Text editor ---------------------------------------------------------------------------------

/// A NUL byte in the first 8 KB is the usual sign of a binary file.
pub fn looks_binary(target: &str) -> std::io::Result<bool> {
    use std::io::Read;
    let mut f = fs::File::open(target)?;
    let mut buf = vec![0u8; 8192];
    let mut read = 0;
    while read < buf.len() {
        let n = f.read(&mut buf[read..])?;
        if n == 0 {
            break;
        }
        read += n;
    }
    Ok(buf[..read].contains(&0))
}

pub fn extension(path: &str) -> String {
    let name = name_of(path);
    match name.rfind('.') {
        Some(i) if i > 0 => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

pub async fn read_text(input: Option<&str>) -> ApiResult<Value> {
    let target = path(input)?;
    blocking(move || {
        let info = fs::metadata(&target).map_err(|e| ApiError::new(404, explain(&e)))?;
        if !info.is_file() {
            return Err(ApiError::bad("Only files can be opened in the editor."));
        }
        if info.len() > MAX_EDIT_BYTES {
            return Err(ApiError::new(
                413,
                format!(
                    "The file is {:.1} MB. Files up to 5 MB open in the editor; download it or view its end instead.",
                    info.len() as f64 / 1024.0 / 1024.0
                ),
            ));
        }
        if looks_binary(&target)? {
            return Err(ApiError::new(415, "This is not a text file."));
        }
        let content = String::from_utf8_lossy(&fs::read(&target)?).into_owned();
        Ok(json!({
            "path": target,
            "content": content,
            "modified": modified(&info),
            "size": info.len(),
            "writable": can_write(&target),
            "protected": write_block(&target),
            "sensitive": is_sensitive(&target),
            "extension": extension(&target),
        }))
    })
    .await
}

/// Programs that can check a file before it replaces one the server depends on.
async fn validate(target: &str, draft: &str) -> ApiResult<Option<String>> {
    let sudoers = target == "/etc/sudoers" || target.starts_with("/etc/sudoers.d/");
    if sudoers && sys::has("visudo") {
        let out = sys::run("visudo", &["-c", "-q", "-f", draft], sys::Opts::default()).await?;
        return Ok((!out.ok).then(|| format!("sudo would reject this file: {}", sys::reason(&out, "syntax error"))));
    }
    if target == "/etc/ssh/sshd_config" {
        let sshd = sys::which("sshd")
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/usr/sbin/sshd".into());
        if fs::metadata(&sshd).is_ok() {
            let out = sys::run(&sshd, &["-t", "-f", draft], sys::Opts::default()).await?;
            return Ok((!out.ok).then(|| format!("The SSH server would reject this file: {}", sys::reason(&out, "syntax error"))));
        }
    }
    Ok(None)
}

pub async fn write_text(input: Option<&str>, content: Option<&str>, expected: Option<f64>) -> ApiResult<Value> {
    let given = path(input)?;
    let Some(content) = content else {
        return Err(ApiError::bad("Nothing to save."));
    };
    must_write(&given)?;
    // Save into the real file behind a link, so the link itself stays a link.
    let target = fs::canonicalize(&given).map(|p| p.to_string_lossy().into_owned()).unwrap_or(given);
    must_write(&target)?;
    let info = fs::metadata(&target).map_err(|e| ApiError::new(404, explain(&e)))?;
    if let Some(expected) = expected
        && (modified(&info) - expected).abs() > 1.0
    {
        return Err(ApiError::new(
            409,
            "The file changed on the server since you opened it. Reload it to see the new version.",
        ));
    }

    // Write next to the file, check it, then swap it in, so a failed save never leaves half a file.
    let draft = join(
        &parent_of(&target),
        &format!(".{}.classeur-{}-{}", name_of(&target), std::process::id(), crate::now_ms()),
    );
    let result: ApiResult<()> = async {
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(info.mode() & 0o7777)
                .open(&draft)?;
            f.write_all(content.as_bytes())?;
            f.sync_all()?;
        }
        let _ = fs::set_permissions(&draft, fs::Permissions::from_mode(info.mode() & 0o7777));
        if let Some(problem) = validate(&target, &draft).await? {
            return Err(ApiError::new(422, problem));
        }
        let _ = std::os::unix::fs::chown(&draft, Some(info.uid()), Some(info.gid()));
        fs::rename(&draft, &target)?;
        Ok(())
    }
    .await;
    if let Err(e) = result {
        let _ = fs::remove_file(&draft);
        return Err(e);
    }
    let after = fs::metadata(&target)?;
    db::log(Activity {
        area: "editor",
        action: "Saved",
        target: &target,
        detail: if is_sensitive(&target) { "Sensitive system file" } else { "" },
        ..Default::default()
    });
    Ok(json!({ "ok": true, "modified": modified(&after), "size": after.len() }))
}

pub use paths::within;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_names() {
        assert_eq!(valid_name(Some("  a.txt ")).unwrap(), "a.txt");
        assert!(valid_name(Some("..")).is_err());
        assert!(valid_name(Some("a/b")).is_err());
        assert!(valid_name(None).is_err());
        assert!(valid_name(Some(&"x".repeat(256))).is_err());
    }

    #[test]
    fn formats_modes_and_extensions() {
        assert_eq!(mode_string(0o100755), "0755");
        assert_eq!(mode_string(0o4755), "4755");
        assert_eq!(extension("/a/b.TAR.GZ"), "gz");
        assert_eq!(extension("/a/.bashrc"), "");
        assert_eq!(extension("/a/README"), "");
    }
}
