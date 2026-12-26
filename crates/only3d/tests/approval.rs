//! Agents cannot start, stop or delete things on a printer without the user's approval.
//! Each test runs the real binary with a throwaway ONLY3D_HOME (no printer configured), so
//! nothing ever reaches a machine: an approved call fails later with "no printer" instead.

use std::io::{BufRead, BufReader, Write};
use only3d_studio::live::UnixStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

fn home(tag: &str) -> std::path::PathBuf {
    let h = std::env::temp_dir().join(format!("osa-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&h).unwrap();
    h
}

struct Mcp {
    child: Child,
    out: BufReader<std::process::ChildStdout>,
}

impl Mcp {
    fn start(home: &std::path::Path, elicitation: bool) -> Mcp {
        Mcp::start_with(home, elicitation, None)
    }

    /// With `socket`: working in the live session there, as an agent's server does in a window.
    fn start_with(home: &std::path::Path, elicitation: bool, socket: Option<&std::path::Path>) -> Mcp {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_only3d"));
        match socket {
            Some(s) => cmd.arg("mcp").env("ONLY3D_SOCKET", s).env("ONLY3D_NO_WINDOW", "1"),
            None => cmd.args(["mcp", "--no-live"]),
        };
        let mut child = cmd
            .env("ONLY3D_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut m = Mcp { child, out };
        let caps = if elicitation { json!({"elicitation": {}}) } else { json!({}) };
        m.send(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": caps, "clientInfo": {"name": "approval-test", "version": "0"}}}));
        m.read();
        m
    }
    fn send(&mut self, v: Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{v}").unwrap();
        stdin.flush().unwrap();
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn call(&mut self, id: u64, tool: &str, args: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": args}}));
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn error_code(result: &Value) -> String {
    result.pointer("/result/structuredContent/error/code").and_then(Value::as_str).unwrap_or("").to_string()
}

#[test]
fn without_a_way_to_ask_the_user_the_answer_is_no() {
    let h = home("noask");
    let mut m = Mcp::start(&h, false);
    // the agent sets confirm itself: still refused
    m.call(1, "printer_skip_objects", json!({"object_ids": [1], "confirm": true}));
    let r = m.read();
    assert_eq!(error_code(&r), "approval_required", "{r}");
    // ungated tools are unaffected
    m.call(2, "describe", json!({}));
    assert_eq!(m.read()["result"]["isError"], false);
    let _ = std::fs::remove_dir_all(h);
}

#[test]
fn the_client_asks_its_user_and_their_answer_decides() {
    let h = home("ask");
    let mut m = Mcp::start(&h, true);

    // declined -> denied_by_user
    m.call(1, "printer_control", json!({"action": "stop"}));
    let ask = m.read();
    assert_eq!(ask["method"], "elicitation/create", "{ask}");
    assert!(ask["params"]["message"].as_str().unwrap().contains("approval-test wants to: Stop the running print"), "{ask}");
    m.send(json!({"jsonrpc": "2.0", "id": ask["id"], "result": {"action": "decline"}}));
    let r = m.read();
    assert_eq!(error_code(&r), "denied_by_user", "{r}");

    // accepted -> the call goes through (and fails only because no printer is configured)
    m.call(2, "printer_control", json!({"action": "stop"}));
    let ask = m.read();
    m.send(json!({"jsonrpc": "2.0", "id": ask["id"], "result": {"action": "accept", "content": {"approve": true}}}));
    let r = m.read();
    let code = error_code(&r);
    assert!(!code.is_empty() && code != "denied_by_user" && code != "approval_required" && code != "confirm_required", "approved stop should reach the printer layer, got {r}");
    let _ = std::fs::remove_dir_all(h);
}

#[test]
fn the_live_socket_gates_whatever_actor_a_caller_claims() {
    let h = home("live");
    let sock = h.join("live.sock");
    let mut serve = Command::new(env!("CARGO_BIN_EXE_only3d"))
        .arg("serve")
        .env("ONLY3D_HOME", &h)
        .env("ONLY3D_SOCKET", &sock)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let t0 = Instant::now();
    let stream = loop {
        if let Ok(s) = UnixStream::connect(&sock) {
            break s;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "only3d serve did not start");
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut w = stream.try_clone().unwrap();
    let mut r = BufReader::new(stream);
    // a program pretending to be the user, asking to delete a printer file
    writeln!(w, "{}", json!({"id": 1, "tool": "printer_file", "args": {"action": "delete", "path": "/x.3mf", "confirm": true}, "actor": "user"})).unwrap();
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    let v: Value = serde_json::from_str(&line).unwrap();
    // `only3d serve` has no window to ask in, so the answer is no
    assert_eq!(v["error"]["code"], "approval_required", "{v}");
    let _ = serve.kill();
    let _ = serve.wait();
    let _ = std::fs::remove_dir_all(h);
}

/// A live session in this process standing in for the window. Its "user" never answers: a
/// request stays up until it is withdrawn, as the window's dialog does. `shown` counts requests.
struct Window {
    _hosted: only3d_studio::live::Hosted,
    studio: std::sync::Arc<std::sync::Mutex<only3d_studio::Studio>>,
    shown: std::sync::Arc<std::sync::atomic::AtomicU64>,
    socket: std::path::PathBuf,
}

impl Window {
    fn open(home: &std::path::Path) -> Window {
        use only3d_studio::approval::{ApprovalRequest, Decision};
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::{Arc, Mutex};
        let studio = Arc::new(Mutex::new(only3d_studio::Studio::new()));
        let shown = Arc::new(AtomicU64::new(0));
        let n = shown.clone();
        let approver: only3d_studio::live::Approver = Arc::new(move |r: ApprovalRequest| {
            n.fetch_add(1, Ordering::SeqCst);
            let t0 = Instant::now();
            while !r.withdrawal.is_set() && t0.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(10));
            }
            if r.withdrawal.is_set() { Decision::Withdrawn } else { Decision::Denied }
        });
        let socket = home.join("w.sock");
        let hosted = only3d_studio::live::host_at(studio.clone(), "window", Some(approver), &socket).unwrap();
        Window { _hosted: hosted, studio, shown, socket }
    }

    fn waiting(&self) -> usize {
        self.studio.lock().unwrap().approvals.list().len()
    }

    fn until(&self, what: &str, n: usize) {
        let t0 = Instant::now();
        while self.waiting() != n {
            assert!(t0.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn cancel(m: &mut Mcp, id: u64, reason: &str) {
    m.send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id, "reason": reason}}));
}

/// The report this thread came from: the agent asked to print, the user asked it a question,
/// the agent's app cancelled the call, and the dialog stayed on screen. Now it goes.
#[test]
fn cancelling_the_call_takes_the_request_off_the_window() {
    let h = home("cancel");
    let win = Window::open(&h);
    let mut m = Mcp::start_with(&h, false, Some(&win.socket));
    m.call(1, "printer_control", json!({"action": "stop"}));
    win.until("the request is shown in the window", 1);
    // a call sent meanwhile waits its turn; cancelled there too, it is never run
    m.call(2, "printer_file", json!({"action": "delete", "path": "/x.3mf", "confirm": true}));
    cancel(&mut m, 2, "");
    cancel(&mut m, 1, "the user asked something else");
    let r = m.read();
    assert_eq!(r["id"], 1, "{r}");
    assert_eq!(error_code(&r), "approval_withdrawn", "{r}");
    let msg = r.pointer("/result/structuredContent/error/message").and_then(Value::as_str).unwrap();
    assert!(msg.contains("Stop the running print") && msg.ends_with(": approval-test cancelled the call (the user asked something else)"), "{msg}");
    win.until("nothing waits in the window", 0);
    // the server is as usable as before, and the cancelled delete never reached the window
    m.call(3, "approvals", json!({}));
    let r = m.read();
    assert_eq!(r["id"], 3, "the cancelled call 2 is neither run nor answered: {r}");
    assert!(r.pointer("/result/content/0/text").and_then(Value::as_str).unwrap().contains("No approval request is waiting"), "{r}");
    assert_eq!(win.shown.load(std::sync::atomic::Ordering::SeqCst), 1, "only the stop was ever shown");
    let _ = std::fs::remove_dir_all(h);
}

/// An agent whose app doesn't cancel calls can still take its request back: `approvals` is
/// answered while the first call waits.
#[test]
fn the_agent_withdraws_its_own_waiting_request_with_a_tool_call() {
    let h = home("tool");
    let win = Window::open(&h);
    let mut m = Mcp::start_with(&h, false, Some(&win.socket));
    m.call(1, "printer_control", json!({"action": "stop"}));
    win.until("the request is shown in the window", 1);
    m.call(2, "approvals", json!({}));
    let r = m.read();
    assert_eq!(r["id"], 2, "{r}");
    assert!(r.pointer("/result/structuredContent/waiting/0/title").and_then(Value::as_str).unwrap().contains("Stop the running print"), "{r}");
    m.call(3, "approvals", json!({"action": "withdraw", "reason": "the user wants to keep it"}));
    // the withdrawal's answer and the stop's refusal come in either order
    let (a, b) = (m.read(), m.read());
    let (gone, stop) = if a["id"] == 3 { (a, b) } else { (b, a) };
    assert_eq!((&gone["id"], &stop["id"]), (&json!(3), &json!(1)));
    assert!(gone.pointer("/result/structuredContent/withdrawn/0/title").is_some(), "{gone}");
    assert_eq!(error_code(&stop), "approval_withdrawn", "{stop}");
    assert!(stop.pointer("/result/structuredContent/error/message").and_then(Value::as_str).unwrap().ends_with(": withdrawn by an agent (the user wants to keep it)"), "{stop}");
    win.until("nothing waits in the window", 0);
    let _ = std::fs::remove_dir_all(h);
}

/// The agent's app closes while its request waits: nobody is left to hear the answer, so the
/// user isn't left with a dialog that would still act.
#[test]
fn an_agent_app_that_closes_takes_its_request_with_it() {
    let h = home("closed");
    let win = Window::open(&h);
    let mut m = Mcp::start_with(&h, false, Some(&win.socket));
    m.call(1, "printer_control", json!({"action": "stop"}));
    win.until("the request is shown in the window", 1);
    // stdin closes first (the app went away); the server is still running then
    drop(m.child.stdin.take());
    win.until("the request is withdrawn", 0);
    let t0 = Instant::now();
    while !win.studio.lock().unwrap().journal.iter().any(|j| j.summary.starts_with("withdrawn before an answer (asked by approval-test)")) {
        assert!(t0.elapsed() < Duration::from_secs(20), "the journal says what became of it");
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = std::fs::remove_dir_all(h);
}

/// Without a window the client's own user is asked. Cancelling the call takes that question
/// back too, and a late answer to it changes nothing.
#[test]
fn cancelling_takes_back_the_question_the_client_was_asked() {
    let h = home("elicit-cancel");
    let mut m = Mcp::start(&h, true);
    m.call(1, "printer_control", json!({"action": "stop"}));
    let ask = m.read();
    assert_eq!(ask["method"], "elicitation/create", "{ask}");
    cancel(&mut m, 1, "");
    let back = m.read();
    assert_eq!((&back["method"], &back["params"]["requestId"]), (&json!("notifications/cancelled"), &ask["id"]), "{back}");
    let r = m.read();
    assert_eq!(error_code(&r), "approval_withdrawn", "{r}");
    // the user clicks approve on the stale question: nothing runs, and nothing is answered
    m.send(json!({"jsonrpc": "2.0", "id": ask["id"], "result": {"action": "accept", "content": {"approve": true}}}));
    m.call(2, "approvals", json!({}));
    let r = m.read();
    assert_eq!(r["id"], 2, "{r}");
    assert!(r.pointer("/result/content/0/text").and_then(Value::as_str).unwrap().contains("No approval request is waiting"), "{r}");

    // the same with the tool: the question is taken back and the call says who did
    m.call(3, "printer_control", json!({"action": "stop"}));
    let ask = m.read();
    m.call(4, "approvals", json!({"action": "withdraw"}));
    let gone = m.read();
    assert_eq!(gone["id"], 4, "{gone}");
    assert!(gone.pointer("/result/structuredContent/withdrawn/0/title").is_some(), "{gone}");
    let back = m.read();
    assert_eq!((&back["method"], &back["params"]["requestId"]), (&json!("notifications/cancelled"), &ask["id"]), "{back}");
    let r = m.read();
    assert_eq!((r["id"].clone(), error_code(&r)), (json!(3), "approval_withdrawn".to_string()), "{r}");
    let _ = std::fs::remove_dir_all(h);
}
