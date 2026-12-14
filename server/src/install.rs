//! Setting Classeur up on a server, and taking it off again. install.sh only downloads and checks
//! the program, then runs `classeur install`.
//!
//! Settings, given as environment variables (an upgrade keeps the ones already in use):
//!   CLASSEUR_DIR   where to install            (default /opt/classeur)
//!   CLASSEUR_HOST  address to listen on        (default 0.0.0.0)
//!   CLASSEUR_PORT  port to listen on           (default 7080)
//!   CLASSEUR_URL   public address, if Classeur is behind a domain name

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const UNIT: &str = "/etc/systemd/system/classeur.service";
const OPENRC: &str = "/etc/init.d/classeur";
const LINK: &str = "/usr/local/bin/classeur";

/// What the 0.x versions (a git copy run by Bun) left in the install folder. Only these are removed;
/// data/ and anything else stay.
const OLD_CODE: [&str; 21] = [
    ".git",
    ".github",
    ".gitignore",
    ".editorconfig",
    "server",
    "web",
    "docs",
    "node_modules",
    "package.json",
    "bun.lock",
    "bun.lockb",
    "tsconfig.json",
    "install.sh",
    "README.md",
    "CHANGELOG.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "LICENSE",
    "AGENTS.md",
    "CLAUDE.md",
    "biome.json",
];

fn say(m: &str) {
    println!("\n==> {m}");
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn has(cmd: &str) -> bool {
    crate::sys::which(cmd).is_some()
}

/// Runs a command, its output shown; true when it succeeded.
fn run(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd).args(args).status().is_ok_and(|s| s.success())
}

/// Runs a command quietly; true when it succeeded.
fn quiet(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Installs the first package of each list that the package manager has; true when the required ones went in.
fn packages() -> Result<(), String> {
    let required = ["curl", "ca-certificates", "tar", "gzip", "bzip2", "zip", "unzip"];
    if has("apt-get") {
        // SAFETY: setting an environment variable before any thread reads it.
        unsafe { std::env::set_var("DEBIAN_FRONTEND", "noninteractive") };
        run("apt-get", &["update", "-q"]);
        let mut args = vec!["install", "-y", "-q"];
        args.extend(required);
        args.push("xz-utils");
        if !run("apt-get", &args) {
            return Err("the required packages could not be installed with apt-get.".into());
        }
        let _ = quiet("apt-get", &["install", "-y", "-q", "7zip"]) || quiet("apt-get", &["install", "-y", "-q", "p7zip-full"]);
        quiet("apt-get", &["install", "-y", "-q", "zstd"]);
    } else if has("dnf") || has("yum") {
        let pm = if has("dnf") { "dnf" } else { "yum" };
        // Many images ship curl-minimal, which conflicts with the full curl package; either works.
        if !has("curl") {
            run(pm, &["install", "-y", "-q", "curl"]);
        }
        if !run(
            pm,
            &[
                "install",
                "-y",
                "-q",
                "ca-certificates",
                "tar",
                "gzip",
                "xz",
                "bzip2",
                "zip",
                "unzip",
            ],
        ) {
            return Err(format!("the required packages could not be installed with {pm}."));
        }
        let _ = quiet(pm, &["install", "-y", "-q", "7zip"]) || quiet(pm, &["install", "-y", "-q", "p7zip", "p7zip-plugins"]);
        quiet(pm, &["install", "-y", "-q", "zstd"]);
    } else if has("zypper") {
        run("zypper", &["--non-interactive", "--quiet", "refresh"]);
        let mut args = vec!["--non-interactive", "--quiet", "install"];
        args.extend(required);
        args.push("xz");
        if !run("zypper", &args) {
            return Err("the required packages could not be installed with zypper.".into());
        }
        let _ = quiet("zypper", &["--non-interactive", "--quiet", "install", "7zip"])
            || quiet("zypper", &["--non-interactive", "--quiet", "install", "p7zip-full"]);
        quiet("zypper", &["--non-interactive", "--quiet", "install", "zstd"]);
    } else if has("pacman") {
        // Arch does not support partial upgrades, so the package database is synced with a full upgrade.
        let mut args = vec!["-Syu", "--noconfirm", "--needed"];
        args.extend(required);
        args.push("xz");
        if !run("pacman", &args) {
            return Err("the required packages could not be installed with pacman.".into());
        }
        let _ = quiet("pacman", &["-S", "--noconfirm", "--needed", "7zip"]) || quiet("pacman", &["-S", "--noconfirm", "--needed", "p7zip"]);
        quiet("pacman", &["-S", "--noconfirm", "--needed", "zstd"]);
    } else if has("apk") {
        // GNU tar and coreutils instead of BusyBox's, for the options Classeur uses.
        let mut args = vec!["add", "--no-cache", "coreutils", "findutils"];
        args.extend(required);
        args.push("xz");
        if !run("apk", &args) {
            return Err("the required packages could not be installed with apk.".into());
        }
        let _ = quiet("apk", &["add", "--no-cache", "7zip"]) || quiet("apk", &["add", "--no-cache", "p7zip"]);
        quiet("apk", &["add", "--no-cache", "zstd"]);
    } else {
        return Err("no supported package manager found (apt, dnf, yum, zypper, pacman or apk).".into());
    }
    Ok(())
}

/// A setting from the environment, else from the service already installed, else the default.
fn setting(key: &str, default: &str) -> String {
    if let Some(v) = env(key) {
        return v;
    }
    let existing = [UNIT, OPENRC]
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap_or_default())
        .collect::<String>();
    existing_setting(&existing, key).unwrap_or_else(|| default.to_string())
}

/// Reads KEY=value from a systemd unit (Environment=KEY=value) or an OpenRC script (export KEY="value" ...).
pub fn existing_setting(text: &str, key: &str) -> Option<String> {
    let pattern = regex::Regex::new(&format!(r#"(?m)(?:^Environment=|[\s"]){key}="?([^"\s]*)"?"#)).ok()?;
    pattern.captures(text).map(|c| c[1].to_string()).filter(|v| !v.is_empty())
}

fn systemd() -> bool {
    Path::new("/run/systemd/system").is_dir() && has("systemctl")
}

fn openrc() -> bool {
    has("rc-service") && Path::new("/etc/init.d").is_dir()
}

pub fn systemd_unit(bin: &Path, dir: &Path, host: &str, port: &str, url: &str) -> String {
    format!(
        "[Unit]
Description=Classeur file manager
After=network.target

[Service]
Type=simple
WorkingDirectory={dir}
ExecStart={bin} serve
Environment=CLASSEUR_DIR={dir}
Environment=CLASSEUR_HOST={host}
Environment=CLASSEUR_PORT={port}
Environment=CLASSEUR_URL={url}
Restart=always
RestartSec=2

[Install]
WantedBy=multi-user.target
",
        dir = dir.display(),
        bin = bin.display()
    )
}

pub fn openrc_script(bin: &Path, dir: &Path, host: &str, port: &str, url: &str) -> String {
    format!(
        r#"#!/sbin/openrc-run
name="Classeur"
description="Classeur file manager"
command="{bin}"
command_args="serve"
command_background=true
directory="{dir}"
pidfile="/run/classeur.pid"
output_log="/var/log/classeur.log"
error_log="/var/log/classeur.log"
export CLASSEUR_DIR="{dir}" CLASSEUR_HOST="{host}" CLASSEUR_PORT="{port}" CLASSEUR_URL="{url}"
supervisor=supervise-daemon
respawn_delay=2

depend() {{
  need net
}}
"#,
        dir = dir.display(),
        bin = bin.display()
    )
}

/// Copies this program to its place, by a rename so a running copy is never half written.
fn place_binary(target: &Path) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if me.canonicalize().ok() == target.canonicalize().ok() {
        return Ok(());
    }
    let dir = target.parent().ok_or("bad install folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let next = dir.join(".classeur-next");
    std::fs::copy(&me, &next).map_err(|e| format!("could not copy the program: {e}"))?;
    std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    std::fs::rename(&next, target).map_err(|e| format!("could not put the program in place: {e}"))
}

/// Removes the code of a 0.x install (a git copy run by Bun), keeping its data. True when there was one.
fn remove_old_install(dir: &Path) -> bool {
    if !dir.join("server").join("index.ts").exists() && !dir.join(".git").is_dir() {
        return false;
    }
    for name in OLD_CODE {
        let path = dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() => {
                let _ = std::fs::remove_dir_all(&path);
            }
            Ok(_) => {
                let _ = std::fs::remove_file(&path);
            }
            Err(_) => {}
        }
    }
    true
}

fn wait_for_first_run(data: &Path, port: &str) {
    let file = data.join("first-run.txt");
    for _ in 0..30 {
        if file.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    println!();
    match std::fs::read_to_string(&file) {
        Ok(text) => print!("{text}"),
        Err(_) => println!("Classeur is running on port {port}. Sign in with your existing password."),
    }
}

pub fn install() -> i32 {
    match install_inner() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error: {e}");
            1
        }
    }
}

fn install_inner() -> Result<(), String> {
    if !crate::sys::is_root() {
        return Err("run this as root (sudo classeur install).".into());
    }
    let dir = PathBuf::from(env("CLASSEUR_DIR").unwrap_or_else(|| {
        let existing = std::fs::read_to_string(UNIT).unwrap_or_default() + &std::fs::read_to_string(OPENRC).unwrap_or_default();
        existing_setting(&existing, "CLASSEUR_DIR")
            .or_else(|| {
                regex::Regex::new(r"(?m)^WorkingDirectory=(\S+)")
                    .ok()?
                    .captures(&existing)
                    .map(|c| c[1].to_string())
            })
            .unwrap_or_else(|| "/opt/classeur".into())
    }));
    if !dir.is_absolute() {
        return Err("CLASSEUR_DIR must be a full path, such as /opt/classeur.".into());
    }
    let host = setting("CLASSEUR_HOST", "0.0.0.0");
    let port = setting("CLASSEUR_PORT", "7080");
    let url = setting("CLASSEUR_URL", "");
    if port.parse::<u16>().is_err() {
        return Err(format!("CLASSEUR_PORT must be a port number; it is {port}."));
    }

    say("Installing required packages");
    packages()?;

    let bin = dir.join("bin").join("classeur");
    let data = dir.join("data");
    say(&format!("Installing Classeur {} to {}", crate::VERSION, dir.display()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if remove_old_install(&dir) {
        println!("An earlier Classeur (0.x) was found: its program files were removed, and its data (password, trash, activity) is kept.");
    }
    place_binary(&bin)?;
    let _ = std::fs::remove_file(LINK);
    let _ = std::os::unix::fs::symlink(&bin, LINK);
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700));

    if systemd() {
        say("Setting up the systemd service");
        std::fs::write(UNIT, systemd_unit(&bin, &dir, &host, &port, &url)).map_err(|e| e.to_string())?;
        quiet("systemctl", &["daemon-reload"]);
        quiet("systemctl", &["enable", "--quiet", "classeur"]);
        if !run("systemctl", &["restart", "classeur"]) {
            return Err("the service did not start. See: journalctl -u classeur".into());
        }
    } else if openrc() {
        say("Setting up the OpenRC service");
        std::fs::write(OPENRC, openrc_script(&bin, &dir, &host, &port, &url)).map_err(|e| e.to_string())?;
        let _ = std::fs::set_permissions(OPENRC, std::fs::Permissions::from_mode(0o755));
        quiet("rc-update", &["add", "classeur", "default"]);
        let _ = quiet("rc-service", &["classeur", "restart"]) || run("rc-service", &["classeur", "start"]);
    } else {
        println!(
            "\nNo service manager was found (systemd or OpenRC), so Classeur was not set to start on its own. Start it with:\n\n  \
             CLASSEUR_HOST={host} CLASSEUR_PORT={port} CLASSEUR_URL={url} {} serve\n",
            bin.display()
        );
        return Ok(());
    }

    wait_for_first_run(&data, &port);
    if host != "127.0.0.1" && has("firewall-cmd") && quiet("firewall-cmd", &["--state"]) {
        println!("firewalld is active. To reach Classeur from outside, open the port:");
        println!("  firewall-cmd --permanent --add-port={port}/tcp && firewall-cmd --reload");
    }
    Ok(())
}

/// Stops and removes Classeur. Its data folder stays unless `--purge` is given.
pub fn uninstall(purge: bool) -> i32 {
    if !crate::sys::is_root() {
        eprintln!("Error: run this as root (sudo classeur uninstall).");
        return 1;
    }
    let dir = crate::config::get().root.clone();
    if systemd() && Path::new(UNIT).exists() {
        quiet("systemctl", &["disable", "--now", "classeur"]);
        let _ = std::fs::remove_file(UNIT);
        quiet("systemctl", &["daemon-reload"]);
    }
    if Path::new(OPENRC).exists() {
        quiet("rc-service", &["classeur", "stop"]);
        quiet("rc-update", &["del", "classeur", "default"]);
        let _ = std::fs::remove_file(OPENRC);
    }
    if std::fs::read_link(LINK).is_ok() {
        let _ = std::fs::remove_file(LINK);
    }
    if purge {
        let _ = std::fs::remove_dir_all(&dir);
        println!("Classeur was removed, with its data and trash ({}).", dir.display());
    } else {
        let _ = std::fs::remove_dir_all(dir.join("bin"));
        println!(
            "Classeur was removed. Its data and trash are kept in {}; delete that folder, or run `classeur uninstall --purge` before, to remove them too.",
            dir.join("data").display()
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_existing_settings() {
        let bin = Path::new("/opt/classeur/bin/classeur");
        let dir = Path::new("/opt/classeur");
        let unit = systemd_unit(bin, dir, "0.0.0.0", "8080", "https://files.example.com");
        assert_eq!(existing_setting(&unit, "CLASSEUR_PORT").as_deref(), Some("8080"));
        assert_eq!(
            existing_setting(&unit, "CLASSEUR_URL").as_deref(),
            Some("https://files.example.com")
        );
        let rc = openrc_script(bin, dir, "127.0.0.1", "7080", "");
        assert_eq!(existing_setting(&rc, "CLASSEUR_HOST").as_deref(), Some("127.0.0.1"));
        assert_eq!(existing_setting(&rc, "CLASSEUR_URL"), None);
        // The 0.x unit.
        let old = "WorkingDirectory=/srv/classeur\nExecStart=/usr/local/bin/bun server/index.ts\nEnvironment=CLASSEUR_HOST=0.0.0.0\nEnvironment=CLASSEUR_PORT=9000\nEnvironment=CLASSEUR_URL=\n";
        assert_eq!(existing_setting(old, "CLASSEUR_PORT").as_deref(), Some("9000"));
        assert_eq!(existing_setting(old, "CLASSEUR_URL"), None);
    }

    #[test]
    fn removes_only_old_code() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir_all(d.join("server")).unwrap();
        std::fs::write(d.join("server/index.ts"), "").unwrap();
        std::fs::create_dir_all(d.join("data")).unwrap();
        std::fs::write(d.join("data/classeur.db"), "x").unwrap();
        std::fs::write(d.join("package.json"), "{}").unwrap();
        std::fs::write(d.join("notes.txt"), "mine").unwrap();
        assert!(remove_old_install(d));
        assert!(!d.join("server").exists() && !d.join("package.json").exists());
        assert!(d.join("data/classeur.db").exists() && d.join("notes.txt").exists());
        assert!(!remove_old_install(d));
    }
}
