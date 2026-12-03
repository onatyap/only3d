//! `only3d` — one binary for people, scripts and agents.

mod mcp;
mod session;

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use only3d_studio::live::{self, LiveClient};
use session::Found;
use only3d_studio::{Actor, Studio, ToolOutput};
use serde_json::{json, Value};

#[derive(Parser)]
#[command(name = "only3d", version, about = "Fast, structured, agent-first 3D modelling, slicing and printing for Bambu Lab printers")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open the desktop app (optionally with a project or model file). Agents attach live.
    Gui {
        input: Option<PathBuf>,
        /// Don't open the live agent socket.
        #[arg(long)]
        no_live: bool,
        /// Self-test: save a PNG of the window after a few frames, then exit.
        #[arg(long)]
        screenshot: Option<PathBuf>,
    },
    /// Run the Model Context Protocol server on stdio (for Claude and other agents).
    Mcp {
        /// Project file to open (and autosave to with --autosave).
        #[arg(long)]
        project: Option<PathBuf>,
        /// Save the project after every change.
        #[arg(long)]
        autosave: bool,
        /// Never attach to a running only3d window.
        #[arg(long)]
        no_live: bool,
        #[command(subcommand)]
        action: Option<McpAction>,
    },
    /// Update only3d to the newest release: download it from GitHub, check it against the
    /// release's checksums, and install it the way this copy was installed.
    Update {
        /// Only say whether a newer version is out, and what changed.
        #[arg(long)]
        check: bool,
    },
    /// List every tool with its JSON Schema (the complete API).
    Tools {
        /// Only names and one-line descriptions.
        #[arg(long)]
        brief: bool,
    },
    /// Call one tool: `only3d call add_object '{"shape":{"type":"box","size":[20,20,10]}}' -p part.only3d.json`
    Call {
        tool: String,
        /// JSON arguments (default {}). Use @file.json to read from a file, - for stdin.
        args: Option<String>,
        /// Project file to load and (if changed) save back.
        #[arg(short, long)]
        project: Option<PathBuf>,
        /// Print structured JSON instead of text.
        #[arg(long)]
        json: bool,
        /// Where to write returned images (default: current directory).
        #[arg(long)]
        image_dir: Option<PathBuf>,
        /// Use the live window session if one is open (default: yes unless --project is given).
        #[arg(long)]
        live: bool,
        /// The live session to use, by the id its window shows (needed when several are open;
        /// `only3d sessions` lists them).
        #[arg(long)]
        session: Option<String>,
    },
    /// List the open only3d sessions (windows and `only3d serve`) with the ids agents use.
    Sessions {
        #[arg(long)]
        json: bool,
    },
    /// Slice model files (STL/3MF/OBJ/SCAD) or a project straight to a print file.
    Slice {
        inputs: Vec<PathBuf>,
        /// Output (.gcode.3mf or .gcode). Default: <first input>.gcode.3mf
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Process overrides, e.g. --set infill_density=0.25 --set wall_loops=3
        #[arg(long = "set", value_name = "KEY=VALUE")]
        set: Vec<String>,
        /// Filament preset, e.g. "Bambu PETG Basic @BBL H2D 0.4 nozzle"
        #[arg(long)]
        filament: Option<String>,
        /// Auto-orient each part first.
        #[arg(long)]
        orient: bool,
        #[arg(long)]
        json: bool,
    },
    /// Render a project or model file to PNG.
    Render {
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// iso, front, back, left, right, top, bottom
        #[arg(long, default_value = "iso")]
        view: String,
        #[arg(long, default_value_t = 1000)]
        width: u32,
        #[arg(long, default_value_t = 750)]
        height: u32,
        /// Show sliced toolpaths.
        #[arg(long)]
        toolpaths: bool,
    },
    /// Mesh report for a model file (size, volume, watertightness, overhangs).
    Info { input: PathBuf },
    /// List the graphics adapters and mark the one the window draws with (ONLY3D_GPU overrides).
    Gpu {
        /// Also time the viewport on it: a 1M-triangle mesh and 2M toolpath segments.
        #[arg(long)]
        bench: bool,
    },
    /// Host a shared live session without a window (agents and CLI attach to it).
    Serve { project: Option<PathBuf> },
}

fn read_args(a: Option<String>) -> Result<Value> {
    let Some(a) = a else { return Ok(json!({})) };
    let text = if a == "-" {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)?;
        s
    } else if let Some(f) = a.strip_prefix('@') {
        std::fs::read_to_string(f).with_context(|| format!("reading {f}"))?
    } else {
        a
    };
    serde_json::from_str(&text).context("arguments must be JSON")
}

fn print_output(o: &ToolOutput, as_json: bool, image_dir: &Path, tool: &str) -> Result<()> {
    let mut paths = Vec::new();
    for (i, im) in o.images.iter().enumerate() {
        std::fs::create_dir_all(image_dir)?;
        let ext = if im.mime == "image/jpeg" { "jpg" } else { "png" };
        let p = image_dir.join(if o.images.len() == 1 { format!("{tool}.{ext}") } else { format!("{tool}_{i}.{ext}") });
        std::fs::write(&p, &im.png)?;
        paths.push(p);
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&json!({"ok": true, "text": o.text, "data": o.data, "images": paths}))?);
    } else {
        println!("{}", o.text);
        for p in paths {
            println!("image: {}", p.display());
        }
    }
    Ok(())
}

/// A tool error from `only3d call`: as JSON on stderr, exit status 2.
fn fail(e: only3d_studio::ToolError) -> ! {
    eprintln!("{}", serde_json::to_string_pretty(&json!({"ok": false, "error": e})).unwrap_or_default());
    std::process::exit(2)
}

fn studio_for_files(inputs: &[PathBuf]) -> Result<Studio> {
    if inputs.len() == 1 && inputs[0].to_string_lossy().ends_with(".only3d.json") {
        return Studio::open(&inputs[0]).map_err(|e| anyhow::anyhow!("{e}"));
    }
    let mut s = Studio::new();
    for p in inputs {
        let abs = dunce::canonicalize(p).with_context(|| format!("{} not found", p.display()))?;
        s.call("import_file", json!({"path": abs}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    s.call("arrange", json!({}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(s)
}

#[derive(clap::Subcommand)]
enum McpAction {
    /// Register only3d with agent apps: claude-code, claude-desktop, codex, gemini, antigravity,
    /// opencode, kimi, cursor, or `skill` for agents that use a shell instead of MCP. With no
    /// app, lists them (and whether only3d is there) and prints the entry for any other client.
    Install {
        /// Apps to add only3d to (config files are merged; the old file is kept as .bak).
        apps: Vec<String>,
        /// Same as `claude-code`.
        #[arg(long)]
        claude_code: bool,
        /// Same as `claude-desktop`.
        #[arg(long)]
        claude_desktop: bool,
        /// Only print the server entry (or each named app's), change nothing.
        #[arg(long)]
        print: bool,
    },
}

/// `only3d call` of a gated tool without the window: the request, then a typed yes on this
/// terminal. No terminal (an agent's shell) means no way to ask, so `approval_required`.
fn call_approved_on_terminal(s: &mut Studio, tool: &str, args: Value) -> Result<only3d_studio::ToolOutput, only3d_studio::ToolError> {
    use only3d_studio::approval::{self, Decision};
    use std::io::{BufRead, IsTerminal, Write};
    let Some(req) = approval::prepare(tool, &args, "the command line", &mut |t, a| s.call(t, a, Actor::Agent))? else {
        return s.call(tool, args, Actor::Agent);
    };
    let decision = if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        eprintln!("\n{}\n\n{}\n", req.title, req.details.trim());
        eprint!("Type yes to go ahead, anything else to cancel: ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(_) if line.trim().eq_ignore_ascii_case("yes") => Decision::Approved,
            _ => Decision::Denied,
        }
    } else {
        Decision::Unavailable
    };
    let mut notes: Vec<(String, bool)> = Vec::new();
    let r = approval::finish(&req, args, decision, &mut |t, a| s.call(t, a, Actor::Agent), &mut |what, ok| notes.push((what.to_string(), ok)));
    for (what, ok) in notes {
        s.note(Actor::User, "approval", &what, ok);
    }
    r.map_err(|mut e| {
        if e.code == "approval_required" {
            e.hint = "a person has to approve this: they can run the same command in a terminal (it asks there), or open the only3d window (run `only3d`) and approve it there".into();
        }
        e
    })
}

/// An app that isn't itself a console program (Claude Desktop) may start `only3d mcp` without
/// hiding it, and Windows then opens a console window just for us. MCP talks over pipes, so let
/// that window go. A terminal, or a console agent like Claude Code, shares its console: kept.
#[cfg(windows)]
fn drop_own_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }
    let mut ids = [0u32; 2];
    // SAFETY: plain Win32 calls with a buffer of the length passed
    unsafe {
        if GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 {
            FreeConsole();
        }
    }
}

#[cfg(not(windows))]
fn drop_own_console() {}

fn main() -> Result<()> {
    // a crash leaves a report in ~/.only3d/crashes, which the next window offers
    only3d_studio::crash::install(env!("CARGO_PKG_VERSION"));
    // test knob: crash on purpose (crates/only3d/tests/crash.rs)
    if std::env::var_os("ONLY3D_TEST_PANIC").is_some() {
        panic!("ONLY3D_TEST_PANIC is set");
    }
    let cli = Cli::parse();
    let cmd = cli.cmd.unwrap_or(Cmd::Gui { input: None, no_live: false, screenshot: None });
    match cmd {
        Cmd::Update { check } => {
            use only3d_studio::update;
            let err = |e: only3d_studio::tools::ToolError| anyhow::anyhow!("{} ({})", e.message, e.hint);
            let newer = update::check_now().map_err(err)?;
            let Some(r) = newer else {
                println!("only3d {} is the newest version.", update::current());
                return Ok(());
            };
            println!("only3d {} is out (you have {}).", r.version, update::current());
            for c in &r.changes {
                println!("  - {c}");
            }
            println!("Release notes: {}", r.url);
            if check {
                println!("Run `only3d update` to install it.");
                return Ok(());
            }
            println!("Downloading and installing…");
            let done = update::install(Some(r)).map_err(err)?;
            println!("{}", done.message);
            Ok(())
        }
        Cmd::Gui { input, no_live, screenshot } => {
            #[cfg(feature = "gui")]
            {
                let title = input.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string());
                let s = match &input {
                    Some(p) => studio_for_files(std::slice::from_ref(p))?,
                    None => Studio::new(),
                };
                let shared = std::sync::Arc::new(std::sync::Mutex::new(s));
                if screenshot.is_none() {
                    only3d_studio::spools::spawn_tracker(shared.clone(), std::time::Duration::from_secs(120));
                }
                // a self-test screenshot isn't a session agents should find
                let start_live_server = !no_live && screenshot.is_none();
                only3d_gui::run(shared, only3d_gui::GuiOptions { project_title: title, screenshot, start_live_server, print_preview: None })
            }
            #[cfg(not(feature = "gui"))]
            {
                let _ = (input, no_live, screenshot);
                bail!("this build has no GUI (rebuild with --features gui)")
            }
        }
        Cmd::Mcp { action: Some(McpAction::Install { mut apps, claude_code, claude_desktop, print }), .. } => {
            if claude_code {
                apps.push("claude-code".into());
            }
            if claude_desktop {
                apps.push("claude-desktop".into());
            }
            mcp::install(&apps, print)
        }
        Cmd::Mcp { project, autosave, no_live, action: None } => {
            drop_own_console();
            mcp::Server::new(project, autosave, !no_live).run()
        }
        Cmd::Tools { brief } => {
            let m = Studio::new().registry().manifest();
            // write, don't println!: a reader that stops early (`| head`) just ends the listing
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            if brief {
                for t in m.as_array().unwrap() {
                    if writeln!(out, "{:<18} {}", t["name"].as_str().unwrap_or(""), t["description"].as_str().unwrap_or("").split(". ").next().unwrap_or("")).is_err() {
                        break;
                    }
                }
            } else {
                let _ = writeln!(out, "{}", serde_json::to_string_pretty(&m)?);
            }
            Ok(())
        }
        Cmd::Call { tool, args, project, json: as_json, image_dir, live: use_live, session: want } => {
            let args = read_args(args)?;
            let image_dir = image_dir.unwrap_or_else(|| PathBuf::from("."));
            if use_live || want.is_some() || project.is_none() {
                let target = match session::find(want.as_deref()).unwrap_or_else(|e| fail(e)) {
                    Found::One(info) => Some(info),
                    Found::Several(all) => fail(session::choice_needed(&all, "run it again with --session <id>")),
                    // a change with no window to show it in would be thrown away: open one.
                    // Reads and printer commands run on their own, as before.
                    Found::None if project.is_none() && only3d_studio::tools::Registry::builtin().get(&tool).is_some_and(|t| t.mutates) => match session::can_open_window() {
                        Ok(()) => Some(session::open_window().unwrap_or_else(|e| fail(e))),
                        Err(why) => fail(only3d_studio::ToolError::new(
                            "no_window",
                            format!("No only3d window is open to make this change in, and none can be opened here: {why}."),
                            "pass -p <file>.only3d.json to work on a project file, or open only3d and run it again",
                        )),
                    },
                    Found::None => None,
                };
                if let Some(info) = target {
                    let Some(mut c) = LiveClient::connect(&info.socket) else {
                        fail(only3d_studio::ToolError::new("window_closed", format!("only3d {} closed just now", info.label()), "run `only3d sessions` to see what is open"))
                    };
                    c.client = Some("only3d call".into());
                    return match c.call(&tool, args, Actor::Agent) {
                        Ok(o) => print_output(&o, as_json, &image_dir, &tool),
                        Err(e) => fail(e),
                    };
                }
            }
            let mut s = match &project {
                Some(p) if p.exists() => Studio::open(p).map_err(|e| anyhow::anyhow!("{e}"))?,
                Some(p) => {
                    let mut s = Studio::new();
                    s.project_path = Some(p.clone());
                    s
                }
                None => Studio::new(),
            };
            let before = s.revision;
            // a printer action that needs the user's approval: with no window to ask, a person
            // at this terminal approves it by typing yes; without a terminal (an agent's shell),
            // it is refused
            let result = if only3d_studio::approval::gate(&tool, &args).is_some() {
                call_approved_on_terminal(&mut s, &tool, args)
            } else {
                s.call(&tool, args, Actor::Agent)
            };
            match result {
                Ok(o) => {
                    if let Some(p) = &project {
                        if s.revision != before || !p.exists() {
                            s.save(Some(p)).map_err(|e| anyhow::anyhow!("{e}"))?;
                        }
                    }
                    print_output(&o, as_json, &image_dir, &tool)
                }
                Err(e) => {
                    eprintln!("{}", serde_json::to_string_pretty(&json!({"ok": false, "error": e}))?);
                    std::process::exit(2)
                }
            }
        }
        Cmd::Slice { inputs, output, set, filament, orient, json: as_json } => {
            if inputs.is_empty() {
                bail!("give at least one model or project file");
            }
            let mut s = studio_for_files(&inputs)?;
            if orient {
                s.call("orient", json!({}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
                s.call("arrange", json!({}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            if let Some(f) = filament {
                s.call("set_filament", json!({"slot": 1, "preset": f}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            let mut overrides = serde_json::Map::new();
            for kv in set {
                let (k, v) = kv.split_once('=').with_context(|| format!("--set {kv}: expected KEY=VALUE"))?;
                let val = serde_json::from_str(v).unwrap_or(Value::String(v.to_string()));
                overrides.insert(k.to_string(), val);
            }
            if !overrides.is_empty() {
                s.call("set_process", json!({"overrides": overrides}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            let out = output.unwrap_or_else(|| {
                let p = &inputs[0];
                let stem = p.file_name().and_then(|n| n.to_str()).unwrap_or("plate").split('.').next().unwrap_or("plate").to_string();
                p.with_file_name(format!("{stem}.gcode.3mf"))
            });
            let o = s.call("export", json!({"path": out}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
            if as_json {
                let sl = s.last_slice.as_ref().map(|x| serde_json::to_value(&x.result.stats).unwrap_or(Value::Null));
                println!("{}", serde_json::to_string_pretty(&json!({"output": out, "stats": sl, "warnings": s.last_slice.as_ref().map(|x| x.result.warnings.clone())}))?);
            } else {
                println!("{}", o.text);
                if let Some(x) = &s.last_slice {
                    for w in &x.result.warnings {
                        println!("warning: {w}");
                    }
                }
            }
            Ok(())
        }
        Cmd::Render { input, output, view, width, height, toolpaths } => {
            let mut s = studio_for_files(std::slice::from_ref(&input))?;
            if toolpaths {
                s.call("slice", json!({}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            let o = s.call("render", json!({"view": view, "width": width, "height": height, "toolpaths": toolpaths}), Actor::Script).map_err(|e| anyhow::anyhow!("{e}"))?;
            let out = output.unwrap_or_else(|| input.with_extension("png"));
            std::fs::write(&out, &o.images[0].png)?;
            println!("wrote {}", out.display());
            Ok(())
        }
        Cmd::Info { input } => {
            let objs = only3d_geom::io::load(&input).map_err(|e| anyhow::anyhow!("{e}"))?;
            for o in objs {
                let r = o.mesh.analyze();
                println!(
                    "{}: {:.2} x {:.2} x {:.2} mm, {:.2} cm³, {} triangles, {}{}, overhang>45° {:.0} mm², {} bodies",
                    o.name,
                    r.size.x,
                    r.size.y,
                    r.size.z,
                    r.volume_mm3 / 1000.0,
                    r.triangles,
                    if r.watertight { "watertight" } else { "NOT watertight" },
                    if r.inverted { " (inverted)" } else { "" },
                    o.mesh.overhang_area(45.0),
                    r.components
                );
            }
            Ok(())
        }
        Cmd::Gpu { bench } => {
            print!("{}", only3d_gui::gpu_report());
            if bench {
                print!("{}", only3d_gui::gpu_bench());
            }
            Ok(())
        }
        Cmd::Sessions { json: as_json } => {
            let all = session::open_sessions();
            if as_json {
                println!("{}", serde_json::to_string_pretty(&all)?);
            } else if all.is_empty() {
                println!("No only3d session is open.");
            } else {
                for s in &all {
                    println!("{}", s.label());
                }
            }
            Ok(())
        }
        Cmd::Serve { project } => {
            let s = match project {
                Some(p) => Studio::open(&p).map_err(|e| anyhow::anyhow!("{e}"))?,
                None => Studio::new(),
            };
            let shared = std::sync::Arc::new(std::sync::Mutex::new(s));
            // kept for good: dropping it would take the session off the list
            let hosted = live::host(shared.clone(), "serve", None)?;
            only3d_studio::spools::spawn_tracker(shared, std::time::Duration::from_secs(120));
            eprintln!("only3d live session {} at {} (Ctrl-C to stop)", hosted.id(), hosted.socket.display());
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }
    }
}
