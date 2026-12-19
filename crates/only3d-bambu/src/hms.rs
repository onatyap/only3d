//! Texts for HMS and print-error codes, from Bambu's per-model code lists.
//!
//! Sources:
//! - `HMS.cpp` (Bambu Studio): the list for a printer model is
//!   `https://e.bambulab.com/query.php?lang=en&d=<dev>`, where `<dev>` is the first three
//!   characters of the serial ("094" for an H2D). It is asked with `v=<version held>` and
//!   answers `result: 201` when that is still the latest. Bambu Studio keeps each as
//!   `hms/hms_en_<dev>.json` in its data folder and refreshes it once a day. The page it opens
//!   for a code is `https://e.bambulab.com/index.php?e=<code>&d=<dev>&s=device_hms&lang=en`.
//!
//! only3d reads the lists Bambu Studio left on this computer and downloads the same list for a
//! connected printer's model into its own folder, so the texts are there without Bambu Studio
//! and as new as Bambu's. The lists are read and cached, not copied into only3d.
//!
//! Bambu lists some codes with an empty text (0500_0600_0002_0014 on every model, for one):
//! [`Lookup::Untitled`] tells those from codes it doesn't list at all.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Bambu's host for the code lists and their pages.
pub const HOST: &str = "https://e.bambulab.com";
/// Set to another base URL to read the lists from there, or to `off` to never download.
pub const URL_ENV: &str = "ONLY3D_HMS_URL";
/// A downloaded list is asked for again after a day, as Bambu Studio does.
const FRESH: Duration = Duration::from_secs(24 * 3600);
/// After a failed download, the next try waits this long (a printer panel asks every few seconds).
const RETRY: Duration = Duration::from_secs(600);

/// What Bambu's lists say about a code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// Its text.
    Text(String),
    /// Listed, with an empty text: Bambu publishes no description for it.
    Untitled,
    /// Not in any list on this computer.
    Unlisted,
}

/// "0500_0600_0002_0014" or "0500060000020014" → "0500060000020014".
pub fn ecode(id: &str) -> String {
    id.chars()
        .filter(char::is_ascii_hexdigit)
        .collect::<String>()
        .to_ascii_uppercase()
}

/// The model part of a serial, which names its list: "094" for an H2D.
pub fn dev_of(serial: &str) -> String {
    serial
        .chars()
        .take(3)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn valid_dev(dev: &str) -> bool {
    dev.len() == 3 && dev.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The page Bambu Studio opens for a code (it leads to the code's wiki page, when it has one).
/// `dev` is the model part of the serial; without one the page is the general one.
pub fn wiki_url(id: &str, dev: Option<&str>) -> String {
    match dev.filter(|d| valid_dev(d)) {
        Some(d) => format!(
            "{HOST}/index.php?e={}&d={}&s=device_hms&lang=en",
            ecode(id),
            d.to_ascii_uppercase()
        ),
        None => format!("{HOST}/index.php?e={}&s=device_hms&lang=en", ecode(id)),
    }
}

/// One model's list.
#[derive(Debug, Default, Clone)]
struct Table {
    ver: u64,
    texts: HashMap<String, String>,
    untitled: HashSet<String>,
}

impl Table {
    /// Reads a list as Bambu serves and stores it: `{ver, data: {device_hms: {en: [{ecode,
    /// intro}]}, device_error: {en: [...]}}}`. `None` when it holds no codes.
    fn parse(v: &Value) -> Option<Table> {
        let mut t = Table {
            ver: version(v),
            ..Default::default()
        };
        let data = v.get("data")?;
        for kind in ["device_hms", "device_error"] {
            let Some(langs) = data.get(kind).and_then(Value::as_object) else {
                continue;
            };
            // English, or whatever language the file holds
            let list = langs
                .get("en")
                .and_then(Value::as_array)
                .or_else(|| langs.values().find_map(Value::as_array));
            for e in list.into_iter().flatten() {
                let Some(code) = e
                    .get("ecode")
                    .and_then(Value::as_str)
                    .map(ecode)
                    .filter(|c| !c.is_empty())
                else {
                    continue;
                };
                match e
                    .get("intro")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(text) => {
                        t.untitled.remove(&code);
                        t.texts.entry(code).or_insert_with(|| text.to_string());
                    }
                    None if !t.texts.contains_key(&code) => {
                        t.untitled.insert(code);
                    }
                    None => {}
                }
            }
        }
        (!t.texts.is_empty() || !t.untitled.is_empty()).then_some(t)
    }

    /// Adds an older or other list: its texts fill what this one lacks.
    fn fill_from(&mut self, other: &Table) {
        for (c, text) in &other.texts {
            if !self.texts.contains_key(c) {
                self.untitled.remove(c);
                self.texts.insert(c.clone(), text.clone());
            }
        }
        for c in &other.untitled {
            if !self.texts.contains_key(c) {
                self.untitled.insert(c.clone());
            }
        }
    }
}

/// `ver` (or `version`) of a list, a number or a string of digits ("202503231214").
fn version(v: &Value) -> u64 {
    ["ver", "version"]
        .iter()
        .filter_map(|k| v.get(*k))
        .find_map(|x| {
            x.as_u64()
                .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
        })
        .unwrap_or(0)
}

/// The lists found on this computer, by model.
#[derive(Debug, Default, Clone)]
pub struct Db {
    by_dev: HashMap<String, Table>,
    any: Table,
}

impl Db {
    /// Reads every `hms_en_<dev>.json` in `dirs`. Where two folders hold a model's list, the
    /// newer version is used first and the other fills what it lacks.
    pub fn load(dirs: &[PathBuf]) -> Db {
        let mut found: Vec<(String, Table)> = Vec::new();
        for e in dirs.iter().flat_map(std::fs::read_dir).flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(dev) = name
                .strip_prefix("hms_en_")
                .and_then(|n| n.strip_suffix(".json"))
                .map(str::to_ascii_uppercase)
            else {
                continue;
            };
            let Some(table) = std::fs::read_to_string(e.path())
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| Table::parse(&v))
            else {
                continue;
            };
            found.push((dev, table));
        }
        found.sort_by(|a, b| b.1.ver.cmp(&a.1.ver).then_with(|| a.0.cmp(&b.0)));
        let mut db = Db::default();
        for (dev, table) in found {
            db.any.fill_from(&table);
            match db.by_dev.get_mut(&dev) {
                Some(t) => t.fill_from(&table),
                None => {
                    db.by_dev.insert(dev, table);
                }
            }
        }
        db
    }

    /// No list at all (Bambu Studio isn't installed and nothing was downloaded).
    pub fn is_empty(&self) -> bool {
        self.by_dev.is_empty()
    }

    /// Whether the model's own list is here.
    pub fn has_model(&self, dev: &str) -> bool {
        self.by_dev.contains_key(&dev.to_ascii_uppercase())
    }

    /// A code's text: from the model's own list when `dev` is given and has one, else from any
    /// model's (the same code means the same thing across models; only the wording differs).
    pub fn lookup(&self, id: &str, dev: Option<&str>) -> Lookup {
        let code = ecode(id);
        let own = dev.and_then(|d| self.by_dev.get(&d.to_ascii_uppercase()));
        if let Some(text) = own
            .and_then(|t| t.texts.get(&code))
            .or_else(|| self.any.texts.get(&code))
        {
            return Lookup::Text(text.clone());
        }
        if own.is_some_and(|t| t.untitled.contains(&code)) || self.any.untitled.contains(&code) {
            Lookup::Untitled
        } else {
            Lookup::Unlisted
        }
    }

    /// Bambu's texts for the `n` codes nearest to an HMS code among those of the same part of
    /// the printer (the same first eight digits), as `("0500_0600_0002_0031", text)`: what a
    /// code without text is probably about. Empty for print errors.
    pub fn related(&self, id: &str, dev: Option<&str>, n: usize) -> Vec<(String, String)> {
        let code = ecode(id);
        let (Some(part), Some(at)) = (
            code.get(..8).filter(|_| code.len() == 16),
            code.get(8..).and_then(|x| u32::from_str_radix(x, 16).ok()),
        ) else {
            return Vec::new();
        };
        let table = dev
            .and_then(|d| self.by_dev.get(&d.to_ascii_uppercase()))
            .unwrap_or(&self.any);
        let mut near: Vec<(u32, &String, &String)> = table
            .texts
            .iter()
            .filter(|(c, _)| c.len() == 16 && c.starts_with(part) && **c != code)
            .filter_map(|(c, t)| Some((u32::from_str_radix(&c[8..], 16).ok()?.abs_diff(at), c, t)))
            .collect();
        near.sort();
        near.into_iter()
            .take(n)
            .map(|(_, c, t)| {
                (
                    format!("{}_{}_{}_{}", &c[..4], &c[4..8], &c[8..12], &c[12..]),
                    t.clone(),
                )
            })
            .collect()
    }
}

/// What a download did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refresh {
    /// The list on disk is less than a day old, or a failed try was minutes ago: nothing asked.
    Fresh,
    /// Bambu's list is the version already held.
    Latest,
    /// A newer list was saved.
    Updated,
    /// Downloads are off (`ONLY3D_HMS_URL=off`).
    Off,
    /// It could not be downloaded; the lists on disk stay in use.
    Failed(String),
}

fn base_url() -> Option<String> {
    match std::env::var(URL_ENV) {
        Ok(v) if v.trim().eq_ignore_ascii_case("off") => None,
        Ok(v) if !v.trim().is_empty() => Some(v.trim().trim_end_matches('/').to_string()),
        _ => Some(HOST.to_string()),
    }
}

/// Whether a list may be downloaded at all.
pub fn downloads_on() -> bool {
    base_url().is_some()
}

fn fresh(path: &Path, within: Duration) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < within)
}

/// Downloads the list of printer model `dev` into `dir/hms_en_<dev>.json`, unless the one there
/// was checked within a day. Sends Bambu the model and the version held, nothing else. Blocks
/// for at most `timeout`; one download runs at a time.
pub fn refresh(dir: &Path, dev: &str, timeout: Duration) -> Refresh {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let dev = dev.to_ascii_uppercase();
    if !valid_dev(&dev) {
        return Refresh::Failed(format!("'{dev}' is not a printer model code"));
    }
    let Some(base) = base_url() else {
        return Refresh::Off;
    };
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir.join(format!("hms_en_{dev}.json"));
    let failed = dir.join(format!("hms_en_{dev}.failed"));
    if fresh(&path, FRESH) || fresh(&failed, RETRY) {
        return Refresh::Fresh;
    }
    let held = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|v| Table::parse(v).is_some());
    let ver = held.as_ref().map(version).unwrap_or(0);
    let outcome = download(
        &format!("{base}/query.php?lang=en&v={ver}&d={dev}"),
        timeout,
    )
    .and_then(|body| {
        let v: Value =
            serde_json::from_str(&body).map_err(|e| format!("Bambu's answer is not JSON: {e}"))?;
        match v.get("result").and_then(Value::as_i64) {
            Some(0) if Table::parse(&v).is_some() => {
                if held.is_some() && version(&v) <= ver {
                    return Ok(None);
                }
                Ok(Some(body))
            }
            Some(201) => Ok(None),
            r => Err(format!(
                "Bambu's answer has no code list (result {})",
                r.map(|x| x.to_string()).unwrap_or_else(|| "missing".into())
            )),
        }
    });
    let _ = std::fs::create_dir_all(dir);
    match outcome {
        Ok(Some(body)) => match write_atomic(&path, &body) {
            Ok(()) => {
                let _ = std::fs::remove_file(&failed);
                Refresh::Updated
            }
            Err(e) => Refresh::Failed(format!("could not save {}: {e}", path.display())),
        },
        Ok(None) => {
            // checked: the day starts again
            match &held {
                Some(_) => {
                    let _ = std::fs::File::options()
                        .write(true)
                        .open(&path)
                        .and_then(|f| f.set_modified(SystemTime::now()));
                }
                // "latest" for a list we don't hold: don't ask again for a while
                None => {
                    let _ = std::fs::write(&failed, "");
                }
            }
            Refresh::Latest
        }
        Err(e) => {
            let _ = std::fs::write(&failed, &e);
            Refresh::Failed(e)
        }
    }
}

fn write_atomic(path: &Path, body: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// GET `url`, at most 16 MB (the H2D's list is about 1 MB).
fn download(url: &str, timeout: Duration) -> Result<String, String> {
    use ureq::tls::{TlsConfig, TlsProvider};
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .tls_config(tls)
        .user_agent(concat!("only3d/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut res = agent
        .get(url)
        .header("accept", "application/json")
        .call()
        .map_err(|e| e.to_string())?;
    res.body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list(ver: &str, hms: &[(&str, &str)], errors: &[(&str, &str)]) -> Value {
        let rows = |r: &[(&str, &str)]| {
            r.iter()
                .map(|(c, t)| json!({"ecode": c, "intro": t}))
                .collect::<Vec<_>>()
        };
        json!({"result": 0, "t": 1, "ver": ver, "data": {"device_hms": {"ver": 1, "en": rows(hms)}, "device_error": {"ver": 1, "en": rows(errors)}}})
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("only3d-hms-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn codes_and_pages() {
        assert_eq!(ecode("0500_0600_0002_0014"), "0500060000020014");
        assert_eq!(ecode("0700_8011"), "07008011");
        assert_eq!(dev_of("0948AB1234567"), "094");
        assert_eq!(
            wiki_url("0500_0600_0002_0014", Some("094")),
            "https://e.bambulab.com/index.php?e=0500060000020014&d=094&s=device_hms&lang=en"
        );
        // a serial that isn't a model code never reaches the URL
        assert_eq!(
            wiki_url("0500_0600_0002_0014", Some("a&b")),
            "https://e.bambulab.com/index.php?e=0500060000020014&s=device_hms&lang=en"
        );
    }

    #[test]
    fn text_untitled_and_unlisted() {
        let dir = temp("lookup");
        let other = temp("lookup-other");
        // the H2D's list has the code with no text; an older copy elsewhere and another model's have more
        std::fs::write(
            dir.join("hms_en_094.json"),
            list(
                "202611010000",
                &[
                    ("0500060000020014", ""),
                    ("0500030000020020", "USB drive is full."),
                ],
                &[("07008011", "AMS filament ran out.")],
            )
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            other.join("hms_en_094.json"),
            list(
                "202503231214",
                &[
                    ("0500030000020020", "old wording"),
                    ("0C00010000010001", "Only in the old list."),
                ],
                &[],
            )
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join("hms_en_093.json"),
            list(
                "202508192303",
                &[
                    ("0500030000020020", "USB drive is full (H2S)."),
                    ("0300010000010007", "Heatbed problem."),
                ],
                &[],
            )
            .to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("hms_action_094.json"), "{}").unwrap();
        std::fs::write(dir.join("hms_en_bad.json"), "not json").unwrap();
        let db = Db::load(&[dir.clone(), other.clone()]);
        assert!(!db.is_empty() && db.has_model("094") && !db.has_model("239"));
        assert_eq!(
            db.lookup("0500_0300_0002_0020", Some("094")),
            Lookup::Text("USB drive is full.".into())
        );
        assert_eq!(
            db.lookup("0500_0300_0002_0020", Some("093")),
            Lookup::Text("USB drive is full (H2S).".into())
        );
        // another copy of the model's list, and another model's, fill what the newest lacks
        assert_eq!(
            db.lookup("0C00_0100_0001_0001", Some("094")),
            Lookup::Text("Only in the old list.".into())
        );
        assert_eq!(
            db.lookup("0300_0100_0001_0007", Some("094")),
            Lookup::Text("Heatbed problem.".into())
        );
        assert_eq!(
            db.lookup("0700_8011", None),
            Lookup::Text("AMS filament ran out.".into())
        );
        assert_eq!(
            db.lookup("0500_0600_0002_0014", Some("094")),
            Lookup::Untitled
        );
        assert_eq!(db.lookup("0500_0600_0002_0014", None), Lookup::Untitled);
        assert_eq!(
            db.lookup("0500_0600_0002_00FF", Some("094")),
            Lookup::Unlisted
        );
        assert!(Db::load(&[temp("lookup-none")]).is_empty());
        // the nearest described codes of the same part, from the model's own list
        assert_eq!(
            db.related("0500_0300_0002_0012", Some("094"), 2),
            vec![(
                "0500_0300_0002_0020".to_string(),
                "USB drive is full.".to_string()
            )]
        );
        assert!(
            db.related("0500_0600_0002_0014", Some("094"), 2).is_empty()
                && db.related("0700_8011", None, 2).is_empty()
        );
    }

    /// Serves `answers` in turn on 127.0.0.1 and returns the base URL and the request lines seen.
    fn serve(answers: Vec<String>) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for body in answers {
                let Ok((mut s, _)) = l.accept() else { return };
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                let _ = r.read_line(&mut first);
                let mut line = String::new();
                while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let _ = tx.send(first.trim().to_string());
                let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        (base, rx)
    }

    // one test for everything that sets ONLY3D_HMS_URL: the variable is the process's
    #[test]
    fn downloads_a_models_list_once_a_day() {
        let dir = temp("refresh");
        let path = dir.join("hms_en_094.json");
        let old = SystemTime::now() - Duration::from_secs(2 * 24 * 3600);
        let age = |p: &Path| {
            std::fs::File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(old)
                .unwrap()
        };
        let (base, seen) = serve(vec![
            list(
                "202611010000",
                &[("0500060000020014", "Camera cable loose.")],
                &[],
            )
            .to_string(),
            json!({"result": 201}).to_string(),
            "<html>busy</html>".to_string(),
        ]);

        std::env::set_var(URL_ENV, "off");
        assert!(!downloads_on());
        assert_eq!(refresh(&dir, "094", Duration::from_secs(5)), Refresh::Off);
        assert!(!path.exists());

        std::env::set_var(URL_ENV, &base);
        assert!(matches!(
            refresh(&dir, "../x", Duration::from_secs(5)),
            Refresh::Failed(_)
        ));
        // nothing held: asks with v=0 and saves the list
        assert_eq!(
            refresh(&dir, "094", Duration::from_secs(5)),
            Refresh::Updated
        );
        assert_eq!(
            seen.recv().unwrap(),
            "GET /query.php?lang=en&v=0&d=094 HTTP/1.1"
        );
        assert_eq!(
            Db::load(std::slice::from_ref(&dir)).lookup("0500_0600_0002_0014", Some("094")),
            Lookup::Text("Camera cable loose.".into())
        );
        // checked within the day: no request
        assert_eq!(refresh(&dir, "094", Duration::from_secs(5)), Refresh::Fresh);
        // a day on: asks with the version held; "latest" keeps the list and restarts the day
        age(&path);
        assert_eq!(
            refresh(&dir, "094", Duration::from_secs(5)),
            Refresh::Latest
        );
        assert_eq!(
            seen.recv().unwrap(),
            "GET /query.php?lang=en&v=202611010000&d=094 HTTP/1.1"
        );
        assert_eq!(refresh(&dir, "094", Duration::from_secs(5)), Refresh::Fresh);
        // an answer that is no list: the one held stays, and the next try waits
        age(&path);
        assert!(matches!(
            refresh(&dir, "094", Duration::from_secs(5)),
            Refresh::Failed(_)
        ));
        assert_eq!(refresh(&dir, "094", Duration::from_secs(5)), Refresh::Fresh);
        assert_eq!(
            Db::load(std::slice::from_ref(&dir)).lookup("0500_0600_0002_0014", None),
            Lookup::Text("Camera cable loose.".into())
        );
        assert!(seen.recv().is_ok() && seen.try_recv().is_err());
        std::env::remove_var(URL_ENV);
    }
}
