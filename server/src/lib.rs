//! Classeur: a file manager for Linux servers, in the browser. One program holds the web server,
//! the interface (embedded at build time), the command line and the installer.

pub mod archive;
pub mod auth;
pub mod browse;
pub mod cli;
pub mod config;
pub mod db;
pub mod error;
pub mod fsops;
pub mod http;
pub mod install;
pub mod jobs;
pub mod paths;
pub mod sites;
pub mod sys;
pub mod transfer;
pub mod update;
pub mod upload;
pub mod usage;
pub mod users;

/// The version of this build, from Cargo.toml (kept equal to VERSION by scripts/bump.sh).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Milliseconds since 1970, as JavaScript's Date.now().
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Bytes as lowercase hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
