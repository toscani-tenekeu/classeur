//! The web server: the JSON API under /api and the interface, embedded at build time.

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;

use crate::archive;
use crate::auth;
use crate::browse::{self, PermissionsInput, SearchInput};
use crate::db::{self, Activity};
use crate::error::{ApiError, ApiResult};
use crate::fsops::{self, path as clean_path};
use crate::jobs;
use crate::sites::encode_component;
use crate::transfer::{self, Purge, TransferInput};
use crate::update;
use crate::upload;
use crate::usage;
use crate::users;

mod assets {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));
}

const CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self'; frame-src 'self'; frame-ancestors 'none'";

fn security(headers: &mut HeaderMap) {
    headers.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
    headers.insert("X-Frame-Options", HeaderValue::from_static("DENY"));
    headers.insert("Referrer-Policy", HeaderValue::from_static("no-referrer"));
    headers.insert("Content-Security-Policy", HeaderValue::from_static(CSP));
}

fn json_response(data: &impl serde::Serialize, status: u16) -> Response {
    let mut r = Response::new(Body::from(serde_json::to_vec(data).unwrap_or_default()));
    *r.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    let h = r.headers_mut();
    security(h);
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json;charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn ok(data: impl serde::Serialize) -> ApiResult<Response> {
    Ok(json_response(&data, 200))
}

fn fail(message: &str, status: u16) -> Response {
    json_response(&json!({ "ok": false, "message": message }), status)
}

fn with_cookie(mut r: Response, cookie: String) -> Response {
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        r.headers_mut().insert(header::SET_COOKIE, v);
    }
    r
}

/// A request's parts that the routes need.
struct Ctx {
    method: Method,
    path: String,
    query: Vec<(String, String)>,
    headers: HeaderMap,
    /// In a mutex so the context can be shared across awaits (a body is not Sync).
    body: std::sync::Mutex<Option<Body>>,
    address: String,
}

impl Ctx {
    fn q(&self, key: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    fn q_all(&self, key: &str) -> Vec<String> {
        self.query.iter().filter(|(k, _)| k == key).map(|(_, v)| v.clone()).collect()
    }
    fn q_num(&self, key: &str) -> f64 {
        self.q(key)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .unwrap_or(0.0)
    }
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
    fn token(&self) -> Option<String> {
        self.header("cookie").and_then(auth::token_from)
    }
    fn secure(&self) -> bool {
        self.header("x-forwarded-proto") == Some("https")
    }
    fn cookie(&self, token: Option<&str>) -> String {
        auth::session_cookie(self.secure(), token)
    }
    /// The JSON body as an object; anything else reads as empty.
    fn take_body(&self) -> Body {
        self.body.lock().unwrap_or_else(|p| p.into_inner()).take().unwrap_or_default()
    }
    async fn json(&self) -> Value {
        let body = self.take_body();
        let Ok(bytes) = axum::body::to_bytes(body, 20_000_000).await else {
            return json!({});
        };
        match serde_json::from_slice::<Value>(if bytes.is_empty() { b"{}" } else { &bytes }) {
            Ok(v @ Value::Object(_)) => v,
            _ => json!({}),
        }
    }
    async fn bytes(&self) -> ApiResult<bytes::Bytes> {
        let body = self.take_body();
        axum::body::to_bytes(body, 64 * 1024 * 1024)
            .await
            .map_err(|_| ApiError::new(413, "This part is too large."))
    }
}

fn s(v: &Value) -> Option<&str> {
    v.as_str()
}

fn array(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// A browser on another site must never be able to trigger an action here.
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let host = headers.get("host").and_then(|v| v.to_str().ok());
    match url::Url::parse(origin) {
        Ok(u) => {
            let mut h = u.host_str().unwrap_or_default().to_string();
            if let Some(p) = u.port() {
                h = format!("{h}:{p}");
            }
            Some(h.as_str()) == host
        }
        Err(_) => false,
    }
}

/// A Content-Disposition header that survives any file name.
pub fn disposition(kind: &str, name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| {
            if (' '..='~').contains(&c) && c != '"' && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{}", encode_component(name))
}

/// The type a browser should see for a file, from its extension.
pub fn mime_of(name: &str) -> &'static str {
    let ext = fsops::extension(name);
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "html" | "htm" => "text/html",
        "txt" | "log" => "text/plain",
        "json" => "application/json",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn previewable(t: &str) -> bool {
    matches!(
        t,
        "image/png"
            | "image/jpeg"
            | "image/gif"
            | "image/webp"
            | "image/avif"
            | "image/bmp"
            | "image/x-icon"
            | "image/svg+xml"
            | "video/mp4"
            | "video/webm"
            | "video/ogg"
            | "audio/mpeg"
            | "audio/ogg"
            | "audio/wav"
            | "audio/webm"
            | "audio/flac"
            | "audio/aac"
            | "audio/mp4"
            | "audio/x-wav"
            | "application/pdf"
    )
}

/// A byte range from a Range header, for a file of this size: Ok(None) without one, Err for one that does not fit.
#[allow(clippy::result_unit_err)]
pub fn byte_range(header: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.and_then(|h| h.strip_prefix("bytes=")) else {
        return Ok(None);
    };
    let Some((a, b)) = spec.split_once('-') else { return Ok(None) };
    if size == 0 || !a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit()) || (a.is_empty() && b.is_empty()) {
        return Ok(None);
    }
    let start = if a.is_empty() {
        size.saturating_sub(b.parse().unwrap_or(0))
    } else {
        a.parse().unwrap_or(u64::MAX)
    };
    let end = if !a.is_empty() && !b.is_empty() {
        b.parse().unwrap_or(u64::MAX)
    } else {
        size - 1
    };
    let end = end.min(size - 1);
    if start > end { Err(()) } else { Ok(Some((start, end))) }
}

/// Sends a file, with byte ranges so videos can be seeked. Anything shown in the browser is locked down,
/// so an uploaded page or SVG can never run code with the signed-in session.
async fn send_file(cx: &Ctx, download: bool) -> ApiResult<Response> {
    let target = clean_path(cx.q("path"))?;
    let info = match tokio::fs::metadata(&target).await {
        Ok(m) if m.is_file() => m,
        _ => return Ok(fail("This is not a file.", 404)),
    };
    let name = target.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("file");
    let detected = mime_of(name);
    let inline = !download && previewable(detected);
    let kind = if download {
        "application/octet-stream"
    } else if inline {
        detected
    } else {
        "text/plain; charset=utf-8"
    };
    let size = info.len();
    let mut file = tokio::fs::File::open(&target).await?;
    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .header(
            header::CONTENT_DISPOSITION,
            disposition(if download { "attachment" } else { "inline" }, name),
        )
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, no-cache")
        .header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "no-referrer")
        .header("X-Frame-Options", "SAMEORIGIN")
        .header(
            "Content-Security-Policy",
            if detected == "application/pdf" && !download {
                "frame-ancestors 'self'"
            } else {
                "sandbox; default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'; frame-ancestors 'self'"
            },
        );
    let body = match byte_range(cx.header("range"), size) {
        Err(()) => {
            return Ok(builder
                .status(416)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(Body::empty())
                .unwrap());
        }
        Ok(Some((start, end))) => {
            file.seek(std::io::SeekFrom::Start(start)).await?;
            builder = builder
                .status(206)
                .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
                .header(header::CONTENT_LENGTH, end - start + 1);
            Body::from_stream(ReaderStream::with_capacity(file.take(end - start + 1), 256 * 1024))
        }
        Ok(None) => {
            builder = builder.header(header::CONTENT_LENGTH, size);
            Body::from_stream(ReaderStream::with_capacity(file, 256 * 1024))
        }
    };
    Ok(builder.body(body).unwrap())
}

/// A stream that owns the program writing it, so the program is killed when the download stops.
struct Piped {
    inner: ReaderStream<tokio::process::ChildStdout>,
    _proc: crate::sys::Proc,
}

impl futures_util::Stream for Piped {
    type Item = std::io::Result<bytes::Bytes>;
    fn poll_next(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Self::Item>> {
        std::pin::Pin::new(&mut self.inner).poll_next(cx)
    }
}

const DEFAULT_FAVOURITES: [&str; 8] = ["/", "/root", "/home", "/var/www", "/etc", "/var/log", "/opt", "/tmp"];

fn favourites() -> Vec<String> {
    if let Some(Value::Array(saved)) = db::get_setting("favourites").and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        return saved.iter().filter_map(|v| v.as_str().map(String::from)).collect();
    }
    DEFAULT_FAVOURITES
        .iter()
        .filter(|p| std::path::Path::new(p).exists())
        .map(|p| p.to_string())
        .collect()
}

fn set_favourites(paths: &[Value]) -> ApiResult<Vec<String>> {
    let mut clean: Vec<String> = Vec::new();
    for p in paths {
        let p = fsops::path_value(p)?;
        if !clean.contains(&p) {
            clean.push(p);
        }
    }
    clean.truncate(50);
    db::set_setting("favourites", &serde_json::to_string(&clean).unwrap_or_default());
    Ok(clean)
}

fn is_uuid(id: &str) -> bool {
    id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

async fn api(cx: Ctx) -> ApiResult<Response> {
    let path = cx.path["/api".len()..].to_string();
    let method = cx.method.clone();
    let route = format!("{} {path}", method.as_str());

    if method != Method::GET && !same_origin(&cx.headers) {
        return Ok(fail("Cross-site request refused.", 403));
    }

    // Open routes
    match route.as_str() {
        "GET /session" => return ok(json!({ "signedIn": auth::is_authed(cx.token().as_deref()), "setupPending": auth::setup_pending() })),
        "POST /setup" => {
            if !auth::allow_attempt(&cx.address) {
                return Ok(fail("Too many attempts. Wait a minute and try again.", 429));
            }
            let data = cx.json().await;
            if !s(&data["token"]).is_some_and(auth::check_setup_token) {
                return Ok(fail("This setup link is no longer valid. Sign in with your password instead.", 403));
            }
            let Some(password) = s(&data["password"]).filter(|p| auth::valid_password(p)) else {
                return Ok(fail("Use a password of at least 10 characters.", 400));
            };
            let password = password.to_string();
            fsops::blocking(move || auth::set_password(&password)).await;
            db::log(Activity {
                area: "account",
                action: "Setup completed",
                ..Default::default()
            });
            let token = auth::create_session();
            return Ok(with_cookie(json_response(&json!({ "ok": true }), 200), cx.cookie(Some(&token))));
        }
        "POST /login" => {
            if !auth::allow_attempt(&cx.address) {
                return Ok(fail("Too many attempts. Wait a minute and try again.", 429));
            }
            let data = cx.json().await;
            let password = s(&data["password"]).map(String::from);
            let right = match password {
                Some(p) => fsops::blocking(move || auth::check_password(&p)).await,
                None => false,
            };
            if !right {
                return Ok(fail("Wrong password.", 401));
            }
            auth::finish_setup();
            let token = auth::create_session();
            return Ok(with_cookie(json_response(&json!({ "ok": true }), 200), cx.cookie(Some(&token))));
        }
        _ => {}
    }

    if !auth::is_authed(cx.token().as_deref()) {
        return Ok(fail("Sign in to continue.", 401));
    }

    match route.as_str() {
        "POST /logout" => {
            auth::end_session(cx.token().as_deref());
            return Ok(with_cookie(json_response(&json!({ "ok": true }), 200), cx.cookie(None)));
        }
        "POST /password" => {
            let data = cx.json().await;
            let current = s(&data["current"]).map(String::from);
            let right = match current {
                Some(p) => fsops::blocking(move || auth::check_password(&p)).await,
                None => false,
            };
            if !right {
                return Ok(fail("The current password is not correct.", 403));
            }
            let Some(password) = s(&data["password"]).filter(|p| auth::valid_password(p)) else {
                return Ok(fail("Use a password of at least 10 characters.", 400));
            };
            let password = password.to_string();
            fsops::blocking(move || auth::set_password(&password)).await;
            db::log(Activity {
                area: "account",
                action: "Password changed",
                ..Default::default()
            });
            let token = auth::create_session();
            return Ok(with_cookie(json_response(&json!({ "ok": true }), 200), cx.cookie(Some(&token))));
        }

        // ---- Browsing --------------------------------------------------------------
        "GET /fs/list" => return ok(fsops::list(Some(cx.q("path").unwrap_or("/"))).await?),
        "GET /fs/details" => return ok(fsops::details(cx.q("path")).await?),
        "GET /fs/size" => return ok(fsops::folder_size(cx.q("path")).await?),
        "GET /fs/usage" => {
            let target = clean_path(cx.q("path"))?;
            // The check stops when the browser stops waiting.
            let token = CancellationToken::new();
            let _stop = token.clone().drop_guard();
            let mut found = usage::check_usage(vec![target], token).await?;
            return ok(found.remove(0));
        }
        "GET /fs/search" => {
            let kind = match cx.q("kind") {
                Some(k @ ("file" | "directory")) => k.to_string(),
                _ => "any".into(),
            };
            let input = SearchInput {
                path: Some(cx.q("path").unwrap_or("/").to_string()),
                query: cx.q("q").unwrap_or("").to_string(),
                extensions: cx
                    .q("ext")
                    .unwrap_or("")
                    .split([' ', '\t', '\n', ',', ';'])
                    .map(String::from)
                    .collect(),
                min_bytes: cx.q_num("min").max(0.0) as u64,
                days: cx.q_num("days"),
                older_than: cx.q("older") == Some("1"),
                kind,
            };
            return ok(browse::search(input).await?);
        }
        "GET /fs/raw" => return send_file(&cx, false).await,
        "GET /fs/download" => return send_file(&cx, true).await,
        "GET /fs/zip" => {
            let paths = cx.q_all("path");
            if paths.is_empty() {
                return Ok(fail("Nothing selected.", 400));
            }
            let mut stream = archive::zip_stream(&paths)?;
            let stdout = stream.proc.child.stdout.take().ok_or_else(ApiError::server)?;
            let body = Body::from_stream(Piped {
                inner: ReaderStream::with_capacity(stdout, 256 * 1024),
                _proc: stream.proc,
            });
            let mut r = Response::new(body);
            let h = r.headers_mut();
            security(h);
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static(stream.content_type));
            if let Ok(v) = HeaderValue::from_str(&disposition("attachment", &stream.name)) {
                h.insert(header::CONTENT_DISPOSITION, v);
            }
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            return Ok(r);
        }
        "GET /fs/tail" => return ok(browse::tail(cx.q("path"), cx.q_num("lines").max(0.0) as usize).await?),
        "GET /fs/text" => return ok(fsops::read_text(cx.q("path")).await?),
        "GET /fs/archive" => return ok(archive::list_archive(cx.q("path")).await?),

        // ---- Changing ---------------------------------------------------------------
        "POST /fs/folder" => {
            let d = cx.json().await;
            return ok(fsops::make_folder(s(&d["parent"]), s(&d["name"])).await?);
        }
        "POST /fs/file" => {
            let d = cx.json().await;
            return ok(fsops::make_file(s(&d["parent"]), s(&d["name"])).await?);
        }
        "POST /fs/rename" => {
            let d = cx.json().await;
            return ok(fsops::rename_item(s(&d["path"]), s(&d["name"])).await?);
        }
        "POST /fs/link" => {
            let d = cx.json().await;
            return ok(fsops::make_link(s(&d["target"]), s(&d["parent"]), s(&d["name"])).await?);
        }
        "PUT /fs/text" => {
            let d = cx.json().await;
            return ok(fsops::write_text(s(&d["path"]), s(&d["content"]), d["modified"].as_f64()).await?);
        }
        "POST /fs/transfer" => {
            let d = cx.json().await;
            let conflict = match s(&d["conflict"]) {
                Some("overwrite") => "overwrite",
                Some("skip") => "skip",
                _ => "rename",
            };
            return ok(transfer::start_transfer(TransferInput {
                op: if s(&d["op"]) == Some("move") { "move" } else { "copy" },
                sources: array(&d["paths"]),
                destination: s(&d["destination"]).map(String::from),
                conflict,
            })
            .await?);
        }
        "POST /fs/trash" => {
            let d = cx.json().await;
            return ok(transfer::trash_items(&array(&d["paths"])).await?);
        }
        "POST /fs/delete" => {
            let d = cx.json().await;
            return ok(transfer::start_delete(&array(&d["paths"])).await?);
        }
        "POST /fs/permissions" => {
            let d = cx.json().await;
            let text = |v: &Value| match v {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            };
            return ok(browse::start_permissions(PermissionsInput {
                paths: array(&d["paths"]),
                file_mode: text(&d["fileMode"]),
                folder_mode: text(&d["folderMode"]),
                user: text(&d["user"]),
                group: text(&d["group"]),
                recursive: d["recursive"] == true,
            })
            .await?);
        }
        "POST /fs/compress" => {
            let d = cx.json().await;
            return ok(archive::start_compress(&array(&d["paths"]), s(&d["name"]), s(&d["format"])).await?);
        }
        "POST /fs/extract" => {
            let d = cx.json().await;
            return ok(archive::start_extract(s(&d["path"]), s(&d["destination"])).await?);
        }
        "POST /fs/fetch" => {
            let d = cx.json().await;
            return ok(upload::start_fetch(s(&d["url"]), s(&d["dir"]), s(&d["name"])).await?);
        }

        // ---- Uploads ----------------------------------------------------------------
        "POST /upload" => {
            let d = cx.json().await;
            return ok(upload::start_upload(s(&d["dir"]), s(&d["relative"]), &d["size"], upload::conflict_of(&d["conflict"])).await?);
        }

        // ---- Jobs, trash, accounts, favourites -------------------------------------
        "GET /jobs" => return ok(jobs::list()),
        "POST /jobs/clear" => {
            jobs::clear_finished();
            return ok(jobs::list());
        }
        "GET /trash" => return ok(transfer::trash_list()?),
        "POST /trash/restore" => {
            let d = cx.json().await;
            let ids: Vec<String> = array(&d["ids"]).iter().map(value_string).collect();
            return ok(transfer::restore_items(&ids).await?);
        }
        "POST /trash/delete" => {
            let d = cx.json().await;
            let ids: Vec<String> = array(&d["ids"]).iter().map(value_string).collect();
            return ok(transfer::purge_trash(Purge::Ids(&ids)).await?);
        }
        "POST /trash/empty" => return ok(transfer::purge_trash(Purge::All).await?),
        "GET /accounts" => return ok(users::accounts().await),
        "GET /favourites" => return ok(favourites()),
        "PUT /favourites" => {
            let d = cx.json().await;
            return ok(set_favourites(&array(&d["paths"]))?);
        }
        "GET /update" => return ok(update::state()),
        "POST /update/check" => return ok(update::check().await),
        "POST /update/apply" => {
            let result = update::apply().await;
            let status = if result.ok { 200 } else { 500 };
            return Ok(json_response(&result, status));
        }
        "POST /update/auto" => {
            let d = cx.json().await;
            update::set_auto(d["enabled"] == true);
            return ok(update::state());
        }
        "GET /activity" => {
            let (rows, freed) = db::activity()?;
            return ok(json!({ "rows": rows, "freed": freed }));
        }
        _ => {}
    }

    // Routes with an id in them.
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method.as_str(), parts.as_slice()) {
        ("PUT", ["upload", id]) if is_uuid(id) => {
            let offset = cx.q_num("offset").max(0.0) as u64;
            let id = id.to_string();
            let chunk = cx.bytes().await?;
            return ok(upload::receive_chunk(&id, offset, &chunk).await?);
        }
        ("POST", ["upload", id, "finish"]) if is_uuid(id) => return ok(upload::finish_upload(id).await?),
        ("DELETE", ["upload", id]) if is_uuid(id) => {
            upload::cancel_upload(id);
            return ok(json!({ "ok": true }));
        }
        ("POST", ["jobs", id, "cancel"]) if is_uuid(id) => return ok(json!({ "ok": jobs::cancel(id) })),
        _ => {}
    }
    Ok(fail("Not found.", 404))
}

fn value_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The interface's files, gzipped at build time; any other address gets index.html, for the router.
fn asset(path: &str, headers: &HeaderMap) -> Response {
    let requested = percent_encoding::percent_decode_str(path).decode_utf8_lossy().into_owned();
    let found = assets::ASSETS.iter().find(|(url, _, _)| *url == requested && requested != "/");
    let Some((url, kind, gz)) = found.or_else(|| assets::ASSETS.iter().find(|(url, _, _)| *url == "/index.html")) else {
        let mut r = Response::new(Body::from(
            "<!doctype html><title>Classeur</title><p>The web interface was not built into this program. Build it with: cd web &amp;&amp; bun run build, then build the server again.</p>",
        ));
        r.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
        security(r.headers_mut());
        return r;
    };
    let accepts_gzip = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|e| e.trim().split(';').next() == Some("gzip")));
    let body = if accepts_gzip {
        gz.to_vec()
    } else {
        let mut out = Vec::new();
        let _ = std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(*gz), &mut out);
        out
    };
    let mut r = Response::new(Body::from(body));
    let h = r.headers_mut();
    security(h);
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    if accepts_gzip {
        h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    let immutable = url.starts_with("/assets/");
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if immutable {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        }),
    );
    r
}

/// The visitor's address. Behind a reverse proxy on this machine every request comes from 127.0.0.1,
/// so the address the proxy forwards is used, and only when the request really comes from the proxy.
pub fn client_address(headers: &HeaderMap, peer: &SocketAddr) -> String {
    let ip = match peer.ip() {
        std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map(std::net::IpAddr::V4).unwrap_or(std::net::IpAddr::V6(v6)),
        v4 => v4,
    };
    if !ip.is_loopback() {
        return ip.to_string();
    }
    let header = |n: &str| headers.get(n).and_then(|v| v.to_str().ok());
    let forwarded = header("x-real-ip").or_else(|| header("x-forwarded-for").and_then(|v| v.rsplit(',').next()));
    forwarded
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(String::from)
        .unwrap_or_else(|| ip.to_string())
}

pub async fn handle(ConnectInfo(peer): ConnectInfo<SocketAddr>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path().to_string();
    if !path.starts_with("/api/") {
        if parts.method != Method::GET && parts.method != Method::HEAD {
            return fail("Not found.", 404);
        }
        return asset(&path, &parts.headers);
    }
    let query = parts
        .uri
        .query()
        .map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let cx = Ctx {
        address: client_address(&parts.headers, &peer),
        method: parts.method,
        path,
        query,
        headers: parts.headers,
        body: std::sync::Mutex::new(Some(body)),
    };
    match api(cx).await {
        Ok(r) => r,
        Err(e) if e.is_cancelled() => Response::builder().status(499).body(Body::empty()).unwrap(),
        Err(e) => fail(&e.message, e.status),
    }
}

pub fn router() -> axum::Router {
    axum::Router::new()
        .fallback(handle)
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(byte_range(Some("bytes=0-9"), 100), Ok(Some((0, 9))));
        assert_eq!(byte_range(Some("bytes=90-"), 100), Ok(Some((90, 99))));
        assert_eq!(byte_range(Some("bytes=-10"), 100), Ok(Some((90, 99))));
        assert_eq!(byte_range(Some("bytes=50-500"), 100), Ok(Some((50, 99))));
        assert_eq!(byte_range(Some("bytes=200-"), 100), Err(()));
        assert_eq!(byte_range(Some("items=1-2"), 100), Ok(None));
        assert_eq!(byte_range(None, 100), Ok(None));
    }

    #[test]
    fn headers() {
        assert_eq!(
            disposition("inline", "a\"é.txt"),
            "inline; filename=\"a__.txt\"; filename*=UTF-8''a%22%C3%A9.txt"
        );
        let mut h = HeaderMap::new();
        h.insert("origin", HeaderValue::from_static("https://files.example.com"));
        h.insert("host", HeaderValue::from_static("files.example.com"));
        assert!(same_origin(&h));
        h.insert("host", HeaderValue::from_static("evil.test"));
        assert!(!same_origin(&h));
        let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let mut f = HeaderMap::new();
        f.insert("x-forwarded-for", HeaderValue::from_static("1.1.1.1, 2.2.2.2"));
        assert_eq!(client_address(&f, &peer), "2.2.2.2");
        let outside: SocketAddr = "8.8.8.8:5000".parse().unwrap();
        assert_eq!(client_address(&f, &outside), "8.8.8.8");
        assert_eq!(mime_of("Movie.MP4"), "video/mp4");
    }
}
