//! Settings from the environment, read once.
//!
//!   CLASSEUR_HOST   address to listen on (default 127.0.0.1; the installer sets 0.0.0.0)
//!   CLASSEUR_PORT   port (default 7080)
//!   CLASSEUR_URL    public address, used only to print the setup link
//!   CLASSEUR_DIR    where Classeur is installed (default: found from the program's own path)
//!   CLASSEUR_DATA   data folder: database, trash, first-run.txt (default <CLASSEUR_DIR>/data)

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub url: String,
    /// The install folder, /opt/classeur for an installed copy.
    pub root: PathBuf,
    pub data_dir: PathBuf,
}

pub const SESSION_DAYS: i64 = 7;
/// Items in the trash older than this are removed for good.
pub const KEEP_TRASH_DAYS: i64 = 30;
/// Largest file the editor opens.
pub const MAX_EDIT_BYTES: u64 = 5 * 1024 * 1024;
pub const KEEP_ACTIVITY_DAYS: i64 = 90;
pub const DAY_MS: i64 = 86_400_000;

static CONFIG: OnceLock<Config> = OnceLock::new();

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

/// The install folder: CLASSEUR_DIR, or the folder that holds `bin/classeur`.
fn find_root() -> PathBuf {
    if let Some(dir) = env("CLASSEUR_DIR") {
        return PathBuf::from(dir);
    }
    let exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    let dir = exe
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if dir.file_name().is_some_and(|n| n == "bin") {
        dir.parent().map(Path::to_path_buf).unwrap_or(dir)
    } else {
        dir
    }
}

impl Config {
    pub fn from_env() -> Config {
        let root = find_root();
        let data_dir = env("CLASSEUR_DATA").map(PathBuf::from).unwrap_or_else(|| root.join("data"));
        let data_dir = std::path::absolute(&data_dir).unwrap_or(data_dir);
        Config {
            host: env("CLASSEUR_HOST").unwrap_or_else(|| "127.0.0.1".into()),
            port: env("CLASSEUR_PORT").and_then(|p| p.parse().ok()).unwrap_or(7080),
            url: env("CLASSEUR_URL").unwrap_or_default(),
            root,
            data_dir,
        }
    }
}

/// Sets the configuration (tests use their own); the first call wins.
pub fn init(config: Config) -> &'static Config {
    let c = CONFIG.get_or_init(|| config);
    let _ = std::fs::create_dir_all(&c.data_dir);
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&c.data_dir, std::fs::Permissions::from_mode(0o700));
    }
    c
}

pub fn get() -> &'static Config {
    CONFIG.get_or_init(Config::from_env)
}
