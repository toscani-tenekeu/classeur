//! Uploads from the browser, in parts, and downloads from a web address straight to the server.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use crate::db::{self, Activity};
use crate::error::{ApiError, ApiResult, explain};
use crate::fsops::{must_write, path, valid_name};
use crate::jobs::{self, Job};
use crate::paths::{join, name_of, parent_of};
use crate::transfer::{free_name, trash_items};
use crate::{now_ms, sys};

#[derive(Debug, Clone)]
struct Upload {
    final_path: String,
    part: String,
    size: u64,
    received: u64,
    conflict: &'static str,
    touched: i64,
}

static UPLOADS: Mutex<Option<HashMap<String, Upload>>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut HashMap<String, Upload>) -> T) -> T {
    let mut guard = UPLOADS.lock().unwrap_or_else(|p| p.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

fn exists(target: &str) -> bool {
    fs::symlink_metadata(target).is_ok()
}

/// The owner of the folder a file lands in becomes its owner, instead of root.
pub fn adopt(target: &str) {
    if let Ok(parent) = fs::metadata(parent_of(target))
        && parent.uid() != 0
    {
        let _ = std::os::unix::fs::chown(target, Some(parent.uid()), Some(parent.gid()));
    }
}

pub fn conflict_of(v: &Value) -> &'static str {
    match v.as_str() {
        Some("overwrite") => "overwrite",
        Some("skip") => "skip",
        _ => "rename",
    }
}

pub async fn start_upload(dir: Option<&str>, relative: Option<&str>, size: &Value, conflict: &'static str) -> ApiResult<Value> {
    let dir = path(dir)?;
    let size = size
        .as_f64()
        .filter(|s| *s >= 0.0 && s.fract() == 0.0 && *s <= 9_007_199_254_740_991.0)
        .ok_or_else(|| ApiError::bad("Invalid size."))? as u64;
    let relative = relative
        .filter(|r| !r.is_empty())
        .ok_or_else(|| ApiError::bad("Give a file name."))?;
    // Folder uploads keep their inner folders: "photos/2024/a.jpg".
    let mut parts: Vec<String> = relative
        .split('/')
        .filter(|p| !p.is_empty())
        .map(|p| valid_name(Some(p)))
        .collect::<ApiResult<_>>()?;
    let name = parts.pop().ok_or_else(|| ApiError::bad("Give a file name."))?;
    let mut folder = dir;
    for part in parts {
        folder = join(&folder, &part);
        must_write(&folder)?;
        if !exists(&folder) {
            fs::create_dir(&folder)?;
            adopt(&folder);
        }
    }
    let final_path = join(&folder, &name);
    must_write(&final_path)?;
    if conflict == "skip" && exists(&final_path) {
        return Ok(json!({ "id": null, "skipped": true }));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let part = join(&folder, &format!(".{name}.{}.part", &id[..8]));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&part)
        .map_err(|e| ApiError::bad(explain(&e)))?;
    with(|m| {
        m.insert(
            id.clone(),
            Upload {
                final_path,
                part,
                size,
                received: 0,
                conflict,
                touched: now_ms(),
            },
        )
    });
    Ok(json!({ "id": id, "skipped": false }))
}

fn unknown() -> ApiError {
    ApiError::new(404, "This upload is no longer known. Start it again.")
}

pub async fn receive_chunk(id: &str, offset: u64, chunk: &[u8]) -> ApiResult<Value> {
    let upload = with(|m| m.get(id).cloned()).ok_or_else(unknown)?;
    if offset != upload.received {
        return Err(ApiError::new(
            409,
            format!("Expected the part starting at byte {}.", upload.received),
        ));
    }
    if upload.received + chunk.len() as u64 > upload.size {
        return Err(ApiError::bad("More data than announced."));
    }
    let mut f = fs::OpenOptions::new().append(true).open(&upload.part)?;
    f.write_all(chunk)?;
    let received = upload.received + chunk.len() as u64;
    with(|m| {
        if let Some(u) = m.get_mut(id) {
            u.received = received;
            u.touched = now_ms();
        }
    });
    Ok(json!({ "received": received }))
}

pub async fn finish_upload(id: &str) -> ApiResult<Value> {
    let upload = with(|m| m.get(id).cloned()).ok_or_else(unknown)?;
    if upload.received != upload.size {
        return Err(ApiError::bad("The file did not arrive completely."));
    }
    let mut final_path = upload.final_path.clone();
    if exists(&final_path) {
        if upload.conflict == "overwrite" {
            let outcome = trash_items(&[Value::String(final_path.clone())]).await?;
            if outcome["ok"] != true {
                return Err(ApiError::bad(
                    outcome["failed"][0]["message"]
                        .as_str()
                        .unwrap_or("The existing file could not be replaced."),
                ));
            }
        } else {
            final_path = free_name(&parent_of(&final_path), name_of(&final_path))?;
        }
    }
    fs::rename(&upload.part, &final_path)?;
    adopt(&final_path);
    with(|m| m.remove(id));
    db::log(Activity {
        area: "upload",
        action: "Uploaded",
        target: &final_path,
        detail: &format!("{} bytes", upload.size),
        ..Default::default()
    });
    Ok(json!({ "ok": true, "path": final_path }))
}

pub fn cancel_upload(id: &str) {
    if let Some(u) = with(|m| m.remove(id)) {
        let _ = fs::remove_file(u.part);
    }
}

/// Unfinished uploads are cleared after a day of silence.
pub fn start_upload_cleanup() {
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            let stale: Vec<String> = with(|m| {
                m.iter()
                    .filter(|(_, u)| now_ms() - u.touched > 86_400_000)
                    .map(|(k, _)| k.clone())
                    .collect()
            });
            for id in stale {
                cancel_upload(&id);
            }
        }
    });
}

// ---- Download from a URL straight to the server --------------------------------------------------

/// The name a download gets from its address: the last part of the path, or "download".
pub fn name_from_url(url: &url::Url) -> String {
    let last = url
        .path_segments()
        .and_then(|mut s| s.rfind(|p| !p.is_empty()).map(String::from))
        .unwrap_or_default();
    let decoded = percent_encoding::percent_decode_str(&last).decode_utf8_lossy().into_owned();
    if decoded.is_empty() { "download".into() } else { decoded }
}

/// The size a server announced, from headers that curl writes as they arrive.
fn content_length(headers: &str) -> u64 {
    headers
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<u64>().ok())
                .flatten()
        })
        .next_back()
        .unwrap_or(0)
}

pub async fn start_fetch(raw_url: Option<&str>, dir: Option<&str>, name: Option<&str>) -> ApiResult<Job> {
    let dir = path(dir)?;
    let url = url::Url::parse(raw_url.unwrap_or("").trim()).map_err(|_| ApiError::bad("That is not a web address."))?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(ApiError::bad("Only http and https addresses can be downloaded."));
    }
    let wanted = name
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(String::from)
        .unwrap_or_else(|| name_from_url(&url));
    let name = valid_name(Some(&wanted))?;
    let mut final_path = join(&dir, &name);
    must_write(&final_path)?;
    if exists(&final_path) {
        final_path = free_name(&dir, &name)?;
    }
    let title = format!("Downloading {}", name_of(&final_path));
    Ok(jobs::start(jobs::init("fetch", title, "bytes", vec![dir]), move |h| async move {
        if !sys::has("curl") {
            return Err(ApiError::bad("curl is needed to download from the web. Install it on the server."));
        }
        let part = format!("{final_path}.part");
        let headers = format!(
            "{}/.classeur-fetch-{}.headers",
            std::env::temp_dir().display(),
            uuid::Uuid::new_v4()
        );
        let href = url.to_string();
        let args = [
            "-fsSL",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--max-redirs",
            "10",
            "--connect-timeout",
            "30",
            "-D",
            &headers,
            "-o",
            &part,
            "--url",
            &href,
        ];
        let progress = {
            let (h, part, headers) = (h.clone(), part.clone(), headers.clone());
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let total = content_length(&sys::read_text(&headers));
                    let done = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                    let mut job = h.job();
                    job.total = total;
                    job.done = done;
                }
            })
        };
        let out = sys::run("curl", &args, sys::Opts::timeout(0).cancel(&h.token)).await;
        progress.abort();
        let _ = fs::remove_file(&headers);
        let failure = match &out {
            Ok(o) if o.ok => match fs::rename(&part, &final_path) {
                Ok(()) => None,
                Err(e) => Some(explain(&e)),
            },
            Ok(o) => Some(sys::reason(o, "The download failed.").trim_start_matches("curl: ").to_string()),
            Err(_) => Some("Cancelled.".into()),
        };
        if let Some(message) = failure {
            let _ = fs::remove_file(&part);
            h.check()?;
            db::log(Activity {
                area: "upload",
                action: "Download failed",
                target: &href,
                detail: &message,
                failed: true,
                ..Default::default()
            });
            return Err(ApiError::bad(message));
        }
        if let Ok(m) = fs::metadata(&final_path) {
            h.set_done(m.len());
        }
        adopt(&final_path);
        db::log(Activity {
            area: "upload",
            action: "Downloaded from the web",
            target: &final_path,
            detail: &href,
            ..Default::default()
        });
        Ok(Some(format!("Saved as {final_path}.")))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_downloads() {
        assert_eq!(
            name_from_url(&url::Url::parse("https://example.com/a/My%20File.tar.gz?x=1").unwrap()),
            "My File.tar.gz"
        );
        assert_eq!(name_from_url(&url::Url::parse("https://example.com/dir/").unwrap()), "dir");
        assert_eq!(name_from_url(&url::Url::parse("https://example.com").unwrap()), "download");
    }

    #[test]
    fn reads_the_announced_size() {
        assert_eq!(
            content_length("HTTP/1.1 302 Found\r\nContent-Length: 0\r\n\r\nHTTP/2 200\r\ncontent-length: 1234\r\n"),
            1234
        );
        assert_eq!(content_length(""), 0);
    }
}
