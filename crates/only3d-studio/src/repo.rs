//! Generators from a GitHub link: fetch a repository at one commit, keep it under
//! `~/.only3d/generators/repos`, and find what only3d can run in it as it is (OpenSCAD files,
//! CadQuery and build123d scripts, generator manifests).
//!
//! Fetching runs nothing. A script found here is added like any other (the user approves it);
//! an OpenSCAD file needs no adding. The folder is named by the commit, so what an object was
//! made from never changes under it.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::tools::ToolError;

/// What any agent needs to know to turn a pasted link into something printable. One text, for
/// the `generators` tool (`action: "guide"`), the MCP prompt and the skill.
pub const GUIDE: &str = include_str!("repo_guide.txt");

/// A parsed GitHub link.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub owner: String,
    pub repo: String,
    /// What follows `/tree/` or `/blob/`: a branch, tag or commit, then a path. Empty for the
    /// repository's front page (its default branch).
    pub rest: Vec<String>,
}

fn bad_link(url: &str, why: &str) -> ToolError {
    ToolError::new("bad_value", format!("{url}: {why}"), "pass a GitHub link such as https://github.com/owner/repo, or one to a folder or file in it; for anything else the user downloads the file and you import it with import_file")
}

pub fn parse(url: &str) -> Result<Link, ToolError> {
    let t = url.trim();
    let t = t.split(['#', '?']).next().unwrap_or(t);
    let t = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(t);
    let t = t.strip_prefix("www.").unwrap_or(t);
    let Some(path) = t.strip_prefix("github.com/") else {
        return Err(bad_link(url, "only github.com links can be fetched"));
    };
    let seg: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let ok = |s: &str| !s.is_empty() && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if seg.len() < 2 || !ok(seg[0]) || !ok(seg[1]) {
        return Err(bad_link(url, "this isn't a link to a repository"));
    }
    let repo = seg[1].strip_suffix(".git").unwrap_or(seg[1]).to_string();
    let rest = match seg.get(2) {
        None => Vec::new(),
        Some(&"tree") | Some(&"blob") => seg[3..].iter().map(|s| s.to_string()).collect(),
        Some(other) => return Err(bad_link(url, &format!("a repository's /{other} page isn't its code; link the repository, a folder or a file"))),
    };
    if rest.iter().any(|s| s == ".." || s.contains('\\')) {
        return Err(bad_link(url, "the path can't hold '..'"));
    }
    Ok(Link { owner: seg[0].to_string(), repo, rest })
}

/// Where a fetched repository came from (kept beside its folder).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Origin {
    pub owner: String,
    pub repo: String,
    pub commit: String,
    #[serde(default)]
    pub license: String,
}

impl Origin {
    pub fn url(&self) -> String {
        format!("https://github.com/{}/{}/tree/{}", self.owner, self.repo, self.commit)
    }
}

/// A repository on disk.
#[derive(Clone, Debug)]
pub struct Fetched {
    pub dir: PathBuf,
    pub origin: Origin,
    /// The folder or file the link pointed at, inside the repository ("" = all of it).
    pub path: String,
}

/// Limits on what is downloaded and unpacked.
const MAX_ZIP: &str = "314572800";
const MAX_UNPACKED: u64 = 1 << 30;
const MAX_FILES: usize = 60_000;

fn net(m: String) -> ToolError {
    ToolError::new("network_error", m, "check the link and the internet connection; a private repository can't be fetched")
}

fn repos_dir(home: &Path) -> PathBuf {
    home.join("repos")
}

/// The licence a LICENSE file is, as far as its first lines say.
fn license_of(dir: &Path) -> String {
    let Ok(rd) = std::fs::read_dir(dir) else { return String::new() };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_ascii_uppercase();
        if !(name.starts_with("LICENSE") || name.starts_with("LICENCE") || name.starts_with("COPYING")) || !e.path().is_file() {
            continue;
        }
        let mut head = vec![0u8; 1500];
        let n = std::fs::File::open(e.path()).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
        let t = String::from_utf8_lossy(&head[..n]).to_ascii_uppercase();
        let v = if t.contains("VERSION 3") { "3.0" } else { "2.0" };
        return if t.contains("AFFERO") {
            format!("AGPL-{v}")
        } else if t.contains("LESSER GENERAL PUBLIC") {
            format!("LGPL-{v}")
        } else if t.contains("GNU GENERAL PUBLIC") {
            format!("GPL-{v}")
        } else if t.contains("MIT LICENSE") || t.contains("PERMISSION IS HEREBY GRANTED, FREE OF CHARGE") {
            "MIT".into()
        } else if t.contains("APACHE LICENSE") {
            "Apache-2.0".into()
        } else if t.contains("MOZILLA PUBLIC") {
            "MPL-2.0".into()
        } else if t.contains("CREATIVE COMMONS") || t.contains("CC0") {
            "Creative Commons (see its LICENSE)".into()
        } else if t.contains("REDISTRIBUTION AND USE IN SOURCE AND BINARY FORMS") {
            "BSD".into()
        } else {
            "see its LICENSE".into()
        };
    }
    String::new()
}

/// Unpack a GitHub zip (one top folder, which is dropped) into `dir`. Links and anything that
/// would land outside `dir` are left out.
fn unpack(zip_path: &Path, dir: &Path) -> Result<String, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("the download isn't a zip: {e}"))?;
    let commit = String::from_utf8_lossy(zip.comment()).trim().to_string();
    if zip.len() > MAX_FILES {
        return Err(format!("the repository has {} files, more than only3d fetches ({MAX_FILES})", zip.len()));
    }
    let mut total = 0u64;
    for k in 0..zip.len() {
        let mut f = zip.by_index(k).map_err(|e| e.to_string())?;
        let Some(name) = f.enclosed_name() else { continue };
        let rel: PathBuf = name.components().skip(1).collect();
        if rel.as_os_str().is_empty() || f.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            continue;
        }
        let out = dir.join(&rel);
        if f.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        total += f.size();
        if total > MAX_UNPACKED {
            return Err("the repository unpacks to more than 1 GB, more than only3d fetches".into());
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut w = std::fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        std::io::copy(&mut f, &mut w).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    Ok(commit)
}

/// Download the repository a link names and unpack it under `home/repos`, in a folder named by
/// its commit. A commit that is here already is not unpacked again.
pub fn fetch(home: &Path, link: &Link) -> Result<Fetched, ToolError> {
    let fail = |m: String| ToolError::new("generator_fetch_failed", m, "check the disk and try again");
    // ONLY3D_GITHUB_ZIP: another place that serves /owner/repo/zip/<ref> (tests use file://)
    let base = std::env::var("ONLY3D_GITHUB_ZIP").unwrap_or_else(|_| "https://codeload.github.com".into());
    let tmp = home.join("tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| fail(format!("can't create {}: {e}", tmp.display())))?;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let zip_path = tmp.join(format!("repo_{}_{n}.zip", std::process::id()));
    // A branch name may hold slashes, so /tree/a/b/c is branch a, a/b or a/b/c: the shortest
    // that exists wins.
    let splits: Vec<usize> = if link.rest.is_empty() { vec![0] } else { (1..=link.rest.len().min(4)).collect() };
    let mut got: Option<String> = None;
    let mut last = String::new();
    for k in &splits {
        let reference = if *k == 0 { "HEAD".to_string() } else { link.rest[..*k].join("/") };
        let url = format!("{}/{}/{}/zip/{}", base.trim_end_matches('/'), link.owner, link.repo, reference);
        let out = only3d_model::proc::command("curl")
            .args(["-fsSL", "--retry", "1", "-m", "600", "--max-filesize", MAX_ZIP, "-H", &format!("User-Agent: only3d/{}", crate::update::current()), "-o"])
            .arg(&zip_path)
            .arg(&url)
            .output()
            .map_err(|e| net(format!("can't run curl: {e}")))?;
        if out.status.success() {
            got = Some(link.rest[*k..].join("/"));
            break;
        }
        last = String::from_utf8_lossy(&out.stderr).trim().to_string();
    }
    let Some(path) = got else {
        let _ = std::fs::remove_file(&zip_path);
        return Err(net(format!("couldn't download github.com/{}/{}: {last}", link.owner, link.repo)));
    };
    let work = tmp.join(format!("repo_{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let unpacked = unpack(&zip_path, &work);
    let _ = std::fs::remove_file(&zip_path);
    let commit = match unpacked {
        Ok(c) if c.len() == 40 && c.chars().all(|ch| ch.is_ascii_hexdigit()) => c,
        Ok(_) => {
            let _ = std::fs::remove_dir_all(&work);
            return Err(fail("the download doesn't say which commit it is, so it can't be pinned".into()));
        }
        Err(m) => {
            let _ = std::fs::remove_dir_all(&work);
            return Err(fail(m));
        }
    };
    let key = format!("{}--{}@{}", link.owner, link.repo, &commit[..12]);
    let dir = repos_dir(home).join(&key);
    let meta = repos_dir(home).join(format!("{key}.json"));
    if dir.is_dir() && meta.is_file() {
        let _ = std::fs::remove_dir_all(&work);
    } else {
        std::fs::create_dir_all(repos_dir(home)).map_err(|e| fail(e.to_string()))?;
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::rename(&work, &dir).map_err(|e| fail(format!("can't place the repository in {}: {e}", dir.display())))?;
        let origin = Origin { owner: link.owner.clone(), repo: link.repo.clone(), commit: commit.clone(), license: license_of(&dir) };
        std::fs::write(&meta, serde_json::to_string_pretty(&origin).unwrap_or_default()).map_err(|e| fail(e.to_string()))?;
    }
    let origin: Origin = std::fs::read_to_string(&meta).ok().and_then(|t| serde_json::from_str(&t).ok()).ok_or_else(|| fail(format!("can't read {}", meta.display())))?;
    if !path.is_empty() && !dir.join(&path).exists() {
        return Err(ToolError::new("not_found", format!("{}/{} has no '{path}' at commit {}", link.owner, link.repo, &commit[..12]), "link the repository itself to see everything in it"));
    }
    Ok(Fetched { dir: dunce::canonicalize(&dir).unwrap_or(dir), origin, path })
}

/// The fetched repository a file belongs to, when it is in one.
pub fn origin_of(home: &Path, file: &Path) -> Option<Origin> {
    let repos = dunce::canonicalize(repos_dir(home)).ok()?;
    let file = dunce::canonicalize(file).ok()?;
    let key = file.strip_prefix(&repos).ok()?.components().next()?.as_os_str().to_string_lossy().to_string();
    serde_json::from_str(&std::fs::read_to_string(repos.join(format!("{key}.json"))).ok()?).ok()
}

/// Something in a repository that only3d can run as it is.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Candidate {
    /// Full path on this computer: what `generate` and `generators` take as `path`.
    pub path: PathBuf,
    /// Path inside the repository.
    pub file: String,
    /// openscad | script | manifest
    pub kind: &'static str,
    /// For a script: cadquery or build123d.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub library: &'static str,
    /// Top-level values that look like parameters (a guess from the text; the real list comes
    /// with `generators {path}`).
    pub params: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// What a repository holds, for whoever decides what to do with it.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Found {
    pub candidates: Vec<Candidate>,
    /// How many candidates there were before the list was cut.
    pub total: usize,
    /// What else the repository looks like, e.g. "a Python package (pyproject.toml)".
    pub looks_like: Vec<String>,
}

const SKIP_DIRS: &[&str] = &["node_modules", "__pycache__", "site-packages", "venv", "dist", "build", "target", "vendor", "third_party"];
const SHOWN: usize = 30;

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 || out.len() > MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() || name.starts_with('.') {
            continue;
        }
        if ft.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                walk(&e.path(), depth + 1, out);
            }
        } else {
            out.push(e.path());
        }
    }
}

fn read_text(p: &Path) -> Option<String> {
    let meta = std::fs::metadata(p).ok()?;
    if meta.len() > 2_000_000 {
        return None;
    }
    Some(String::from_utf8_lossy(&std::fs::read(p).ok()?).to_string())
}

/// A name at the start of the line, `=`, and a number, true/false or quoted text.
fn assigned_literal(line: &str, python: bool) -> bool {
    let Some((name, value)) = line.split_once('=') else { return false };
    let name = name.trim_end();
    if name.is_empty() || line.starts_with([' ', '\t']) || name.starts_with('_') || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    let value = value.split(if python { "#" } else { "//" }).next().unwrap_or("").trim().trim_end_matches(';').trim();
    if value.is_empty() || value.starts_with('=') {
        return false;
    }
    value.parse::<f64>().is_ok() || matches!(value, "true" | "false" | "True" | "False") || (value.len() >= 2 && value.starts_with(['"', '\'']) && value.ends_with(['"', '\''])) || (!python && value.starts_with('[') && value.ends_with(']'))
}

/// An OpenSCAD file that draws something itself (a library only defines modules and functions).
fn scad_candidate(text: &str) -> Option<usize> {
    let mut params = 0;
    let mut draws = false;
    let mut depth = 0i32;
    let mut defining = false;
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or("");
        let t = line.trim();
        if depth == 0 && !t.is_empty() {
            if t.starts_with("module ") || t.starts_with("function ") {
                defining = true;
            } else if t.starts_with("include") || t.starts_with("use") || t.starts_with("/*") || t.starts_with('*') || t.starts_with("assert") || t.starts_with("echo") {
            } else if assigned_literal(line, false) {
                params += 1;
            } else if !defining && t.contains('(') && !t.contains('=') {
                draws = true;
            }
        }
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        if depth <= 0 {
            depth = 0;
            if defining && (t.ends_with('}') || t.ends_with(';')) {
                defining = false;
            }
        }
    }
    draws.then_some(params)
}

/// A path without `.` and `..` parts, for comparing.
fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// The files a .scad file pulls in with `include <...>` or `use <...>`.
fn scad_includes(text: &str, file: &Path, repo: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let t = raw.split("//").next().unwrap_or("").trim_start();
        if !(t.starts_with("include") || t.starts_with("use")) {
            continue;
        }
        let Some(name) = t.split_once('<').and_then(|(_, r)| r.split_once('>')).map(|(n, _)| n.trim()) else { continue };
        let beside = tidy(&file.parent().unwrap_or(repo).join(name));
        out.push(if beside.is_file() { beside } else { tidy(&repo.join(name)) });
    }
    out
}

fn imports(text: &str, module: &str) -> bool {
    text.lines().map(str::trim_start).any(|l| [format!("import {module}"), format!("from {module}")].iter().any(|p| l.strip_prefix(p.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '.', ',']))))
}

/// Look through a fetched repository (or the folder or file of it the link named).
pub fn inspect(repo: &Path, path: &str) -> Found {
    let start = repo.join(path);
    let mut files = Vec::new();
    if start.is_file() {
        files.push(start.clone());
    } else {
        walk(&start, 0, &mut files);
    }
    let rel = |p: &Path| p.strip_prefix(repo).unwrap_or(p).to_string_lossy().replace('\\', "/");
    let mut found = Found::default();
    // a .scad file that another one includes is a library part, whatever it draws; the whole
    // repository counts, also when the link named one folder of it
    let mut all = Vec::new();
    walk(repo, 0, &mut all);
    let mut included: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    for f in all.iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("scad"))) {
        if let Some(t) = read_text(f) {
            included.extend(scad_includes(&t, f, repo).into_iter().filter(|i| i != &tidy(f)));
        }
    }
    let one_file = start.is_file();
    let mut manifest_scripts: Vec<PathBuf> = Vec::new();
    for f in &files {
        if f.file_name().is_some_and(|n| n == only3d_model::generator::MANIFEST_FILE) {
            if let Some(m) = read_text(f).and_then(|t| only3d_model::generator::Manifest::parse(&t).ok()) {
                let script = f.with_file_name(m.script());
                if script.is_file() {
                    found.candidates.push(Candidate { path: script.clone(), file: rel(&script), kind: "manifest", library: "", params: m.params.len(), name: m.name.clone() });
                    manifest_scripts.push(script);
                }
            }
        }
    }
    for f in &files {
        let ext = f.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if ext == "scad" {
            if !one_file && included.contains(&tidy(f)) {
                continue;
            }
            if let Some(params) = read_text(f).and_then(|t| scad_candidate(&t)) {
                found.candidates.push(Candidate { path: f.clone(), file: rel(f), kind: "openscad", library: "", params, name: String::new() });
            }
        } else if ext == "py" && !manifest_scripts.contains(f) {
            let Some(text) = read_text(f) else { continue };
            let library = if imports(&text, "build123d") {
                "build123d"
            } else if imports(&text, "cadquery") {
                "cadquery"
            } else {
                continue;
            };
            // a script, not a module of a package or a test: it shows something, or names a result
            let shows = text.contains("show_object(") || text.contains("show(") || text.lines().any(|l| l.starts_with("result ") || l.starts_with("result="));
            let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if !shows || name.starts_with("test_") || name == "setup.py" || name == "conftest.py" {
                continue;
            }
            let params = only3d_model::generator::params_from_text(&text).len();
            found.candidates.push(Candidate { path: f.clone(), file: rel(f), kind: "script", library, params, name: String::new() });
        }
    }
    // manifests first, then shallow before deep (what a repository means you to open sits at
    // its top), then what has the most to set
    found.candidates.sort_by(|a, b| (b.kind == "manifest").cmp(&(a.kind == "manifest")).then(a.file.matches('/').count().cmp(&b.file.matches('/').count())).then(b.params.cmp(&a.params)).then(a.file.cmp(&b.file)));
    found.total = found.candidates.len();
    found.candidates.truncate(SHOWN);

    let has = |name: &str| repo.join(name).is_file();
    let count = |ext: &str| files.iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))).count();
    let mut looks = Vec::new();
    // a pyproject alone can be there for the tests or the docs
    let package = all.iter().any(|f| f.file_name().is_some_and(|n| n == "__init__.py") && !rel(f).split('/').any(|d| matches!(d, "tests" | "test" | "docs" | "examples")));
    if (has("pyproject.toml") || has("setup.py") || has("setup.cfg")) && package {
        looks.push("a Python package (it can be imported by a wrapper script)".to_string());
    } else if count("py") > 0 {
        looks.push(format!("{} Python file{}", count("py"), if count("py") == 1 { "" } else { "s" }));
    }
    if has("package.json") || has("index.html") {
        looks.push("a web app or JavaScript project (only3d can't run it)".to_string());
    }
    if has("Cargo.toml") || has("CMakeLists.txt") || has("go.mod") {
        looks.push("a program that needs building (only3d can't run it)".to_string());
    }
    if has("Dockerfile") || has("docker-compose.yml") {
        looks.push("it ships a Docker setup, so it likely runs as a server".to_string());
    }
    if files.iter().any(|f| f.file_name().is_some_and(|n| n == "requirements.txt")) && read_text(&repo.join("requirements.txt")).is_some_and(|t| t.contains("torch")) {
        looks.push("it needs PyTorch, so likely a GPU model (only3d can't run it)".to_string());
    }
    let models = count("stl") + count("3mf") + count("step") + count("stp");
    if models > 0 {
        looks.push(format!("{models} ready-made model file{} (STL, 3MF or STEP), which import_file takes by path", if models == 1 { "" } else { "s" }));
    }
    if count("scad") > found.candidates.iter().filter(|c| c.kind == "openscad").count() && count("scad") > 0 && found.total < SHOWN {
        looks.push("OpenSCAD library files (modules to call from a .scad file of your own)".to_string());
    }
    found.looks_like = looks;
    found
}

/// Save a wrapper script an agent wrote at the repository's root, as `only3d_<name>.py`.
pub fn save_wrapper(repo: &Path, name: &str, source: &str) -> Result<PathBuf, ToolError> {
    let clean: String = name.trim().to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let clean = clean.trim_matches('_');
    if clean.is_empty() || clean.len() > 40 {
        return Err(ToolError::new("bad_value", "`name` for the wrapper: a few letters or digits, e.g. \"gear\"", "it becomes only3d_<name>.py in the fetched repository"));
    }
    if source.trim().is_empty() || source.len() > 200_000 {
        return Err(ToolError::new("bad_value", "`script` is empty or far too long for a wrapper", "send the Python source of a short wrapper; `generators` with action guide says what it holds"));
    }
    let p = repo.join(format!("only3d_{clean}.py"));
    std::fs::write(&p, source).map_err(|e| ToolError::new("generator_failed", format!("can't write {}: {e}", p.display()), "check the disk"))?;
    Ok(p)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn links_are_read_and_others_refused() {
        let l = parse("https://github.com/kennetek/gridfinity-rebuilt-openscad").unwrap();
        assert_eq!((l.owner.as_str(), l.repo.as_str(), l.rest.len()), ("kennetek", "gridfinity-rebuilt-openscad", 0));
        assert_eq!(parse("github.com/a/b.git/").unwrap().repo, "b");
        assert_eq!(parse("https://www.github.com/a/b/tree/main/src/x?tab=readme#top").unwrap().rest, ["main", "src", "x"]);
        assert_eq!(parse("https://github.com/a/b/blob/v1.2/gear.scad").unwrap().rest, ["v1.2", "gear.scad"]);
        for bad in ["https://gitlab.com/a/b", "https://github.com/a", "https://github.com/a/b/issues/3", "https://github.com/a/b/tree/main/../../x", "https://github.com/a b/c", "/etc/passwd"] {
            assert_eq!(parse(bad).unwrap_err().code, "bad_value", "{bad}");
        }
    }

    /// A GitHub-style zip: one top folder, the commit as the archive comment.
    pub(crate) fn make_zip(path: &Path, commit: &str, files: &[(&str, &str)]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        z.set_comment(commit);
        let opt = zip::write::SimpleFileOptions::default();
        for (name, text) in files {
            z.start_file(format!("repo-main/{name}"), opt).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    pub(crate) const SCAD: &str = "// Width\nwidth = 40; // [10:100]\nlabel = \"hi\";\nmodule plate(w) { cube([w, 20, 3]); }\nplate(width);\n";
    pub(crate) const SCRIPT: &str = "import cadquery as cq\nlength = 80.0  # [10:200]\nresult = cq.Workplane('XY').box(length, 40, 10)\nshow_object(result)\n";

    #[test]
    fn a_repository_is_sorted_into_what_runs_and_what_it_looks_like() {
        let d = std::env::temp_dir().join(format!("o3d_repo_inspect_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (name, text) in [
            ("tag.scad", SCAD),
            ("lib/utils.scad", "module helper(x) {\n  cube(x);\n}\nfunction twice(x) = x * 2;\n"),
            ("examples/plate.py", SCRIPT),
            ("pkg/__init__.py", ""),
            ("lib/draws.scad", "width = 3;\ncube(width);\n"),
            ("deep/tag2.scad", "include <../lib/draws.scad>\na = 1;\nb = 2;\nc = 3;\ncube(a);\n"),
            ("pkg/core.py", "import cadquery as cq\ndef make(x):\n    return cq.Workplane().box(x, x, x)\n"),
            ("tests/test_plate.py", "import cadquery as cq\nshow_object(1)\n"),
            ("node_modules/x/y.scad", SCAD),
            ("pyproject.toml", "[project]\nname='pkg'\n"),
            ("LICENSE", "MIT License\n\nCopyright (c) someone\n"),
            ("models/a.stl", "solid\n"),
        ] {
            let p = d.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let f = inspect(&d, "");
        let got: Vec<(&str, &str, usize)> = f.candidates.iter().map(|c| (c.file.as_str(), c.kind, c.params)).collect();
        assert_eq!(got, [("tag.scad", "openscad", 2), ("deep/tag2.scad", "openscad", 3), ("examples/plate.py", "script", 1)]);
        assert_eq!(f.candidates[2].library, "cadquery");
        // a link to the included file itself still offers it
        assert_eq!(inspect(&d, "lib/draws.scad").candidates.len(), 1);
        assert!(f.looks_like.iter().any(|l| l.contains("Python package")) && f.looks_like.iter().any(|l| l.contains("1 ready-made model file (STL")) && f.looks_like.iter().any(|l| l.contains("OpenSCAD library")), "{:?}", f.looks_like);
        assert_eq!(license_of(&d), "MIT");
        // a link to one file looks at that file only
        assert_eq!(inspect(&d, "examples/plate.py").candidates.len(), 1);
        assert!(inspect(&d, "pkg").candidates.is_empty());
        let w = save_wrapper(&d, "My Gear!", "x = 1\n").unwrap();
        assert!(w.ends_with("only3d_my_gear.py"));
        assert_eq!(save_wrapper(&d, "../..", "x = 1").unwrap_err().code, "bad_value");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_zip_unpacks_inside_its_folder_and_names_its_commit() {
        let d = std::env::temp_dir().join(format!("o3d_repo_unpack_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let commit = "0123456789abcdef0123456789abcdef01234567";
        make_zip(&d.join("r.zip"), commit, &[("a/tag.scad", SCAD), ("../../escape.txt", "x"), ("LICENSE", "Apache License\nVersion 2.0")]);
        assert_eq!(unpack(&d.join("r.zip"), &d.join("out")).unwrap(), commit);
        assert!(d.join("out/a/tag.scad").is_file() && d.join("out/LICENSE").is_file());
        assert!(!d.join("escape.txt").exists() && !d.parent().unwrap().join("escape.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
