//! Live sessions. Every only3d window (and `only3d serve`) is a session with a short id, like
//! `k7m2`, shown on the window's agent link chip. It listens on its own local Unix-domain socket
//! (Windows 10 and later have them too, through `uds_windows`) and lists itself in
//! [`sessions_dir`]; the MCP server and CLI find it there and attach, so an agent's edits appear
//! on the user's screen as they happen and the agent sees what the user selected.
//!
//! The list is per user, whatever ONLY3D_HOME says: agents find the window the user is looking
//! at even when it runs with another profile. With several open, a client never guesses; it
//! asks which one (by id).
//!
//! Protocol: one JSON object per line.
//!   → {"id": 1, "tool": "add_object", "args": {...}, "actor": "agent", "client": "Codex"}
//!   ← {"id": 1, "ok": true, "text": "...", "data": {...}, "images": [{"png_base64": "...", "caption": "..."}]}
//!   ← {"id": 1, "ok": false, "error": {"code": "...", "message": "...", "hint": "..."}}
//! Besides the tools: `__session` (which session this is, without waiting for a busy one),
//! `__attach` (an agent binds to it for good: the window shows its name) and `__manifest`.
//!
//! While a call waits for the user's approval, its caller can take it back:
//!   → {"withdraw": 1, "reason": "cancelled by Codex"}
//! names the call's id and gets no line of its own: the call is answered `approval_withdrawn`
//! (or with what it did, when the user had already approved it). A connection that closes
//! withdraws whatever it was waiting for.

use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
pub use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
pub use uds_windows::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::approval::{gated_call, ApprovalRequest, Decision};
use crate::tools::{Actor, ImageOut, ToolError, ToolOutput};
use crate::Studio;

/// Where sessions list themselves (`<id>.json`, with `<id>.sock` beside it). Per user, not per
/// ONLY3D_HOME; ONLY3D_SESSIONS moves it (tests).
pub fn sessions_dir() -> PathBuf {
    match std::env::var_os("ONLY3D_SESSIONS").filter(|v| !v.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => std::env::home_dir().unwrap_or_default().join(".only3d").join("sessions"),
    }
}

/// ONLY3D_SOCKET: one fixed socket (tests, evals). A session served there isn't listed, and a
/// client attaches to that one or to none.
pub fn explicit_socket() -> Option<PathBuf> {
    std::env::var_os("ONLY3D_SOCKET").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn socket_for(id: &str) -> PathBuf {
    let p = sessions_dir().join(format!("{id}.sock"));
    // Unix socket paths are limited to ~104 bytes on macOS
    if p.as_os_str().len() < 100 {
        return p;
    }
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "user".into());
    if cfg!(unix) {
        PathBuf::from(format!("/tmp/only3d-{user}-{id}.sock"))
    } else {
        std::env::temp_dir().join(format!("only3d-{user}-{id}.sock"))
    }
}

/// Letters and digits that can't be mistaken for each other (no 0/o, 1/l/i).
const ID_CHARS: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";

fn new_id() -> String {
    use std::hash::BuildHasher;
    // RandomState is seeded randomly per process; the time keeps two in one process apart
    let mut h = std::collections::hash_map::RandomState::new().hash_one((std::process::id(), std::time::SystemTime::now()));
    (0..4)
        .map(|_| {
            let c = ID_CHARS[(h % ID_CHARS.len() as u64) as usize] as char;
            h /= ID_CHARS.len() as u64;
            c
        })
        .collect()
}

/// What a session writes to [`sessions_dir`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    /// "window" or "serve".
    pub kind: String,
    pub pid: u32,
    pub socket: PathBuf,
    pub started_ms: u64,
}

/// A session as a client sees it (from its record and its `__session` answer).
#[derive(Clone, Debug, Serialize)]
pub struct SessionInfo {
    pub id: String,
    pub kind: String,
    pub pid: u32,
    pub socket: PathBuf,
    /// The project's name; `None` while the session is too busy to say.
    pub title: Option<String>,
    pub path: Option<PathBuf>,
    pub objects: Option<usize>,
    /// The agents attached to it right now.
    pub agents: Vec<String>,
    /// Its ONLY3D_HOME (profile: printers, spools, settings).
    pub home: Option<PathBuf>,
    #[serde(skip)]
    pub started_ms: u64,
}

impl SessionInfo {
    /// `window k7m2 · bracket (3 objects)`.
    pub fn label(&self) -> String {
        let mut s = format!("{} {}", self.kind, self.id);
        if let Some(t) = &self.title {
            s.push_str(&format!(" · {t}"));
        }
        match self.objects {
            Some(1) => s.push_str(" (1 object)"),
            Some(n) => s.push_str(&format!(" ({n} objects)")),
            None => s.push_str(" (busy)"),
        }
        if !self.agents.is_empty() {
            s.push_str(&format!(", used by {}", self.agents.join(", ")));
        }
        s
    }

    fn fill(&mut self, v: &Value) {
        self.title = v.get("title").and_then(Value::as_str).map(str::to_string);
        self.path = v.get("path").and_then(Value::as_str).map(PathBuf::from);
        self.objects = v.get("objects").and_then(Value::as_u64).map(|n| n as usize);
        self.agents = v.get("agents").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        self.home = v.get("home").and_then(Value::as_str).map(PathBuf::from);
    }
}

/// Ask the session on `socket` who it is. `None` if nothing listens there; a session too busy
/// to answer within a couple of seconds comes back without its project details.
pub fn probe(socket: &Path) -> Option<Value> {
    let stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut w = stream.try_clone().ok()?;
    writeln!(w, "{}", json!({"id": 0, "tool": "__session"})).ok()?;
    let mut line = String::new();
    match BufReader::new(stream).read_line(&mut line) {
        Ok(n) if n > 0 => serde_json::from_str::<Value>(&line).ok().and_then(|v| v.get("data").cloned()).or(Some(Value::Null)),
        _ => Some(Value::Null),
    }
}

/// The open sessions, oldest first. Records of sessions that are gone (a crash, a kill) are
/// removed on the way.
pub fn list_sessions() -> Vec<SessionInfo> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir(sessions_dir()) else { return out };
    for e in dir.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Some(rec) = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<SessionRecord>(&t).ok()) else { continue };
        match probe(&rec.socket) {
            None => {
                // a session binds its socket before writing its record, so nothing listening
                // means it is gone
                let _ = std::fs::remove_file(&p);
                let _ = std::fs::remove_file(&rec.socket);
            }
            Some(v) => {
                let mut info = SessionInfo { id: rec.id, kind: rec.kind, pid: rec.pid, socket: rec.socket, title: None, path: None, objects: None, agents: Vec::new(), home: None, started_ms: rec.started_ms };
                info.fill(&v);
                out.push(info);
            }
        }
    }
    out.sort_by_key(|s| (s.started_ms, s.id.clone()));
    out
}

/// The session on an explicit socket (ONLY3D_SOCKET), if one listens there.
pub fn session_at(socket: &Path) -> Option<SessionInfo> {
    let v = probe(socket)?;
    let mut info = SessionInfo {
        id: v.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
        kind: v.get("kind").and_then(Value::as_str).unwrap_or("session").to_string(),
        pid: v.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32,
        socket: socket.to_path_buf(),
        title: None,
        path: None,
        objects: None,
        agents: Vec::new(),
        home: None,
        started_ms: 0,
    };
    info.fill(&v);
    Some(info)
}

/// Shared between a session's connections and its window: who it is and who is attached.
pub struct LiveMeta {
    pub id: String,
    pub kind: String,
    agents: Mutex<Vec<(u64, String)>>,
    next_conn: AtomicU64,
}

impl LiveMeta {
    fn new(kind: &str) -> LiveMeta {
        LiveMeta { id: new_id(), kind: kind.to_string(), agents: Mutex::new(Vec::new()), next_conn: AtomicU64::new(1) }
    }

    /// The agents attached right now (an agent app's MCP server stays attached until it exits).
    pub fn agents(&self) -> Vec<String> {
        let mut v: Vec<String> = self.agents.lock().map(|a| a.iter().map(|(_, n)| n.clone()).collect()).unwrap_or_default();
        v.dedup();
        v
    }

    fn info(&self, studio: &Mutex<Studio>) -> Value {
        let mut v = json!({"id": self.id, "kind": self.kind, "pid": std::process::id(), "home": crate::config_dir(), "agents": self.agents()});
        // never wait for a busy session: a client is only asking who we are
        if let Ok(s) = studio.try_lock() {
            v["title"] = json!(s.project.name);
            v["path"] = json!(s.project_path);
            v["objects"] = json!(s.project.objects.len());
            v["revision"] = json!(s.revision);
        }
        v
    }
}

/// A session being served: removes its record and socket when dropped.
pub struct Hosted {
    pub meta: Arc<LiveMeta>,
    pub socket: PathBuf,
    record: Option<PathBuf>,
}

impl Hosted {
    pub fn id(&self) -> &str {
        &self.meta.id
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        if let Some(r) = &self.record {
            let _ = std::fs::remove_file(r);
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

pub fn output_to_json(id: &Value, r: &Result<ToolOutput, ToolError>) -> Value {
    match r {
        Ok(o) => json!({
            "id": id, "ok": true, "text": o.text, "data": o.data,
            "images": o.images.iter().map(|i| json!({"png_base64": base64::engine::general_purpose::STANDARD.encode(&i.png), "caption": i.caption, "mime": i.mime})).collect::<Vec<_>>()
        }),
        Err(e) => json!({"id": id, "ok": false, "error": e}),
    }
}

pub fn json_to_output(v: &Value) -> Result<ToolOutput, ToolError> {
    if v.get("ok").and_then(|x| x.as_bool()) == Some(true) {
        let images = v
            .get("images")
            .and_then(|i| i.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|i| {
                        let png = base64::engine::general_purpose::STANDARD.decode(i.get("png_base64")?.as_str()?).ok()?;
                        Some(ImageOut { png, caption: i.get("caption").and_then(|c| c.as_str()).unwrap_or("").to_string(), mime: i.get("mime").and_then(|c| c.as_str()).unwrap_or("image/png").to_string() })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(ToolOutput { text: v.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string(), data: v.get("data").cloned().unwrap_or(Value::Null), images })
    } else {
        let e = v.get("error").cloned().unwrap_or(Value::Null);
        Err(serde_json::from_value(e.clone()).unwrap_or_else(|_| ToolError::new("live_error", e.to_string(), "")))
    }
}

/// Asks the user to approve an agent's request (see [`crate::approval`]); blocks until answered.
///
/// It watches `ApprovalRequest::withdrawal` while it waits and returns
/// [`Decision::Withdrawn`] soon after that is set, with the request taken off the screen.
pub type Approver = Arc<dyn Fn(ApprovalRequest) -> Decision + Send + Sync>;

/// Serve `studio` as a live session (`kind`: "window" or "serve") on its own socket and list it,
/// or on ONLY3D_SOCKET unlisted. Spawns a thread and returns at once; keep the [`Hosted`]: dropping
/// it takes the session off the list. `approver` (the window's dialog) answers gated printer
/// actions; without one (`only3d serve`) they are refused.
pub fn host(studio: Arc<Mutex<Studio>>, kind: &str, approver: Option<Approver>) -> std::io::Result<Hosted> {
    if let Some(path) = explicit_socket() {
        return host_at(studio, kind, approver, &path);
    }
    let meta = Arc::new(LiveMeta::new(kind));
    let dir = sessions_dir();
    std::fs::create_dir_all(&dir)?;
    let mut meta = meta;
    // ids are random; on the rare clash with a listed session, draw again
    for _ in 0..20 {
        if !dir.join(format!("{}.json", meta.id)).exists() {
            break;
        }
        meta = Arc::new(LiveMeta::new(kind));
    }
    let socket = socket_for(&meta.id);
    listen(studio, &socket, approver, meta.clone())?;
    let rec = SessionRecord { id: meta.id.clone(), kind: kind.to_string(), pid: std::process::id(), socket: socket.clone(), started_ms: crate::now_ms() as u64 };
    let path = dir.join(format!("{}.json", meta.id));
    // write then rename, so a client never reads half a record
    let tmp = dir.join(format!(".{}.json.tmp", meta.id));
    std::fs::write(&tmp, serde_json::to_vec(&rec).unwrap_or_default())?;
    std::fs::rename(&tmp, &path)?;
    Ok(Hosted { meta, socket, record: Some(path) })
}

/// Serve `studio` on the socket at `path` without listing it (ONLY3D_SOCKET, tests).
pub fn host_at(studio: Arc<Mutex<Studio>>, kind: &str, approver: Option<Approver>, path: &Path) -> std::io::Result<Hosted> {
    let meta = Arc::new(LiveMeta::new(kind));
    listen(studio, path, approver, meta.clone())?;
    Ok(Hosted { meta, socket: path.to_path_buf(), record: None })
}

fn listen(studio: Arc<Mutex<Studio>>, path: &Path, approver: Option<Approver>, meta: Arc<LiveMeta>) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    if path.exists() {
        // stale socket from a crashed session?
        if UnixStream::connect(path).is_ok() {
            return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, format!("another only3d session is live at {}", path.display())));
        }
        let _ = std::fs::remove_file(path);
    }
    let listener = UnixListener::bind(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    std::thread::Builder::new().name("only3d-live".into()).spawn(move || {
        for conn in listener.incoming().flatten() {
            let st = studio.clone();
            let ap = approver.clone();
            let m = meta.clone();
            std::thread::spawn(move || handle(st, conn, ap, m));
        }
    })?;
    Ok(())
}

fn handle(studio: Arc<Mutex<Studio>>, conn: UnixStream, approver: Option<Approver>, meta: Arc<LiveMeta>) {
    let mut w = match conn.try_clone() {
        Ok(w) => w,
        Err(_) => return,
    };
    let conn_id = meta.next_conn.fetch_add(1, Ordering::Relaxed);
    let board = match studio.lock() {
        Ok(s) => s.approvals.clone(),
        Err(_) => return,
    };
    // The connection is read on its own thread, so that a withdrawal, or the caller going
    // away, is seen while this one waits for the user's answer.
    let (tx, lines) = std::sync::mpsc::channel::<String>();
    let reader = {
        let board = board.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(conn).lines() {
                let Ok(line) = line else { break };
                if let Some((call, reason)) = withdrawal_line(&line) {
                    board.withdraw_call(conn_id, &call, &reason);
                } else if tx.send(line).is_err() {
                    break;
                }
            }
            board.conn_closed(conn_id, "whoever asked is no longer connected");
        })
    };
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(&line) {
            Ok(req) => {
                let id = req.get("id").cloned().unwrap_or(Value::Null);
                let tool = req.get("tool").and_then(|t| t.as_str()).unwrap_or("");
                let args = req.get("args").cloned().unwrap_or(json!({}));
                let actor: Actor = req.get("actor").cloned().and_then(|a| serde_json::from_value(a).ok()).unwrap_or(Actor::Agent);
                let requester = req.get("client").and_then(|c| c.as_str()).unwrap_or("an agent").to_string();
                if tool == "__session" {
                    let r = Ok(ToolOutput::text(format!("{} {}", meta.kind, meta.id)).with_data(meta.info(&studio)));
                    if writeln!(w, "{}", output_to_json(&id, &r)).is_err() {
                        break;
                    }
                    continue;
                }
                if tool == "__attach" {
                    if let Ok(mut a) = meta.agents.lock() {
                        a.retain(|(c, _)| *c != conn_id);
                        a.push((conn_id, requester.clone()));
                    }
                    if let Ok(mut s) = studio.lock() {
                        s.note(Actor::Agent, "agent_attached", &format!("{requester} is working in this window"), true);
                    }
                    let r = Ok(ToolOutput::text(format!("attached to {} {}", meta.kind, meta.id)).with_data(meta.info(&studio)));
                    if writeln!(w, "{}", output_to_json(&id, &r)).is_err() {
                        break;
                    }
                    continue;
                }
                // the lock is taken per tool call and never held while the user decides
                let mut call = |t: &str, a: Value| match studio.lock() {
                    Ok(mut s) => {
                        if t == "__manifest" {
                            Ok(ToolOutput::text("manifest").with_data(s.registry().manifest()))
                        } else {
                            s.call(t, a, actor)
                        }
                    }
                    Err(_) => Err(ToolError::new("session_poisoned", "the live session crashed", "restart only3d")),
                };
                // Everything arriving here comes from another program, whatever actor it claims:
                // the window's own actions never use the socket. So the gate always applies.
                let mut withdrawn: Option<String> = None;
                let mut approve = |mut r: ApprovalRequest| {
                    let Some(ask) = &approver else { return Decision::Unavailable };
                    let ticket = board.open(&mut r, Some((conn_id, &id)));
                    // taken back while its preflight ran: the user is never asked
                    let answer = if r.withdrawal.is_set() { Decision::Withdrawn } else { ask(r) };
                    // a withdrawal wins over an answer given in the same moment, so whoever
                    // withdrew it is never told "withdrawn" about something that then ran
                    match board.close(ticket) {
                        Some(why) => {
                            withdrawn = Some(why);
                            Decision::Withdrawn
                        }
                        None => answer,
                    }
                };
                let mut note = |what: &str, ok: bool| {
                    if let Ok(mut s) = studio.lock() {
                        s.note(Actor::User, "approval", what, ok);
                    }
                };
                // waiting calls must not hold the session lock (the window would stall)
                let r = match tool {
                    "wait_for_event" => match studio.lock() {
                        Ok(s) => {
                            let log = s.events.clone();
                            drop(s);
                            crate::events::wait_tool(&log, &args)
                        }
                        Err(_) => Err(ToolError::new("session_poisoned", "the live session crashed", "restart only3d")),
                    },
                    "printer_wait" => crate::printer::wait_unlocked(&studio, args, actor),
                    _ => gated_call(tool, args, &requester, &mut call, &mut approve, &mut note).map_err(|e| lapsed_in(e, &meta.id)),
                };
                board.call_done(conn_id, &id);
                let r = r.map_err(|e| crate::approval::with_reason(e, withdrawn.as_deref()));
                output_to_json(&id, &r)
            }
            Err(e) => json!({"id": null, "ok": false, "error": {"code": "bad_request", "message": e.to_string(), "hint": "send one JSON object per line"}}),
        };
        if writeln!(w, "{resp}").is_err() {
            break;
        }
    }
    // the caller is gone, or will be told so: stop reading, and forget what was kept for it
    let _ = w.shutdown(std::net::Shutdown::Both);
    let _ = reader.join();
    board.forget_conn(conn_id);
    let left: Vec<String> = match meta.agents.lock() {
        Ok(mut a) => {
            let gone = a.iter().filter(|(c, _)| *c == conn_id).map(|(_, n)| n.clone()).collect();
            a.retain(|(c, _)| *c != conn_id);
            gone
        }
        Err(_) => Vec::new(),
    };
    // an event, so the window redraws its agent link chip
    for name in left {
        if let Ok(s) = studio.lock() {
            s.events.push("agent_detached", Some(Actor::Agent), format!("{name} stopped working in this window"), json!({}));
        }
    }
}

/// A caller's line taking back the call it is waiting on: the call's id and why.
fn withdrawal_line(line: &str) -> Option<(Value, String)> {
    if !line.contains("\"withdraw\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("tool").is_some() {
        return None;
    }
    let call = v.get("withdraw")?.clone();
    Some((call, v.get("reason").and_then(Value::as_str).unwrap_or("withdrawn by whoever asked").to_string()))
}

/// A request nobody answered names the window it waited in: the user may have several (F-29).
fn lapsed_in(mut e: ToolError, window: &str) -> ToolError {
    if e.code == "approval_timeout" {
        e.message.push_str(&format!(" in only3d window {window}"));
    }
    e
}

/// How long [`LiveClient::call`] waits for the window's answer to `tool`: no limit of its own for
/// a call the user approves (the window ends an unanswered request itself, and the connection
/// ends if the window closes), a minute past its own timeout for a wait, and ten minutes for
/// anything else.
fn read_limit(tool: &str, args: &Value) -> Option<Duration> {
    if crate::approval::gate(tool, args).is_some() {
        return None;
    }
    let wait = match tool {
        "printer_wait" => args.get("timeout_s").and_then(Value::as_u64).unwrap_or(600).min(3600),
        "wait_for_event" => args.get("timeout_s").and_then(Value::as_u64).unwrap_or(120).min(1800),
        _ => 0,
    };
    Some(Duration::from_secs((wait + 60).max(600)))
}

/// Client side of the live socket.
pub struct LiveClient {
    stream: UnixStream,
    /// The window's lines, read on a thread of their own; `None` when the connection ended.
    /// Waiting on this, not on the socket, is what lets a call look around while it waits:
    /// read timeouts aren't dependable on Windows' Unix sockets.
    lines: std::sync::mpsc::Receiver<Option<String>>,
    next_id: u64,
    /// Shown to the user in approval requests (e.g. the MCP client's name).
    pub client: Option<String>,
}

impl Drop for LiveClient {
    fn drop(&mut self) {
        // ends the reading thread, and tells the window we are gone
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

impl LiveClient {
    pub fn connect(path: &Path) -> Option<LiveClient> {
        let stream = UnixStream::connect(path).ok()?;
        let reader = BufReader::new(stream.try_clone().ok()?);
        let (tx, lines) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("only3d-live-client".into())
            .spawn(move || {
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    if tx.send(Some(line)).is_err() {
                        return;
                    }
                }
                let _ = tx.send(None);
            })
            .ok()?;
        Some(LiveClient { stream, lines, next_id: 1, client: None })
    }

    pub fn call(&mut self, tool: &str, args: Value, actor: Actor) -> Result<ToolOutput, ToolError> {
        self.call_watched(tool, args, actor, None)
    }

    /// [`call`](Self::call), looking at `abandoned` a few times a second while the answer is
    /// awaited. Once it gives a reason, the window is told that the call is withdrawn: a request
    /// waiting for the user's approval is taken off their screen and the answer is
    /// `approval_withdrawn`. An approval the user had already given still counts, and the answer
    /// then says what was done.
    pub fn call_watched(&mut self, tool: &str, args: Value, actor: Actor, mut abandoned: Option<&mut dyn FnMut() -> Option<String>>) -> Result<ToolOutput, ToolError> {
        use std::sync::mpsc::RecvTimeoutError;
        let gone = |e: &str| ToolError::new("live_disconnected", e, "the only3d window was closed");
        let id = self.next_id;
        self.next_id += 1;
        // a call the user approves waits for the window's answer, never giving up before it (an
        // answer given up on was reported as "nothing was done"); a wait waits as long as it asks
        let deadline = read_limit(tool, &args).map(|d| Instant::now() + d);
        let req = json!({"id": id, "tool": tool, "args": args, "actor": actor, "client": self.client});
        writeln!(self.stream, "{req}").map_err(|e| gone(&e.to_string()))?;
        loop {
            let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            let wait = match (&abandoned, left) {
                (Some(_), Some(l)) => l.min(WATCH_EVERY),
                (Some(_), None) => WATCH_EVERY,
                (None, Some(l)) => l,
                // no limit: wake now and then only to go on waiting
                (None, None) => Duration::from_secs(3600),
            };
            match self.lines.recv_timeout(wait) {
                Ok(Some(line)) => {
                    let v: Value = serde_json::from_str(&line).map_err(|e| ToolError::new("live_protocol", e.to_string(), ""))?;
                    // only the answer to this call: a line left over from an earlier one is skipped
                    if v.get("id") == Some(&json!(id)) {
                        return json_to_output(&v);
                    }
                }
                Ok(None) | Err(RecvTimeoutError::Disconnected) => return Err(gone("connection closed")),
                Err(RecvTimeoutError::Timeout) => {
                    if left.is_some_and(|l| l.is_zero()) {
                        return Err(gone("the window didn't answer in time"));
                    }
                    if let Some(reason) = abandoned.as_mut().and_then(|f| f()) {
                        // said once; the answer still comes on this connection
                        abandoned = None;
                        writeln!(self.stream, "{}", json!({"withdraw": id, "reason": reason})).map_err(|e| gone(&e.to_string()))?;
                    }
                }
            }
        }
    }
}

/// How often a watched call looks whether its caller gave up.
const WATCH_EVERY: Duration = Duration::from_millis(150);

#[cfg(test)]
mod tests {
    use super::*;

    /// A call waiting for the user's approval doesn't give up before the window answers, and a
    /// `printer_wait` of up to an hour isn't cut off after ten minutes.
    #[test]
    fn a_call_the_user_approves_waits_for_them() {
        assert_eq!(read_limit("print", &json!({"confirm": true})), None);
        assert_eq!(read_limit("printer_control", &json!({"action": "stop"})), None);
        assert_eq!(read_limit("print", &json!({})), Some(Duration::from_secs(600)), "the dry run isn't approved");
        assert_eq!(read_limit("printer_wait", &json!({"timeout_s": 3000})), Some(Duration::from_secs(3060)));
        assert_eq!(read_limit("wait_for_event", &json!({})), Some(Duration::from_secs(600)));
    }

    /// A session on a socket of its own whose "user" never answers: the approver waits until the
    /// request is withdrawn, as the window's dialog does. `asked` counts the requests shown.
    fn unanswered(tag: &str) -> (Hosted, Arc<Mutex<Studio>>, Arc<AtomicU64>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("o3d-wd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let studio = Arc::new(Mutex::new(Studio::new()));
        let asked = Arc::new(AtomicU64::new(0));
        let n = asked.clone();
        let approver: Approver = Arc::new(move |r: ApprovalRequest| {
            n.fetch_add(1, Ordering::SeqCst);
            let t0 = Instant::now();
            while !r.withdrawal.is_set() {
                assert!(t0.elapsed() < Duration::from_secs(30), "never withdrawn");
                std::thread::sleep(Duration::from_millis(10));
            }
            Decision::Withdrawn
        });
        let hosted = host_at(studio.clone(), "window", Some(approver), &dir.join("s.sock")).unwrap();
        (hosted, studio, asked, dir)
    }

    fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
        let t0 = Instant::now();
        while !ok() {
            assert!(t0.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn stop() -> Value {
        json!({"action": "stop"})
    }

    /// The caller gives up while the user is being asked: the request leaves the screen, the
    /// call says it was withdrawn and why, and nothing was sent to the printer.
    #[test]
    fn a_caller_that_gives_up_withdraws_its_request() {
        let (hosted, studio, asked, dir) = unanswered("cancel");
        let board = studio.lock().unwrap().approvals.clone();
        let mut c = LiveClient::connect(&hosted.socket).unwrap();
        c.client = Some("claude-code".into());
        let mut polls = 0;
        // gives up only once the request is on the user's screen
        let mut abandoned = || {
            polls += 1;
            (!board.list().is_empty()).then(|| "claude-code cancelled the call".to_string())
        };
        let e = c.call_watched("printer_control", stop(), Actor::Agent, Some(&mut abandoned)).unwrap_err();
        assert_eq!(e.code, "approval_withdrawn", "{e:?}");
        assert!(e.message.contains("Stop the running print") && e.message.ends_with(": claude-code cancelled the call"), "{e:?}");
        assert!(polls >= 1);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert!(board.list().is_empty());
        let s = studio.lock().unwrap();
        assert!(s.journal.iter().any(|j| j.summary.starts_with("withdrawn before an answer (asked by claude-code)")), "the journal says what became of it");
        drop(s);
        // the connection is as good as before
        assert!(c.call("describe", json!({}), Actor::Agent).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A caller that gives up before its request is even shown (the preflight still runs):
    /// the user is never asked.
    #[test]
    fn giving_up_before_the_request_is_shown_never_asks_the_user() {
        let (hosted, studio, asked, dir) = unanswered("early");
        // connected and answered once, so the connection is being read
        let mut w = UnixStream::connect(&hosted.socket).unwrap();
        let mut r = BufReader::new(w.try_clone().unwrap());
        writeln!(w, "{}", json!({"id": 1, "tool": "__session"})).unwrap();
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        // hold the session so the call can't get past its preflight yet
        let held = studio.lock().unwrap();
        writeln!(w, "{}", json!({"id": 5, "tool": "printer_control", "args": stop()})).unwrap();
        writeln!(w, "{}", json!({"withdraw": 5, "reason": "changed its mind"})).unwrap();
        // (not a fixed pause: on a busy machine the withdrawal was sometimes read only after
        // the request had been shown)
        let board = held.approvals.clone();
        wait_until("the withdrawal has arrived", || board.keeps_a_withdrawal());
        drop(held);
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!((&v["id"], &v["error"]["code"]), (&json!(5), &json!("approval_withdrawn")), "{v}");
        assert!(v["error"]["message"].as_str().unwrap().ends_with(": changed its mind"), "{v}");
        assert_eq!(asked.load(Ordering::SeqCst), 0, "nothing was shown");
        // the withdrawal was for that call only: the next one asks as usual
        writeln!(w, "{}", json!({"id": 6, "tool": "printer_control", "args": stop()})).unwrap();
        wait_until("the next request is shown", || asked.load(Ordering::SeqCst) == 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A caller that goes away (its app closed, `only3d call` was interrupted) leaves no
    /// request behind for the user to approve by accident.
    #[test]
    fn a_caller_that_disconnects_withdraws_its_request() {
        let (hosted, studio, asked, dir) = unanswered("gone");
        let board = studio.lock().unwrap().approvals.clone();
        let mut w = UnixStream::connect(&hosted.socket).unwrap();
        writeln!(w, "{}", json!({"id": 1, "tool": "printer_control", "args": stop(), "client": "only3d call"})).unwrap();
        wait_until("the request is shown", || board.list().len() == 1);
        drop(w);
        wait_until("the request is withdrawn", || board.list().is_empty());
        wait_until("the journal says so", || studio.lock().unwrap().journal.iter().any(|j| j.summary.starts_with("withdrawn before an answer (asked by only3d call)")));
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `approvals`, called on another connection while a request waits: it lists the request and
    /// takes it back, and the waiting call is told who did.
    #[test]
    fn another_connection_lists_and_withdraws_a_waiting_request() {
        let (hosted, studio, _asked, dir) = unanswered("tool");
        let board = studio.lock().unwrap().approvals.clone();
        let socket = hosted.socket.clone();
        let waiting = std::thread::spawn(move || {
            let mut c = LiveClient::connect(&socket).unwrap();
            c.client = Some("codex".into());
            c.call("printer_file", json!({"action": "delete", "path": "/x.3mf", "confirm": true}), Actor::Agent)
        });
        wait_until("the request is shown", || board.list().len() == 1);
        let mut side = LiveClient::connect(&hosted.socket).unwrap();
        let listed = side.call("approvals", json!({}), Actor::Agent).unwrap();
        assert!(listed.text.contains("Delete '/x.3mf' from the printer (asked by codex"), "{}", listed.text);
        let id = listed.data["waiting"][0]["id"].clone();
        let gone = side.call("approvals", json!({"action": "withdraw", "id": id, "reason": "wrong file"}), Actor::Agent).unwrap();
        assert_eq!(gone.data["withdrawn"][0]["id"], id);
        let e = waiting.join().unwrap().unwrap_err();
        assert_eq!(e.code, "approval_withdrawn");
        assert!(e.message.ends_with(": withdrawn by an agent (wrong file)"), "{e:?}");
        assert!(side.call("approvals", json!({}), Actor::Agent).unwrap().text.contains("No approval request is waiting"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_line_that_takes_a_call_back_is_a_withdrawal() {
        assert_eq!(withdrawal_line(r#"{"withdraw": 3, "reason": "x"}"#), Some((json!(3), "x".to_string())));
        assert_eq!(withdrawal_line(r#"{"withdraw": 3}"#).unwrap().0, json!(3));
        // a tool call that happens to carry the word is a tool call
        assert_eq!(withdrawal_line(r#"{"id": 1, "tool": "approvals", "args": {"action": "withdraw"}}"#), None);
        assert_eq!(withdrawal_line(r#"{"id": 1, "tool": "set_params", "withdraw": 1}"#), None);
        assert_eq!(withdrawal_line("not json \"withdraw\""), None);
    }

    /// F-29: a request nobody answered says so, and names the window it waited in. Driven with
    /// a stand-in for the tools, so no printer is reached.
    #[test]
    fn a_lapsed_approval_names_its_window() {
        let mut asked = 0;
        let mut call = |_: &str, _: Value| Ok(ToolOutput::text("idle"));
        let e = gated_call("printer_control", json!({"action": "stop"}), "an agent", &mut call, &mut |_| {
            asked += 1;
            Decision::TimedOut
        }, &mut |_, _| {})
        .unwrap_err();
        let e = lapsed_in(e, "k7m2");
        assert_eq!(e.code, "approval_timeout");
        assert!(e.message.contains("not done") && e.message.contains(&crate::approval::wait_text()) && e.message.ends_with("in only3d window k7m2"), "{e:?}");
        assert!(e.hint.contains("ask whether they still want it"), "{e:?}");
        assert_eq!(asked, 1, "the user was asked once");
        // other errors are left as they are
        assert_eq!(lapsed_in(ToolError::new("denied_by_user", "no", ""), "k7m2").message, "no");
    }
}
