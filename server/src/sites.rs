//! The folders that nginx, Apache and Caddy serve, read from their configuration, and sites deployed
//! as releases side by side.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::Mutex;

use regex::Regex;
use serde::Serialize;

use crate::paths::{name_of, parent_of, within};
use crate::sys::{self, Opts};

/// A folder a web server sends to visitors, and the address it is reached at.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WebRoot {
    /// nginx, apache or caddy.
    pub server: &'static str,
    pub site: String,
    /// http or https.
    pub scheme: &'static str,
    /// The folder as written in the configuration.
    pub declared: String,
    /// The same folder with links resolved.
    pub dir: String,
    /// The address the folder is reached at, such as / or /static.
    pub mount: String,
    pub logs: Vec<String>,
}

/// Releases of a site deployed side by side, with a link pointing at the one that is live.
#[derive(Debug, Clone, Serialize)]
pub struct ReleaseSet {
    pub site: String,
    pub link: String,
    pub dir: String,
    pub current: String,
    /// Every release folder other than the live one, newest first.
    pub others: Vec<String>,
}

fn resolved(path: &str) -> Option<String> {
    let real = fs::canonicalize(path).ok()?;
    real.is_dir().then(|| real.to_string_lossy().into_owned())
}

#[derive(Debug, Clone)]
struct Directive {
    name: String,
    args: Vec<String>,
    block: Option<Vec<Directive>>,
}

impl Directive {
    fn arg(&self, i: usize) -> Option<&str> {
        self.args.get(i).map(String::as_str)
    }
}

fn find<'a>(list: &'a [Directive], name: &str) -> Option<&'a Directive> {
    list.iter().find(|d| d.name == name)
}

/// Reads nginx configuration syntax: words, quoted strings, comments, `;` and blocks.
fn parse_nginx(text: &str) -> Vec<Directive> {
    let pattern = Regex::new(r#"#[^\n]*|"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|([{};])|([^\s{};"'#]+)"#).unwrap();
    let mut tokens: Vec<String> = Vec::new();
    for c in pattern.captures_iter(text) {
        if c[0].starts_with('#') {
            continue;
        }
        let t = c
            .get(1)
            .or(c.get(2))
            .or(c.get(3))
            .or(c.get(4))
            .map(|m| m.as_str())
            .unwrap_or_default();
        tokens.push(t.to_string());
    }
    fn block(tokens: &[String], index: &mut usize) -> Vec<Directive> {
        let mut list = Vec::new();
        let mut words: Vec<String> = Vec::new();
        while *index < tokens.len() {
            let token = tokens[*index].clone();
            *index += 1;
            match token.as_str() {
                ";" => {
                    if !words.is_empty() {
                        list.push(Directive {
                            name: words[0].clone(),
                            args: words[1..].to_vec(),
                            block: None,
                        });
                    }
                    words.clear();
                }
                "{" => {
                    let name = words.first().cloned().unwrap_or_default();
                    let args = words.get(1..).map(<[String]>::to_vec).unwrap_or_default();
                    let inner = block(tokens, index);
                    list.push(Directive {
                        name,
                        args,
                        block: Some(inner),
                    });
                    words.clear();
                }
                "}" => return list,
                _ => words.push(token),
            }
        }
        list
    }
    let mut index = 0;
    block(&tokens, &mut index)
}

fn site_name(names: &[String]) -> String {
    names
        .iter()
        .find(|n| *n != "_" && *n != "localhost" && !n.starts_with('~'))
        .cloned()
        .unwrap_or_else(|| "Default site".into())
}

fn trim_slashes(s: &str) -> &str {
    s.trim_end_matches('/')
}

/// Locations that hand requests to a program instead of reading files from disk.
fn hands_off(list: &[Directive]) -> bool {
    list.iter()
        .any(|e| ["proxy_pass", "return", "fastcgi_pass", "uwsgi_pass", "grpc_pass"].contains(&e.name.as_str()))
}

pub fn nginx_roots_from(text: &str, resolve: &dyn Fn(&str) -> Option<String>) -> Vec<WebRoot> {
    let mut roots = Vec::new();

    fn servers(list: &[Directive], roots: &mut Vec<WebRoot>, resolve: &dyn Fn(&str) -> Option<String>) {
        for item in list {
            match &item.block {
                Some(b) if item.name == "server" => add_server(b, roots, resolve),
                Some(b) => servers(b, roots, resolve),
                None => {}
            }
        }
    }

    fn add_server(block: &[Directive], roots: &mut Vec<WebRoot>, resolve: &dyn Fn(&str) -> Option<String>) {
        let names: Vec<String> = block
            .iter()
            .filter(|d| d.name == "server_name")
            .flat_map(|d| d.args.clone())
            .collect();
        let listens: Vec<String> = block.iter().filter(|d| d.name == "listen").flat_map(|d| d.args.clone()).collect();
        let scheme = if listens.iter().any(|a| a == "ssl" || a.ends_with("443")) {
            "https"
        } else {
            "http"
        };
        let logs: Vec<String> = block
            .iter()
            .filter(|d| d.name == "access_log" && d.arg(0).is_some_and(|a| !a.is_empty() && a != "off"))
            .map(|d| d.args[0].clone())
            .collect();
        let site = site_name(&names);
        let mut add = |declared: &str, mount: &str| {
            if !declared.starts_with('/') || declared.contains('$') {
                return;
            }
            let tidy = Some(trim_slashes(declared)).filter(|t| !t.is_empty()).unwrap_or("/").to_string();
            if let Some(dir) = resolve(&tidy).filter(|d| d != "/") {
                roots.push(WebRoot {
                    server: "nginx",
                    site: site.clone(),
                    scheme,
                    declared: tidy,
                    dir,
                    mount: mount.to_string(),
                    logs: logs.clone(),
                });
            }
        };
        let server_root = find(block, "root").and_then(|d| d.arg(0)).map(String::from);
        let top = block.iter().find(|d| d.name == "location" && d.args.len() == 1 && d.args[0] == "/");
        if let Some(sr) = &server_root
            && !top.and_then(|t| t.block.as_deref()).is_some_and(hands_off)
        {
            add(sr, "/");
        }

        fn locations(list: &[Directive], inherited: Option<&str>, server_root: Option<&str>, add: &mut dyn FnMut(&str, &str)) {
            for item in list {
                let (true, Some(b)) = (item.name == "location", item.block.as_deref()) else {
                    continue;
                };
                let modifier = if item.args.len() > 1 { item.args[0].as_str() } else { "" };
                let path = item.args.last().map(String::as_str).unwrap_or("/");
                let root = find(b, "root").and_then(|d| d.arg(0));
                let alias = find(b, "alias").and_then(|d| d.arg(0));
                let regex = modifier == "~" || modifier == "~*";
                if !hands_off(b) && path == "/" && modifier.is_empty() {
                    if let Some(r) = root
                        && Some(r) != server_root
                    {
                        add(r, "/");
                    }
                } else if !hands_off(b) {
                    // With root, the address is appended to the folder; only the part under the location is served.
                    let served = root.or(if alias.is_some() { None } else { inherited });
                    let folder = if modifier == "=" { parent_of(path) } else { path.to_string() };
                    if let Some(s) = served
                        && !regex
                        && Some(s) != server_root
                    {
                        add(&format!("{}{}", trim_slashes(s), folder), &folder);
                    } else if let Some(r) = root
                        && regex
                    {
                        add(r, "/");
                    }
                    if let Some(a) = alias
                        && !regex
                    {
                        let a = if modifier == "=" { parent_of(a) } else { a.to_string() };
                        add(&a, &folder);
                    }
                }
                locations(b, root.or(inherited), server_root, add);
            }
        }
        locations(block, server_root.as_deref(), server_root.as_deref(), &mut add);
    }

    servers(&parse_nginx(text), &mut roots, resolve);
    roots
}

async fn nginx_roots() -> Vec<WebRoot> {
    if !sys::has("nginx") {
        return Vec::new();
    }
    let Ok(out) = sys::run("nginx", &["-T"], Opts::timeout(20)).await else {
        return Vec::new();
    };
    if out.stdout.is_empty() {
        return Vec::new();
    }
    nginx_roots_from(&out.stdout, &resolved)
}

fn apache_files() -> Vec<String> {
    let mut files: Vec<String> = vec!["/etc/apache2/apache2.conf".into(), "/etc/httpd/conf/httpd.conf".into()];
    for dir in ["/etc/apache2/sites-enabled", "/etc/httpd/conf.d"] {
        if let Ok(entries) = fs::read_dir(dir) {
            let mut names: Vec<String> = entries
                .flatten()
                .map(|e| format!("{dir}/{}", e.file_name().to_string_lossy()))
                .collect();
            names.sort();
            files.extend(names);
        }
    }
    files
}

pub fn apache_roots_from(text: &str, resolve: &dyn Fn(&str) -> Option<String>, roots: &mut Vec<WebRoot>) {
    struct Host {
        names: Vec<String>,
        scheme: &'static str,
        logs: Vec<String>,
        dirs: Vec<(String, String)>,
    }
    let open_re = Regex::new(r"(?i)^<VirtualHost\s+([^>]*)>").unwrap();
    let close_re = Regex::new(r"(?i)^</VirtualHost>").unwrap();
    let unquote = |v: &str| {
        v.trim_start_matches('"')
            .trim_end_matches('"')
            .replace("${APACHE_LOG_DIR}", "/var/log/apache2")
    };
    let mut host: Option<Host> = None;
    for line in sys::lines(text) {
        if line.starts_with('#') {
            continue;
        }
        if let Some(c) = open_re.captures(line) {
            host = Some(Host {
                names: vec![],
                scheme: if c[1].contains(":443") { "https" } else { "http" },
                logs: vec![],
                dirs: vec![],
            });
            continue;
        }
        if close_re.is_match(line) {
            if let Some(h) = host.take() {
                for (declared, mount) in &h.dirs {
                    if let Some(dir) = resolve(declared).filter(|d| d != "/") {
                        roots.push(WebRoot {
                            server: "apache",
                            site: site_name(&h.names),
                            scheme: h.scheme,
                            declared: declared.clone(),
                            dir,
                            mount: mount.clone(),
                            logs: h.logs.clone(),
                        });
                    }
                }
            }
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let (Some(h), Some(key)) = (host.as_mut(), words.first()) else {
            continue;
        };
        let rest = &words[1..];
        match key.to_lowercase().as_str() {
            "servername" | "serveralias" => h.names.extend(rest.iter().map(|s| s.to_string())),
            "documentroot" if !rest.is_empty() => h.dirs.push((unquote(rest[0]), "/".into())),
            "alias" if rest.len() >= 2 => h.dirs.push((unquote(rest[1]), rest[0].to_string())),
            "customlog" if !rest.is_empty() && unquote(rest[0]).starts_with('/') => h.logs.push(unquote(rest[0])),
            _ => {}
        }
    }
}

fn apache_roots() -> Vec<WebRoot> {
    if !sys::has("apache2") && !sys::has("httpd") && !sys::has("apachectl") {
        return Vec::new();
    }
    let mut roots = Vec::new();
    for file in apache_files() {
        apache_roots_from(&sys::read_text(&file), &resolved, &mut roots);
    }
    roots
}

pub fn caddy_roots_from(text: &str, resolve: &dyn Fn(&str) -> Option<String>) -> Vec<WebRoot> {
    let mut roots = Vec::new();
    let root_re = Regex::new(r"^root\s+(?:\S+\s+)?(/\S+)$").unwrap();
    let comment = Regex::new(r"#.*$").unwrap();
    let mut depth: i64 = 0;
    let mut names: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = comment.replace(raw, "");
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if depth == 0 && line.ends_with('{') {
            names = line[..line.len() - 1]
                .split([' ', '\t', ','])
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
        }
        if depth > 0
            && let Some(c) = root_re.captures(line)
        {
            let declared = c[1].to_string();
            let site = site_name(
                &names
                    .iter()
                    .map(|n| n.trim_start_matches("https://").trim_start_matches("http://").to_string())
                    .collect::<Vec<_>>(),
            );
            let scheme = if names.iter().any(|n| n.starts_with("http://") || n.starts_with(':')) {
                "http"
            } else {
                "https"
            };
            if let Some(dir) = resolve(&declared).filter(|d| d != "/") {
                roots.push(WebRoot {
                    server: "caddy",
                    site,
                    scheme,
                    declared,
                    dir,
                    mount: "/".into(),
                    logs: vec![],
                });
            }
        }
        depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
    }
    roots
}

fn caddy_roots() -> Vec<WebRoot> {
    let text = sys::read_text("/etc/caddy/Caddyfile");
    if text.is_empty() {
        return Vec::new();
    }
    caddy_roots_from(&text, &resolved)
}

static CACHE: Mutex<Option<(i64, Vec<WebRoot>)>> = Mutex::new(None);

/// Every folder that nginx, Apache or Caddy serves, read from their configuration.
pub async fn web_roots() -> Vec<WebRoot> {
    if let Some((at, roots)) = CACHE.lock().unwrap_or_else(|p| p.into_inner()).as_ref()
        && crate::now_ms() - at < 60_000
    {
        return roots.clone();
    }
    let mut all = nginx_roots().await;
    all.extend(apache_roots());
    all.extend(caddy_roots());
    let mut seen = HashSet::new();
    let roots: Vec<WebRoot> = all
        .into_iter()
        .filter(|r| seen.insert(format!("{}|{}|{}", r.site, r.dir, r.mount)))
        .collect();
    *CACHE.lock().unwrap_or_else(|p| p.into_inner()) = Some((crate::now_ms(), roots.clone()));
    roots
}

/// The web root that serves a file, preferring the most specific one.
pub fn root_serving<'a>(roots: &'a [WebRoot], file: &str) -> Option<&'a WebRoot> {
    roots.iter().filter(|r| within(file, &r.dir)).max_by_key(|r| r.dir.len())
}

const URI_COMPONENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// As JavaScript's encodeURIComponent.
pub fn encode_component(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, URI_COMPONENT).to_string()
}

/// The address a file under a web root is reached at: (url, path).
pub fn address_of(root: &WebRoot, file: &str) -> (String, String) {
    let rest: Vec<String> = file[root.dir.len().min(file.len())..].split('/').map(encode_component).collect();
    let mut path = format!("{}{}", trim_slashes(&root.mount), rest.join("/"));
    if path.is_empty() {
        path = "/".into();
    }
    (format!("{}://{}{}", root.scheme, root.site, path), path)
}

fn release_dir(name: &str) -> bool {
    Regex::new(r"(?i)^(releases?|versions?|builds?|deploys?|deployments?)$")
        .unwrap()
        .is_match(name)
}

fn mtime(path: &str) -> f64 {
    fs::metadata(path).map(|m| crate::fsops::modified(&m)).unwrap_or(0.0)
}

/// Sites deployed as releases side by side (releases/<id>, with a "current" link to one of them).
/// Found by following the links in each web root's path.
pub fn release_sets(roots: &[WebRoot]) -> Vec<ReleaseSet> {
    let mut sets: Vec<ReleaseSet> = Vec::new();
    let mut known: HashMap<String, ()> = HashMap::new();
    for root in roots {
        let parts: Vec<&str> = root.declared.split('/').filter(|p| !p.is_empty()).collect();
        for index in 1..=parts.len() {
            let link = format!("/{}", parts[..index].join("/"));
            let Ok(meta) = fs::symlink_metadata(&link) else { break };
            if !meta.file_type().is_symlink() {
                continue;
            }
            let Ok(target) = fs::canonicalize(&link) else { break };
            let target = target.to_string_lossy().into_owned();
            let dir = parent_of(&target);
            if dir == "/" || known.contains_key(&dir) {
                break;
            }
            if !release_dir(name_of(&dir)) && parent_of(&dir) != parent_of(&link) {
                break;
            }
            let Ok(entries) = fs::read_dir(&dir) else { break };
            let mut others: Vec<String> = entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| format!("{dir}/{}", e.file_name().to_string_lossy()))
                .filter(|p| *p != target)
                .collect();
            if others.is_empty() {
                break;
            }
            others.sort_by(|a, b| mtime(b).total_cmp(&mtime(a)));
            known.insert(dir.clone(), ());
            sets.push(ReleaseSet {
                site: root.site.clone(),
                link,
                dir,
                current: target,
                others,
            });
            break;
        }
    }
    sets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(p: &str) -> Option<String> {
        Some(p.to_string())
    }

    #[test]
    fn reads_nginx() {
        let conf = r#"
http {
  server {
    listen 443 ssl;
    server_name _ example.com www.example.com;
    root /var/www/site/;
    access_log /var/log/nginx/site.log;
    location / { try_files $uri $uri/ =404; }
    location /static/ { alias /srv/static/; }
    location /media { root /srv; }
    location /api { proxy_pass http://127.0.0.1:3000; }
    location ~ \.php$ { fastcgi_pass unix:/run/php.sock; }
  }
  server {
    listen 80;
    location / { proxy_pass http://127.0.0.1:8080; }
    root /var/www/app;
  }
}"#;
        let roots = nginx_roots_from(conf, &same);
        let pairs: Vec<(&str, &str, &str, &str)> = roots
            .iter()
            .map(|r| (r.site.as_str(), r.scheme, r.dir.as_str(), r.mount.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("example.com", "https", "/var/www/site", "/"),
                ("example.com", "https", "/srv/static", "/static/"),
                ("example.com", "https", "/srv/media", "/media"),
            ]
        );
        assert_eq!(roots[0].logs, vec!["/var/log/nginx/site.log".to_string()]);
    }

    #[test]
    fn reads_apache_and_caddy() {
        let mut roots = Vec::new();
        apache_roots_from(
            "<VirtualHost *:443>\nServerName shop.test\nDocumentRoot \"/var/www/shop\"\nAlias /img /srv/img\nCustomLog ${APACHE_LOG_DIR}/shop.log combined\n</VirtualHost>\n",
            &same,
            &mut roots,
        );
        assert_eq!(roots.len(), 2);
        assert_eq!(
            (roots[0].scheme, roots[0].site.as_str(), roots[0].dir.as_str()),
            ("https", "shop.test", "/var/www/shop")
        );
        assert_eq!(roots[1].mount, "/img");
        assert_eq!(roots[0].logs, vec!["/var/log/apache2/shop.log".to_string()]);
        let caddy = caddy_roots_from("blog.test {\n  root * /srv/blog # comment\n  file_server\n}\n", &same);
        assert_eq!(
            (caddy[0].site.as_str(), caddy[0].scheme, caddy[0].dir.as_str()),
            ("blog.test", "https", "/srv/blog")
        );
    }

    #[test]
    fn builds_addresses() {
        let root = WebRoot {
            server: "nginx",
            site: "example.com".into(),
            scheme: "https",
            declared: "/srv/static".into(),
            dir: "/srv/static".into(),
            mount: "/static/".into(),
            logs: vec![],
        };
        assert_eq!(
            address_of(&root, "/srv/static/a b/c.png").0,
            "https://example.com/static/a%20b/c.png"
        );
        assert_eq!(
            root_serving(std::slice::from_ref(&root), "/srv/static/x").map(|r| r.site.as_str()),
            Some("example.com")
        );
        assert_eq!(encode_component("a+b/é"), "a%2Bb%2F%C3%A9");
    }
}
