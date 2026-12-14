//! The SQLite database, data/classeur.sqlite. The tables and their columns are the same as in
//! Classeur 0.x, so an existing database is used as it is.

use std::sync::{Mutex, OnceLock};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::config::{self, DAY_MS, KEEP_ACTIVITY_DAYS};
use crate::now_ms;

static DB: OnceLock<Mutex<Connection>> = OnceLock::new();

const SCHEMA: &str = "
  PRAGMA journal_mode = WAL;
  PRAGMA foreign_keys = ON;

  CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
  );

  CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
  );

  CREATE TABLE IF NOT EXISTS activity (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    at      INTEGER NOT NULL,
    area    TEXT NOT NULL,
    action  TEXT NOT NULL,
    target  TEXT NOT NULL DEFAULT '',
    detail  TEXT NOT NULL DEFAULT '',
    ok      INTEGER NOT NULL DEFAULT 1,
    freed   INTEGER NOT NULL DEFAULT 0
  );
  CREATE INDEX IF NOT EXISTS activity_at ON activity (at DESC);

  CREATE TABLE IF NOT EXISTS trash (
    id          TEXT PRIMARY KEY,
    original    TEXT NOT NULL,
    stored      TEXT NOT NULL,
    name        TEXT NOT NULL,
    directory   INTEGER NOT NULL,
    size        INTEGER NOT NULL,
    deleted_at  INTEGER NOT NULL
  );
";

fn open() -> Mutex<Connection> {
    let path = config::get().data_dir.join("classeur.sqlite");
    let conn = Connection::open(&path).unwrap_or_else(|e| panic!("cannot open {}: {e}", path.display()));
    conn.busy_timeout(std::time::Duration::from_secs(5)).ok();
    conn.execute_batch(SCHEMA).expect("database schema");
    Mutex::new(conn)
}

/// Runs f with the database. The connection is shared; keep f short.
pub fn with<T>(f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let lock = DB.get_or_init(open);
    let conn = lock.lock().unwrap_or_else(|p| p.into_inner());
    f(&conn)
}

pub fn get_setting(key: &str) -> Option<String> {
    with(|c| {
        c.query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0))
            .optional()
    })
    .ok()
    .flatten()
}

pub fn set_setting(key: &str, value: &str) {
    let _ = with(|c| {
        c.execute(
            "INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
    });
}

pub fn delete_setting(key: &str) {
    let _ = with(|c| c.execute("DELETE FROM settings WHERE key = ?", [key]));
}

/// One line of the Activity page.
#[derive(Debug, Default, Clone)]
pub struct Activity<'a> {
    /// files, trash, archive, upload, permissions, editor, account or update.
    pub area: &'a str,
    pub action: &'a str,
    pub target: &'a str,
    pub detail: &'a str,
    pub failed: bool,
    /// Bytes freed, for permanent deletions.
    pub freed: u64,
}

pub fn log(entry: Activity) {
    let detail: String = entry.detail.chars().take(2000).collect();
    let _ = with(|c| {
        c.execute(
            "INSERT INTO activity (at, area, action, target, detail, ok, freed) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                now_ms(),
                entry.area,
                entry.action,
                entry.target,
                detail,
                if entry.failed { 0 } else { 1 },
                entry.freed as i64
            ],
        )
    });
}

#[derive(Debug, Serialize)]
pub struct ActivityRow {
    pub id: i64,
    pub at: i64,
    pub area: String,
    pub action: String,
    pub target: String,
    pub detail: String,
    pub ok: i64,
    pub freed: i64,
}

/// The newest 300 lines, and the bytes freed in all.
pub fn activity() -> rusqlite::Result<(Vec<ActivityRow>, i64)> {
    with(|c| {
        let mut st = c.prepare("SELECT id, at, area, action, target, detail, ok, freed FROM activity ORDER BY id DESC LIMIT 300")?;
        let rows = st
            .query_map([], |r| {
                Ok(ActivityRow {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    area: r.get(2)?,
                    action: r.get(3)?,
                    target: r.get(4)?,
                    detail: r.get(5)?,
                    ok: r.get(6)?,
                    freed: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let freed: Option<i64> = c.query_row("SELECT SUM(freed) FROM activity", [], |r| r.get(0))?;
        Ok((rows, freed.unwrap_or(0)))
    })
}

/// Forgets old activity and expired sessions.
pub fn prune() {
    let now = now_ms();
    let _ = with(|c| {
        c.execute("DELETE FROM activity WHERE at < ?", [now - KEEP_ACTIVITY_DAYS * DAY_MS])?;
        c.execute("DELETE FROM sessions WHERE expires_at < ?", [now])
    });
}
