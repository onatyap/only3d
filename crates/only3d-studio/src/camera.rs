//! The chamber camera's RTSPS stream (X1 and H2 series, port 322), read through ffmpeg.
//!
//! A live view is one RTSPS session: one ffmpeg process stays connected and writes a JPEG a
//! second to its stdout, and whoever wants a picture reads the newest one ([`LiveView`]). A
//! viewer that opens a new session for every frame (as only3d did up to 0.3.0, F-57) is
//! suspected of taking the printer's live-view service down.
//!
//! A session is always closed the way ffmpeg's `q` key closes it, which sends the RTSP TEARDOWN.
//! ffmpeg is only killed when it has not gone [`TEARDOWN`] after being asked.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use only3d_bambu::camera::RTSPS_PORT;
use only3d_bambu::PrinterConfig;

use crate::tools::ToolError;

/// How long ffmpeg gets to close its session after being asked, before it is killed.
pub(crate) const TEARDOWN: Duration = Duration::from_secs(4);
/// A live view that has sent no picture for this long is closed.
const STALL: Duration = Duration::from_secs(15);
/// How long a snapshot waits for an open live view's next picture.
const FRESH_WAIT: Duration = Duration::from_secs(10);
/// A live view's picture this recent is good as a snapshot.
const FRESH: Duration = Duration::from_secs(5);
/// What the printer puts in `ipcam.rtsp_url` while it isn't serving the stream.
const DISABLED: &str = "disable";

pub(crate) fn ffmpeg() -> Result<PathBuf, ToolError> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let on_path = || std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(exe)).find(|f| f.is_file()));
    ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"].into_iter().map(PathBuf::from).find(|p| p.exists()).or_else(on_path).ok_or_else(|| ToolError::new("ffmpeg_missing", "the H2D camera is an RTSPS H.264 stream and decoding it needs ffmpeg", "brew install ffmpeg"))
}

/// ffmpeg's arguments up to and including the stream.
pub(crate) fn input_args(url: &str) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-rtsp_transport", "tcp", "-tls_verify", "0", "-timeout", "8000000", "-i"].map(String::from).to_vec();
    a.push(url.to_string());
    a
}

/// ffmpeg's arguments for a live view: a JPEG a second on stdout until it is told to stop.
fn live_args(url: &str) -> Vec<String> {
    let mut a = input_args(url);
    a.extend(["-an", "-vf", "fps=1", "-f", "image2pipe", "-c:v", "mjpeg", "-q:v", "3", "-flush_packets", "1", "pipe:1"].map(String::from));
    a
}

/// Stop an ffmpeg that was started with a piped stdin: ask it to quit (it then closes its RTSP
/// session with a TEARDOWN) and kill it only when it hasn't gone after [`TEARDOWN`]. Says
/// whether it went by itself.
pub(crate) fn stop(child: &mut Child) -> bool {
    // ffmpeg reads `q` from stdin as its quit key; the pipe stays open until it has gone
    let stdin = child.stdin.take().and_then(|mut i| i.write_all(b"q\n").and_then(|_| i.flush()).ok().map(|_| i));
    let deadline = Instant::now() + TEARDOWN;
    let clean = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if stdin.is_some() && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    drop(stdin);
    clean
}

// ---------------------------------------------------------------------------------------------
// What the printer says about its live view

fn reported() -> &'static Mutex<BTreeMap<String, String>> {
    static R: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    &R
}

/// Remember `ipcam.rtsp_url` from a printer's status report (`None`: no longer known, e.g.
/// after the connection dropped).
pub(crate) fn note_rtsp_url(printer: &str, url: Option<&str>) {
    let mut g = reported().lock().unwrap();
    match url {
        Some(u) => {
            if g.get(printer).map(String::as_str) != Some(u) {
                g.insert(printer.to_string(), u.to_string());
            }
        }
        None => {
            g.remove(printer);
        }
    }
}

/// The error to return instead of connecting, while the printer's own status says it isn't
/// serving the live view. Only what a connected printer reports counts; without a status
/// the camera is tried.
pub(crate) fn refused_by_printer(printer: &str) -> Option<ToolError> {
    let off = reported().lock().unwrap().get(printer).is_some_and(|u| u.eq_ignore_ascii_case(DISABLED));
    off.then(|| {
        ToolError::new(
            "camera_off",
            format!("'{printer}' reports that it isn't serving its live view (ipcam.rtsp_url is \"{DISABLED}\"), so only3d doesn't try to connect to the camera"),
            "turn on \"LAN Only Liveview\" on the printer (Settings → Network). If it is on, the printer's live-view service is down: a restart of the printer brings it back, and printing works without it",
        )
    })
}

// ---------------------------------------------------------------------------------------------
// One viewer at a time

/// The printer serves one RTSPS viewer at a time: every only3d process (GUI live view, CLI,
/// MCP) takes this lock before it connects and holds it while its session is open.
pub(crate) fn lock(cfg: &PrinterConfig) -> Result<std::fs::File, ToolError> {
    let id: String = cfg.serial.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let path = crate::config_dir().join(if id.is_empty() { "camera.lock".to_string() } else { format!("camera-{id}.lock") });
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| ToolError::new("camera_failed", format!("camera lock {}: {e}", path.display()), ""))?;
    let waited = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(std::fs::TryLockError::WouldBlock) if waited.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => {
                return Err(ToolError::new(
                    "camera_busy",
                    format!("another only3d process has been using the camera of '{}' for 20 s, most likely a window showing its live view", cfg.name),
                    "take the picture through that window (its session reuses the live view), or hide its Camera section and try again",
                ))
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The session

#[derive(Default)]
struct State {
    seq: u64,
    frame: Option<Arc<Vec<u8>>>,
    at: Option<Instant>,
    /// Why the session is over (ffmpeg's last words, or "closed").
    ended: Option<String>,
}

/// What a session holds while it is open: the viewer lock and the port that carries the
/// stream through a remote route.
type Held = (Option<std::fs::File>, Option<only3d_bambu::route::LocalForward>);

/// A picture and its number in the session.
type Numbered = (u64, Arc<Vec<u8>>);

struct Session {
    printer: String,
    started: Instant,
    state: Mutex<State>,
    fresh: Condvar,
    child: Mutex<Option<Child>>,
    held: Mutex<Option<Held>>,
}

impl Session {
    /// Start `program` and read JPEGs from its stdout until it ends.
    fn start(printer: &str, program: &std::path::Path, args: &[String], secret: &str, held: Held) -> Result<Arc<Session>, ToolError> {
        let mut child = only3d_model::proc::command(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| ToolError::new("ffmpeg_failed", e.to_string(), ""))?;
        let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let s = Arc::new(Session { printer: printer.to_string(), started: Instant::now(), state: Mutex::new(State::default()), fresh: Condvar::new(), child: Mutex::new(Some(child)), held: Mutex::new(Some(held)) });
        let (me, secret) = (s.clone(), secret.to_string());
        std::thread::Builder::new()
            .name("camera-session".into())
            .spawn(move || {
                let words = std::thread::spawn(move || {
                    let mut e = Vec::new();
                    let _ = err.read_to_end(&mut e);
                    e
                });
                let (mut buf, mut chunk) = (Vec::new(), vec![0u8; 64 * 1024]);
                while let Ok(n) = out.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    while let Some(jpg) = take_jpeg(&mut buf) {
                        let mut g = me.state.lock().unwrap();
                        g.seq += 1;
                        g.frame = Some(Arc::new(jpg));
                        g.at = Some(Instant::now());
                        me.fresh.notify_all();
                    }
                }
                // the stream is over: ffmpeg went by itself, or `close` is taking it down
                let child = me.child.lock().unwrap().take();
                if let Some(mut c) = child {
                    let _ = c.wait();
                }
                let said = String::from_utf8_lossy(&words.join().unwrap_or_default()).to_string();
                let said = if secret.is_empty() { said } else { said.replace(&secret, "********") };
                let said = said.lines().filter(|l| !l.trim().is_empty()).take(3).collect::<Vec<_>>().join(" | ");
                me.finish(if said.is_empty() { "the camera stream ended".into() } else { said });
            })
            .map_err(|e| ToolError::new("camera_failed", e.to_string(), ""))?;
        Ok(s)
    }

    fn finish(&self, why: String) {
        *self.held.lock().unwrap() = None;
        let mut g = self.state.lock().unwrap();
        g.ended.get_or_insert(why);
        self.fresh.notify_all();
    }

    fn ended(&self) -> bool {
        self.state.lock().unwrap().ended.is_some()
    }

    /// Close the RTSPS session (with a teardown) and release the viewer lock.
    fn close(&self) {
        self.state.lock().unwrap().ended.get_or_insert_with(|| "the live view was closed".into());
        let child = self.child.lock().unwrap().take();
        if let Some(mut c) = child {
            stop(&mut c);
        }
        self.finish("the live view was closed".into());
    }

    /// The newest picture after `seen`, waiting up to `wait` for it: `Ok(None)` when none
    /// came in that time.
    fn frame_after(&self, seen: u64, wait: Duration) -> Result<Option<Numbered>, ToolError> {
        let deadline = Instant::now() + wait;
        let mut g = self.state.lock().unwrap();
        loop {
            if g.seq > seen {
                if let Some(f) = &g.frame {
                    return Ok(Some((g.seq, f.clone())));
                }
            }
            if let Some(why) = &g.ended {
                return Err(ToolError::new("camera_failed", why.clone(), "check that the chamber camera is on"));
            }
            let quiet = g.at.unwrap_or(self.started).elapsed();
            if quiet > STALL {
                drop(g);
                self.close();
                return Err(ToolError::new("camera_timeout", format!("the chamber camera sent no picture for {} s", quiet.as_secs()), "check that the camera is on and LAN Only Liveview is enabled; the printer may be busy with another viewer (Bambu Studio, Handy)"));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            g = self.fresh.wait_timeout(g, left.min(Duration::from_secs(1))).unwrap().0;
        }
    }
}

/// The live view open in this process, if any.
fn open_session() -> &'static Mutex<Option<Arc<Session>>> {
    static S: Mutex<Option<Arc<Session>>> = Mutex::new(None);
    &S
}

/// The session open for `printer` in this process, if it is still running.
fn current(printer: &str) -> Option<Arc<Session>> {
    let mut g = open_session().lock().unwrap();
    if g.as_ref().is_some_and(|s| s.ended()) {
        *g = None;
    }
    g.clone().filter(|s| s.printer == printer)
}

/// A snapshot from the live view this process has open for `printer`, so that a photo never
/// opens a second session next to it. `None` when no live view is open.
pub(crate) fn live_snapshot(printer: &str) -> Option<Result<Vec<u8>, ToolError>> {
    let s = current(printer)?;
    let (seq, at) = {
        let g = s.state.lock().unwrap();
        (g.seq, g.at)
    };
    // the newest picture when it is recent, else the next one
    let seen = if at.is_some_and(|t| t.elapsed() < FRESH) { seq.saturating_sub(1) } else { seq };
    Some(match s.frame_after(seen, FRESH_WAIT) {
        Ok(Some((_, f))) => Ok(f.to_vec()),
        Ok(None) => Err(ToolError::new("camera_timeout", format!("the live view of '{printer}' sent no new picture within {} s", FRESH_WAIT.as_secs()), "try again in a moment")),
        Err(e) => Err(e),
    })
}

/// Close the live view this process has open, with a teardown (the window calls it on quit).
pub fn close_live_view() {
    let s = open_session().lock().unwrap().take();
    if let Some(s) = s {
        s.close();
    }
}

/// One open RTSPS session to a printer's chamber camera. Dropping it closes the session.
pub struct LiveView {
    session: Arc<Session>,
    seen: u64,
}

impl LiveView {
    /// Open the live view of the named (or default) printer. `camera_no_stream` means the
    /// printer has no RTSPS stream to stay connected to (P1 and A1 series): take single
    /// pictures with [`crate::printer::camera_jpeg`] instead.
    pub fn open(name: Option<&str>) -> Result<LiveView, ToolError> {
        let cfg = crate::printer::pick_printer(name)?;
        if let Some(e) = refused_by_printer(&cfg.name) {
            return Err(e);
        }
        if let Some(session) = current(&cfg.name) {
            return Ok(LiveView { session, seen: 0 });
        }
        let Ok((_, route)) = only3d_bambu::route::dial(&cfg, RTSPS_PORT, Duration::from_secs(2)) else {
            return Err(ToolError::new("camera_no_stream", format!("'{}' doesn't answer on its RTSPS camera port {RTSPS_PORT}", cfg.name), "on the X1 and H2 series, turn on \"LAN Only Liveview\" on the printer (Settings → Network)"));
        };
        let ffmpeg = ffmpeg()?;
        let lock = lock(&cfg)?;
        // ffmpeg can't use the remote route's proxy: it gets a port on this computer that does
        let forward = match route {
            only3d_bambu::Route::Proxy => Some(only3d_bambu::route::forward_local(&cfg, RTSPS_PORT, Duration::from_secs(10)).map_err(crate::printer::bambu_err)?),
            only3d_bambu::Route::Direct => None,
        };
        let stream = forward.as_ref().map(|f| f.addr.to_string()).unwrap_or_else(|| only3d_bambu::route::host_port(&cfg.host, RTSPS_PORT));
        let url = format!("rtsps://bblp:{}@{stream}/streaming/live/1", cfg.access_code);
        let session = Session::start(&cfg.name, &ffmpeg, &live_args(&url), &cfg.access_code, (Some(lock), forward))?;
        let old = open_session().lock().unwrap().replace(session.clone());
        if let Some(old) = old {
            old.close();
        }
        Ok(LiveView { session, seen: 0 })
    }

    /// The printer this live view shows.
    pub fn printer(&self) -> &str {
        &self.session.printer
    }

    /// The next picture (a JPEG), waiting up to `wait` for it; `Ok(None)` when none came in
    /// that time. An error means the session is over: it ended, or sent nothing for 15 s and
    /// was closed.
    pub fn next_frame(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, ToolError> {
        Ok(self.session.frame_after(self.seen, wait)?.map(|(seq, f)| {
            self.seen = seq;
            f.to_vec()
        }))
    }
}

impl Drop for LiveView {
    fn drop(&mut self) {
        let mut g = open_session().lock().unwrap();
        if g.as_ref().is_some_and(|s| Arc::ptr_eq(s, &self.session)) {
            *g = None;
        }
        drop(g);
        self.session.close();
    }
}

// ---------------------------------------------------------------------------------------------
// Splitting ffmpeg's output into pictures

/// Take the first complete JPEG off the front of `buf` (ffmpeg writes them back to back).
/// `None` until one is complete.
fn take_jpeg(buf: &mut Vec<u8>) -> Option<Vec<u8>> {
    // drop anything before a start-of-image marker
    let start = buf.windows(2).position(|w| w == [0xFF, 0xD8]);
    match start {
        Some(0) => {}
        Some(n) => {
            buf.drain(..n);
        }
        None => {
            let keep = usize::from(buf.last() == Some(&0xFF));
            buf.drain(..buf.len() - keep);
            return None;
        }
    }
    let end = jpeg_end(buf)?;
    let rest = buf.split_off(end);
    Some(std::mem::replace(buf, rest))
}

/// The length of the JPEG at the start of `b` (which begins with FF D8), when all of it is
/// there. Walks the segments, so an FF D9 inside a header segment doesn't end the picture.
fn jpeg_end(b: &[u8]) -> Option<usize> {
    let mut i = 2;
    loop {
        // a marker: FF (any number of them), then its code
        if *b.get(i)? != 0xFF {
            // not a marker where one belongs: resynchronise on the next FF
            i += b[i..].iter().position(|&x| x == 0xFF)?;
            continue;
        }
        let code = *b.get(i + 1)?;
        match code {
            0xFF => i += 1,
            0xD9 => return Some(i + 2),
            // markers without a length: stuffed bytes, restarts, start-of-image, TEM
            0x00 | 0x01 | 0xD0..=0xD8 => i += 2,
            _ => {
                let len = u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]) as usize;
                i += 2 + len.max(2);
                if code == 0xDA {
                    // the scan: runs to the next marker that isn't a stuffed byte or a restart
                    loop {
                        i += b.get(i..)?.iter().position(|&x| x == 0xFF)?;
                        match *b.get(i + 1)? {
                            0x00 | 0xD0..=0xD7 => i += 2,
                            0xFF => i += 1,
                            _ => break,
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small but well-formed JPEG: a header segment that holds FF D9, then a scan with a
    /// stuffed FF and a restart marker.
    fn jpeg(tag: u8) -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x06, 0xFF, 0xD9, tag, 0x00];
        j.extend([0xFF, 0xDA, 0x00, 0x04, 0x01, 0x02, 0x11, 0xFF, 0x00, 0x22, 0xFF, 0xD0, 0x33, tag, 0xFF, 0xD9]);
        j
    }

    #[test]
    fn splits_back_to_back_jpegs_however_they_arrive() {
        let (a, b) = (jpeg(1), jpeg(2));
        let mut all = vec![0x00, 0x13];
        all.extend(&a);
        all.extend(&b);
        all.extend(&a[..7]);
        for step in [1, 3, 7, all.len()] {
            let (mut buf, mut got) = (Vec::new(), Vec::new());
            for chunk in all.chunks(step) {
                buf.extend_from_slice(chunk);
                while let Some(j) = take_jpeg(&mut buf) {
                    got.push(j);
                }
            }
            assert_eq!(got, vec![a.clone(), b.clone()], "in chunks of {step}");
            assert_eq!(buf, a[..7], "the unfinished picture stays in the buffer");
        }
    }

    #[test]
    fn a_printer_that_reports_its_live_view_off_is_not_connected_to() {
        assert!(refused_by_printer("cam-test").is_none(), "nothing reported: the camera is tried");
        note_rtsp_url("cam-test", Some("rtsps://192.168.1.20/streaming/live/1"));
        assert!(refused_by_printer("cam-test").is_none());
        note_rtsp_url("cam-test", Some("disable"));
        let e = refused_by_printer("cam-test").unwrap();
        assert_eq!(e.code, "camera_off");
        assert!(e.hint.contains("LAN Only Liveview") && e.hint.contains("restart"), "{}", e.hint);
        assert!(refused_by_printer("another").is_none());
        note_rtsp_url("cam-test", None);
        assert!(refused_by_printer("cam-test").is_none(), "the connection dropped: no longer known");
    }

    /// A stand-in for ffmpeg: writes a picture every 50 ms until it reads `q`, then says so.
    #[cfg(unix)]
    fn fake_ffmpeg(dir: &std::path::Path, on_q: &str) -> (PathBuf, Vec<String>) {
        let frame = dir.join("frame.jpg");
        std::fs::write(&frame, jpeg(7)).unwrap();
        let script = format!(
            "echo started >> {log}; (while :; do cat {frame}; sleep 0.05; done) & W=$!; while read -r k; do if [ \"$k\" = q ]; then {on_q} fi; done",
            log = dir.join("log").display(),
            frame = frame.display(),
        );
        (PathBuf::from("/bin/sh"), vec!["-c".into(), script])
    }

    #[cfg(unix)]
    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("o3d_camera_{tag}_{}_{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    fn log(dir: &std::path::Path) -> String {
        std::fs::read_to_string(dir.join("log")).unwrap_or_default()
    }

    #[cfg(unix)]
    #[test]
    fn a_live_view_is_one_process_and_is_asked_to_quit() {
        let dir = temp("quit");
        let quit = format!("kill $W; echo teardown >> {}; exit 0;", dir.join("log").display());
        let (sh, args) = fake_ffmpeg(&dir, &quit);
        let s = Session::start("fake", &sh, &args, "", (None, None)).unwrap();
        let mut seen = 0;
        for _ in 0..5 {
            let (seq, f) = s.frame_after(seen, Duration::from_secs(5)).unwrap().expect("a picture");
            assert!(seq > seen);
            assert_eq!(*f, jpeg(7));
            seen = seq;
        }
        assert_eq!(log(&dir), "started\n", "five pictures, one session");
        let t = Instant::now();
        s.close();
        assert!(t.elapsed() < TEARDOWN, "it went when asked, without being killed");
        assert_eq!(log(&dir), "started\nteardown\n");
        assert!(s.ended() && s.held.lock().unwrap().is_none());
        assert_eq!(s.frame_after(u64::MAX, Duration::from_secs(1)).unwrap_err().code, "camera_failed");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_session_that_ignores_the_request_is_killed_after_the_wait() {
        let dir = temp("deaf");
        let (sh, args) = fake_ffmpeg(&dir, "kill $W; sleep 60;");
        let s = Session::start("fake", &sh, &args, "", (None, None)).unwrap();
        s.frame_after(0, Duration::from_secs(5)).unwrap().expect("a picture");
        let t = Instant::now();
        s.close();
        assert!(t.elapsed() >= TEARDOWN && t.elapsed() < TEARDOWN + Duration::from_secs(3), "{:?}", t.elapsed());
        assert!(s.ended());
    }

    #[cfg(unix)]
    #[test]
    fn a_session_that_ends_by_itself_says_why() {
        let args = vec!["-c".to_string(), "echo 'rtsps://bblp:12345678@h:322: Connection refused' >&2; exit 1".to_string()];
        let s = Session::start("fake", std::path::Path::new("/bin/sh"), &args, "12345678", (None, None)).unwrap();
        let e = s.frame_after(0, Duration::from_secs(5)).unwrap_err();
        assert_eq!(e.code, "camera_failed");
        assert_eq!(e.message, "rtsps://bblp:********@h:322: Connection refused");
    }
}
