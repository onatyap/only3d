//! The user approves what an agent does to the printer.
//!
//! Some calls start or stop machine motion or destroy data on the printer: starting a print,
//! stopping one, skipping objects, deleting printer files, loading/unloading filament, heating
//! the nozzle or bed (even on an idle printer), drying filament in an AMS, changing heat or fans
//! mid-print, and adding a generator (third-party code that then runs on this computer). Turning a heater off or stopping drying needs no approval. When an *agent* makes one of these calls (over MCP or the live socket),
//! the user is asked: in the only3d window when one is open, otherwise through the agent's
//! own app (MCP elicitation). An agent passing `confirm: true` is not enough on its own: it only
//! asks for the action; the user's answer decides it.
//!
//! [`gated_call`] holds no lock while it waits, so the window stays responsive.
//!
//! A request can be taken back before the user answers ([`Board`]): the agent cancels its call
//! or goes away, or any agent calls the `approvals` tool. The dialog closes, nothing is done and
//! the waiting call ends with `approval_withdrawn`. Nothing here can answer a request for the
//! user: a withdrawal only ever makes less happen.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::tools::{def, ImageOut, Registry, ToolError, ToolOutput};
use crate::Studio;

/// What the user is asked to approve.
#[derive(Clone, Debug)]
pub struct ApprovalRequest {
    /// Who is asking, e.g. "claude-code" (the MCP client name) or "an agent".
    pub requester: String,
    pub tool: String,
    /// One line, e.g. "Start printing 'first print tile' on h2d".
    pub title: String,
    /// The preflight checklist or the printer's current state, plus the exact request.
    pub details: String,
    /// The camera picture of the plate, when the preflight took one.
    pub images: Vec<ImageOut>,
    /// Its number on the session's [`Board`] (0 until it is put there).
    pub id: u64,
    /// Set when the request is taken back: whoever shows it stops asking.
    pub withdrawal: Withdrawal,
}

/// Whether a request was taken back before the user answered. Shared between the [`Board`] and
/// whoever is showing the request.
#[derive(Clone, Debug, Default)]
pub struct Withdrawal(Arc<AtomicBool>);

impl Withdrawal {
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// How long a request waits for the user's answer before it is denied. 5 minutes let a stop
/// request lapse while nobody looked at the window (F-29).
pub const WAIT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// [`WAIT`] in words, for messages.
pub fn wait_text() -> String {
    format!("{} minutes", WAIT.as_secs() / 60)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Approved,
    Denied,
    /// Nobody answered in time.
    TimedOut,
    /// There is no way to ask the user here (no window, client cannot elicit).
    Unavailable,
    /// Taken back before the user answered (see [`Board`]).
    Withdrawn,
}

/// The requests of one session that wait for the user's answer, so they can be listed and taken
/// back. Cheap to clone: every clone is the same board.
#[derive(Clone, Default)]
pub struct Board(Arc<Mutex<BoardState>>);

#[derive(Default)]
struct BoardState {
    next_id: u64,
    waiting: Vec<Waiting>,
    /// Withdrawals that arrived before their request was shown (its preflight was still
    /// running): (connection, call id, reason).
    early: Vec<(u64, Value, String)>,
    /// Connections that closed while their calls were still queued or running.
    gone: Vec<(u64, String)>,
}

struct Waiting {
    id: u64,
    /// The live connection and call it came on; `None` for a request made in this process.
    from: Option<(u64, Value)>,
    requester: String,
    tool: String,
    title: String,
    since: Instant,
    withdrawal: Withdrawal,
    /// Why it was withdrawn; `None` while it still waits.
    reason: Option<String>,
}

/// A waiting request, as `approvals` lists it.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Open {
    pub id: u64,
    pub requester: String,
    pub tool: String,
    pub title: String,
    pub waiting_s: u64,
}

/// Which waiting requests to withdraw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The one with this id.
    Id(u64),
    /// The only one waiting; with several, the caller has to say which.
    Only,
    All,
}

/// Reasons come from other programs: one line, not too long.
fn tidy(reason: &str) -> String {
    let one: String = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(200).collect()
}

impl Waiting {
    fn open(&self) -> Open {
        Open { id: self.id, requester: self.requester.clone(), tool: self.tool.clone(), title: self.title.clone(), waiting_s: self.since.elapsed().as_secs() }
    }

    fn withdraw(&mut self, reason: &str) {
        if self.reason.is_none() {
            self.reason = Some(tidy(reason));
            self.withdrawal.0.store(true, Ordering::SeqCst);
        }
    }
}

impl Board {
    fn state(&self) -> MutexGuard<'_, BoardState> {
        // a panic elsewhere must not leave a request that can't be taken back
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Put `req` on the board before the user is asked, and give it its id. `from` is the live
    /// connection and call it came on. A request whose call was already taken back (or whose
    /// connection is gone) starts withdrawn: check `req.withdrawal` before asking anyone.
    pub fn open(&self, req: &mut ApprovalRequest, from: Option<(u64, &Value)>) -> u64 {
        let mut st = self.state();
        st.next_id += 1;
        let id = st.next_id;
        req.id = id;
        req.withdrawal = Withdrawal::default();
        let mut w = Waiting {
            id,
            from: from.map(|(c, call)| (c, call.clone())),
            requester: req.requester.clone(),
            tool: req.tool.clone(),
            title: req.title.clone(),
            since: Instant::now(),
            withdrawal: req.withdrawal.clone(),
            reason: None,
        };
        if let Some((conn, call)) = from {
            let early = st.early.iter().find(|(c, k, _)| *c == conn && k == call).map(|(_, _, why)| why.clone());
            let gone = st.gone.iter().find(|(c, _)| *c == conn).map(|(_, why)| why.clone());
            if let Some(why) = early.or(gone) {
                w.withdraw(&why);
            }
        }
        st.waiting.push(w);
        id
    }

    /// Take request `id` off the board once the asking is over. `Some(reason)` when it was
    /// withdrawn: then it counts as withdrawn whatever answer was given in the same moment.
    /// After this a withdrawal can no longer reach it.
    pub fn close(&self, id: u64) -> Option<String> {
        let mut st = self.state();
        let i = st.waiting.iter().position(|w| w.id == id)?;
        st.waiting.remove(i).reason
    }

    /// The requests still waiting for an answer, oldest first.
    pub fn list(&self) -> Vec<Open> {
        self.state().waiting.iter().filter(|w| w.reason.is_none()).map(Waiting::open).collect()
    }

    /// Take back waiting requests; returns the ones withdrawn (none when nothing waits).
    pub fn withdraw(&self, which: Which, reason: &str) -> Result<Vec<Open>, ToolError> {
        let mut st = self.state();
        let open: Vec<Open> = st.waiting.iter().filter(|w| w.reason.is_none()).map(Waiting::open).collect();
        let listing = || open.iter().map(|o| format!("- {}: {} (asked by {})", o.id, o.title, o.requester)).collect::<Vec<_>>().join("\n");
        let ids: Vec<u64> = match which {
            Which::All => open.iter().map(|o| o.id).collect(),
            Which::Only if open.len() > 1 => {
                return Err(ToolError::new(
                    "approval_choice_needed",
                    format!("{} approval requests are waiting, so it isn't clear which one to withdraw:\n{}", open.len(), listing()),
                    "nothing was withdrawn; call again with the id of yours, or all: true to withdraw every one",
                ));
            }
            Which::Only => open.iter().map(|o| o.id).collect(),
            Which::Id(id) if open.iter().any(|o| o.id == id) => vec![id],
            Which::Id(id) => {
                let now = if open.is_empty() { "none is waiting".to_string() } else { format!("waiting now:\n{}", listing()) };
                return Err(ToolError::new(
                    "approval_not_found",
                    format!("no approval request {id} is waiting; {now}"),
                    "it was already answered, withdrawn or lapsed: the call that asked says which",
                ));
            }
        };
        for w in st.waiting.iter_mut().filter(|w| ids.contains(&w.id)) {
            w.withdraw(reason);
        }
        Ok(open.into_iter().filter(|o| ids.contains(&o.id)).collect())
    }

    /// The agent on connection `conn` takes back its call `call`. When that call's request isn't
    /// shown yet, the withdrawal is kept for it.
    pub fn withdraw_call(&self, conn: u64, call: &Value, reason: &str) {
        let mut st = self.state();
        let mut found = false;
        for w in st.waiting.iter_mut().filter(|w| w.from.as_ref().is_some_and(|(c, k)| *c == conn && k == call)) {
            w.withdraw(reason);
            found = true;
        }
        if !found {
            st.early.push((conn, call.clone(), tidy(reason)));
        }
    }

    /// Whether a withdrawal is being kept for a call whose request isn't shown yet.
    #[cfg(test)]
    pub(crate) fn keeps_a_withdrawal(&self) -> bool {
        !self.state().early.is_empty()
    }

    /// Call `call` on `conn` has been answered: a withdrawal kept for it is dropped.
    pub fn call_done(&self, conn: u64, call: &Value) {
        self.state().early.retain(|(c, k, _)| !(*c == conn && k == call));
    }

    /// Connection `conn` closed: nobody waits for its answers any more, so what it asked for is
    /// withdrawn, and so is whatever it still has queued.
    pub fn conn_closed(&self, conn: u64, reason: &str) {
        let mut st = self.state();
        for w in st.waiting.iter_mut().filter(|w| w.from.as_ref().is_some_and(|(c, _)| *c == conn)) {
            w.withdraw(reason);
        }
        st.gone.push((conn, tidy(reason)));
    }

    /// Everything queued on `conn` has been dealt with: forget it.
    pub fn forget_conn(&self, conn: u64) {
        let mut st = self.state();
        st.early.retain(|(c, _, _)| *c != conn);
        st.gone.retain(|(c, _)| *c != conn);
    }
}

/// An `approval_withdrawn` error says why, when the board knows.
pub fn with_reason(mut e: ToolError, reason: Option<&str>) -> ToolError {
    if let (true, Some(why)) = (e.code == "approval_withdrawn", reason.filter(|r| !r.is_empty())) {
        e.message.push_str(&format!(": {why}"));
    }
    e
}

#[derive(Deserialize, JsonSchema, Default, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalsAction {
    #[default]
    List,
    Withdraw,
}

#[derive(Deserialize, JsonSchema)]
pub struct ApprovalsIn {
    #[serde(default)]
    pub action: ApprovalsAction,
    /// Which to withdraw (from list); not needed when one waits.
    #[serde(default)]
    pub id: Option<u64>,
    /// Withdraw every one.
    #[serde(default)]
    pub all: bool,
    /// Why, in a few words.
    #[serde(default)]
    pub reason: Option<String>,
}

fn t_approvals(s: &mut Studio, i: ApprovalsIn) -> Result<ToolOutput, ToolError> {
    let line = |o: &Open| format!("- {}: {} (asked by {}, waiting {} s)", o.id, o.title, o.requester, o.waiting_s);
    match i.action {
        ApprovalsAction::List => {
            let open = s.approvals.list();
            let text = if open.is_empty() {
                "No approval request is waiting for the user.".to_string()
            } else {
                format!("Waiting for the user's answer:\n{}\nwithdraw takes one back; only the user can approve.", open.iter().map(line).collect::<Vec<_>>().join("\n"))
            };
            Ok(ToolOutput::text(text).with_data(json!({"waiting": open})))
        }
        ApprovalsAction::Withdraw => {
            let which = match (i.id, i.all) {
                (Some(id), _) => Which::Id(id),
                (None, true) => Which::All,
                (None, false) => Which::Only,
            };
            let by = match s.current_actor {
                crate::tools::Actor::User => "the user",
                _ => "an agent",
            };
            let reason = match i.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                Some(r) => format!("withdrawn by {by} ({r})"),
                None => format!("withdrawn by {by}"),
            };
            let gone = s.approvals.withdraw(which, &reason)?;
            let text = if gone.is_empty() {
                "No approval request was waiting, so there was nothing to withdraw.".to_string()
            } else {
                format!("Withdrawn, so the user is no longer asked and nothing was done:\n{}", gone.iter().map(line).collect::<Vec<_>>().join("\n"))
            };
            Ok(ToolOutput::text(text).with_data(json!({"withdrawn": gone})))
        }
    }
}

pub fn register(r: &mut Registry) {
    r.add(def::<ApprovalsIn>(
        "approvals",
        "Approval requests",
        "Requests waiting for the user's approval. list (default), or withdraw one you no longer want: its dialog closes and nothing is done. Can't approve.",
        false,
        true,
        t_approvals,
    ));
}

/// The title of the approval a call needs, or `None` when it needs none.
///
/// It reads the arguments by name. That is sound only because every tool refuses arguments that
/// aren't an object before parsing them (`tools::object_args`), so a call the gate lets through
/// can't carry its fields some other way, such as a positional array.
pub fn gate(tool: &str, args: &Value) -> Option<String> {
    let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let confirm = args.get("confirm").and_then(Value::as_bool).unwrap_or(false);
    let printer = args.get("name").and_then(Value::as_str).map(|n| format!(" on {n}")).unwrap_or_default();
    match tool {
        "print" if confirm => Some(format!("Start a print{printer}")),
        "printer_control" if s("action") == "stop" => {
            let hold = if args.get("hold_bed").and_then(Value::as_bool) == Some(true) { " and keep the bed hot" } else { "" };
            Some(format!("Stop the running print{printer}{hold} (cannot be undone)"))
        }
        "printer_skip_objects" if confirm => Some(format!("Skip objects of the running print{printer} (cannot be undone)")),
        "printer_file" if s("action") == "delete" => Some(format!("Delete '{}' from the printer{printer}", args.get("path").and_then(Value::as_str).unwrap_or("?"))),
        "printer_ams" if matches!(s("action").as_str(), "load" | "unload") => Some(format!("{} filament{printer}", if s("action") == "load" { "Load" } else { "Unload" })),
        // drying heats the AMS for hours; stopping it, like turning a heater off, is always allowed
        "printer_ams" if s("action") == "dry" && confirm => Some(format!("Dry filament in AMS {}{printer}", args.get("ams_id").map(Value::to_string).unwrap_or_else(|| "0".into()))),
        "printer_set" => match heats(args) {
            Some(what) => Some(format!("Heat {what}{printer}")),
            None if confirm => Some(format!("Change temperatures or fans during a running print{printer}")),
            None => None,
        },
        "printer_alert" if s("action") == "ignore_for_print" => {
            let code = args.get("code").and_then(Value::as_str).map(|c| format!(" {c}")).unwrap_or_else(|| "s without a description".into());
            Some(format!("Start the next print despite the printer's alert{code}{printer}"))
        }
        "printer_alert" if !matches!(s("action").as_str(), "" | "list") => Some(format!("Answer the printer's alert: {}{printer}", s("action"))),
        "printer_nozzle" => Some(format!("Switch to the {} nozzle{printer} (the toolhead moves)", s("side"))),
        // a generator is third-party code that runs on the user's computer
        "generators" if s("action") == "add" && confirm => {
            let which = [args.get("tool"), args.get("path")].into_iter().flatten().find_map(Value::as_str).unwrap_or("?");
            Some(format!("Add the generator '{which}' (it runs code on this computer)"))
        }
        // replacing the app itself is the user's call
        "update" if args.get("install").and_then(Value::as_bool) == Some(true) => {
            Some(format!("Update only3d to {}", crate::update::known().map(|r| r.version).unwrap_or_else(|| "the newest version".into())))
        }
        _ => None,
    }
}

/// What a `printer_set` call heats, e.g. "the left nozzle to 220 °C and the bed to 60 °C", or
/// `None` when it heats nothing (no temperature given, or 0 = off). Heating an idle printer
/// needs the user too: nobody may be there to watch it. A value that isn't plainly a number
/// counts as heating, so a malformed request is asked about rather than let through.
fn heats(args: &Value) -> Option<String> {
    let nozzle = match args.get("nozzle").and_then(Value::as_str) {
        Some(side) => format!("the {} nozzle", side.to_ascii_lowercase()),
        None => "the nozzle".to_string(),
    };
    let parts: Vec<String> = [("nozzle_temp", nozzle), ("bed_temp", "the bed".to_string())]
        .into_iter()
        .filter_map(|(key, what)| {
            let v = args.get(key).filter(|v| !v.is_null())?;
            match v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())) {
                Some(c) if c <= 0.0 => None,
                Some(c) => Some(format!("{what} to {c} °C")),
                None => Some(format!("{what} ({v})")),
            }
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" and "))
}

/// Run `tool` for an agent, asking the user first when [`gate`] says so.
///
/// `call` runs a tool (taking whatever lock it needs only for that call); `approve` asks the user
/// and blocks until they answer; `note` records the decision in the session journal.
pub fn gated_call(
    tool: &str,
    args: Value,
    requester: &str,
    call: &mut dyn FnMut(&str, Value) -> Result<ToolOutput, ToolError>,
    approve: &mut dyn FnMut(ApprovalRequest) -> Decision,
    note: &mut dyn FnMut(&str, bool),
) -> Result<ToolOutput, ToolError> {
    match prepare(tool, &args, requester, call)? {
        None => call(tool, args),
        Some(req) => {
            let decision = approve(req.clone());
            finish(&req, args, decision, call, note)
        }
    }
}

/// The approval request for a gated call (`None` when the call needs none). Shows the user what
/// they are approving: a print gets its full preflight (checklist + plate photo), and a failing
/// preflight is returned to the agent as an error without bothering the user.
pub fn prepare(tool: &str, args: &Value, requester: &str, call: &mut dyn FnMut(&str, Value) -> Result<ToolOutput, ToolError>) -> Result<Option<ApprovalRequest>, ToolError> {
    let Some(mut title) = gate(tool, args) else { return Ok(None) };
    let (details, images) = if tool == "print" {
        let mut dry = args.clone();
        dry["confirm"] = json!(false);
        let pre = call("print", dry)?;
        // the filament isn't the project's and nobody has chosen a tray: the agent asks the user
        // which first, rather than the user approving a print that would then refuse to start
        if let Some(e) = crate::printer::choice_needed(&pre) {
            return Err(e);
        }
        // a multi-filament print that isn't verified on this printer needs the user's yes to
        // that first (multi_filament_ok); the approval then shows why
        if let Some(e) = crate::printer::multi_filament_unacked(&pre, args) {
            return Err(e);
        }
        // Say *what* will be printed before anything else: project, objects and material, and a
        // picture of the model; then the plate photo and the checklist.
        let (what, name) = describe_job(call);
        if let Some(n) = name {
            title = format!("Print '{n}'{}", args.get("name").and_then(Value::as_str).map(|p| format!(" on {p}")).unwrap_or_default());
        }
        if pre.data.get("multi_filament").is_some_and(Value::is_object) {
            title.push_str(" (multi-filament: not verified on this printer)");
        }
        let mut images = call("render", json!({"view": "iso", "width": 720, "height": 420})).map(|o| o.images).unwrap_or_default();
        images.extend(pre.images);
        (format!("{what}{}", pre.text), images)
    } else if tool == "printer_ams" && args.get("action").and_then(Value::as_str) == Some("dry") {
        // show the job as it will be sent (filament, temperature, hours); a request the printer
        // can't take goes back to the agent without bothering the user
        let mut plan = args.clone();
        plan["confirm"] = json!(false);
        let pre = call("printer_ams", plan)?;
        if let Some(t) = pre.data.get("title").and_then(Value::as_str) {
            title = format!("{t}{}", args.get("name").and_then(Value::as_str).map(|p| format!(" on {p}")).unwrap_or_default());
        }
        let status = call("printer_status", json!({"name": args.get("name")})).map(|o| o.text).unwrap_or_default();
        let plan_text = pre.data.get("plan").and_then(Value::as_str).unwrap_or(&pre.text);
        (format!("{plan_text}\n\n{status}"), Vec::new())
    } else if tool == "generators" {
        // what it would fetch and run (and the script itself, when it isn't one of ours); a
        // generator that is already added needs no second yes
        let mut dry = args.clone();
        dry["confirm"] = json!(false);
        let pre = call("generators", dry)?;
        match pre.data.get("plan").and_then(Value::as_str) {
            Some(plan) => (plan.to_string(), Vec::new()),
            None => return Ok(None),
        }
    } else {
        let status = call("printer_status", json!({"name": args.get("name")})).map(|o| o.text).unwrap_or_else(|e| format!("(printer status unavailable: {})", e.message));
        (format!("{status}\n\nRequest: {tool} {}", serde_json::to_string(args).unwrap_or_default()), Vec::new())
    };
    Ok(Some(ApprovalRequest { requester: requester.to_string(), tool: tool.to_string(), title, details, images, id: 0, withdrawal: Withdrawal::default() }))
}

/// A few lines on what a print job contains, from `describe`: the visible objects with their
/// sizes and each filament they use with its spool. Also returns the project name.
pub fn describe_job(call: &mut dyn FnMut(&str, Value) -> Result<ToolOutput, ToolError>) -> (String, Option<String>) {
    let Ok(d) = call("describe", json!({})) else { return (String::new(), None) };
    let data = &d.data;
    let name = data.get("name").and_then(Value::as_str).map(str::to_string);
    let objects: Vec<&Value> = data.get("objects").and_then(Value::as_array).map(|a| a.iter().filter(|o| o.get("hidden") != Some(&json!(true))).collect()).unwrap_or_default();
    if objects.is_empty() {
        return (String::new(), name);
    }
    let size = |o: &Value| -> String {
        let s: Vec<f64> = o.get("size").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
        if s.len() == 3 {
            format!("{:.1} x {:.1} x {:.1} mm", s[0], s[1], s[2])
        } else {
            String::new()
        }
    };
    let mut t = format!("What: {} object{}", objects.len(), if objects.len() == 1 { "" } else { "s" });
    for o in objects.iter().take(6) {
        let n = o.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).or_else(|| o.get("id").and_then(Value::as_str)).unwrap_or("?");
        t.push_str(&format!("\n  - {n}  {}", size(o)));
    }
    if objects.len() > 6 {
        t.push_str(&format!("\n  - and {} more", objects.len() - 6));
    }
    let used: std::collections::BTreeSet<u64> = objects.iter().filter_map(|o| o.get("filament").and_then(Value::as_u64)).collect();
    for slot in used {
        if let Some(f) = data.get("filaments").and_then(|f| f.get(slot.saturating_sub(1) as usize)) {
            let preset = f.get("preset").and_then(Value::as_str).unwrap_or("?");
            let preset = preset.split(" @").next().unwrap_or(preset);
            let spool = f.get("spool").and_then(Value::as_str).map(|s| format!(", spool {s}")).unwrap_or_default();
            t.push_str(&format!("\nFilament {slot}: {preset} {}{spool}", f.get("color").and_then(Value::as_str).unwrap_or("")));
        }
    }
    t.push_str("\n\n");
    (t, name)
}

/// Act on the user's answer to `req`: run the call (once, confirmed) or explain the refusal.
pub fn finish(
    req: &ApprovalRequest,
    args: Value,
    decision: Decision,
    call: &mut dyn FnMut(&str, Value) -> Result<ToolOutput, ToolError>,
    note: &mut dyn FnMut(&str, bool),
) -> Result<ToolOutput, ToolError> {
    let (tool, title, requester) = (req.tool.as_str(), req.title.as_str(), req.requester.as_str());
    match decision {
        Decision::Approved => {
            note(&format!("approved for {requester}: {title}"), true);
            let mut a = args;
            if matches!(tool, "print" | "printer_control" | "printer_skip_objects" | "printer_file" | "printer_set" | "printer_ams" | "generators") {
                a["confirm"] = json!(true);
            }
            let mut out = call(tool, a)?;
            out.text = format!("The user approved this in only3d. {}", out.text);
            Ok(out)
        }
        Decision::Denied => {
            note(&format!("denied for {requester}: {title}"), false);
            Err(ToolError::new("denied_by_user", format!("the user declined: {title}"), "don't retry it; ask the user what they would like instead"))
        }
        Decision::TimedOut => {
            note(&format!("unanswered request from {requester}: {title}"), false);
            Err(ToolError::new(
                "approval_timeout",
                format!("not done: nobody answered the approval request ({title}) within {}", wait_text()),
                "tell the user it lapsed and ask whether they still want it; only then call again",
            ))
        }
        Decision::Withdrawn => {
            note(&format!("withdrawn before an answer (asked by {requester}): {title}"), false);
            Err(ToolError::new(
                "approval_withdrawn",
                format!("not done: the approval request ({title}) was withdrawn before the user answered"),
                "nothing was done and the user is no longer asked; call again only if they want it",
            ))
        }
        Decision::Unavailable => Err(ToolError::new(
            "approval_required",
            format!("{title}: this needs the user's approval, and there is no way to ask them from here"),
            "ask the user to open the only3d window (run `only3d`) so they can approve it there, or to do it themselves",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(t: &str) -> ToolOutput {
        ToolOutput::text(t)
    }

    #[test]
    fn only_risky_printer_actions_are_gated() {
        assert!(gate("print", &json!({"confirm": true})).is_some());
        assert!(gate("print", &json!({})).is_none(), "the preflight alone is read-only");
        assert!(gate("update", &json!({"install": true})).is_some());
        assert!(gate("update", &json!({})).is_none(), "checking is read-only");
        assert!(gate("printer_control", &json!({"action": "stop"})).is_some());
        assert!(gate("printer_control", &json!({"action": "pause"})).is_none());
        assert!(gate("printer_control", &json!({"action": "stop", "hold_bed": true})).unwrap().contains("keep the bed hot"));
        assert!(gate("printer_file", &json!({"action": "delete", "path": "/a.3mf"})).is_some());
        assert!(gate("printer_file", &json!({"action": "download", "path": "/a.3mf"})).is_none());
        assert!(gate("printer_ams", &json!({"action": "load"})).is_some());
        assert!(gate("printer_ams", &json!({"action": "set_slot"})).is_none());
        assert!(gate("add_object", &json!({})).is_none());
        assert!(gate("printer_alert", &json!({})).is_none(), "listing alerts is read-only");
        assert!(gate("printer_alert", &json!({"action": "resume"})).is_some());
        assert!(gate("printer_nozzle", &json!({"side": "left"})).is_some());
    }

    #[test]
    fn heating_needs_the_user_even_when_idle_and_cooling_does_not() {
        let g = |a: Value| gate("printer_set", &a);
        assert_eq!(g(json!({"nozzle_temp": 220})).as_deref(), Some("Heat the nozzle to 220 °C"));
        assert_eq!(g(json!({"nozzle_temp": 220, "nozzle": "left", "bed_temp": 60, "name": "h2d"})).as_deref(), Some("Heat the left nozzle to 220 °C and the bed to 60 °C on h2d"));
        assert_eq!(g(json!({"bed_temp": 60, "nozzle_temp": 0})).as_deref(), Some("Heat the bed to 60 °C"));
        assert!(g(json!({"nozzle_temp": "220"})).is_some(), "a number sent as text still heats");
        assert!(g(json!({"nozzle_temp": "hot"})).is_some(), "an unreadable value is asked about, not let through");
        assert!(g(json!({"nozzle_temp": 0, "bed_temp": 0})).is_none(), "turning heaters off is always allowed");
        assert!(g(json!({"nozzle_temp": null})).is_none());
        assert!(g(json!({"light": true, "speed": "silent"})).is_none());
        assert!(g(json!({"part_fan": 50})).is_none(), "fans on an idle printer are harmless");
        assert_eq!(g(json!({"part_fan": 50, "confirm": true})).as_deref(), Some("Change temperatures or fans during a running print"));
        assert_eq!(g(json!({"nozzle_temp": 0, "confirm": true})).as_deref(), Some("Change temperatures or fans during a running print"));
    }

    /// F-56: printing despite an alert is the user's call, and the request names the alert.
    #[test]
    fn ignoring_an_alert_for_a_print_asks_the_user() {
        assert_eq!(gate("printer_alert", &json!({"action": "ignore_for_print", "code": "0500_0400_0002_0099", "name": "h2d"})).unwrap(), "Start the next print despite the printer's alert 0500_0400_0002_0099 on h2d");
        assert_eq!(gate("printer_alert", &json!({"action": "ignore_for_print"})).unwrap(), "Start the next print despite the printer's alerts without a description");
        assert!(gate("printer_alert", &json!({"action": "list"})).is_none() && gate("printer_alert", &json!({})).is_none());
    }

    #[test]
    fn approved_heating_runs_once_confirmed() {
        let mut sent = Vec::new();
        let mut call = |t: &str, a: Value| {
            sent.push((t.to_string(), a.clone()));
            Ok(out("ok"))
        };
        let mut title = String::new();
        let r = gated_call("printer_set", json!({"bed_temp": 60}), "x", &mut call, &mut |r| {
            title = r.title;
            Decision::Approved
        }, &mut |_, _| {});
        assert!(r.unwrap().text.starts_with("The user approved"));
        assert_eq!(title, "Heat the bed to 60 °C");
        // asked once, then sent once with confirm, so a running print doesn't ask a second time
        assert_eq!(sent.iter().filter(|(t, _)| t == "printer_set").count(), 1);
        assert_eq!(sent.last().unwrap().1, json!({"bed_temp": 60, "confirm": true}));
    }

    #[test]
    fn approval_decides_not_the_agents_confirm() {
        let mut calls: Vec<(String, Value)> = Vec::new();
        let mut call = |t: &str, a: Value| {
            calls.push((t.to_string(), a.clone()));
            Ok(out(if a["confirm"] == json!(true) { "started" } else { "ready: [x] all good" }))
        };
        let mut asked = None;
        let mut approve = |r: ApprovalRequest| {
            asked = Some(r.details.clone());
            Decision::Denied
        };
        let mut notes = Vec::new();
        let mut note = |s: &str, ok: bool| notes.push((s.to_string(), ok));
        let r = gated_call("print", json!({"confirm": true}), "claude-code", &mut call, &mut approve, &mut note);
        assert_eq!(r.unwrap_err().code, "denied_by_user");
        // the user saw the preflight, and the print itself was never sent
        assert!(asked.as_deref().unwrap().contains("ready: [x] all good"));
        assert!(calls.iter().all(|(_, a)| a["confirm"] != json!(true)), "{calls:?}");
        assert!(calls.iter().any(|(t, a)| t == "print" && a["confirm"] == json!(false)));
        assert_eq!(notes, vec![("denied for claude-code: Start a print".to_string(), false)]);
    }

    #[test]
    fn a_print_whose_filament_needs_a_choice_goes_back_to_the_agent() {
        let mut calls: Vec<(String, Value)> = Vec::new();
        let mut call = |t: &str, a: Value| {
            calls.push((t.to_string(), a.clone()));
            Ok(ToolOutput::text("Not started: the filament needs the user's choice\n[?] filament 1 → A1 (tray 0)").with_data(json!({"ready": false, "needs_choice": true, "question": "Ask the user which to print with: A1 (tray 0) anyway (print {\"tray\": 0})"})))
        };
        let mut asked = false;
        let mut approve = |_: ApprovalRequest| {
            asked = true;
            Decision::Approved
        };
        let mut note = |_: &str, _: bool| {};
        let e = gated_call("print", json!({"confirm": true}), "claude-code", &mut call, &mut approve, &mut note).unwrap_err();
        assert_eq!(e.code, "filament_choice_needed");
        assert!(e.hint.contains("{\"tray\": 0}") && e.message.contains("A1 (tray 0)"), "{e:?}");
        // nobody was asked to approve it, and nothing was sent
        assert!(!asked);
        assert!(calls.iter().all(|(_, a)| a["confirm"] != json!(true)), "{calls:?}");
    }

    #[test]
    fn an_unverified_multi_filament_print_needs_the_users_yes_before_the_approval() {
        let note = "Multi-filament printing is not verified on a Bambu Lab H2D: a filament change hung it";
        let calls = std::cell::RefCell::new(Vec::<Value>::new());
        let mut call = |t: &str, a: Value| {
            if t == "print" {
                calls.borrow_mut().push(a.clone());
            }
            Ok(ToolOutput::text(format!("Ready to print\n[!] {note}")).with_data(json!({"ready": true, "multi_filament": {"verified": false, "note": note}})))
        };
        // without the extra yes: back to the agent, and the user isn't asked
        let mut asked = None;
        let e = gated_call("print", json!({"confirm": true}), "claude-code", &mut call, &mut |r| {
            asked = Some(r.title);
            Decision::Approved
        }, &mut |_, _| {})
        .unwrap_err();
        assert_eq!(e.code, "multi_filament_unverified");
        assert!(e.message.contains(note) && asked.is_none(), "{e:?}");
        assert!(calls.borrow().iter().all(|a| a["confirm"] != json!(true)));
        // with it: the user is asked, and the title says what is unverified
        let r = gated_call("print", json!({"confirm": true, "multi_filament_ok": true}), "claude-code", &mut call, &mut |r| {
            asked = Some(r.title);
            Decision::Approved
        }, &mut |_, _| {});
        assert!(r.is_ok());
        assert!(asked.unwrap().contains("multi-filament: not verified"));
        assert_eq!(calls.borrow().last().unwrap(), &json!({"confirm": true, "multi_filament_ok": true}));
    }

    #[test]
    fn a_print_request_says_what_will_be_printed() {
        let mut call = |t: &str, a: Value| -> Result<ToolOutput, ToolError> {
            Ok(match t {
                "describe" => ToolOutput::text("").with_data(json!({"name": "first print tile",
                    "objects": [{"id": "tile", "name": "tile", "size": [40.0, 40.0, 3.0], "filament": 1, "hidden": false}],
                    "filaments": [{"preset": "Bambu PETG Basic @BBL H2D 0.4 nozzle", "color": "#7F7E83", "spool": "petg-7f7e83-1"}]})),
                "print" if a["confirm"] == json!(false) => out("Ready to print on 'h2d' (15 layers, ~6 min, 3.6 g):"),
                _ => out(""),
            })
        };
        let req = prepare("print", &json!({"confirm": true, "name": "h2d"}), "claude-code", &mut call).unwrap().unwrap();
        assert_eq!(req.title, "Print 'first print tile' on h2d");
        assert!(req.details.starts_with("What: 1 object\n  - tile  40.0 x 40.0 x 3.0 mm\nFilament 1: Bambu PETG Basic #7F7E83, spool petg-7f7e83-1"), "{}", req.details);
        assert!(req.details.contains("15 layers, ~6 min, 3.6 g"));
    }

    #[test]
    fn approved_runs_once_with_confirm_and_says_so() {
        let mut sent = Vec::new();
        let mut call = |t: &str, a: Value| {
            sent.push((t.to_string(), a["confirm"].clone()));
            Ok(out("ok"))
        };
        let r = gated_call("printer_control", json!({"action": "stop"}), "x", &mut call, &mut |_| Decision::Approved, &mut |_, _| {}).unwrap();
        assert!(r.text.starts_with("The user approved"));
        assert_eq!(sent, vec![("printer_status".to_string(), Value::Null), ("printer_control".to_string(), json!(true))]);
    }

    #[test]
    fn starting_to_dry_needs_the_user_and_shows_the_job() {
        let dry = |a: Value| gate("printer_ams", &a);
        assert!(dry(json!({"action": "dry"})).is_none(), "without confirm it only plans");
        assert!(dry(json!({"action": "stop_drying", "confirm": true})).is_none(), "stopping a heater is always allowed");
        assert_eq!(dry(json!({"action": "dry", "ams_id": 1, "confirm": true})).as_deref(), Some("Dry filament in AMS 1"));
        let mut sent = Vec::new();
        let mut call = |t: &str, a: Value| -> Result<ToolOutput, ToolError> {
            sent.push((t.to_string(), a.clone()));
            Ok(match t {
                "printer_ams" if a["confirm"] == json!(false) => ToolOutput::text("Ready").with_data(json!({"title": "Dry PETG in AMS A at 65 °C for 12 h", "plan": "Dry PETG in AMS A at 65 °C for 12 h on h2d.\n- the Bambu PETG Basic preset recommends 65 °C for 12 h"})),
                "printer_ams" => out("started"),
                _ => out("h2d: IDLE"),
            })
        };
        let mut asked = None;
        let r = gated_call("printer_ams", json!({"action": "dry", "confirm": true, "name": "h2d"}), "x", &mut call, &mut |r| {
            asked = Some((r.title.clone(), r.details.clone()));
            Decision::Approved
        }, &mut |_, _| {});
        assert!(r.unwrap().text.starts_with("The user approved"));
        let (title, details) = asked.unwrap();
        assert_eq!(title, "Dry PETG in AMS A at 65 °C for 12 h on h2d");
        assert!(details.starts_with("Dry PETG in AMS A at 65 °C for 12 h on h2d.\n- the Bambu PETG Basic preset") && details.ends_with("h2d: IDLE"), "{details}");
        // planned once without confirm, then sent once with it
        let confirms: Vec<&Value> = sent.iter().filter(|(t, _)| t == "printer_ams").map(|(_, a)| &a["confirm"]).collect();
        assert_eq!(confirms, vec![&json!(false), &json!(true)]);
    }

    fn request(title: &str) -> ApprovalRequest {
        ApprovalRequest { requester: "claude-code".into(), tool: "print".into(), title: title.into(), details: String::new(), images: Vec::new(), id: 0, withdrawal: Withdrawal::default() }
    }

    #[test]
    fn a_withdrawn_request_does_nothing_and_says_so() {
        let mut sent = Vec::new();
        let mut call = |t: &str, a: Value| {
            sent.push((t.to_string(), a));
            Ok(out("ok"))
        };
        let mut notes = Vec::new();
        let r = gated_call("printer_control", json!({"action": "stop"}), "claude-code", &mut call, &mut |_| Decision::Withdrawn, &mut |s, ok| notes.push((s.to_string(), ok)));
        let e = with_reason(r.unwrap_err(), Some("claude-code cancelled the call"));
        assert_eq!(e.code, "approval_withdrawn");
        assert!(e.message.starts_with("not done") && e.message.ends_with(": claude-code cancelled the call"), "{e:?}");
        assert!(e.hint.contains("nothing was done"), "{e:?}");
        // the stop itself was never sent
        assert!(sent.iter().all(|(t, _)| t != "printer_control"), "{sent:?}");
        assert_eq!(notes, vec![("withdrawn before an answer (asked by claude-code): Stop the running print (cannot be undone)".to_string(), false)]);
        // other errors keep their message
        assert_eq!(with_reason(ToolError::new("denied_by_user", "no", ""), Some("x")).message, "no");
    }

    #[test]
    fn the_board_lists_what_waits_and_takes_requests_back() {
        let b = Board::default();
        assert!(b.list().is_empty());
        assert!(b.withdraw(Which::Only, "x").unwrap().is_empty(), "nothing waiting is not an error");
        let (mut one, mut two) = (request("Print 'tile'"), request("Stop the running print"));
        let (a, c) = (b.open(&mut one, None), b.open(&mut two, None));
        assert_eq!((one.id, two.id), (a, c));
        assert_eq!(b.list().iter().map(|o| o.title.as_str()).collect::<Vec<_>>(), vec!["Print 'tile'", "Stop the running print"]);
        // with several waiting, nobody guesses which
        let e = b.withdraw(Which::Only, "x").unwrap_err();
        assert_eq!(e.code, "approval_choice_needed");
        assert!(e.message.contains(&format!("- {a}: Print 'tile' (asked by claude-code)")), "{e:?}");
        assert!(!one.withdrawal.is_set() && !two.withdrawal.is_set());
        assert_eq!(b.withdraw(Which::Id(99), "x").unwrap_err().code, "approval_not_found");
        // by id: that one only, and whoever shows it sees it at once
        let gone = b.withdraw(Which::Id(a), "changed  my\nmind").unwrap();
        assert_eq!(gone.iter().map(|o| o.id).collect::<Vec<_>>(), vec![a]);
        assert!(one.withdrawal.is_set() && !two.withdrawal.is_set());
        assert_eq!(b.list().len(), 1, "a withdrawn request no longer waits");
        assert_eq!(b.withdraw(Which::Id(a), "again").unwrap_err().code, "approval_not_found", "withdrawn once");
        // the asking ends: the reason comes back, on one line
        assert_eq!(b.close(a).as_deref(), Some("changed my mind"));
        // an answered request is closed without a reason, and can't be withdrawn afterwards
        assert_eq!(b.close(c), None);
        assert_eq!(b.withdraw(Which::Id(c), "late").unwrap_err().code, "approval_not_found");
        assert!(!two.withdrawal.is_set());
        // all: every one
        let (mut x, mut y) = (request("a"), request("b"));
        b.open(&mut x, None);
        b.open(&mut y, None);
        assert_eq!(b.withdraw(Which::All, "x").unwrap().len(), 2);
        assert!(x.withdrawal.is_set() && y.withdrawal.is_set());
    }

    #[test]
    fn a_call_withdraws_its_own_request_even_before_it_is_shown() {
        let b = Board::default();
        // shown: only the request of that call on that connection
        let (mut mine, mut other) = (request("mine"), request("other"));
        b.open(&mut mine, Some((1, &json!(7))));
        b.open(&mut other, Some((2, &json!(7))));
        b.withdraw_call(1, &json!(7), "cancelled");
        assert!(mine.withdrawal.is_set() && !other.withdrawal.is_set());
        // not shown yet (the preflight still runs): kept, so the user is never asked
        b.withdraw_call(1, &json!(8), "cancelled early");
        let mut late = request("late");
        let id = b.open(&mut late, Some((1, &json!(8))));
        assert!(late.withdrawal.is_set());
        assert_eq!(b.close(id).as_deref(), Some("cancelled early"));
        // once that call is answered, the kept withdrawal doesn't reach a later one
        b.call_done(1, &json!(8));
        let mut next = request("next");
        b.open(&mut next, Some((1, &json!(8))));
        assert!(!next.withdrawal.is_set());
    }

    #[test]
    fn a_closed_connection_withdraws_what_it_asked_and_what_it_queued() {
        let b = Board::default();
        let (mut waiting, mut other) = (request("waiting"), request("other"));
        b.open(&mut waiting, Some((1, &json!(1))));
        b.open(&mut other, Some((2, &json!(1))));
        b.conn_closed(1, "gone");
        assert!(waiting.withdrawal.is_set() && !other.withdrawal.is_set());
        let mut queued = request("queued");
        b.open(&mut queued, Some((1, &json!(2))));
        assert!(queued.withdrawal.is_set(), "nobody waits for its answer");
        b.forget_conn(1);
        let mut fresh = request("fresh");
        b.open(&mut fresh, Some((1, &json!(3))));
        assert!(!fresh.withdrawal.is_set());
    }

    #[test]
    fn the_approvals_tool_lists_and_withdraws_but_never_approves() {
        let mut s = Studio::new();
        let r = s.call("approvals", json!({}), crate::tools::Actor::Agent).unwrap();
        assert!(r.text.contains("No approval request is waiting"), "{}", r.text);
        let r = s.call("approvals", json!({"action": "withdraw"}), crate::tools::Actor::Agent).unwrap();
        assert!(r.text.contains("nothing to withdraw"), "{}", r.text);
        let (mut one, mut two) = (request("Print 'tile'"), request("Heat the bed to 60 °C"));
        let (a, b) = (s.approvals.open(&mut one, None), s.approvals.open(&mut two, None));
        let r = s.call("approvals", json!({"action": "list"}), crate::tools::Actor::Agent).unwrap();
        assert!(r.text.contains(&format!("- {a}: Print 'tile' (asked by claude-code")) && r.text.contains("only the user can approve"), "{}", r.text);
        assert_eq!(r.data["waiting"].as_array().unwrap().len(), 2);
        assert_eq!(s.call("approvals", json!({"action": "withdraw"}), crate::tools::Actor::Agent).unwrap_err().code, "approval_choice_needed");
        let r = s.call("approvals", json!({"action": "withdraw", "id": b, "reason": "the user changed the plan"}), crate::tools::Actor::Agent).unwrap();
        assert!(r.text.contains("nothing was done") && r.data["withdrawn"][0]["id"] == json!(b), "{}", r.text);
        assert_eq!(s.approvals.close(b).as_deref(), Some("withdrawn by an agent (the user changed the plan)"));
        assert!(!one.withdrawal.is_set());
        // there is no action that answers for the user
        assert_eq!(s.call("approvals", json!({"action": "approve", "id": a}), crate::tools::Actor::Agent).unwrap_err().code, "bad_input");
        let r = s.call("approvals", json!({"action": "withdraw", "all": true}), crate::tools::Actor::Agent).unwrap();
        assert_eq!(r.data["withdrawn"].as_array().unwrap().len(), 1);
        assert!(one.withdrawal.is_set());
    }

    #[test]
    fn adding_a_generator_needs_the_user_and_shows_what_would_run() {
        assert!(gate("generators", &json!({"action": "add", "tool": "vase"})).is_none(), "asking what it would add is free");
        assert!(gate("generators", &json!({"action": "add", "path": "x.py", "confirm": true})).unwrap().contains("'x.py'"));
        assert!(gate("generate", &json!({"tool": "vase"})).is_none() && gate("generators", &json!({"action": "remove", "tool": "vase", "confirm": true})).is_none() && gate("generators", &json!({"confirm": true})).is_none());
        let mut calls: Vec<Value> = Vec::new();
        let mut call = |_: &str, a: Value| {
            calls.push(a.clone());
            Ok(if a["confirm"] == json!(true) { ToolOutput::text("Added 'Vase'") } else { ToolOutput::text("plan").with_data(json!({"plan": "Adding 'Vase' lets only3d run this script"})) })
        };
        let req = prepare("generators", &json!({"action": "add", "tool": "vase", "confirm": true}), "an agent", &mut call).unwrap().unwrap();
        assert!(req.details.contains("lets only3d run this script"), "{}", req.details);
        // the plan was read without confirm; denied, nothing more is called
        let e = finish(&req, json!({"action": "add", "tool": "vase", "confirm": true}), Decision::Denied, &mut call, &mut |_, _| {}).unwrap_err();
        assert_eq!(e.code, "denied_by_user");
        assert_eq!(calls, vec![json!({"action": "add", "tool": "vase", "confirm": false})]);
        // already added: there is no plan, so nobody is asked
        let mut added = |_: &str, _: Value| Ok(ToolOutput::text("'Vase' is already added."));
        assert!(prepare("generators", &json!({"action": "add", "tool": "vase", "confirm": true}), "an agent", &mut added).unwrap().is_none());
    }

    #[test]
    fn no_way_to_ask_means_no() {
        let mut call = |_: &str, _: Value| Ok(out("ok"));
        let r = gated_call("printer_file", json!({"action": "delete", "path": "/x"}), "x", &mut call, &mut |_| Decision::Unavailable, &mut |_, _| {});
        assert_eq!(r.unwrap_err().code, "approval_required");
    }
}
