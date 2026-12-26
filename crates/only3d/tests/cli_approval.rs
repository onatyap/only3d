//! Printer actions that need the user's approval can't go around it through the command line:
//! `only3d call -p` without a window asks on the terminal, and without one (an agent's shell)
//! refuses; a batch can't carry one either. The test home has no printer, so nothing could
//! reach a printer even if a gate failed.

use std::process::{Command, Stdio};

fn run(home: &std::path::Path, tool: &str, args: &str) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_only3d"))
        .args(["call", tool, args, "-p"])
        .arg(home.join("p.only3d.json"))
        .env("ONLY3D_HOME", home)
        .env("ONLY3D_SOCKET", home.join("none.sock"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn gated_calls_need_a_person() {
    let home = std::env::temp_dir().join(format!("o3d-cli-approval-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let (ok, out) = run(&home, "printer_control", r#"{"action": "stop"}"#);
    assert!(!ok && out.contains("approval_required") && out.contains("run the same command in a terminal"), "{out}");
    let (ok, out) = run(&home, "print", r#"{"confirm": true}"#);
    assert!(!ok && !out.contains("Uploaded"), "{out}");
    let (ok, out) = run(&home, "batch", r#"{"calls": [{"tool": "printer_file", "args": {"action": "delete", "path": "/x.3mf"}}]}"#);
    assert!(!ok && out.contains("not_batchable"), "{out}");
    // heating an idle printer needs a person too; turning a heater off doesn't (it fails here
    // only because the test home has no printer)
    let (ok, out) = run(&home, "printer_set", r#"{"nozzle_temp": 220}"#);
    assert!(!ok && out.contains("approval_required"), "{out}");
    let (ok, out) = run(&home, "batch", r#"{"calls": [{"tool": "printer_set", "args": {"bed_temp": 60}}]}"#);
    assert!(!ok && out.contains("not_batchable"), "{out}");
    let (ok, out) = run(&home, "printer_set", r#"{"nozzle_temp": 0}"#);
    assert!(!ok && !out.contains("approval_required"), "{out}");
    // adding a generator (code that then runs here) needs a person; asking what it would add
    // doesn't, and nothing is approved or fetched either way
    let (ok, out) = run(&home, "generators", r#"{"action": "add", "tool": "vase", "confirm": true}"#);
    assert!(!ok && out.contains("approval_required") && out.contains("Add the generator 'vase'"), "{out}");
    let (ok, out) = run(&home, "generators", r#"{"action": "add", "tool": "vase"}"#);
    assert!(ok && out.contains("Nothing was added"), "{out}");
    let (ok, out) = run(&home, "generate", r#"{"tool": "vase"}"#);
    assert!(!ok && out.contains("generator_not_added"), "{out}");
    let (ok, out) = run(&home, "batch", r#"{"calls": [{"tool": "generators", "args": {"action": "add", "tool": "vase", "confirm": true}}]}"#);
    assert!(!ok && out.contains("not_batchable"), "{out}");
    assert!(!home.join("generators").join("approved.json").exists() && !home.join("generators").join("cache").exists());
    // positional arguments would reach the tool as its fields in order, past the gate, which
    // reads them by name: they are refused as input, directly and inside a batch. (A regression
    // here would show as no_printer: the test home has none.)
    for (tool, args) in [
        ("print", "[null, true]"),
        ("printer_control", r#"["stop", null, true]"#),
        ("printer_set", "[null, null, null, 120, 300]"),
        ("printer_file", r#"[null, "delete", "/x.3mf", null, true]"#),
        ("printer_ams", r#"[null, "load", 0, 0]"#),
        ("printer_alert", r#"[null, "resume"]"#),
        ("printer_skip_objects", "[null, [1], true]"),
        ("batch", r#"{"calls": [{"tool": "printer_control", "args": ["stop", null, true]}]}"#),
        ("batch", r#"{"calls": [{"tool": "printer_set", "args": [null, null, null, 60]}]}"#),
    ] {
        let (ok, out) = run(&home, tool, args);
        assert!(!ok && out.contains("bad_input") && out.contains("not an array"), "{tool} {args}: {out}");
    }
    let _ = std::fs::remove_dir_all(home);
}

/// F-27: a saved Bambu printer's address can change without asking for its access code again;
/// its certificate pin stays.
#[test]
fn a_printer_can_move_to_a_new_address() {
    let home = std::env::temp_dir().join(format!("o3d-cli-move-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let (ok, out) = run(&home, "printer_add", r#"{"name": "h2d", "host": "192.168.1.20", "serial": "0948AB0C1200123", "access_code": "12345678"}"#);
    assert!(ok, "{out}");
    let book = home.join("printers.json");
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&book).unwrap()).unwrap();
    v["printers"][0]["cert_sha256"] = serde_json::json!("ab".repeat(32));
    std::fs::write(&book, v.to_string()).unwrap();
    let (ok, out) = run(&home, "printer_add", r#"{"name": "h2d", "host": "10.0.0.5"}"#);
    assert!(ok && out.contains("Moved printer 'h2d' from 192.168.1.20 to 10.0.0.5"), "{out}");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&book).unwrap()).unwrap();
    let p = &v["printers"][0];
    assert_eq!((p["host"].as_str(), p["serial"].as_str(), p["access_code"].as_str()), (Some("10.0.0.5"), Some("0948AB0C1200123"), Some("12345678")), "{v}");
    assert_eq!(p["cert_sha256"].as_str(), Some("ab".repeat(32).as_str()), "the pin is kept: {v}");
    assert_eq!(v["printers"].as_array().unwrap().len(), 1);
    // a new printer still needs its code
    let (ok, out) = run(&home, "printer_add", r#"{"name": "x1", "host": "10.0.0.8", "serial": "00M09A000000001"}"#);
    assert!(!ok && out.contains("missing_field"), "{out}");
    let _ = std::fs::remove_dir_all(home);
}

/// A saved printer gets a remote route (for when this computer is away from its network) with
/// only its name, keeps it when its address changes, and loses it with "none".
#[test]
fn a_printer_gets_a_remote_route() {
    let home = std::env::temp_dir().join(format!("o3d-cli-via-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let (ok, out) = run(&home, "printer_add", r#"{"name": "h2d", "host": "127.0.0.1", "serial": "0948AB0C1200123", "access_code": "12345678"}"#);
    assert!(ok, "{out}");
    let (ok, out) = run(&home, "printer_add", r#"{"name": "h2d", "via": "127.0.0.1:1055"}"#);
    assert!(!ok && out.contains("invalid_via") && out.contains("socks5://"), "{out}");
    // a proxy that isn't running: the route is saved, and printer_status with reach says neither way answers
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let (ok, out) = run(&home, "printer_add", &format!(r#"{{"name": "h2d", "via": "socks5://me:s3cret@{dead}"}}"#));
    assert!(ok && out.contains(&format!("reached through socks5://me:********@{dead}")) && !out.contains("s3cret"), "{out}");
    let book = home.join("printers.json");
    let read = || -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(&book).unwrap()).unwrap() };
    let p = &read()["printers"][0];
    assert_eq!((p["host"].as_str(), p["access_code"].as_str()), (Some("127.0.0.1"), Some("12345678")), "address and code are kept");
    let (ok, out) = run(&home, "printer_list", "{}");
    assert!(ok && out.contains("remote route socks5://me:********@") && !out.contains("s3cret"), "{out}");
    let (ok, out) = run(&home, "printer_status", r#"{"reach": true}"#);
    assert!(ok && out.contains("doesn't answer, directly or through its remote route") && out.contains("8883 status and control (MQTT): direct: no answer, remote route: no answer"), "{out}");
    let (ok, out) = run(&home, "printer_add", r#"{"name": "h2d", "host": "127.0.0.2"}"#);
    assert!(ok, "{out}");
    assert!(read()["printers"][0]["via"].as_str().is_some_and(|v| v.contains("s3cret")), "a new address keeps the route");
    let (ok, out) = run(&home, "printer_add", r#"{"name": "h2d", "via": "none"}"#);
    assert!(ok && out.contains("remote route is removed"), "{out}");
    assert!(read()["printers"][0].get("via").is_none());
    let _ = std::fs::remove_dir_all(home);
}
