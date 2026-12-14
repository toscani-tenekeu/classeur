//! Embeds the built web interface (web/dist, built by Vite and gzipped by web/scripts/finish.ts) in the binary.
//! Without a build the binary still compiles (for `cargo test`), and serves a page that says how to build it.
//! The release build sets CLASSEUR_REQUIRE_WEB=1 so a missing interface fails the build instead.
use std::path::Path;

fn mime(p: &str) -> &'static str {
    match p.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, root, out);
        } else if let Some(s) = p.to_str().filter(|s| s.ends_with(".gz")) {
            let rel = p.strip_prefix(root).unwrap().to_str().unwrap().trim_end_matches(".gz").to_string();
            out.push((format!("/{rel}"), s.to_string()));
        }
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/dist");
    println!("cargo:rerun-if-changed=../web/dist");
    println!("cargo:rerun-if-env-changed=CLASSEUR_REQUIRE_WEB");
    // The commit shown in Settings: GitHub's, else the local checkout's.
    let commit = std::env::var("GITHUB_SHA")
        .ok()
        .map(|s| s.chars().take(7).collect::<String>())
        .or_else(|| {
            let out = std::process::Command::new("git")
                .args(["rev-parse", "--short", "HEAD"])
                .output()
                .ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        });
    if let Some(c) = commit.filter(|c| !c.is_empty()) {
        println!("cargo:rustc-env=CLASSEUR_COMMIT={c}");
    }
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    files.sort();
    if std::env::var("CLASSEUR_REQUIRE_WEB").as_deref() == Ok("1") && !files.iter().any(|(u, _)| u == "/index.html") {
        panic!("web/dist has no index.html.gz: build the interface first (cd web && bun run build)");
    }
    let mut code = String::from("pub static ASSETS: &[(&str, &str, &[u8])] = &[\n");
    for (url, path) in &files {
        code.push_str(&format!("    ({url:?}, {:?}, include_bytes!({path:?})),\n", mime(url)));
    }
    code.push_str("];\n");
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("assets.rs"), code).unwrap();
}
