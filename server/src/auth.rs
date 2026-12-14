//! The admin password, the one-time setup link, sessions and the sign-in limit.
//!
//! Passwords are Argon2id PHC strings, so hashes written by Classeur 0.x (Bun.password) keep working.
//! Sessions are random tokens in a cookie; only their SHA-256 is stored.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use argon2::{Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::{self, DAY_MS, SESSION_DAYS};
use crate::{db, now_ms};

pub const COOKIE: &str = "classeur_session";

/// Bun.password's defaults: Argon2id, 64 MiB, 2 passes, 1 lane, 32-byte output.
fn hasher() -> Argon2<'static> {
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(65_536, 2, 1, Some(32)).expect("argon2 parameters"),
    )
}

pub fn hash_password(password: &str) -> String {
    hasher().hash_password(password.as_bytes()).expect("argon2 hash").to_string()
}

pub fn verify(password: &str, stored: &str) -> bool {
    let Ok(hash) = PasswordHash::new(stored) else { return false };
    hasher().verify_password(password.as_bytes(), &hash).is_ok()
}

fn random(len: usize) -> String {
    let mut bytes = vec![0u8; len];
    rand::fill(&mut bytes[..]);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn sha256(value: &str) -> String {
    Sha256::digest(value.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn setup_file() -> PathBuf {
    config::get().data_dir.join("first-run.txt")
}

/// First start: an admin password is generated and a one-time setup link is printed. The link lets
/// the owner choose their own password; the generated one works as it is for anyone who keeps it.
pub fn ensure_admin() -> Option<(String, String)> {
    if db::get_setting("password_hash").is_some() {
        return None;
    }
    let password = random(12);
    let token = random(24);
    db::set_setting("password_hash", &hash_password(&password));
    db::set_setting("setup_token", &token);
    Some((password, token))
}

pub fn setup_pending() -> bool {
    db::get_setting("setup_token").is_some()
}

pub fn check_setup_token(given: &str) -> bool {
    match db::get_setting("setup_token") {
        Some(token) => token.len() == given.len() && bool::from(token.as_bytes().ct_eq(given.as_bytes())),
        None => false,
    }
}

pub fn finish_setup() {
    db::delete_setting("setup_token");
    let _ = std::fs::remove_file(setup_file());
}

/// Sets a new password and signs everyone out.
pub fn set_password(password: &str) {
    db::set_setting("password_hash", &hash_password(password));
    finish_setup();
    let _ = db::with(|c| c.execute("DELETE FROM sessions", []));
}

pub fn check_password(password: &str) -> bool {
    db::get_setting("password_hash").is_some_and(|h| verify(password, &h))
}

/// A password is a string of 10 to 200 characters (UTF-16 units, as the browser counts them).
pub fn valid_password(value: &str) -> bool {
    (10..=200).contains(&value.encode_utf16().count())
}

pub fn create_session() -> String {
    let token = random(32);
    let now = now_ms();
    let _ = db::with(|c| {
        c.execute(
            "INSERT INTO sessions (token_hash, created_at, expires_at) VALUES (?, ?, ?)",
            params![sha256(&token), now, now + SESSION_DAYS * DAY_MS],
        )
    });
    token
}

/// The session token in a Cookie header.
pub fn token_from(cookie_header: &str) -> Option<String> {
    cookie_header.split(';').find_map(|part| {
        let (name, value) = part.trim().split_once('=')?;
        (name == COOKIE).then(|| value.to_string())
    })
}

pub fn is_authed(token: Option<&str>) -> bool {
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return false;
    };
    let expires: Option<i64> = db::with(|c| {
        c.query_row("SELECT expires_at FROM sessions WHERE token_hash = ?", [sha256(token)], |r| {
            r.get(0)
        })
        .optional()
    })
    .ok()
    .flatten();
    expires.is_some_and(|e| e > now_ms())
}

pub fn end_session(token: Option<&str>) {
    if let Some(token) = token {
        let _ = db::with(|c| c.execute("DELETE FROM sessions WHERE token_hash = ?", [sha256(token)]));
    }
}

pub fn session_cookie(secure: bool, token: Option<&str>) -> String {
    let age = if token.is_some() { SESSION_DAYS * 86_400 } else { 0 };
    format!(
        "{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{}",
        token.unwrap_or(""),
        if secure { "; Secure" } else { "" }
    )
}

/// Five tries a minute per address is plenty for a person and useless for guessing.
static ATTEMPTS: Mutex<Option<HashMap<String, (u32, i64)>>> = Mutex::new(None);

pub fn allow_attempt(address: &str) -> bool {
    let now = now_ms();
    let mut guard = ATTEMPTS.lock().unwrap_or_else(|p| p.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() > 10_000 {
        map.retain(|_, (_, reset)| *reset >= now);
    }
    match map.get_mut(address) {
        Some((count, reset)) if *reset >= now => {
            *count += 1;
            *count <= 5
        }
        _ => {
            map.insert(address.to_string(), (1, now + 60_000));
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_a_hash_written_by_bun_password() {
        let bun = "$argon2id$v=19$m=65536,t=2,p=1$SwwfxMbMmjoHdY96FulDU3nUe4LfIrI5LV2PJDy28QE$LulI5lvdQPdrbnLBogLPAOSYznFniExtWCvSm5oXx4s";
        assert!(verify("correct horse battery", bun));
        assert!(!verify("correct horse batterY", bun));
        assert!(!verify("x", "not-a-hash"));
    }

    #[test]
    fn hashes_new_passwords_like_bun() {
        let h = hash_password("a long secret phrase");
        assert!(h.starts_with("$argon2id$v=19$m=65536,t=2,p=1$"));
        assert!(verify("a long secret phrase", &h));
    }

    #[test]
    fn reads_the_cookie_and_writes_it() {
        assert_eq!(token_from("a=1; classeur_session=abc=; b=2").as_deref(), Some("abc="));
        assert_eq!(token_from("a=1"), None);
        assert_eq!(
            session_cookie(true, Some("t")),
            "classeur_session=t; Path=/; HttpOnly; SameSite=Strict; Max-Age=604800; Secure"
        );
        assert_eq!(
            session_cookie(false, None),
            "classeur_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0"
        );
    }

    #[test]
    fn limits_attempts() {
        for _ in 0..5 {
            assert!(allow_attempt("192.0.2.1"));
        }
        assert!(!allow_attempt("192.0.2.1"));
        assert!(allow_attempt("192.0.2.2"));
    }

    #[test]
    fn checks_password_length() {
        assert!(valid_password("0123456789"));
        assert!(!valid_password("012345678"));
        assert!(!valid_password(&"x".repeat(201)));
    }
}
