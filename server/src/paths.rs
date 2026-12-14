//! What may be changed on the server, and what may not.

use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;

use crate::config;

/// Turns any user-given value into a clean absolute path, or None.
pub fn clean(input: &str) -> Option<String> {
    if !input.starts_with('/') || input.contains('\0') || input.len() > 4096 {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for c in Path::new(input).components() {
        match c {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(s) => parts.push(s.to_str()?),
            Component::Prefix(_) => return None,
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// path is parent or inside it.
pub fn within(path: &str, parent: &str) -> bool {
    parent == "/" || path == parent || (path.starts_with(parent) && path.as_bytes().get(parent.len()) == Some(&b'/'))
}

pub fn parent_of(path: &str) -> String {
    match path.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => path[..i].to_string(),
    }
}

pub fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or("")
}

pub fn join(dir: &str, name: &str) -> String {
    if dir == "/" { format!("/{name}") } else { format!("{dir}/{name}") }
}

/// Kernel views and device files: they can be looked at, never changed.
const VIRTUAL: [&str; 4] = ["/proc", "/sys", "/dev", "/run"];

/// The operating system itself. Changing anything here can stop the server from booting.
const SYSTEM: [&str; 10] = [
    "/boot", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/usr", "/snap", "/efi",
];

/// Writable spots inside the system trees.
const WRITABLE_INSIDE_SYSTEM: [&str; 3] = ["/usr/local", "/usr/share/nginx", "/usr/share/caddy"];

/// Folders that may be filled and emptied, but never removed or renamed themselves.
pub const KEEP: [&str; 31] = [
    "/home",
    "/root",
    "/etc",
    "/var",
    "/opt",
    "/srv",
    "/tmp",
    "/mnt",
    "/media",
    "/usr/local",
    "/lost+found",
    "/var/log",
    "/var/lib",
    "/var/cache",
    "/var/tmp",
    "/var/spool",
    "/var/www",
    "/var/backups",
    "/var/mail",
    "/var/lib/dpkg",
    "/var/lib/rpm",
    "/var/lib/pacman",
    "/var/lib/apk",
    "/var/lib/docker",
    "/var/lib/containerd",
    "/etc/ssh",
    "/etc/systemd",
    "/etc/sudoers.d",
    "/etc/nginx",
    "/etc/apache2",
    "/etc/httpd",
];

/// Files whose loss, or a mistake in which, can lock you out of the server.
static SENSITIVE: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"^/etc/(passwd|shadow|group|gshadow|sudoers|fstab|crypttab|hosts|resolv\.conf|hostname|crontab|login\.defs)$",
        r"^/etc/sudoers\.d/",
        r"^/etc/ssh/sshd_config(\.d/.*)?$",
        r"^/etc/(network|netplan|NetworkManager|sysconfig/network-scripts|systemd)/",
        r"^/etc/(pam\.d|security|selinux)/",
        r"^/etc/(default/grub|mkinitcpio\.conf|dracut\.conf)$",
        r"^/root/\.ssh/",
        r"^/home/[^/]+/\.ssh/",
    ]
    .iter()
    .map(|p| Regex::new(p).unwrap())
    .collect()
});

static OWN: OnceLock<Vec<String>> = OnceLock::new();

/// Classeur's own install and data folders, as real paths.
pub fn own_paths() -> &'static [String] {
    OWN.get_or_init(|| {
        let c = config::get();
        [&c.root, &c.data_dir]
            .iter()
            .map(|p| p.canonicalize().unwrap_or_else(|_| PathBuf::from(p)).to_string_lossy().into_owned())
            .filter(|p| p != "/")
            .collect()
    })
}

static MOUNTS: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);

/// Undoes the octal escapes of /proc/self/mounts.
pub fn unescape_mount(value: &str) -> String {
    value
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

/// Every mount point, read from the kernel.
pub fn mount_points() -> Vec<String> {
    let mut cache = MOUNTS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((at, list)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(10)
    {
        return list.clone();
    }
    let list: Vec<String> = std::fs::read_to_string("/proc/self/mounts")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split(' ').nth(1))
        .filter(|v| !v.is_empty())
        .map(unescape_mount)
        .collect();
    *cache = Some((Instant::now(), list.clone()));
    list
}

/// Why a path cannot be changed, or None when it can.
pub fn write_block(path: &str) -> Option<&'static str> {
    if path.contains("/.classeur-trash") {
        return Some("This is Classeur’s trash. Use the Trash page to restore or delete what is in it.");
    }
    if VIRTUAL.iter().any(|d| within(path, d)) {
        return Some("This is a live view of the kernel or of devices. It cannot be changed here.");
    }
    if own_paths().iter().any(|d| within(path, d)) {
        return Some("Classeur’s own files cannot be changed from inside it.");
    }
    if WRITABLE_INSIDE_SYSTEM.iter().any(|d| within(path, d) && path != *d) {
        return None;
    }
    if SYSTEM.iter().any(|d| within(path, d)) {
        return Some("This belongs to the operating system. Changing it could stop the server from starting.");
    }
    None
}

/// Why a path cannot be deleted, moved or renamed itself, or None when it can.
pub fn remove_block(path: &str) -> Option<&'static str> {
    if let Some(b) = write_block(path) {
        return Some(b);
    }
    if path == "/" || path.split('/').count() <= 2 {
        return Some("Top-level folders are needed by the system and cannot be removed.");
    }
    if KEEP.contains(&path) || parent_of(path) == "/home" {
        return Some("The system or a user needs this folder. Its contents can be changed, not the folder itself.");
    }
    if mount_points().iter().any(|m| m == path) {
        return Some("A disk is mounted here. Unmount it before removing the folder.");
    }
    if own_paths().iter().map(String::as_str).chain(KEEP).any(|d| within(d, path)) {
        return Some("This folder holds something the system needs.");
    }
    None
}

/// True when a deletion would reach into another mounted disk.
pub fn contains_mount(path: &str) -> bool {
    mount_points().iter().any(|m| m != path && within(m, path))
}

pub fn is_sensitive(path: &str) -> bool {
    SENSITIVE.iter().any(|r| r.is_match(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_paths() {
        assert_eq!(clean("/a/b/../c/./d/"), Some("/a/c/d".into()));
        assert_eq!(clean("/"), Some("/".into()));
        assert_eq!(clean("//x//y"), Some("/x/y".into()));
        assert_eq!(clean("/../.."), Some("/".into()));
        assert_eq!(clean("relative"), None);
        assert_eq!(clean("/a\0b"), None);
    }

    #[test]
    fn knows_parents_and_insides() {
        assert!(within("/var/www/a", "/var/www"));
        assert!(within("/var/www", "/var/www"));
        assert!(!within("/var/wwwx", "/var/www"));
        assert!(within("/anything", "/"));
        assert_eq!(parent_of("/a/b"), "/a");
        assert_eq!(parent_of("/a"), "/");
        assert_eq!(name_of("/a/b.txt"), "b.txt");
        assert_eq!(join("/", "x"), "/x");
        assert_eq!(join("/a", "x"), "/a/x");
    }

    #[test]
    fn blocks_system_and_virtual_paths() {
        assert!(write_block("/proc/1").is_some());
        assert!(write_block("/usr/bin/ls").is_some());
        assert!(write_block("/usr/local/bin/x").is_none());
        assert!(write_block("/usr/local").is_some());
        assert!(write_block("/srv/x/.classeur-trash/y").is_some());
        assert!(write_block("/srv/site/index.html").is_none());
        assert!(remove_block("/etc").is_some());
        assert!(remove_block("/home/alice").is_some());
        assert!(remove_block("/var/www").is_some());
        assert!(remove_block("/var").is_some());
        assert!(remove_block("/srv/site/old").is_none());
    }

    #[test]
    fn knows_sensitive_files() {
        assert!(is_sensitive("/etc/sudoers"));
        assert!(is_sensitive("/etc/ssh/sshd_config"));
        assert!(is_sensitive("/home/bob/.ssh/authorized_keys"));
        assert!(!is_sensitive("/etc/nginx/nginx.conf"));
    }

    #[test]
    fn unescapes_mount_points() {
        assert_eq!(unescape_mount("/mnt/my\\040disk"), "/mnt/my disk");
    }
}
