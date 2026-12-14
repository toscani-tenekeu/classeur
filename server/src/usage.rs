//! Works out, for each file, whether a website, a project or a program uses it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::sync::OnceLock;

use regex::Regex;
use serde::Serialize;
use sha1::{Digest, Sha1};
use tokio_util::sync::CancellationToken;

use crate::error::{ApiError, ApiResult};
use crate::paths::{name_of, parent_of, within};
use crate::sites::{ReleaseSet, WebRoot, address_of, release_sets, root_serving, web_roots};
use crate::sys::{self, Opts};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reference {
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Serialize)]
pub struct SiteRef {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct ReleaseRef {
    pub site: String,
    pub current: String,
    pub previous: bool,
}

#[derive(Debug, Serialize)]
pub struct ProjectRef {
    pub root: String,
    pub git: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct Requests {
    pub count: u64,
    pub last: Option<i64>,
    pub since: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileUse {
    pub path: String,
    /// used, maybe or unused.
    pub r#use: &'static str,
    pub label: String,
    pub reasons: Vec<String>,
    pub site: Option<SiteRef>,
    pub release: Option<ReleaseRef>,
    pub project: Option<ProjectRef>,
    pub references: Vec<Reference>,
    pub reference_count: usize,
    pub requests: Option<Requests>,
    pub open_by: Vec<String>,
    pub copy_of: Option<String>,
}

/// Text files that can name other files: pages, styles, scripts, templates and settings.
const TEXT: [&str; 50] = [
    "html",
    "htm",
    "xhtml",
    "css",
    "scss",
    "sass",
    "less",
    "js",
    "mjs",
    "cjs",
    "jsx",
    "ts",
    "tsx",
    "mts",
    "vue",
    "svelte",
    "astro",
    "php",
    "phtml",
    "twig",
    "blade",
    "md",
    "mdx",
    "json",
    "yml",
    "yaml",
    "xml",
    "svg",
    "txt",
    "py",
    "rb",
    "erb",
    "go",
    "rs",
    "java",
    "kt",
    "cs",
    "liquid",
    "hbs",
    "ejs",
    "pug",
    "njk",
    "webmanifest",
    "toml",
    "ini",
    "conf",
    "map",
    "",
    "",
    "",
];

/// Folders of installed dependencies, caches and version control, never read for links.
const SKIP_DIRS: [&str; 23] = [
    ".git",
    ".svn",
    ".hg",
    "node_modules",
    "bower_components",
    "vendor",
    ".cache",
    "__pycache__",
    ".venv",
    "venv",
    ".tox",
    ".turbo",
    ".parcel-cache",
    "coverage",
    ".pnpm-store",
    ".yarn",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".output",
    ".angular",
    ".gradle",
    "target",
];

const PROJECT_MARKERS: [&str; 8] = [
    ".git",
    "package.json",
    "composer.json",
    "pyproject.toml",
    "requirements.txt",
    "go.mod",
    "Cargo.toml",
    "Gemfile",
];

const MAX_TEXT: u64 = 2 * 1024 * 1024;
const READ_BUDGET: u64 = 400 * 1024 * 1024;
const FILES_PER_SCOPE: usize = 60_000;

fn generated() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"/(node_modules|bower_components|vendor|\.next|\.nuxt|\.svelte-kit|\.cache|__pycache__|\.venv|venv|target|\.gradle)/")
            .unwrap()
    })
}

fn is_text(name: &str) -> bool {
    let e = extension(name);
    !e.is_empty() && TEXT.contains(&e.as_str())
}

fn extension(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot + 1..].to_lowercase(),
        _ => String::new(),
    }
}

/// As decodeURIComponent, keeping the text as it is when it does not decode.
pub fn safe_decode(value: &str) -> String {
    if !value.contains('%') {
        return value.to_string();
    }
    match percent_encoding::percent_decode_str(value).decode_utf8() {
        Ok(s)
            if value
                .split('%')
                .skip(1)
                .all(|p| p.len() >= 2 && p.is_char_boundary(2) && u8::from_str_radix(&p[..2], 16).is_ok()) =>
        {
            s.into_owned()
        }
        _ => value.to_string(),
    }
}

fn check(token: &CancellationToken) -> ApiResult<()> {
    if token.is_cancelled() { Err(ApiError::cancelled()) } else { Ok(()) }
}

/// Programs that have each file open right now.
fn open_files(targets: &HashSet<String>, token: &CancellationToken) -> ApiResult<HashMap<String, Vec<String>>> {
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(procs) = fs::read_dir("/proc") else { return Ok(found) };
    for p in procs.flatten() {
        check(token)?;
        let pid = p.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = fs::read_link(fd.path()) else { continue };
            let target = target.to_string_lossy().into_owned();
            if !targets.contains(&target) {
                continue;
            }
            let name = fs::read_to_string(format!("/proc/{pid}/comm"))
                .map(|s| s.trim().to_string())
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or(pid.clone());
            let list = found.entry(target).or_default();
            if !list.contains(&name) {
                list.push(name);
            }
        }
    }
    Ok(found)
}

fn exists(p: &str) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// The nearest folder above a file that looks like the top of a project.
fn project_of(file: &str, cache: &mut HashMap<String, Option<String>>) -> Option<String> {
    let mut visited = Vec::new();
    let mut dir = parent_of(file);
    let mut found: Option<String> = None;
    while dir != "/" && !dir.is_empty() {
        if let Some(hit) = cache.get(&dir) {
            found = hit.clone();
            break;
        }
        visited.push(dir.clone());
        // A git folder wins over markers further down, such as a package.json in a sub-package.
        if exists(&format!("{dir}/.git")) {
            found = Some(dir);
            break;
        }
        dir = parent_of(&dir);
    }
    if found.is_none() {
        // No git repository: the nearest folder with a project file.
        found = visited
            .iter()
            .find(|c| PROJECT_MARKERS.iter().any(|m| exists(&format!("{c}/{m}"))))
            .cloned();
    }
    for item in visited {
        cache.insert(item, found.clone());
    }
    found
}

async fn git_states(root: &str, files: &[String], token: &CancellationToken) -> ApiResult<HashMap<String, &'static str>> {
    let mut states = HashMap::new();
    if !exists(&format!("{root}/.git")) {
        return Ok(states);
    }
    let relative: Vec<String> = files.iter().map(|f| f[root.len() + 1..].to_string()).collect();
    let mut args: Vec<String> = ["-c", "safe.directory=*", "-C", root, "ls-files", "-z", "--"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    args.extend(relative.iter().take(2000).cloned());
    let tracked = sys::run("git", &args, Opts::timeout(60).cancel(token)).await?;
    if !tracked.ok {
        return Ok(states);
    }
    let tracked_set: HashSet<&str> = tracked.stdout.split('\0').filter(|s| !s.is_empty()).collect();
    let rest: Vec<&String> = relative.iter().filter(|f| !tracked_set.contains(f.as_str())).collect();
    let mut ignored_set: HashSet<String> = HashSet::new();
    if !rest.is_empty() {
        let mut opts = Opts::timeout(60).cancel(token);
        opts.input = Some(format!("{}\0", rest.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\0")).into_bytes());
        let out = sys::run(
            "git",
            &["-c", "safe.directory=*", "-C", root, "check-ignore", "-z", "--stdin"],
            opts,
        )
        .await?;
        ignored_set = out.stdout.split('\0').filter(|s| !s.is_empty()).map(String::from).collect();
    }
    for (file, name) in files.iter().zip(&relative) {
        let state = if tracked_set.contains(name.as_str()) {
            "tracked"
        } else if ignored_set.contains(name) {
            "ignored"
        } else {
            "untracked"
        };
        states.insert(file.clone(), state);
    }
    Ok(states)
}

#[derive(Default, Clone)]
struct ScopeScan {
    references: HashMap<String, Vec<Reference>>,
    /// Every file under the scope whose name is one being checked, for spotting copies.
    named: HashMap<String, Vec<String>>,
    complete: bool,
}

/// Characters that end a file name inside code or markup.
fn separator(c: char) -> bool {
    " \t\n\r\"'`()<>[]{},;=\\|*?#&/:".contains(c)
}

/// File names in a text that end with one of the extensions. Each ".ext" is found first and the name is read
/// backwards from it, which stays fast on minified files with very long lines.
pub fn names_in(text: &str, pattern: &Regex) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for m in pattern.find_iter(text) {
        let end = m.end();
        // The regex crate has no lookahead: a letter or digit right after the extension means it is not one.
        if text[end..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let mut start = m.start();
        for (i, c) in text[..m.start()].char_indices().rev() {
            if separator(c) || end - i > 256 {
                break;
            }
            start = i;
        }
        if start == m.start() {
            continue;
        }
        out.push((safe_decode(&text[start..end]), start));
    }
    out
}

const URI: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b';')
    .remove(b'/')
    .remove(b'?')
    .remove(b':')
    .remove(b'@')
    .remove(b'&')
    .remove(b'=')
    .remove(b'+')
    .remove(b'$')
    .remove(b',')
    .remove(b'#');

/// Reads the text files under a folder and notes every place that names one of the files being checked.
/// Matching is by file name: "logo.png" in a page counts for every logo.png in that folder.
fn scan_scope(
    dir: &str,
    names: &HashSet<String>,
    token: &CancellationToken,
    budget: &mut u64,
    skip_dependencies: bool,
) -> ApiResult<ScopeScan> {
    let mut scan = ScopeScan {
        complete: true,
        ..Default::default()
    };
    // Names with spaces or other separators cannot be found as tokens, so they are looked up directly.
    let awkward: Vec<&String> = names.iter().filter(|n| n.chars().any(separator)).collect();
    let mut extensions: Vec<String> = names
        .iter()
        .map(|n| extension(n))
        .filter(|e| !e.is_empty())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    extensions.sort();
    let alternatives = if extensions.is_empty() {
        "x^".to_string()
    } else {
        extensions.iter().map(|e| regex::escape(e)).collect::<Vec<_>>().join("|")
    };
    let pattern = Regex::new(&format!(r"(?i)\.(?:{alternatives})")).unwrap();
    let mut seen = 0usize;
    let mut stack = vec![dir.to_string()];
    'walk: while let Some(current) = stack.pop() {
        check(token)?;
        let Ok(entries) = fs::read_dir(&current) else { continue };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let full = format!("{}/{name}", current.trim_end_matches('/'));
            if kind.is_dir() {
                if name == ".git" || (skip_dependencies && SKIP_DIRS.contains(&name.as_str())) {
                    continue;
                }
                stack.push(full);
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            seen += 1;
            if seen > FILES_PER_SCOPE {
                scan.complete = false;
                break 'walk;
            }
            if names.contains(&name) {
                scan.named.entry(name.clone()).or_default().push(full.clone());
            }
            if !is_text(&name) {
                continue;
            }
            check(token)?;
            let Ok(meta) = fs::metadata(&full) else { continue };
            let size = meta.len();
            if size > MAX_TEXT || size > *budget {
                if size > *budget {
                    scan.complete = false;
                }
                continue;
            }
            *budget -= size;
            let Ok(bytes) = fs::read(&full) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            let mut note = |found: &str, index: usize| {
                let list = scan.references.entry(found.to_string()).or_default();
                if list.len() >= 50 && list.iter().any(|r| r.file == full) {
                    return;
                }
                let line = 1 + text[..index].bytes().filter(|b| *b == b'\n').count();
                list.push(Reference { file: full.clone(), line });
            };
            for (found, index) in names_in(&text, &pattern) {
                if names.contains(&found) && found != name {
                    note(&found, index);
                }
            }
            for n in &awkward {
                if **n == name {
                    continue;
                }
                let encoded = percent_encoding::utf8_percent_encode(n, URI).to_string();
                let plus = n.replace(' ', "+");
                let mut forms = vec![n.to_string()];
                for f in [encoded, plus] {
                    if !forms.contains(&f) {
                        forms.push(f);
                    }
                }
                if let Some(index) = forms.iter().find_map(|f| text.find(f.as_str())) {
                    note(n, index);
                }
            }
        }
    }
    Ok(scan)
}

#[derive(Default)]
struct LogHits {
    hits: HashMap<String, (u64, i64)>,
    since: Option<i64>,
    lines: u64,
}

fn log_line() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r#"\[(\d{2})/(\w{3})/(\d{4}):(\d{2}):(\d{2}):(\d{2}) ([+-]\d{4})\] "(?:GET|HEAD) ([^ ?"]+)[^"]*" (\d{3})"#).unwrap()
    })
}

/// Days from 1970-01-01 to a date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn log_time(c: &regex::Captures) -> i64 {
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        .iter()
        .position(|m| *m == &c[2])
        .unwrap_or(0) as i64;
    let n = |i: usize| c[i].parse::<i64>().unwrap_or(0);
    let zone = &c[7];
    let offset =
        (zone[1..3].parse::<i64>().unwrap_or(0) * 60 + zone[3..].parse::<i64>().unwrap_or(0)) * if zone.starts_with('-') { -1 } else { 1 };
    let days = days_from_civil(n(3), month + 1, n(1));
    ((days * 86_400 + n(4) * 3600 + n(5) * 60 + n(6)) * 1000) - offset * 60_000
}

/// Counts successful requests for each address in a site's access logs, the current file and a few rotated ones.
fn read_logs(logs: &[String], wanted: &HashSet<String>, token: &CancellationToken) -> ApiResult<LogHits> {
    let mut result = LogHits::default();
    let files: Vec<String> = logs
        .iter()
        .flat_map(|l| {
            [
                l.clone(),
                format!("{l}.1"),
                format!("{l}.2.gz"),
                format!("{l}.3.gz"),
                format!("{l}.4.gz"),
            ]
        })
        .filter(|f| exists(f))
        .collect();
    for file in files {
        check(token)?;
        let Ok(meta) = fs::metadata(&file) else { continue };
        if meta.len() == 0 || meta.len() > 200 * 1024 * 1024 {
            continue;
        }
        let Ok(raw) = fs::read(&file) else { continue };
        let bytes = if file.ends_with(".gz") {
            let mut out = Vec::new();
            if flate2::read::GzDecoder::new(&raw[..]).read_to_end(&mut out).is_err() {
                continue;
            }
            out
        } else {
            raw
        };
        let text = String::from_utf8_lossy(&bytes);
        for (i, line) in text.split('\n').enumerate() {
            if i % 20_000 == 0 {
                check(token)?;
            }
            let Some(c) = log_line().captures(line) else { continue };
            result.lines += 1;
            let at = log_time(&c);
            if result.since.is_none_or(|s| at < s) {
                result.since = Some(at);
            }
            if c[9].parse::<u16>().unwrap_or(0) >= 400 {
                continue;
            }
            let path = safe_decode(&c[8]);
            if !wanted.contains(&path) {
                continue;
            }
            let entry = result.hits.entry(path).or_insert((0, 0));
            entry.0 += 1;
            entry.1 = entry.1.max(at);
        }
    }
    Ok(result)
}

fn hash_of(file: &str) -> Option<String> {
    if fs::metadata(file).ok()?.len() > 512 * 1024 * 1024 {
        return None;
    }
    let mut f = fs::File::open(file).ok()?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(crate::hex(&hasher.finalize()))
}

/// True when a site builds its pages from code, where links can live in a database.
fn dynamic_site(root: &WebRoot) -> bool {
    let upload = Regex::new(r"/uploads?(/|$)").unwrap();
    fs::read_dir(&root.dir)
        .map(|e| e.flatten().any(|e| e.file_name().to_string_lossy().ends_with(".php")))
        .unwrap_or(false)
        || upload.is_match(&root.dir)
}

fn release_of(sets: &[ReleaseSet], file: &str) -> Option<ReleaseRef> {
    sets.iter().find_map(|set| {
        let other = set.others.iter().find(|d| within(file, d))?;
        Some(ReleaseRef {
            site: set.site.clone(),
            current: set.current.clone(),
            previous: Some(other) == set.others.first(),
        })
    })
}

fn files_count(n: usize, what: &str) -> String {
    if n == 1 {
        format!("One file of the {what} refers to it.")
    } else {
        format!("{n} files of the {what} refer to it.")
    }
}

/// Works out, for each file, whether a website, a project or a program uses it.
pub async fn check_usage(paths: Vec<String>, token: CancellationToken) -> ApiResult<Vec<FileUse>> {
    let mut files: Vec<String> = Vec::new();
    for p in paths {
        if !files.contains(&p) {
            files.push(p);
        }
    }
    let roots = web_roots().await;
    let releases = release_sets(&roots);

    let open = {
        let (targets, t) = (files.iter().cloned().collect::<HashSet<_>>(), token.clone());
        tokio::task::spawn_blocking(move || open_files(&targets, &t))
            .await
            .map_err(|_| ApiError::server())??
    };

    let mut projects: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut project_for: HashMap<String, String> = HashMap::new();
    let mut states: HashMap<String, &'static str> = HashMap::new();
    {
        let mut cache = HashMap::new();
        for file in &files {
            // Files of a live site or an old release are judged by the site, not by a project around it.
            if root_serving(&roots, file).is_some() || release_of(&releases, file).is_some() {
                continue;
            }
            let Some(root) = project_of(file, &mut cache) else { continue };
            project_for.insert(file.clone(), root.clone());
            projects.entry(root).or_default().push(file.clone());
        }
        for (root, list) in &projects {
            check(&token)?;
            states.extend(git_states(root, list, &token).await?);
        }
    }

    // Each website folder and each project is read once, for all the names that matter in it.
    let mut scopes: Vec<(String, HashSet<String>, bool)> = Vec::new();
    let mut add_scope = |dir: &str, name: &str, site: bool| match scopes.iter_mut().find(|s| s.0 == dir) {
        Some(s) => {
            s.1.insert(name.to_string());
        }
        None => scopes.push((dir.to_string(), HashSet::from([name.to_string()]), site)),
    };
    let all_names: Vec<String> = files
        .iter()
        .map(|f| name_of(f).to_string())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    for file in &files {
        if let Some(root) = root_serving(&roots, file) {
            add_scope(&root.dir, name_of(file), true);
        }
        if let Some(project) = project_for.get(file) {
            add_scope(project, name_of(file), false);
        }
    }
    // Every live site is read too, to recognise copies of its files anywhere else.
    for root in &roots {
        for name in &all_names {
            add_scope(&root.dir, name, true);
        }
    }

    let scans: HashMap<String, ScopeScan> = {
        let token = token.clone();
        tokio::task::spawn_blocking(move || -> ApiResult<HashMap<String, ScopeScan>> {
            let mut ordered = scopes;
            ordered.sort_by_key(|s| s.0.len());
            // A folder inside another of the same kind is covered when the outer one is read.
            for i in 0..ordered.len() {
                let (dir, site) = (ordered[i].0.clone(), ordered[i].2);
                if let Some(j) = (0..ordered.len()).find(|&j| ordered[j].0 != dir && within(&dir, &ordered[j].0) && ordered[j].2 == site) {
                    let names = ordered[i].1.clone();
                    ordered[j].1.extend(names);
                }
            }
            let mut budget = READ_BUDGET;
            let mut scans: HashMap<String, ScopeScan> = HashMap::new();
            let mut done: Vec<(String, bool)> = Vec::new();
            for (dir, names, site) in &ordered {
                // A folder inside one already read shares its results.
                let parent = done.iter().find(|(d, s)| within(dir, d) && s == site).map(|(d, _)| d.clone());
                let scan = match parent {
                    Some(p) => scans[&p].clone(),
                    None => scan_scope(dir, names, &token, &mut budget, !site)?,
                };
                scans.insert(dir.clone(), scan);
                done.push((dir.clone(), *site));
            }
            Ok(scans)
        })
        .await
        .map_err(|_| ApiError::server())??
    };

    // Requests per address, from each site's access logs.
    let hits_by_site: HashMap<String, LogHits> = {
        let mut wanted: HashMap<String, HashSet<String>> = HashMap::new();
        for file in &files {
            let Some(root) = root_serving(&roots, file).filter(|r| !r.logs.is_empty()) else {
                continue;
            };
            wanted
                .entry(root.logs.join("|"))
                .or_default()
                .insert(safe_decode(&address_of(root, file).1));
        }
        let token = token.clone();
        tokio::task::spawn_blocking(move || -> ApiResult<HashMap<String, LogHits>> {
            let mut out = HashMap::new();
            for (key, paths) in wanted {
                let logs: Vec<String> = key.split('|').map(String::from).collect();
                out.insert(key, read_logs(&logs, &paths, &token)?);
            }
            Ok(out)
        })
        .await
        .map_err(|_| ApiError::server())??
    };

    // Copies of live files: same name and same content as a file a site serves.
    let copies: HashMap<String, String> = {
        let (files, roots, token) = (files.clone(), roots.clone(), token.clone());
        let named: HashMap<String, HashMap<String, Vec<String>>> = roots
            .iter()
            .filter_map(|r| scans.get(&r.dir).map(|s| (r.dir.clone(), s.named.clone())))
            .collect();
        tokio::task::spawn_blocking(move || -> ApiResult<HashMap<String, String>> {
            let mut hashes: HashMap<String, Option<String>> = HashMap::new();
            let mut hash = |f: &str| hashes.entry(f.to_string()).or_insert_with(|| hash_of(f)).clone();
            let mut copies = HashMap::new();
            'files: for file in &files {
                check(&token)?;
                if root_serving(&roots, file).is_some() {
                    continue;
                }
                let Ok(meta) = fs::metadata(file) else { continue };
                for root in &roots {
                    let twins = named.get(&root.dir).and_then(|n| n.get(name_of(file))).cloned().unwrap_or_default();
                    for twin in twins {
                        if twin == *file || fs::metadata(&twin).map(|m| m.len()).ok() != Some(meta.len()) {
                            continue;
                        }
                        let mine = hash(file);
                        if mine.is_some() && mine == hash(&twin) {
                            copies.insert(file.clone(), twin);
                            continue 'files;
                        }
                    }
                }
            }
            Ok(copies)
        })
        .await
        .map_err(|_| ApiError::server())??
    };

    Ok(files
        .iter()
        .map(|file| {
            let name = name_of(file);
            let root = root_serving(&roots, file);
            let release = release_of(&releases, file);
            let project_root = project_for.get(file).cloned();
            let git = states.get(file).copied();
            let open_by = open.get(file).cloned().unwrap_or_default();

            let mut references: Vec<Reference> = Vec::new();
            let mut complete = true;
            if let Some(scope) = root.map(|r| r.dir.clone()).or(project_root.clone())
                && let Some(scan) = scans.get(&scope)
            {
                references = scan.references.get(name).cloned().unwrap_or_default();
                complete = scan.complete;
            }

            let mut reasons: Vec<String> = Vec::new();
            let mut r#use = "unused";
            let mut label = "No use found".to_string();
            let mut site = None;
            let mut requests = None;

            if let Some(root) = root {
                let (url, path) = address_of(root, file);
                site = Some(SiteRef {
                    name: root.site.clone(),
                    url,
                });
                reasons.push(format!("{} serves it at {path}.", root.site));
                let logs = if root.logs.is_empty() {
                    None
                } else {
                    hits_by_site.get(&root.logs.join("|"))
                };
                match logs {
                    Some(logs) if logs.lines > 0 => {
                        let hit = logs.hits.get(&safe_decode(&path));
                        requests = Some(Requests {
                            count: hit.map(|h| h.0).unwrap_or(0),
                            last: hit.map(|h| h.1),
                            since: logs.since,
                        });
                        reasons.push(match hit {
                            Some(h) => format!("Requested {} times in the access log.", h.0),
                            None => "Never requested in the access log.".into(),
                        });
                    }
                    _ if !root.logs.is_empty() => reasons.push("The access log is empty, so visits cannot be counted.".into()),
                    _ => {}
                }
                if !references.is_empty() || requests.as_ref().is_some_and(|r| r.count > 0) {
                    r#use = "used";
                    label = format!("Live on {}", root.site);
                    if !references.is_empty() {
                        reasons.push(files_count(references.len(), "site"));
                    }
                } else {
                    r#use = "maybe";
                    label = "Live, not linked".into();
                    reasons
                        .push("No page, style or script of the site refers to it. Other sites or bookmarks may still link to it.".into());
                    if dynamic_site(root) {
                        reasons.push("This site builds pages with code: links stored in a database are not seen.".into());
                    }
                }
            } else if let Some(release) = &release {
                label = if release.previous { "Previous release" } else { "Old release" }.into();
                reasons.push(format!(
                    "It belongs to an old release of {}; the site serves {}.",
                    release.site, release.current
                ));
                if release.previous {
                    reasons.push("This is the release before the live one, kept for going back.".into());
                }
            } else if let Some(project) = &project_root {
                let is_generated = generated().is_match(&file[project.len()..]);
                reasons.push(match git {
                    Some("tracked") => format!("Kept in git in {project}, so deleting it here leaves it in the project's history."),
                    Some("ignored") => format!("In {project}, ignored by git: usually something built or downloaded."),
                    Some(_) => format!("In {project}, but never committed to git."),
                    None => format!("In the project {project}."),
                });
                if is_generated {
                    r#use = "maybe";
                    label = "Dependency or build file".into();
                    reasons.push(
                        "Installed or built by a tool. Reinstalling or rebuilding brings it back, but the project may need it now.".into(),
                    );
                } else if !references.is_empty() {
                    r#use = "used";
                    label = "Used in project".into();
                    reasons.push(files_count(references.len(), "project"));
                } else if git == Some("tracked") {
                    r#use = "maybe";
                    label = "In git, not linked".into();
                    reasons.push("No file of the project refers to it.".into());
                } else {
                    label = "Not linked in project".into();
                    reasons.push("No file of the project refers to it.".into());
                }
            } else {
                reasons.push("It is not inside a website folder or a project.".into());
            }

            let copy_of = copies.get(file).cloned();
            if let Some(copy) = &copy_of {
                reasons.push(format!("Same content as {copy}, which is live."));
                if r#use == "unused" && release.is_none() {
                    label = "Copy of a live file".into();
                }
            }
            if !open_by.is_empty() {
                r#use = "used";
                label = "Open now".into();
                reasons.insert(0, format!("Open right now in {}.", open_by.join(", ")));
            }
            if !complete {
                reasons.push("The folder was too large to read completely, so some links may have been missed.".into());
            }
            let reference_count = references.len();
            references.truncate(20);
            FileUse {
                path: file.clone(),
                r#use,
                label,
                reasons,
                site,
                release,
                project: project_root.map(|root| ProjectRef { root, git }),
                references,
                reference_count,
                requests,
                open_by,
                copy_of,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_names() {
        let re = Regex::new(r"(?i)\.(?:png|css)").unwrap();
        let found = names_in(r#"<img src="/img/logo.png"> <link href='a%20b.css'> x.pngx"#, &re);
        assert_eq!(found, vec![("logo.png".to_string(), 15), ("a b.css".to_string(), 38)]);
        assert_eq!(safe_decode("a%zz"), "a%zz");
        assert_eq!(safe_decode("a%20b"), "a b");
    }

    #[test]
    fn reads_log_times() {
        let line = r#"1.2.3.4 - - [10/Oct/2024:13:55:36 +0200] "GET /img/logo.png?v=2 HTTP/1.1" 200 2326"#;
        let c = log_line().captures(line).unwrap();
        assert_eq!(&c[8], "/img/logo.png");
        assert_eq!(log_time(&c), 1_728_561_336_000);
    }

    #[test]
    fn scans_a_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        fs::write(format!("{root}/package.json"), "{}").unwrap();
        fs::write(format!("{root}/index.html"), "<img src=\"logo.png\">\n<img src=\"my pic.jpg\">").unwrap();
        fs::write(format!("{root}/logo.png"), "x").unwrap();
        let names: HashSet<String> = ["logo.png".to_string(), "my pic.jpg".to_string()].into();
        let mut budget = READ_BUDGET;
        let scan = scan_scope(&root, &names, &CancellationToken::new(), &mut budget, true).unwrap();
        assert_eq!(scan.references["logo.png"][0].line, 1);
        assert_eq!(scan.references["my pic.jpg"][0].line, 2);
        assert_eq!(scan.named["logo.png"].len(), 1);
        let mut cache = HashMap::new();
        assert_eq!(project_of(&format!("{root}/logo.png"), &mut cache), Some(root));
    }
}
