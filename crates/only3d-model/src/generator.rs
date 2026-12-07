//! Generators: programs that make models from parameters, run outside only3d and brought in
//! through `import`.
//!
//! A generator is a script plus, optionally, a manifest (`only3d-generator.json` beside it) that
//! names its parameters, how to run it and what it gives back. The first run kind is `python`:
//! CadQuery and build123d scripts, which also work with no manifest at all (their top-level
//! assignments are the parameters, and what they show is the result).
//!
//! Nothing a generator needs ships with only3d. The Python and the packages are fetched the
//! first time, into `~/.only3d/generators`, by a pinned `uv`, and each generator pins its package
//! versions. A script is third-party code, so nothing runs until the user has added it
//! ([`Host::approve`]): the approval names the script's contents and its packages, and a changed
//! script needs a new one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use only3d_geom::io::ImportedObject;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::scad::ScadVar;
use crate::ModelError;

/// The manifest format this only3d reads (`only3d_generator` in the file).
pub const FORMAT: u32 = 1;
/// The manifest's file name, in the script's folder.
pub const MANIFEST_FILE: &str = "only3d-generator.json";
/// The Python a script runs on when nothing says otherwise.
pub const PYTHON: &str = "3.12";
/// Packages for scripts that name none: the version each import gets.
pub const CADQUERY: &str = "cadquery==2.8.0";
pub const BUILD123D: &str = "build123d==0.14.0";
/// Packages published after this are ignored when resolving the two above, so their own
/// dependencies stay the ones they were tested with.
pub const EXCLUDE_NEWER: &str = "2026-12-05T00:00:00Z";

/// The `uv` that fetches Python and packages, with the SHA-256 of each platform's download.
pub const UV_VERSION: &str = "0.13.13";
const UV_ASSETS: &[(&str, &str, &str, &str)] = &[
    ("macos", "aarch64", "uv-aarch64-apple-darwin.tar.gz", "9e859ab62a9ad9a37ad8f33bb6982fd1529f1d6cd166355b77eb30fec703a5e5"),
    ("macos", "x86_64", "uv-x86_64-apple-darwin.tar.gz", "3d03adbdd9f943190a6cc21042396d084f5389a2f2fdeea947616ed8f39d90f5"),
    ("linux", "x86_64", "uv-x86_64-unknown-linux-gnu.tar.gz", "f5721ccf97321af0b405ca7d615a830a332848e3dfb293bcd93e95c829ab37a9"),
    ("linux", "aarch64", "uv-aarch64-unknown-linux-gnu.tar.gz", "0fde2c32458c8679c6abfd391a99a3c313527d777859ac2331aa9882bff0aa9e"),
    ("windows", "x86_64", "uv-x86_64-pc-windows-msvc.zip", "b656d0fee47bfac6d2656743c74131b248aaadcfa7359fa0b0c05b07d8ed576a"),
    ("windows", "aarch64", "uv-aarch64-pc-windows-msvc.zip", "c01879cbb34ff21add63abe9a3ff44ce164eebf630b559b9a0fc3776604a86b9"),
];

const RUNNER: &str = include_str!("generator_runner.py");

/// How long one run may take, and how long fetching Python and the packages may.
const RUN_LIMIT: Duration = Duration::from_secs(10 * 60);
const FETCH_LIMIT: Duration = Duration::from_secs(45 * 60);
/// Results kept on disk, so reopening a project doesn't run every generator again.
const KEPT_RUNS: usize = 48;

/// A generator that ships with only3d: its manifest and script are in the binary (a few kB);
/// what it runs on is still fetched on first use.
pub struct Builtin {
    pub manifest: &'static str,
    pub script: &'static str,
}

pub const BUILTINS: &[Builtin] = &[
    Builtin { manifest: include_str!("../../../generators/vase/only3d-generator.json"), script: include_str!("../../../generators/vase/vase.py") },
    Builtin { manifest: include_str!("../../../generators/lamp/only3d-generator.json"), script: include_str!("../../../generators/lamp/lamp.py") },
];

fn err(code: &'static str, message: impl Into<String>) -> ModelError {
    ModelError::Generator { code, message: message.into() }
}

/// A generator's manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// The format version ([`FORMAT`]).
    pub only3d_generator: u32,
    /// Short name agents call it by: lower-case letters, digits, `-` and `_`.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub homepage: String,
    pub run: Run,
    #[serde(default)]
    pub params: Vec<Param>,
    /// What a run gives back, for whoever reads the list (the script decides the real names).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<OutputDecl>,
}

/// How a generator runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Run {
    /// A CadQuery or build123d script (or any Python that shows a mesh).
    Python {
        /// The script's file name, in the manifest's folder.
        script: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        python: Option<String>,
        /// Packages, each pinned: `build123d==0.14.0`.
        #[serde(default)]
        requires: Vec<String>,
        /// Ignore packages published after this (RFC 3339), which pins what `requires` pull in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exclude_newer: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    Number,
    Integer,
    Boolean,
    String,
    /// One of `options`.
    Choice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Param {
    /// The script's top-level variable.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(rename = "type")]
    pub kind: ParamKind,
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputDecl {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl Param {
    /// As the variable the Parameters panel and `set_params` work with.
    fn var(&self) -> ScadVar {
        let kind = match self.kind {
            ParamKind::Number | ParamKind::Integer => "number",
            ParamKind::Boolean => "boolean",
            ParamKind::String => "string",
            ParamKind::Choice if self.default.is_number() => "number",
            ParamKind::Choice => "string",
        };
        let label = |v: &Value| v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
        ScadVar {
            name: self.name.clone(),
            caption: self.caption.clone(),
            group: if self.group.is_empty() { "Parameters".into() } else { self.group.clone() },
            initial: self.default.clone(),
            kind: kind.into(),
            min: self.min,
            max: self.max,
            step: self.step.or((self.kind == ParamKind::Integer).then_some(1.0)),
            options: self.options.iter().map(|o| (label(o), o.clone())).collect(),
        }
    }
}

impl Manifest {
    /// Read and check a manifest.
    pub fn parse(text: &str) -> Result<Manifest, ModelError> {
        let bad = |m: String| err("generator_bad_manifest", m);
        let v: Value = serde_json::from_str(text).map_err(|e| bad(format!("the manifest isn't JSON: {e}")))?;
        match v.get("only3d_generator").and_then(Value::as_u64) {
            Some(n) if n == FORMAT as u64 => {}
            Some(n) => return Err(bad(format!("the manifest is format {n}; this only3d reads format {FORMAT} (update only3d)"))),
            None => return Err(bad(format!("the manifest has no \"only3d_generator\": {FORMAT}"))),
        }
        match v.get("run").and_then(|r| r.get("kind")).and_then(Value::as_str) {
            Some("python") => {}
            Some(k) => return Err(bad(format!("run kind '{k}' isn't one this only3d can run (it runs: python)"))),
            None => return Err(bad("the manifest has no run.kind".into())),
        }
        let m: Manifest = serde_json::from_value(v).map_err(|e| bad(format!("the manifest: {e}")))?;
        if m.id.is_empty() || !m.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') {
            return Err(bad(format!("id '{}' must be lower-case letters, digits, - or _", m.id)));
        }
        let Run::Python { script, requires, .. } = &m.run;
        if script.is_empty() || script.contains(['/', '\\']) || !is_script(Path::new(script)) {
            return Err(bad(format!("run.script '{script}' must be a .py file in the manifest's folder")));
        }
        if let Some(r) = requires.iter().find(|r| !r.contains("==")) {
            return Err(bad(format!("requires '{r}' must be pinned to a version, e.g. {BUILD123D}")));
        }
        for p in &m.params {
            let ok = match p.kind {
                ParamKind::Number | ParamKind::Integer => p.default.is_number(),
                ParamKind::Boolean => p.default.is_boolean(),
                ParamKind::String => p.default.is_string(),
                ParamKind::Choice => !p.options.is_empty() && p.options.contains(&p.default),
            };
            if !ok {
                return Err(bad(format!("parameter '{}': its default doesn't fit its type{}", p.name, if p.kind == ParamKind::Choice { " (a choice's default is one of its options)" } else { "" })));
            }
        }
        Ok(m)
    }

    pub fn script(&self) -> &str {
        let Run::Python { script, .. } = &self.run;
        script
    }
}

pub fn is_script(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("py"))
}

/// The built-in generator with this id.
pub fn builtin(id: &str) -> Option<(Manifest, &'static Builtin)> {
    builtins().into_iter().find(|(m, _)| m.id == id)
}

pub fn builtins() -> Vec<(Manifest, &'static Builtin)> {
    BUILTINS.iter().filter_map(|b| Manifest::parse(b.manifest).ok().map(|m| (m, b))).collect()
}

/// A script ready to run: what it is and what it runs on.
#[derive(Clone, Debug)]
pub struct Generator {
    pub script: PathBuf,
    pub manifest: Option<Manifest>,
    /// SHA-256 of the script, which an approval names.
    pub sha256: String,
    pub python: String,
    pub requires: Vec<String>,
    pub exclude_newer: Option<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The `dependencies` of a script's inline metadata (PEP 723: a `# /// script` comment block),
/// or `None` when it has no such block.
fn inline_requires(source: &str) -> Option<Vec<String>> {
    let mut block: Option<String> = None;
    for line in source.lines() {
        let t = line.trim_end();
        match &mut block {
            None if t == "# /// script" => block = Some(String::new()),
            None => {}
            Some(_) if t == "# ///" => break,
            Some(b) => match t.strip_prefix('#') {
                Some(rest) => {
                    b.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                    b.push('\n');
                }
                None => return None,
            },
        }
    }
    let block = block?;
    // `dependencies = [ "a", "b" ]`, on one line or several
    let Some(at) = block.find("dependencies") else { return Some(Vec::new()) };
    let rest = &block[at..];
    let (open, close) = (rest.find('[')?, rest.find(']')?);
    let mut out = Vec::new();
    // comments go first, line by line (no package name holds " #")
    let list: String = rest.get(open + 1..close)?.lines().map(|l| l.split(" #").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    for item in list.split(',') {
        let item = item.trim().trim_matches(['"', '\'']).trim();
        if !item.is_empty() {
            out.push(item.to_string());
        }
    }
    Some(out)
}

/// Does the script import this top-level module?
fn imports(source: &str, module: &str) -> bool {
    source.lines().map(str::trim_start).any(|l| {
        [format!("import {module}"), format!("from {module}")].iter().any(|p| l.strip_prefix(p.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '.', ','])))
    })
}

impl Generator {
    /// Read a script and the manifest beside it, when that names it.
    pub fn resolve(script: &Path) -> Result<Generator, ModelError> {
        let io = |e: std::io::Error| ModelError::Import { path: script.display().to_string(), message: e.to_string() };
        let bytes = std::fs::read(script).map_err(io)?;
        let source = String::from_utf8_lossy(&bytes);
        let file_name = script.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let manifest = match script.parent().map(|d| d.join(MANIFEST_FILE)).filter(|m| m.is_file()) {
            Some(m) => {
                let text = std::fs::read_to_string(&m).map_err(io)?;
                // a manifest for another script in the folder says nothing about this one
                match Manifest::parse(&text) {
                    Ok(man) if man.script() == file_name => Some(man),
                    Ok(_) => None,
                    Err(e) => {
                        let names_this = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.pointer("/run/script").and_then(Value::as_str).map(|s| s == file_name)).unwrap_or(true);
                        if names_this {
                            return Err(e);
                        }
                        None
                    }
                }
            }
            None => None,
        };
        let (python, requires, exclude_newer) = match &manifest {
            Some(Manifest { run: Run::Python { python, requires, exclude_newer, .. }, .. }) => (python.clone().unwrap_or_else(|| PYTHON.into()), requires.clone(), exclude_newer.clone()),
            None => match inline_requires(&source) {
                Some(deps) => (PYTHON.to_string(), deps, None),
                None => {
                    let mut deps = Vec::new();
                    if imports(&source, "build123d") {
                        deps.push(BUILD123D.to_string());
                    }
                    if imports(&source, "cadquery") {
                        deps.push(CADQUERY.to_string());
                    }
                    (PYTHON.to_string(), deps, Some(EXCLUDE_NEWER.to_string()))
                }
            },
        };
        Ok(Generator { script: script.to_path_buf(), manifest, sha256: sha256(&bytes), python, requires, exclude_newer })
    }

    /// What it is called: the manifest's name, else the file's.
    pub fn title(&self) -> String {
        match &self.manifest {
            Some(m) => m.name.clone(),
            None => self.script.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
        }
    }

    /// "Python 3.12 with build123d==0.14.0".
    pub fn runs_on(&self) -> String {
        if self.requires.is_empty() {
            format!("Python {}", self.python)
        } else {
            format!("Python {} with {}", self.python, self.requires.join(", "))
        }
    }

    /// Names the Python and packages, so generators that share them share one download.
    fn env_key(&self) -> String {
        let mut reqs = self.requires.clone();
        reqs.sort();
        sha256(format!("{}\n{}\n{}", self.python, reqs.join("\n"), self.exclude_newer.as_deref().unwrap_or("")).as_bytes())[..16].to_string()
    }
}

/// One approval: this script, with these packages, may run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Approval {
    /// Where the script was when it was added (for the list; the hash is what counts).
    pub script: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub sha256: String,
    pub python: String,
    pub requires: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_newer: Option<String>,
    #[serde(default)]
    pub at_ms: u64,
}

impl Approval {
    fn covers(&self, g: &Generator) -> bool {
        self.sha256 == g.sha256 && self.python == g.python && self.requires == g.requires && self.exclude_newer == g.exclude_newer
    }
}

/// Where generators live on this machine and what runs them.
#[derive(Clone, Debug)]
pub struct Host {
    /// `~/.only3d/generators`: approvals, the fetched `uv`, Python and packages, and kept runs.
    pub home: PathBuf,
    /// Run scripts with this Python as it is (it must have their packages) and fetch nothing.
    /// From `ONLY3D_GENERATOR_PYTHON`; tests use it. Scripts still need adding.
    pub python: Option<PathBuf>,
}

impl Default for Host {
    fn default() -> Self {
        Host::from_env()
    }
}

/// The output of a helper program that had to finish in time.
struct Finished {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Host {
    pub fn from_env() -> Host {
        let base = std::env::var_os("ONLY3D_HOME").map(PathBuf::from).unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".only3d"));
        Host { home: base.join("generators"), python: std::env::var_os("ONLY3D_GENERATOR_PYTHON").filter(|p| !p.is_empty()).map(PathBuf::from) }
    }

    fn approvals_file(&self) -> PathBuf {
        self.home.join("approved.json")
    }

    /// Every approval given on this machine.
    pub fn approvals(&self) -> Vec<Approval> {
        std::fs::read_to_string(self.approvals_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn store_approvals(&self, list: &[Approval]) -> Result<(), ModelError> {
        let io = |e: std::io::Error| err("generator_failed", format!("can't write {}: {e}", self.approvals_file().display()));
        std::fs::create_dir_all(&self.home).map_err(io)?;
        std::fs::write(self.approvals_file(), serde_json::to_string_pretty(list).unwrap_or_default()).map_err(io)
    }

    /// Has the user added this script, as it is now, with these packages?
    pub fn approved(&self, g: &Generator) -> bool {
        self.approvals().iter().any(|a| a.covers(g))
    }

    /// Record the user's approval. Only call this for the user.
    pub fn approve(&self, g: &Generator) -> Result<(), ModelError> {
        let mut list = self.approvals();
        let script = g.script.display().to_string();
        // an older version of the same file is replaced
        list.retain(|a| !a.covers(g) && a.script != script);
        let at_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        list.push(Approval { script, name: g.title(), sha256: g.sha256.clone(), python: g.python.clone(), requires: g.requires.clone(), exclude_newer: g.exclude_newer.clone(), at_ms });
        self.store_approvals(&list)
    }

    /// Take the approval back. Returns whether there was one.
    pub fn revoke(&self, g: &Generator) -> Result<bool, ModelError> {
        let mut list = self.approvals();
        let before = list.len();
        let script = g.script.display().to_string();
        list.retain(|a| !a.covers(g) && a.script != script);
        if list.len() == before {
            return Ok(false);
        }
        self.store_approvals(&list)?;
        Ok(true)
    }

    /// Delete everything fetched (uv, Python, packages) and the kept runs. Approvals stay.
    pub fn purge(&self) -> Result<(), ModelError> {
        for d in ["cache", "python", "envs", "runs", "tmp"] {
            let p = self.home.join(d);
            if p.exists() {
                std::fs::remove_dir_all(&p).map_err(|e| err("generator_failed", format!("can't delete {}: {e}", p.display())))?;
            }
        }
        if let Ok(rd) = std::fs::read_dir(&self.home) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("uv-") {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        Ok(())
    }

    fn uv_path(&self) -> PathBuf {
        if let Some(p) = std::env::var_os("ONLY3D_UV").filter(|p| !p.is_empty()) {
            return PathBuf::from(p);
        }
        self.home.join(format!("uv-{UV_VERSION}")).join(if cfg!(windows) { "uv.exe" } else { "uv" })
    }

    fn env_marker(&self, g: &Generator) -> PathBuf {
        self.home.join("envs").join(format!("{}.ok", g.env_key()))
    }

    /// Are the Python and packages this generator runs on here already?
    pub fn installed(&self, g: &Generator) -> bool {
        self.python.is_some() || (self.uv_path().is_file() && self.env_marker(g).is_file())
    }

    /// Run a helper to its end, or stop it after `limit`. Output goes through files, so a
    /// program that prints a lot can't block on a full pipe.
    fn finish(&self, mut cmd: std::process::Command, limit: Duration, what: &str) -> Result<Finished, ModelError> {
        let fail = |m: String| err("generator_failed", m);
        let tmp = self.home.join("tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| fail(format!("can't create {}: {e}", tmp.display())))?;
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (out_p, err_p) = (tmp.join(format!("{}_{n}.out", std::process::id())), tmp.join(format!("{}_{n}.err", std::process::id())));
        let file = |p: &Path| std::fs::File::create(p).map_err(|e| fail(format!("can't write {}: {e}", p.display())));
        cmd.stdin(std::process::Stdio::null()).stdout(file(&out_p)?).stderr(file(&err_p)?);
        let mut child = cmd.spawn().map_err(|e| fail(format!("could not start {what}: {e}")))?;
        let started = std::time::Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if started.elapsed() > limit => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(e) => return Err(fail(format!("{what}: {e}"))),
            }
        };
        let read = |p: &Path| {
            let t = std::fs::read(p).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
            let _ = std::fs::remove_file(p);
            t
        };
        let (stdout, stderr) = (read(&out_p), read(&err_p));
        match status {
            Some(s) => Ok(Finished { ok: s.success(), stdout, stderr }),
            None => Err(fail(format!("{what} was stopped after {} minutes", limit.as_secs() / 60))),
        }
    }

    /// Fetch the pinned `uv` (checked against its SHA-256) unless it is here.
    fn ensure_uv(&self) -> Result<PathBuf, ModelError> {
        let uv = self.uv_path();
        if uv.is_file() {
            return Ok(uv);
        }
        let fail = |m: String| err("generator_fetch_failed", m);
        let Some((_, _, asset, want)) = UV_ASSETS.iter().find(|(os, arch, ..)| *os == std::env::consts::OS && *arch == std::env::consts::ARCH) else {
            return Err(fail(format!("there is no uv download for {} {}: install uv yourself and set ONLY3D_UV to its path", std::env::consts::OS, std::env::consts::ARCH)));
        };
        let dir = uv.parent().expect("uv has a folder").to_path_buf();
        let work = self.home.join("tmp").join(format!("uv_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| fail(format!("can't create {}: {e}", work.display())))?;
        let archive = work.join(asset);
        let url = format!("https://github.com/astral-sh/uv/releases/download/{UV_VERSION}/{asset}");
        let mut curl = crate::proc::command("curl");
        curl.args(["-fsSL", "--retry", "2", "-m", "600", "-o"]).arg(&archive).arg(&url);
        let got = self.finish(curl, FETCH_LIMIT, "curl")?;
        if !got.ok {
            return Err(fail(format!("couldn't download uv {UV_VERSION} ({url}): {}", got.stderr.trim())));
        }
        let have = sha256(&std::fs::read(&archive).map_err(|e| fail(e.to_string()))?);
        if have != *want {
            let _ = std::fs::remove_dir_all(&work);
            return Err(fail(format!("the uv download doesn't match its checksum (got {have}, expected {want}); nothing was installed")));
        }
        // bsdtar (macOS, Windows 10 and later) reads .zip as well as .tar.gz
        let mut tar = crate::proc::command("tar");
        tar.arg("-xf").arg(&archive).arg("-C").arg(&work);
        let x = self.finish(tar, FETCH_LIMIT, "tar")?;
        let name = uv.file_name().expect("uv has a name");
        let found = [work.join(name), work.join(asset.trim_end_matches(".tar.gz").trim_end_matches(".zip")).join(name)].into_iter().find(|p| p.is_file());
        let Some(found) = found.filter(|_| x.ok) else {
            return Err(fail(format!("couldn't unpack {asset}: {}", x.stderr.trim())));
        };
        std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
        std::fs::rename(&found, &uv).or_else(|_| std::fs::copy(&found, &uv).map(|_| ())).map_err(|e| fail(format!("can't place uv in {}: {e}", dir.display())))?;
        let _ = std::fs::remove_dir_all(&work);
        Ok(uv)
    }

    /// `uv run … python`, set to keep everything under [`Host::home`]. The caller adds the
    /// Python arguments.
    fn uv_python(&self, uv: &Path, g: &Generator, packages: bool, offline: bool) -> std::process::Command {
        let mut c = crate::proc::command(uv);
        c.env("UV_CACHE_DIR", self.home.join("cache")).env("UV_PYTHON_INSTALL_DIR", self.home.join("python")).env_remove("VIRTUAL_ENV").env_remove("PYTHONPATH").env_remove("PYTHONHOME");
        c.args(["run", "--quiet", "--no-project", "--no-config", "--python-preference", "only-managed", "--python", &g.python]);
        if offline {
            c.arg("--offline");
        }
        if packages {
            for r in &g.requires {
                c.args(["--with", r]);
            }
            if let Some(d) = &g.exclude_newer {
                c.args(["--exclude-newer", d]);
            }
        }
        c.arg("python");
        c
    }

    /// Fetch what this generator runs on: uv, then its Python and packages. Safe to repeat.
    pub fn install(&self, g: &Generator) -> Result<(), ModelError> {
        if self.python.is_some() || self.installed(g) {
            return Ok(());
        }
        let uv = self.ensure_uv()?;
        let mut c = self.uv_python(&uv, g, true, false);
        c.args(["-c", "pass"]);
        let r = self.finish(c, FETCH_LIMIT, "uv")?;
        if !r.ok {
            let lines: Vec<&str> = r.stderr.lines().filter(|l| !l.trim().is_empty()).collect();
            return Err(err("generator_fetch_failed", format!("couldn't fetch {}: {}", g.runs_on(), lines[lines.len().saturating_sub(6)..].join(" | "))));
        }
        let marker = self.env_marker(g);
        let io = |e: std::io::Error| err("generator_failed", format!("can't write {}: {e}", marker.display()));
        std::fs::create_dir_all(marker.parent().expect("marker has a folder")).map_err(io)?;
        std::fs::write(&marker, g.runs_on()).map_err(io)
    }

    /// The runner script, written out beside the rest (named by its contents, so a new only3d
    /// never runs an old one).
    fn runner(&self) -> Result<PathBuf, ModelError> {
        let p = self.home.join(format!("runner-{}.py", &sha256(RUNNER.as_bytes())[..12]));
        if !p.is_file() {
            let io = |e: std::io::Error| err("generator_failed", format!("can't write {}: {e}", p.display()));
            std::fs::create_dir_all(&self.home).map_err(io)?;
            std::fs::write(&p, RUNNER).map_err(io)?;
        }
        Ok(p)
    }

    /// `python runner.py`, on the overriding Python or through uv.
    fn python_command(&self, g: &Generator, packages: bool) -> Result<std::process::Command, ModelError> {
        let runner = self.runner()?;
        let mut c = match &self.python {
            Some(py) => crate::proc::command(py),
            None => self.uv_python(&self.uv_path(), g, packages, true),
        };
        // UTF-8 whatever the system's code page is (Windows)
        c.env("PYTHONUTF8", "1").env("PYTHONDONTWRITEBYTECODE", "1").arg(runner);
        if let Some(dir) = g.script.parent().filter(|d| d.is_dir()) {
            c.current_dir(dir);
        }
        Ok(c)
    }

    fn not_added(&self, g: &Generator, why: &str) -> ModelError {
        err("generator_not_added", format!("{} {why}. It runs on {}", g.script.display(), g.runs_on()))
    }

    /// What the runner said went wrong: its own message, else the last lines it printed.
    fn failure(stderr: &str) -> String {
        if let Some(m) = stderr.lines().rev().find_map(|l| l.strip_prefix("only3d-generator-error: ")) {
            return m.to_string();
        }
        let lines: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(4)..].join(" | ")
    }

    /// The parameters of a generator: the manifest's, else the script's top-level assignments
    /// (read by Python without running the script).
    pub fn describe(&self, g: &Generator) -> Result<Vec<ScadVar>, ModelError> {
        if let Some(m) = &g.manifest {
            return Ok(m.params.iter().map(Param::var).collect());
        }
        if self.python.is_none() && !self.uv_path().is_file() {
            // no Python here yet: read the plain assignments from the text, which is what the
            // user sees before they add it
            let source = std::fs::read_to_string(&g.script).map_err(|e| ModelError::Import { path: g.script.display().to_string(), message: e.to_string() })?;
            return Ok(params_from_text(&source).iter().map(Param::var).collect());
        }
        let mut c = self.python_command(g, false)?;
        c.arg("describe").arg(&g.script);
        let r = self.finish(c, RUN_LIMIT, "Python")?;
        if !r.ok {
            return Err(err("generator_failed", format!("{}: {}", g.script.display(), Self::failure(&r.stderr))));
        }
        #[derive(Deserialize)]
        struct Described {
            params: Vec<Param>,
        }
        let d: Described = serde_json::from_str(&r.stdout).map_err(|e| err("generator_failed", format!("{}: its parameter list: {e}", g.script.display())))?;
        Ok(d.params.iter().map(Param::var).collect())
    }

    /// Run a generator with these values (the script's own for the rest) and load what it made:
    /// one object per result, with the script's names and colours.
    pub fn run(&self, g: &Generator, values: &BTreeMap<String, Value>) -> Result<Vec<ImportedObject>, ModelError> {
        if !self.approved(g) {
            return Err(self.not_added(g, "is a script the user hasn't added, so it wasn't run"));
        }
        if !self.installed(g) {
            return Err(self.not_added(g, "is added, but what it runs on isn't fetched yet"));
        }
        let params = serde_json::to_string(values).unwrap_or_default();
        let key = sha256(format!("{}\n{}\n{}\n{}", g.sha256, params, g.env_key(), sha256(RUNNER.as_bytes())).as_bytes())[..24].to_string();
        let runs = self.home.join("runs");
        let done = runs.join(&key);
        if let Ok(objs) = load_outputs(&done) {
            return Ok(objs);
        }
        let fail = |m: String| err("generator_failed", m);
        let work = runs.join(format!("{key}.{}.tmp", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| fail(format!("can't create {}: {e}", work.display())))?;
        let params_file = work.join("params.json");
        std::fs::write(&params_file, &params).map_err(|e| fail(e.to_string()))?;
        let mut c = self.python_command(g, true)?;
        c.arg("run").arg(&g.script).arg(&params_file).arg(&work);
        let r = self.finish(c, RUN_LIMIT, "the generator");
        let objs = match r {
            Ok(r) if r.ok => load_outputs(&work).map_err(|m| fail(format!("{}: {m}", g.script.display()))),
            Ok(r) => Err(fail(format!("{}: {}", g.script.display(), Self::failure(&r.stderr)))),
            Err(e) => Err(e),
        };
        let objs = match objs {
            Ok(o) => o,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&work);
                return Err(e);
            }
        };
        // keep the result for next time (another window may have got there first)
        let _ = std::fs::remove_dir_all(&done);
        if std::fs::rename(&work, &done).is_err() {
            let _ = std::fs::remove_dir_all(&work);
        }
        self.prune_runs(&done);
        Ok(objs)
    }

    /// Keep the newest [`KEPT_RUNS`] results.
    fn prune_runs(&self, keep: &Path) {
        let Ok(rd) = std::fs::read_dir(self.home.join("runs")) else { return };
        let mut dirs: Vec<(std::time::SystemTime, PathBuf)> = rd.flatten().filter(|e| e.path() != keep && !e.file_name().to_string_lossy().ends_with(".tmp")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        dirs.sort();
        let extra = (dirs.len() + 1).saturating_sub(KEPT_RUNS);
        for (_, p) in dirs.into_iter().take(extra) {
            let _ = std::fs::remove_dir_all(p);
        }
    }

    /// Write a built-in generator's files under [`Host::home`] and return its script's path.
    /// Each version has its own folder, so a project made with an older one keeps running it.
    pub fn materialize(&self, id: &str) -> Result<PathBuf, ModelError> {
        let Some((m, b)) = builtin(id) else {
            return Err(err("generator_unknown", format!("no generator '{id}' (there are: {})", builtins().iter().map(|(m, _)| m.id.as_str()).collect::<Vec<_>>().join(", "))));
        };
        let dir = self.home.join("builtin").join(format!("{}-{}", m.id, if m.version.is_empty() { "0" } else { &m.version }));
        let io = |e: std::io::Error| err("generator_failed", format!("can't write {}: {e}", dir.display()));
        std::fs::create_dir_all(&dir).map_err(io)?;
        for (name, text) in [(MANIFEST_FILE, b.manifest), (m.script(), b.script)] {
            let p = dir.join(name);
            if std::fs::read_to_string(&p).ok().as_deref() != Some(text) {
                std::fs::write(&p, text).map_err(io)?;
            }
        }
        Ok(dir.join(m.script()))
    }
}

/// A Python literal: a number, True/False or quoted text.
fn py_literal(v: &str) -> Option<(ParamKind, Value)> {
    if v == "True" || v == "False" {
        return Some((ParamKind::Boolean, Value::Bool(v == "True")));
    }
    if let Ok(i) = v.replace('_', "").parse::<i64>() {
        return Some((ParamKind::Integer, i.into()));
    }
    if let Ok(f) = v.replace('_', "").parse::<f64>() {
        return Some((ParamKind::Number, serde_json::json!(f)));
    }
    let q = v.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let inner = v.strip_prefix(q)?.strip_suffix(q)?;
    (!inner.contains(q) && !inner.contains('\\')).then(|| (ParamKind::String, Value::String(inner.to_string())))
}

/// The parameters of a script read from its text alone, for when there is no Python yet: its
/// top-level `name = literal` lines, with the caption above and the `# [min:max]`, `# [min:step:max]`
/// or `# [a, b]` after. The runner's own reading (with Python's parser) replaces this once the
/// generator is added; the two agree on scripts written one assignment per line.
pub fn params_from_text(source: &str) -> Vec<Param> {
    let mut out: Vec<Param> = Vec::new();
    let mut group = String::new();
    let mut above: Option<String> = None;
    let mut in_doc: Option<&str> = None;
    for line in source.lines() {
        let t = line.trim();
        if let Some(q) = in_doc {
            if t.contains(q) {
                in_doc = None;
            }
            continue;
        }
        if let Some(q) = ["\"\"\"", "'''"].into_iter().find(|q| t.starts_with(q) || t.contains(&format!("= {q}"))) {
            if t.matches(q).count() % 2 == 1 {
                in_doc = Some(q);
            }
            above = None;
            continue;
        }
        if let Some(c) = t.strip_prefix('#') {
            let c = c.trim();
            if c.starts_with('[') && c.ends_with(']') && !c.contains(':') && !c.contains(',') {
                group = c[1..c.len() - 1].trim().to_string();
                above = None;
            } else {
                above = (!c.is_empty() && !c.starts_with("///")).then(|| c.to_string());
            }
            continue;
        }
        let caption = above.take();
        if line.starts_with([' ', '\t']) {
            continue;
        }
        let Some((name, rest)) = line.split_once('=') else { continue };
        let name = name.split(':').next().unwrap_or("").trim();
        if name.is_empty() || name.starts_with('_') || rest.starts_with('=') || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.starts_with(|c: char| c.is_ascii_digit()) || out.iter().any(|p| p.name == name) {
            continue;
        }
        let (value, comment) = match rest.split_once(" #").or_else(|| rest.split_once("\t#")) {
            Some((v, c)) => (v.trim(), c.trim()),
            None => (rest.trim(), ""),
        };
        let Some((kind, default)) = py_literal(value) else { continue };
        let mut p = Param { name: name.to_string(), caption: caption.unwrap_or_default(), group: group.clone(), kind, default, min: None, max: None, step: None, options: Vec::new() };
        if let Some((inner, after)) = comment.strip_prefix('[').and_then(|c| c.split_once(']')) {
            let nums: Vec<Option<f64>> = inner.split(':').map(|x| x.trim().parse().ok()).collect();
            if (nums.len() == 2 || nums.len() == 3) && nums.iter().all(Option::is_some) {
                p.min = nums[0];
                p.max = nums[nums.len() - 1];
                if nums.len() == 3 {
                    p.step = nums[1];
                }
            } else {
                p.options = inner.split(',').map(|o| o.trim().trim_matches(['"', '\''])).filter(|o| !o.is_empty()).filter_map(|o| if kind == ParamKind::String { Some(Value::String(o.to_string())) } else { o.parse::<f64>().ok().map(|n| serde_json::json!(n)) }).collect();
            }
            if p.caption.is_empty() {
                p.caption = after.trim().to_string();
            }
        } else if p.caption.is_empty() {
            p.caption = comment.to_string();
        }
        out.push(p);
    }
    out
}

fn parse_colour(c: &str) -> Option<[u8; 3]> {
    let h = c.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

/// The objects of a finished run (its `outputs.json` and the meshes that names).
fn load_outputs(dir: &Path) -> Result<Vec<ImportedObject>, String> {
    #[derive(Deserialize)]
    struct Out {
        name: String,
        file: String,
        #[serde(default)]
        color: Option<String>,
    }
    #[derive(Deserialize)]
    struct Outputs {
        outputs: Vec<Out>,
    }
    let text = std::fs::read_to_string(dir.join("outputs.json")).map_err(|_| "it finished without writing its results".to_string())?;
    let o: Outputs = serde_json::from_str(&text).map_err(|e| format!("its result list: {e}"))?;
    if o.outputs.is_empty() {
        return Err("it made nothing".into());
    }
    o.outputs
        .into_iter()
        .map(|out| {
            if out.file.contains(['/', '\\']) {
                return Err(format!("result '{}' names a file outside its folder", out.name));
            }
            let mesh = only3d_geom::io::load_merged(&dir.join(&out.file)).map_err(|e| format!("result '{}': {e}", out.name))?;
            Ok(ImportedObject { name: out.name, mesh, color: out.color.as_deref().and_then(parse_colour), parts: Vec::new() })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("o3d_gen_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A Python to run test scripts with, when the machine has one.
    pub(crate) fn python() -> Option<PathBuf> {
        ["python3", "python"].into_iter().find(|p| crate::proc::command(p).args(["-c", "import sys; sys.exit(0 if sys.version_info >= (3, 9) else 1)"]).output().is_ok_and(|o| o.status.success())).map(PathBuf::from)
    }

    /// A script that needs no packages: a box as a raw mesh, with two parameters.
    pub(crate) const BOX_SCRIPT: &str = r##"# Width in mm
width = 20.0  # [5:100]
# [Look]
tall = False
colour = "red"  # [red, blue]
_h = 30.0 if tall else 10.0
def _box(x0, w, h):
    v = [(x0 + x, y, z) for z in (0, h) for y in (0, w) for x in (0, w)]
    f = [(0, 2, 1), (1, 2, 3), (4, 5, 6), (5, 7, 6), (0, 1, 4), (1, 5, 4), (2, 6, 3), (3, 6, 7), (0, 4, 2), (2, 4, 6), (1, 3, 5), (3, 7, 5)]
    return v, f
show_object(_box(0, width, _h), name="body", options={"color": "#FF0000" if colour == "red" else "#0000FF"})
show_object(_box(width + 10, width / 2, _h), name="cap")
"##;

    #[test]
    fn built_in_manifests_are_valid_and_match_their_scripts() {
        let all = builtins();
        assert_eq!(all.len(), BUILTINS.len(), "a built-in manifest doesn't parse");
        for (m, b) in &all {
            assert!(!m.params.is_empty() && !m.description.is_empty() && !m.license.is_empty(), "{}", m.id);
            let Run::Python { requires, exclude_newer, .. } = &m.run;
            assert!(!requires.is_empty() && exclude_newer.is_some(), "{} pins what it runs on", m.id);
            // every parameter is a top-level assignment of the script, with the same default
            for p in &m.params {
                let line = b.script.lines().find(|l| l.starts_with(&format!("{} = ", p.name))).unwrap_or_else(|| panic!("{}: the script has no top-level `{}`", m.id, p.name));
                let value = line.split('=').nth(1).unwrap().split('#').next().unwrap().trim().trim_matches('"');
                let same = match &p.default {
                    Value::Number(n) => value.parse::<f64>().ok() == n.as_f64(),
                    Value::Bool(b) => value == if *b { "True" } else { "False" },
                    Value::String(s) => value == s,
                    _ => false,
                };
                assert!(same, "{}: `{}` is {value} in the script and {} in the manifest", m.id, p.name, p.default);
            }
        }
    }

    #[test]
    fn manifests_say_what_is_wrong() {
        let base = serde_json::json!({"only3d_generator": 1, "id": "x", "name": "X", "run": {"kind": "python", "script": "x.py", "requires": ["build123d==0.14.0"]}});
        assert!(Manifest::parse(&base.to_string()).is_ok());
        let with = |path: &str, v: Value| {
            let mut m = base.clone();
            *m.pointer_mut(path).unwrap() = v;
            Manifest::parse(&m.to_string()).unwrap_err().to_string()
        };
        assert!(with("/only3d_generator", 2.into()).contains("format 2"));
        assert!(with("/run/kind", "page".into()).contains("'page' isn't one this only3d can run"));
        assert!(with("/run/script", "../x.py".into()).contains("in the manifest's folder"));
        assert!(with("/run/requires", serde_json::json!(["build123d"])).contains("pinned"));
        assert!(with("/id", "Bad Id".into()).contains("lower-case"));
        let mut m = base.clone();
        m["params"] = serde_json::json!([{"name": "n", "type": "choice", "default": "c", "options": ["a", "b"]}]);
        assert!(Manifest::parse(&m.to_string()).unwrap_err().to_string().contains("one of its options"));
    }

    #[test]
    fn scripts_without_a_manifest_get_pinned_packages() {
        let d = temp("resolve");
        let f = d.join("a.py");
        std::fs::write(&f, "import cadquery as cq\nfrom build123d import *\nx = 1\n").unwrap();
        let g = Generator::resolve(&f).unwrap();
        assert_eq!(g.requires, vec![BUILD123D.to_string(), CADQUERY.to_string()]);
        assert_eq!(g.exclude_newer.as_deref(), Some(EXCLUDE_NEWER));
        // inline metadata (PEP 723) wins
        std::fs::write(&f, "# /// script\n# requires-python = \">=3.11\"\n# dependencies = [\n#   \"trimesh==4.5.0\",  # meshes\n#   \"numpy==2.1.0\",\n# ]\n# ///\nimport cadquery\n").unwrap();
        let g2 = Generator::resolve(&f).unwrap();
        assert_eq!(g2.requires, vec!["trimesh==4.5.0".to_string(), "numpy==2.1.0".to_string()]);
        assert!(g2.exclude_newer.is_none() && g2.sha256 != g.sha256);
        // `import cadquery_plugins` is not cadquery
        std::fs::write(&f, "import cadquery_plugins\n").unwrap();
        assert!(Generator::resolve(&f).unwrap().requires.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_script_runs_only_once_added_and_again_only_while_unchanged() {
        let Some(py) = python() else { return };
        let d = temp("run");
        let host = Host { home: d.join("home"), python: Some(py) };
        let f = d.join("box.py");
        std::fs::write(&f, BOX_SCRIPT).unwrap();
        let g = Generator::resolve(&f).unwrap();
        assert_eq!(host.run(&g, &BTreeMap::new()).unwrap_err().code(), "generator_not_added");
        host.approve(&g).unwrap();

        let vars = host.describe(&g).unwrap();
        let names: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["width", "tall", "colour"]);
        assert_eq!((vars[0].caption.as_str(), vars[0].min, vars[0].max, vars[0].group.as_str()), ("Width in mm", Some(5.0), Some(100.0), "Parameters"));
        assert_eq!((vars[1].kind.as_str(), vars[1].group.as_str()), ("boolean", "Look"));
        assert_eq!(vars[2].options.len(), 2);

        let objs = host.run(&g, &BTreeMap::new()).unwrap();
        assert_eq!(objs.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["body", "cap"]);
        assert_eq!((objs[0].color, objs[1].color), (Some([255, 0, 0]), None));
        let size = objs[0].mesh.bounds().size();
        assert!((size.x - 20.0).abs() < 1e-4 && (size.z - 10.0).abs() < 1e-4, "{size:?}");

        let values: BTreeMap<String, Value> = [("width".to_string(), 40.into()), ("tall".to_string(), true.into()), ("colour".to_string(), "blue".into())].into();
        let objs = host.run(&g, &values).unwrap();
        let size = objs[0].mesh.bounds().size();
        assert!((size.x - 40.0).abs() < 1e-4 && (size.z - 30.0).abs() < 1e-4 && objs[0].color == Some([0, 0, 255]), "{size:?}");
        // the result is kept: the same run again needs no Python
        let kept = Host { home: host.home.clone(), python: Some(PathBuf::from("no-such-python")) };
        assert_eq!(kept.run(&g, &values).unwrap().len(), 2);

        // what the script can't take, in its words
        let e = host.run(&g, &[("nope".to_string(), 1.into())].into()).unwrap_err();
        assert!(e.code() == "generator_failed" && e.to_string().contains("no top-level parameter 'nope'"), "{e}");
        let e = host.run(&g, &[("width".to_string(), "wide".into())].into()).unwrap_err();
        assert!(e.to_string().contains("expected float"), "{e}");

        // an edited script is a different script
        std::fs::write(&f, format!("{BOX_SCRIPT}\nimport os\n")).unwrap();
        let edited = Generator::resolve(&f).unwrap();
        assert_eq!(host.run(&edited, &BTreeMap::new()).unwrap_err().code(), "generator_not_added");
        assert!(host.revoke(&edited).unwrap() && !host.approved(&g), "removing by path takes the old approval too");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_script_shows_its_parameters_before_there_is_a_python() {
        let d = temp("text");
        let f = d.join("box.py");
        std::fs::write(&f, format!("\"\"\"A box.\nnot = 1\n\"\"\"\nimport os\n{BOX_SCRIPT}\nsides: int = 6  # [3:1:12] Flat sides\nx == 3\ncount = len('abc')\n")).unwrap();
        let g = Generator::resolve(&f).unwrap();
        let host = Host { home: d.join("home"), python: None };
        let vars = host.describe(&g).unwrap();
        assert_eq!(vars.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["width", "tall", "colour", "sides"]);
        assert_eq!((vars[0].caption.as_str(), vars[0].min, vars[0].max, vars[0].kind.as_str()), ("Width in mm", Some(5.0), Some(100.0), "number"));
        assert_eq!((vars[1].kind.as_str(), vars[1].group.as_str(), vars[2].options.len()), ("boolean", "Look", 2));
        assert_eq!((vars[3].step, vars[3].caption.as_str(), vars[3].initial.clone()), (Some(1.0), "Flat sides", serde_json::json!(6)));
        // and it is what Python's own parser reads, where there is one
        if let Some(py) = python() {
            let real = Host { home: d.join("home2"), python: Some(py) }.describe(&g).unwrap();
            assert_eq!(real.iter().map(|v| (v.name.clone(), v.initial.clone(), v.min, v.max)).collect::<Vec<_>>(), vars.iter().map(|v| (v.name.clone(), v.initial.clone(), v.min, v.max)).collect::<Vec<_>>());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failing_script_reports_its_error_and_line() {
        let Some(py) = python() else { return };
        let d = temp("fail");
        let host = Host { home: d.join("home"), python: Some(py) };
        let f = d.join("bad.py");
        std::fs::write(&f, "size = 3\nraise ValueError('size is too small')\n").unwrap();
        let g = Generator::resolve(&f).unwrap();
        host.approve(&g).unwrap();
        let e = host.run(&g, &BTreeMap::new()).unwrap_err().to_string();
        assert!(e.contains("ValueError: size is too small (line 2)"), "{e}");
        std::fs::write(&f, "size = 3\n").unwrap();
        let g = Generator::resolve(&f).unwrap();
        host.approve(&g).unwrap();
        assert!(host.run(&g, &BTreeMap::new()).unwrap_err().to_string().contains("made nothing to show"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn built_ins_are_written_out_with_their_manifest() {
        let d = temp("builtin");
        let host = Host { home: d.clone(), python: None };
        let script = host.materialize("vase").unwrap();
        let g = Generator::resolve(&script).unwrap();
        assert_eq!(g.manifest.as_ref().map(|m| m.id.as_str()), Some("vase"));
        assert_eq!(g.requires, vec![BUILD123D.to_string()]);
        assert!(!host.approved(&g) && !host.installed(&g));
        assert!(host.describe(&g).unwrap().iter().any(|v| v.name == "height" && v.max == Some(300.0)));
        assert_eq!(host.materialize("nope").unwrap_err().code(), "generator_unknown");
        let _ = std::fs::remove_dir_all(&d);
    }
}
