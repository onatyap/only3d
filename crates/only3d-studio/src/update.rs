//! New versions of only3d: knowing one is out, telling people quietly, and installing it.
//!
//! At most once a day (and only while checking is on) only3d asks GitHub for its newest release
//! and remembers the answer in `~/.only3d/update.json`, so every window, agent and terminal sees
//! the same news without asking again. Nothing about you or your projects is sent.
//!
//! Telling: the window shows a chip in its status bar; `describe` gives agents one line to pass
//! on; `only3d update` says it in a terminal. Nothing pops up.
//!
//! Installing (`update` with `install: true`, `only3d update`, or the chip's Update button): the
//! file for this computer is downloaded from the release, checked against the release's
//! `SHA256SUMS.txt`, and installed the way this copy was installed: the app bundle replaced on
//! macOS, the installer run on Windows, the AppImage or binary replaced on Linux. A .deb install
//! needs the user's password, so the file is saved and the command given.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::tools::ToolError;

/// GitHub's list of only3d's releases.
const API: &str = "https://api.github.com/repos/onatyap/only3d/releases?per_page=10";
/// Where the releases are, for people.
pub const RELEASES: &str = "https://github.com/onatyap/only3d/releases";
/// How often to ask GitHub.
const DAY: u64 = 86_400;

/// This build's version.
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub size: u64,
}

/// A release newer than this build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// Its page on GitHub.
    pub url: String,
    /// What changed, in a few lines (the release notes' "What changed" section).
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// What is remembered between runs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct State {
    /// When GitHub was last asked (Unix seconds).
    #[serde(default)]
    checked: u64,
    /// The newest release then, if newer than the build that asked.
    #[serde(default)]
    latest: Option<Release>,
    /// The user turned the check off.
    #[serde(default)]
    off: bool,
    /// A version the user chose to skip: the window's chip stays hidden for it.
    #[serde(default)]
    skipped: Option<String>,
    /// A version installed and waiting for only3d to restart.
    #[serde(default)]
    installed: Option<String>,
}

fn state_path() -> PathBuf {
    crate::config_dir().join("update.json")
}

fn load() -> State {
    std::fs::read_to_string(state_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn store(st: &State) {
    let p = state_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, serde_json::to_string_pretty(st).unwrap_or_default());
}

fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Whether only3d may ask GitHub on its own: on unless turned off, and never in tests or
/// headless test runs (`ONLY3D_NO_WINDOW`, `ONLY3D_NO_UPDATE_CHECK`).
pub fn checking() -> bool {
    !cfg!(test) && std::env::var_os("ONLY3D_NO_UPDATE_CHECK").is_none() && std::env::var_os("ONLY3D_NO_WINDOW").is_none() && !load().off
}

/// Turn the daily check on or off (Preferences).
pub fn set_checking(on: bool) {
    let mut st = load();
    st.off = !on;
    store(&st);
}

/// The newer release known from the last check, if any (no network).
pub fn known() -> Option<Release> {
    let r = load().latest?;
    (version(&r.version)? > version(current())?).then_some(r)
}

/// The newer release to show in the window: as [`known`], unless the user skipped it.
pub fn to_show() -> Option<Release> {
    let st = load();
    known().filter(|r| st.skipped.as_deref() != Some(r.version.as_str()))
}

/// A newer version installed and waiting for only3d to restart (no network).
pub fn waiting_restart() -> Option<String> {
    let v = load().installed?;
    (version(&v)? > version(current())?).then_some(v)
}

/// Hide the window's chip for `version` (a newer one shows again).
pub fn skip(version: &str) {
    let mut st = load();
    st.skipped = Some(version.to_string());
    store(&st);
}

/// Ask GitHub in the background when the last check is a day old (and checking is on). `done`
/// runs with the newer release, if there is one, once the answer is in.
pub fn refresh_in_background(done: impl FnOnce(Option<Release>) + Send + 'static) {
    if !checking() || now_s().saturating_sub(load().checked) < DAY {
        return;
    }
    // claim the check now, so two windows don't both ask
    let mut st = load();
    st.checked = now_s();
    store(&st);
    std::thread::spawn(move || {
        let found = fetch().ok().flatten();
        let mut st = load();
        st.latest = found.clone();
        store(&st);
        done(found);
    });
}

/// Ask GitHub now. `Ok(None)`: this build is the newest.
pub fn check_now() -> Result<Option<Release>, ToolError> {
    let found = fetch()?;
    let mut st = load();
    st.checked = now_s();
    st.latest = found.clone();
    store(&st);
    Ok(found)
}

fn curl(args: &[&str]) -> Result<Vec<u8>, ToolError> {
    let agent = format!("User-Agent: only3d/{}", current());
    let out = only3d_model::proc::command("curl")
        .args(["-fsSL", "--retry", "2", "-H", &agent])
        .args(args)
        .output()
        .map_err(|e| ToolError::new("network_error", format!("can't run curl: {e}"), "check your internet connection, or download the new version from the releases page"))?;
    if !out.status.success() {
        return Err(ToolError::new("network_error", format!("GitHub didn't answer: {}", String::from_utf8_lossy(&out.stderr).trim()), "check your internet connection and try again later"));
    }
    Ok(out.stdout)
}

fn fetch() -> Result<Option<Release>, ToolError> {
    // ONLY3D_UPDATE_API: another release list in GitHub's format, to test updating end to end
    // against a local server (tools/update_e2e.sh)
    let api = std::env::var("ONLY3D_UPDATE_API").unwrap_or_else(|_| API.to_string());
    let body = curl(&["-m", "10", "-H", "Accept: application/vnd.github+json", &api])?;
    Ok(newest(&String::from_utf8_lossy(&body), current()))
}

/// The newest release in GitHub's release list that is newer than `current` (drafts aside;
/// pre-releases count, since every only3d release is one for now).
pub fn newest(json: &str, current: &str) -> Option<Release> {
    let cur = version(current)?;
    let list: Value = serde_json::from_str(json).ok()?;
    list.as_array()?
        .iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            let assets = r["assets"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| Some(Asset { name: x["name"].as_str()?.to_string(), url: x["browser_download_url"].as_str()?.to_string(), size: x["size"].as_u64().unwrap_or(0) }))
                        .collect()
                })
                .unwrap_or_default();
            let rel = Release { version: tag.trim_start_matches('v').to_string(), url: r["html_url"].as_str()?.to_string(), changes: changes(r["body"].as_str().unwrap_or("")), assets };
            Some((version(tag)?, rel))
        })
        .filter(|(v, _)| *v > cur)
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r)
}

/// The headlines of a release's "What changed" section: each bullet's bold lead (or its first
/// sentence), at most six.
pub fn changes(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in body.lines() {
        let t = line.trim();
        if t.starts_with("## ") {
            inside = t.to_ascii_lowercase().contains("what changed");
            continue;
        }
        if !inside || !t.starts_with("- ") {
            continue;
        }
        let item = &t[2..];
        let head = match item.strip_prefix("**").and_then(|r| r.split_once("**")) {
            Some((bold, _)) => bold.trim_end_matches([':', '.']).to_string(),
            None => item.split(". ").next().unwrap_or(item).trim_end_matches('.').to_string(),
        };
        if !head.is_empty() {
            out.push(head);
        }
        if out.len() == 6 {
            break;
        }
    }
    out
}

/// "v0.2.1-beta" -> (0, 2, 1)
fn version(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|x| x.parse::<u64>().ok());
    Some((parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0)))
}

/// The line for agents (`describe`): what is out and how to update, or nothing.
pub fn agent_line() -> Option<String> {
    let r = known()?;
    let what = if r.changes.is_empty() { String::new() } else { format!(" New: {}.", r.changes.join("; ")) };
    Some(format!(
        "Update: only3d {} is out (this is {}).{what} Mention it to the user once, not again; if they want it, call update with install: true (they approve it in the window), or they click the chip in the window's status bar.",
        r.version,
        current()
    ))
}

/// How this copy of only3d was installed, which decides how it updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// macOS: the app bundle at this path.
    MacApp(PathBuf),
    /// Windows: installed by the installer (or the portable zip, which the installer replaces
    /// with an installed copy).
    Windows,
    /// Linux: an AppImage at this path.
    AppImage(PathBuf),
    /// Linux: installed from the .deb (in /usr): needs the user's password.
    Deb,
    /// Linux: the binary from the .tar.gz, at this path.
    Binary(PathBuf),
    /// Built from source (cargo): update with git.
    Source,
}

pub fn this_install() -> Install {
    let exe = std::env::current_exe().ok().and_then(|p| dunce::canonicalize(&p).ok().or(Some(p))).unwrap_or_default();
    detect(&exe, std::env::var_os("APPIMAGE").map(PathBuf::from), std::env::consts::OS)
}

fn detect(exe: &Path, appimage: Option<PathBuf>, os: &str) -> Install {
    let s = exe.to_string_lossy().replace('\\', "/");
    if s.contains("/target/release/") || s.contains("/target/debug/") {
        return Install::Source;
    }
    match os {
        "macos" => match exe.ancestors().find(|a| a.extension().is_some_and(|e| e == "app")) {
            Some(app) => Install::MacApp(app.to_path_buf()),
            None => Install::Binary(exe.to_path_buf()),
        },
        "windows" => Install::Windows,
        _ => match appimage {
            Some(a) => Install::AppImage(a),
            None if s.starts_with("/usr/") => Install::Deb,
            None => Install::Binary(exe.to_path_buf()),
        },
    }
}

/// The release file for this install, by its name's ending.
fn asset_for<'a>(r: &'a Release, how: &Install) -> Option<&'a Asset> {
    let arch = std::env::consts::ARCH;
    let want = match how {
        Install::MacApp(_) => "-macos-universal.dmg".to_string(),
        Install::Windows => format!("-windows-{}-setup.exe", if arch == "aarch64" { "arm64" } else { "x64" }),
        Install::AppImage(_) => format!("-linux-{arch}.AppImage"),
        Install::Deb => format!("-linux-{}.deb", if arch == "aarch64" { "arm64" } else { "amd64" }),
        Install::Binary(_) if cfg!(target_os = "macos") => "-macos-universal.dmg".to_string(),
        Install::Binary(_) => format!("-linux-{arch}.tar.gz"),
        Install::Source => return None,
    };
    r.assets.iter().find(|a| a.name.ends_with(&want))
}

/// The SHA-256 a `SHA256SUMS.txt` gives `name`.
fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let (h, n) = (it.next()?, it.next()?);
        (n.trim_start_matches('*') == name).then(|| h.to_ascii_lowercase())
    })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The last install done in this process, until the window takes it ([`take_installed`]).
static DONE: std::sync::Mutex<Option<Installed>> = std::sync::Mutex::new(None);
/// Wakes the window when an install is done ([`on_installed`]).
static WAKE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Call `wake` whenever an install finishes in this process, whoever asked for it (the window's
/// Update now, or an agent's `update` through the window): the window then takes it with
/// [`take_installed`] and offers Restart, or closes for the Windows installer.
pub fn on_installed(wake: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(wake));
}

/// The install done in this process since the last call, if any.
pub fn take_installed() -> Option<Installed> {
    DONE.lock().ok()?.take()
}

/// Say an install finished: [`install`] calls it (the window's self-test does too, to show what
/// an agent's install looks like).
pub fn announce(done: &Installed) {
    if let Ok(mut d) = DONE.lock() {
        *d = Some(done.clone());
    }
    if let Some(w) = WAKE.get() {
        w();
    }
}

/// What installing did, and what is left to do.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Installed {
    pub version: String,
    /// One or two sentences for the user.
    pub message: String,
    /// Restart only3d to use the new version (the window offers to).
    pub restart: bool,
    /// The window should quit so an installer can replace it (Windows).
    pub quit: bool,
}

/// Download, check and install `r` (or the newest release) for this computer.
pub fn install(r: Option<Release>) -> Result<Installed, ToolError> {
    let r = match r.or_else(known) {
        Some(r) => r,
        None => check_now()?.ok_or_else(|| ToolError::new("up_to_date", format!("only3d {} is the newest version", current()), "nothing to do"))?,
    };
    let how = this_install();
    if how == Install::Source {
        return Err(ToolError::new("built_from_source", format!("this only3d was built from source; only3d {} is out", r.version), "update the checkout (git pull) and build again (cargo build --release)"));
    }
    let asset = asset_for(&r, &how).ok_or_else(|| ToolError::new("no_download", format!("the release of only3d {} has no file for this computer", r.version), format!("download it from {}", r.url)))?;
    // the file and its checksum
    let dir = crate::config_dir().join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| ToolError::new("io_error", format!("{}: {e}", dir.display()), ""))?;
    let file = dir.join(&asset.name);
    let sums = r.assets.iter().find(|a| a.name == "SHA256SUMS.txt").ok_or_else(|| ToolError::new("no_checksum", "the release has no SHA256SUMS.txt to check the download against", format!("download it by hand from {}", r.url)))?;
    let sums = String::from_utf8_lossy(&curl(&["-m", "30", &sums.url])?).to_string();
    let want = sum_for(&sums, &asset.name).ok_or_else(|| ToolError::new("no_checksum", format!("SHA256SUMS.txt doesn't list {}", asset.name), format!("download it by hand from {}", r.url)))?;
    let path = file.to_string_lossy().to_string();
    curl(&["-m", "900", "-o", &path, &asset.url])?;
    let got = hex(&Sha256::digest(std::fs::read(&file).map_err(|e| ToolError::new("io_error", format!("{path}: {e}"), ""))?));
    if got != want {
        let _ = std::fs::remove_file(&file);
        return Err(ToolError::new("checksum_mismatch", format!("the download of {} doesn't match its checksum, so it wasn't installed", asset.name), "try again later; if it keeps failing, download it from the releases page"));
    }
    let done = |message: String, restart: bool, quit: bool| Installed { version: r.version.clone(), message, restart, quit };
    let out = match how {
        Install::MacApp(app) => {
            replace_mac_app(&file, &app)?;
            done(format!("only3d {} is installed in {}. Restart only3d to use it.", r.version, app.display()), true, false)
        }
        Install::Windows => {
            only3d_model::proc::command(&file).spawn().map_err(|e| ToolError::new("io_error", format!("can't start the installer: {e}"), format!("run {path} yourself")))?;
            done(format!("The only3d {} installer is open: follow it, and only3d starts again when it's done. The window closes now so the installer can replace it.", r.version), false, true)
        }
        Install::AppImage(target) => {
            swap_in(&file, &target)?;
            done(format!("only3d {} replaced {}. Restart only3d to use it.", r.version, target.display()), true, false)
        }
        Install::Binary(target) if cfg!(target_os = "macos") => {
            replace_mac_binary(&file, &target)?;
            done(format!("only3d {} replaced {}. Restart only3d to use it.", r.version, target.display()), true, false)
        }
        Install::Binary(target) => {
            let unpacked = dir.join(format!("only3d-{}", r.version));
            let _ = std::fs::remove_dir_all(&unpacked);
            std::fs::create_dir_all(&unpacked).map_err(|e| ToolError::new("io_error", format!("{}: {e}", unpacked.display()), ""))?;
            run("tar", &["-xzf", &path, "-C", &unpacked.to_string_lossy()])?;
            let bin = find_file(&unpacked, "only3d").ok_or_else(|| ToolError::new("bad_download", "the .tar.gz has no only3d in it", format!("download it from {}", r.url)))?;
            swap_in(&bin, &target)?;
            done(format!("only3d {} replaced {}. Restart only3d to use it.", r.version, target.display()), true, false)
        }
        Install::Deb => done(format!("Downloaded only3d {} to {path}. Installing a .deb needs your password: run `sudo apt install {path}`, then restart only3d.", r.version), false, false),
        Install::Source => unreachable!(),
    };
    // the news is old now; the window offers to restart
    let mut st = load();
    st.latest = None;
    st.installed = out.restart.then(|| r.version.clone());
    store(&st);
    announce(&out);
    Ok(out)
}

fn run(cmd: &str, args: &[&str]) -> Result<(), ToolError> {
    let out = only3d_model::proc::command(cmd).args(args).output().map_err(|e| ToolError::new("io_error", format!("can't run {cmd}: {e}"), ""))?;
    if !out.status.success() {
        return Err(ToolError::new("install_failed", format!("{cmd} failed: {}", String::from_utf8_lossy(&out.stderr).trim()), "download the new version from the releases page and install it by hand"));
    }
    Ok(())
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
    }
    None
}

/// Put `new` where `target` is: copied next to it, then renamed over it (a running program keeps
/// its old file open), executable.
fn swap_in(new: &Path, target: &Path) -> Result<(), ToolError> {
    let tmp = target.with_extension("update");
    let fail = |e: std::io::Error| {
        ToolError::new("install_failed", format!("can't replace {}: {e}", target.display()), "check you can write to that folder, or download the new version from the releases page")
    };
    std::fs::copy(new, &tmp).map_err(fail)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(fail)?;
    }
    std::fs::rename(&tmp, target).map_err(fail)
}

/// Open the disk image, copy its only3d.app over `app` (the old bundle is renamed away first, so
/// a failure leaves it in place), and close the image.
fn replace_mac_app(dmg: &Path, app: &Path) -> Result<(), ToolError> {
    let mount = crate::config_dir().join("updates").join("mount");
    let _ = std::fs::create_dir_all(&mount);
    let m = mount.to_string_lossy().to_string();
    run("hdiutil", &["attach", "-nobrowse", "-readonly", "-mountpoint", &m, &dmg.to_string_lossy()])?;
    let result = (|| {
        let src = mount.join("only3d.app");
        let parent = app.parent().unwrap_or(Path::new("/Applications"));
        let fresh = parent.join(".only3d-update.app");
        let old = parent.join(".only3d-old.app");
        let _ = std::fs::remove_dir_all(&fresh);
        let _ = std::fs::remove_dir_all(&old);
        run("ditto", &[&src.to_string_lossy(), &fresh.to_string_lossy()])?;
        let fail = |e: std::io::Error| ToolError::new("install_failed", format!("can't replace {}: {e}", app.display()), "check you can write to that folder (Applications needs an administrator account), or install the .dmg by hand");
        std::fs::rename(app, &old).map_err(fail)?;
        if let Err(e) = std::fs::rename(&fresh, app) {
            let _ = std::fs::rename(&old, app);
            return Err(fail(e));
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    })();
    let _ = run("hdiutil", &["detach", "-quiet", &m]);
    result
}

/// A bare macOS binary (not in an app bundle): take the one inside the disk image's app.
fn replace_mac_binary(dmg: &Path, target: &Path) -> Result<(), ToolError> {
    let mount = crate::config_dir().join("updates").join("mount");
    let _ = std::fs::create_dir_all(&mount);
    let m = mount.to_string_lossy().to_string();
    run("hdiutil", &["attach", "-nobrowse", "-readonly", "-mountpoint", &m, &dmg.to_string_lossy()])?;
    let r = swap_in(&mount.join("only3d.app/Contents/MacOS/only3d"), target);
    let _ = run("hdiutil", &["detach", "-quiet", &m]);
    r
}

/// Start this only3d again, as a new process (after an update).
pub fn relaunch() {
    match this_install() {
        Install::MacApp(app) => {
            let _ = only3d_model::proc::command("open").arg("-n").arg(app).spawn();
        }
        Install::AppImage(p) | Install::Binary(p) => {
            let _ = only3d_model::proc::command(p).arg("gui").spawn();
        }
        _ => {
            if let Ok(exe) = std::env::current_exe() {
                let _ = only3d_model::proc::command(exe).spawn();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[
        {"tag_name": "v0.3.0", "draft": true, "html_url": "https://x/v0.3.0"},
        {"tag_name": "v0.2.1", "draft": false, "prerelease": true, "html_url": "https://x/v0.2.1",
         "body": "An early build.\n\n## Install\n\n- **macOS**: open it.\n\n## What changed\n\n- **Gyroid infill and Arachne walls:** both print now.\n- A printer that refuses only3d's commands says so. More text.\n\n## Good to know\n\n- No telemetry.",
         "assets": [
            {"name": "only3d-0.2.1-macos-universal.dmg", "browser_download_url": "https://x/a.dmg", "size": 10},
            {"name": "only3d-0.2.1-windows-x64-setup.exe", "browser_download_url": "https://x/s.exe", "size": 5},
            {"name": "only3d-0.2.1-linux-x86_64.AppImage", "browser_download_url": "https://x/a.AppImage", "size": 7},
            {"name": "only3d-0.2.1-linux-amd64.deb", "browser_download_url": "https://x/a.deb", "size": 7},
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://x/sums", "size": 1}]},
        {"tag_name": "v0.1.0", "draft": false, "html_url": "https://x/v0.1.0"},
        {"tag_name": "nightly", "draft": false, "html_url": "https://x/nightly"}
    ]"#;

    #[test]
    fn only_a_newer_release_counts() {
        let r = newest(LIST, "0.1.0").unwrap();
        assert_eq!((r.version.as_str(), r.url.as_str()), ("0.2.1", "https://x/v0.2.1"));
        assert_eq!(r.assets.len(), 5);
        assert_eq!(newest(LIST, "0.2.1"), None, "the same version");
        assert_eq!(newest(LIST, "0.10.0"), None, "compared as numbers, not text");
        assert_eq!(newest("not json", "0.1.0"), None);
        assert_eq!(newest(r#"{"message": "Not Found"}"#, "0.1.0"), None, "a private repo answers 404");
    }

    #[test]
    fn what_changed_comes_from_the_notes() {
        let r = newest(LIST, "0.1.0").unwrap();
        assert_eq!(r.changes, vec!["Gyroid infill and Arachne walls", "A printer that refuses only3d's commands says so"]);
        assert!(changes("no sections at all\n- a bullet").is_empty());
    }

    #[test]
    fn the_install_decides_the_download() {
        let r = newest(LIST, "0.1.0").unwrap();
        let mac = detect(Path::new("/Applications/only3d.app/Contents/MacOS/only3d"), None, "macos");
        assert_eq!(mac, Install::MacApp(PathBuf::from("/Applications/only3d.app")));
        assert_eq!(asset_for(&r, &mac).unwrap().name, "only3d-0.2.1-macos-universal.dmg");
        assert_eq!(detect(Path::new("/home/user/only3d/target/release/only3d"), None, "linux"), Install::Source);
        assert_eq!(detect(Path::new("/tmp/.mount_x/usr/bin/only3d"), Some(PathBuf::from("/home/user/only3d.AppImage")), "linux"), Install::AppImage(PathBuf::from("/home/user/only3d.AppImage")));
        assert_eq!(detect(Path::new("/usr/bin/only3d"), None, "linux"), Install::Deb);
        assert_eq!(detect(Path::new("/home/user/bin/only3d"), None, "linux"), Install::Binary(PathBuf::from("/home/user/bin/only3d")));
        assert_eq!(detect(Path::new("C:/Users/user/AppData/Local/Programs/only3d/only3d-app.exe"), None, "windows"), Install::Windows);
        assert!(asset_for(&r, &Install::Source).is_none());
    }

    #[test]
    fn checksums_are_read_by_file_name() {
        let sums = "abc123  only3d-0.2.1-macos-universal.dmg\nDEF456 *only3d-0.2.1-windows-x64-setup.exe\n";
        assert_eq!(sum_for(sums, "only3d-0.2.1-macos-universal.dmg").as_deref(), Some("abc123"));
        assert_eq!(sum_for(sums, "only3d-0.2.1-windows-x64-setup.exe").as_deref(), Some("def456"));
        assert_eq!(sum_for(sums, "other"), None);
        assert_eq!(hex(&Sha256::digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    /// An install wakes the window once, whoever asked for it.
    #[test]
    fn an_install_is_announced_once() {
        let done = Installed { version: "9.9.9".into(), message: "installed".into(), restart: true, quit: false };
        announce(&done);
        assert_eq!(take_installed(), Some(done));
        assert_eq!(take_installed(), None);
    }

    #[test]
    fn no_network_in_tests() {
        assert!(!checking());
    }
}
