//! The command line: `classeur` (or `classeur serve`) runs the server; the other commands install,
//! remove and look after it.

use std::io::{BufRead, Write};
use std::net::SocketAddr;

use crate::{auth, config, http, transfer, update, upload};

const HELP: &str = "Classeur: a file manager for Linux servers, in the browser.

Usage:
  classeur [serve]          run the server (what the service does)
  classeur install          install or upgrade on this server, as a service (as root)
  classeur uninstall        remove the service and the program; --purge also removes the data and trash
  classeur passwd           set a new admin password; everyone is signed out
  classeur version          print the version
  classeur help             print this help

Settings for serve and install, as environment variables:
  CLASSEUR_HOST   address to listen on (default 127.0.0.1; the installer uses 0.0.0.0)
  CLASSEUR_PORT   port (default 7080)
  CLASSEUR_URL    public address, if Classeur is behind a domain name
  CLASSEUR_DIR    install folder (default /opt/classeur)
";

pub fn main() -> i32 {
    if std::env::consts::OS != "linux" {
        eprintln!("Classeur only runs on Linux.");
        return 1;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("serve") => serve(),
        Some("install") => crate::install::install(),
        Some("uninstall") => crate::install::uninstall(args.iter().any(|a| a == "--purge")),
        Some("passwd") => passwd(),
        Some("version" | "--version" | "-V") => {
            println!("classeur {}", crate::VERSION);
            0
        }
        Some("help" | "--help" | "-h") => {
            print!("{HELP}");
            0
        }
        Some(other) => {
            eprintln!("Unknown command: {other}\n\n{HELP}");
            1
        }
    }
}

/// Reads a line without showing it, when the input is a terminal.
fn ask(question: &str) -> String {
    print!("{question}");
    let _ = std::io::stdout().flush();
    let fd = libc::STDIN_FILENO;
    // SAFETY: termios is plain data; tcgetattr/tcsetattr only read and write it for stdin.
    let mut saved: libc::termios = unsafe { std::mem::zeroed() };
    let terminal = unsafe { libc::tcgetattr(fd, &mut saved) } == 0;
    if terminal {
        let mut quiet = saved;
        quiet.c_lflag &= !libc::ECHO;
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &quiet) };
    }
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    if terminal {
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &saved) };
    }
    println!();
    line.trim_end_matches(['\n', '\r']).to_string()
}

fn passwd() -> i32 {
    config::init(config::Config::from_env());
    let password = ask("New password: ");
    if !auth::valid_password(&password) {
        eprintln!("Use a password of at least 10 characters.");
        return 1;
    }
    if ask("Repeat it: ") != password {
        eprintln!("The two passwords do not match.");
        return 1;
    }
    auth::set_password(&password);
    println!("Password saved. Everyone has been signed out.");
    0
}

/// The first IPv4 address of this machine that is not the loopback, for the printed link.
fn outside_address() -> Option<String> {
    // Connecting a UDP socket sends nothing; it only picks the address the system would use.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
}

pub fn public_url(c: &config::Config) -> String {
    if !c.url.is_empty() {
        return c.url.trim_end_matches('/').to_string();
    }
    let mut host = c.host.clone();
    if host == "0.0.0.0" || host == "::" {
        host = outside_address().unwrap_or_else(|| "localhost".into());
    }
    if host.contains(':') {
        host = format!("[{host}]");
    }
    format!("http://{host}:{}", c.port)
}

fn serve() -> i32 {
    let c = config::init(config::Config::from_env());
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Error: {e}");
            return 1;
        }
    };
    runtime.block_on(async {
        let address: SocketAddr = match format!("{}:{}", c.host, c.port).parse().or_else(|_| format!("[{}]:{}", c.host, c.port).parse()) {
            Ok(a) => a,
            Err(_) => {
                eprintln!("Error: CLASSEUR_HOST is not an IP address: {}", c.host);
                return 1;
            }
        };
        let listener = match tokio::net::TcpListener::bind(address).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("Error: cannot listen on {address}: {e}");
                return 1;
            }
        };
        transfer::start_trash_purge();
        upload::start_upload_cleanup();
        update::start_checks();

        let url = public_url(c);
        println!("Classeur is listening on {url}");
        if let Some((password, token)) = auth::ensure_admin() {
            let text = format!(
                "Classeur is ready.\n\nSetup link:      {url}/setup?token={token}\nAdmin password:  {password}\n\nOpen the link once to choose your own password, or sign in with the one above.\n"
            );
            let file = auth::setup_file();
            let _ = std::fs::write(&file, &text);
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
            }
            println!("\n{text}");
        }
        if !crate::sys::is_root() {
            println!("Not running as root: cleaning and service actions will be limited.");
        }
        let app = http::router().into_make_service_with_connect_info::<SocketAddr>();
        if let Err(e) = axum::serve(listener, app).await {
            eprintln!("Error: {e}");
            return 1;
        }
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_public_url() {
        let mut c = config::Config::from_env();
        c.url = "https://files.example.com/".into();
        assert_eq!(public_url(&c), "https://files.example.com");
        c.url.clear();
        c.host = "127.0.0.1".into();
        c.port = 7080;
        assert_eq!(public_url(&c), "http://127.0.0.1:7080");
    }
}
