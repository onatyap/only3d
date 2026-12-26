//! Generator tools: `generators` lists them, adds one (the user's approval, then the fetch) or
//! takes one out again, and `generate` runs one into the project.
//!
//! A generator is a script only3d runs for its models (`only3d_model::generator`). A run comes
//! in through `import_file`, so each result is an ordinary object whose shape is an `import` of
//! the script with its values; `set_params` with `object` runs it again.

use std::collections::BTreeMap;
use std::path::PathBuf;

use only3d_model::generator::{self, Generator};
use only3d_model::scad::ScadVar;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::tools::{def, scad_vars_line, ImportIn, Registry, ToolError, ToolOutput};
use crate::Studio;

#[derive(Deserialize, JsonSchema, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    List,
    Add,
    Remove,
    /// Fetch a GitHub repository and list what only3d can run in it.
    Repo,
    Guide,
}

#[derive(Deserialize, JsonSchema, Default)]
pub struct GeneratorsIn {
    /// list (default; with `tool` or `path`: its parameters), add (lets it run), remove, repo (fetch a GitHub `url`, list what runs) or guide (how to go from a link to a print).
    #[serde(default)]
    pub action: Action,
    /// A built-in generator's id, e.g. "vase".
    #[serde(default)]
    pub tool: Option<String>,
    /// Or a script (.py).
    #[serde(default)]
    pub path: Option<String>,
    /// repo: a GitHub link (repository, folder or file).
    #[serde(default)]
    pub url: Option<String>,
    /// repo: a wrapper script you wrote for it, saved as only3d_<name>.py.
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// add: false shows what it would fetch and run.
    #[serde(default)]
    pub confirm: bool,
    /// remove: also delete what was fetched.
    #[serde(default)]
    pub purge: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct GenerateIn {
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    /// e.g. {"height": 180}; the rest keep their defaults.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub position: Option<[f32; 2]>,
}

/// The generator a call names: a built-in by `tool` (written out under ~/.only3d first), or a
/// script by `path`.
fn locate(s: &Studio, tool: &Option<String>, path: &Option<String>) -> Result<Generator, ToolError> {
    let script: PathBuf = match (tool.as_deref().filter(|t| !t.is_empty()), path.as_deref().filter(|p| !p.is_empty())) {
        (Some(_), Some(_)) => return Err(ToolError::new("bad_value", "give `tool` or `path`, not both", "`tool` names a built-in generator, `path` a script of your own")),
        (None, None) => return Err(ToolError::new("bad_value", "which generator? give `tool` or `path`", "call `generators` to list the built-in ones")),
        (Some(id), None) => s.evaluator.generators.materialize(id)?,
        (None, Some(p)) => {
            let full = only3d_model::shape::resolve_path(&s.evaluator.base_dir, p);
            if !full.is_file() {
                return Err(ToolError::new("not_found", format!("{} does not exist", full.display()), "paths are relative to the project file (or absolute)"));
            }
            if !generator::is_script(&full) {
                return Err(ToolError::new("bad_value", format!("{} is not a Python script", full.display()), "generators are CadQuery or build123d scripts (.py) or OpenSCAD files (.scad); other model files go through import_file"));
            }
            full
        }
    };
    Ok(Generator::resolve(&script)?)
}

/// The .scad file a call's `path` names, if it names one. OpenSCAD files run through the user's
/// OpenSCAD, which can't start programs or reach the network, so they need no adding.
fn scad_path(s: &Studio, path: &Option<String>) -> Option<PathBuf> {
    let full = only3d_model::shape::resolve_path(&s.evaluator.base_dir, path.as_deref().filter(|p| !p.is_empty())?);
    (only3d_model::scad::is_scad(&full) && full.is_file()).then_some(full)
}

/// "added", or what is missing.
fn state(s: &Studio, g: &Generator) -> &'static str {
    let h = &s.evaluator.generators;
    match (h.approved(g), h.installed(g)) {
        (true, true) => "added",
        (true, false) => "added, not fetched yet (action add fetches it)",
        (false, _) => "not added",
    }
}

fn info(s: &Studio, g: &Generator, vars: Option<&[ScadVar]>) -> Value {
    let h = &s.evaluator.generators;
    let mut v = json!({
        "name": g.title(),
        "script": g.script,
        "sha256": g.sha256,
        "python": g.python,
        "requires": g.requires,
        "added": h.approved(g),
        "fetched": h.installed(g),
    });
    if let Some(m) = &g.manifest {
        v["tool"] = json!(m.id);
        v["version"] = json!(m.version);
        v["description"] = json!(m.description);
        v["license"] = json!(m.license);
        v["homepage"] = json!(m.homepage);
        v["outputs"] = json!(m.outputs);
    }
    if let Some(vars) = vars {
        v["params"] = json!(vars);
    }
    v
}

fn t_generators(s: &mut Studio, i: GeneratorsIn) -> Result<ToolOutput, ToolError> {
    match i.action {
        Action::List => {}
        Action::Add => return generator_add(s, i),
        Action::Remove => return generator_remove(s, i),
        Action::Repo => return generator_repo(s, i),
        Action::Guide => return Ok(ToolOutput::text(crate::repo::GUIDE)),
    }
    if let Some(scad) = scad_path(s, &i.path) {
        let file = scad.display().to_string();
        let vars = s.evaluator.scad_vars(&file)?;
        let t = if vars.is_empty() { format!("{file}: an OpenSCAD file with no customizer variables. generate runs it; it needs no adding.") } else { format!("{file}: an OpenSCAD file; generate runs it and it needs no adding.\nParameters: {}", scad_vars_line(&vars, &BTreeMap::new())) };
        return Ok(ToolOutput::text(t).with_data(json!({"script": scad, "kind": "openscad", "params": *vars})));
    }
    if i.tool.is_some() || i.path.is_some() {
        let g = locate(s, &i.tool, &i.path)?;
        let vars = s.evaluator.scad_vars(&g.script.display().to_string());
        let mut t = format!("{}: {}", g.title(), state(s, &g));
        if let Some(m) = &g.manifest {
            if !m.description.is_empty() {
                t.push_str(&format!("\n{}", m.description));
            }
            if !m.outputs.is_empty() {
                t.push_str(&format!("\nGives: {}", m.outputs.iter().map(|o| if o.description.is_empty() { o.name.clone() } else { format!("{} ({})", o.name, o.description) }).collect::<Vec<_>>().join("; ")));
            }
        }
        t.push_str(&format!("\nRuns on {}. Script: {}", g.runs_on(), g.script.display()));
        match &vars {
            Ok(v) if v.is_empty() => t.push_str("\nNo parameters."),
            Ok(v) => t.push_str(&format!("\nParameters: {}", scad_vars_line(v, &BTreeMap::new()))),
            Err(e) => t.push_str(&format!("\nParameters: not read yet ({e})")),
        }
        return Ok(ToolOutput::text(t).with_data(info(s, &g, vars.as_ref().ok().map(|v| v.as_slice()))));
    }
    let mut t = String::from("Generators make models from parameters. Each runs code that is fetched on first use, so the user adds it once (action add); then `generate` runs it.");
    let mut list = Vec::new();
    for (m, _) in generator::builtins() {
        let g = locate(s, &Some(m.id.clone()), &None)?;
        t.push_str(&format!("\n  {}: {} {} · {} · {}", m.id, m.name, m.version, state(s, &g), m.description));
        list.push(info(s, &g, None));
    }
    t.push_str("\nYour own CadQuery or build123d script works the same way: pass its `path`. With `tool` or `path`: its parameters.");
    let added: Vec<Value> = s.evaluator.generators.approvals().iter().filter(|a| !list.iter().any(|l| l["sha256"] == json!(a.sha256))).map(|a| json!({"script": a.script, "name": a.name, "requires": a.requires})).collect();
    if !added.is_empty() {
        t.push_str(&format!("\nAdded scripts: {}", added.iter().filter_map(|a| a["script"].as_str()).collect::<Vec<_>>().join(", ")));
    }
    Ok(ToolOutput::text(t).with_data(json!({"generators": list, "added_scripts": added, "folder": s.evaluator.generators.home})))
}

/// What the user is told before they add a generator.
fn plan(s: &Studio, g: &Generator) -> String {
    let h = &s.evaluator.generators;
    let mut t = format!("Adding '{}' lets only3d run this script on this computer:\n  {}\n  SHA-256 {}\n", g.title(), g.script.display(), g.sha256);
    if let Some(m) = &g.manifest {
        let by = [("by", &m.author), ("licence", &m.license), ("from", &m.homepage)].iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ");
        if !by.is_empty() {
            t.push_str(&format!("  {by}\n"));
        }
    }
    if let Some(o) = crate::repo::origin_of(&h.home, &g.script) {
        t.push_str(&format!("  from github.com/{}/{} at commit {} (licence: {})\n", o.owner, o.repo, &o.commit[..12.min(o.commit.len())], if o.license.is_empty() { "none stated" } else { &o.license }));
        if g.script.file_name().is_some_and(|n| n.to_string_lossy().starts_with("only3d_")) {
            t.push_str("  This script is a wrapper an agent wrote around that repository's code; nobody else has reviewed it.\n");
        }
        t.push_str("  It can use the other files of that repository, which this approval does not list.\n");
    }
    t.push_str(&format!("It runs on {}.", g.runs_on()));
    if h.installed(g) {
        t.push_str(" Those are here already, so nothing is downloaded.");
    } else {
        t.push_str(&format!(" Those are downloaded once into {} (about 1 GB for build123d, about 2 GB for CadQuery), not into only3d itself.", h.home.display()));
    }
    t.push_str("\nThe script and its packages are other people's code and are not sandboxed: they can do what any program you run can. Only add scripts you trust. If the script changes, only3d asks again.");
    if g.manifest.is_none() || generator::builtins().iter().all(|(m, _)| Some(m) != g.manifest.as_ref()) {
        if let Ok(src) = std::fs::read_to_string(&g.script) {
            let total = src.lines().count();
            let head: Vec<&str> = src.lines().take(40).collect();
            t.push_str(&format!("\n\nThe script{}:\n{}", if total > head.len() { format!(" (first {} of {total} lines)", head.len()) } else { String::new() }, head.join("\n")));
        }
    }
    t
}

fn generator_add(s: &mut Studio, i: GeneratorsIn) -> Result<ToolOutput, ToolError> {
    if let Some(scad) = scad_path(s, &i.path) {
        return Ok(ToolOutput::text(format!("{} is an OpenSCAD file: it needs no adding. Run it with generate.", scad.display())));
    }
    let g = locate(s, &i.tool, &i.path)?;
    let host = s.evaluator.generators.clone();
    if host.approved(&g) && host.installed(&g) {
        return Ok(ToolOutput::text(format!("'{}' is already added. Run it with generate.", g.title())).with_data(info(s, &g, None)));
    }
    let plan = plan(s, &g);
    if !i.confirm {
        return Ok(ToolOutput::text(format!("{plan}\n\nNothing was added. To add it, call generators again with action add and confirm: true; the user approves it in only3d.")).with_data(json!({"plan": plan, "generator": info(s, &g, None)})));
    }
    host.approve(&g)?;
    host.install(&g)?;
    let vars = s.evaluator.scad_vars(&g.script.display().to_string()).ok();
    let params = match &vars {
        Some(v) if !v.is_empty() => format!("\nParameters: {}", scad_vars_line(v, &BTreeMap::new())),
        _ => String::new(),
    };
    Ok(ToolOutput::text(format!("Added '{}' ({}). Run it with generate.{params}", g.title(), g.runs_on())).with_data(info(s, &g, vars.as_ref().map(|v| v.as_slice()))))
}

fn generator_remove(s: &mut Studio, i: GeneratorsIn) -> Result<ToolOutput, ToolError> {
    let host = s.evaluator.generators.clone();
    let mut t = String::new();
    if i.tool.is_some() || i.path.is_some() {
        let g = locate(s, &i.tool, &i.path)?;
        t = if host.revoke(&g)? { format!("Removed '{}': it no longer runs, and objects made with it stop rebuilding until it is added again.", g.title()) } else { format!("'{}' was not added.", g.title()) };
    } else if !i.purge {
        return Err(ToolError::new("bad_value", "which generator? give `tool` or `path`", "or purge: true to delete everything fetched for generators"));
    }
    if i.purge {
        host.purge()?;
        t.push_str(&format!("{}Deleted what was fetched for generators in {}. It is fetched again when one is next added.", if t.is_empty() { "" } else { " " }, host.home.display()));
    }
    // meshes made by a removed generator must not come from the evaluator's memory
    s.evaluator.clear_cache();
    s.evaluated = None;
    s.evaluated_plate = None;
    Ok(ToolOutput::text(t))
}

/// `action: "repo"`: fetch the repository a link names (at one commit; nothing runs) and say
/// what only3d can run in it. With `script`: save an agent's wrapper there first.
fn generator_repo(s: &mut Studio, i: GeneratorsIn) -> Result<ToolOutput, ToolError> {
    let Some(url) = i.url.as_deref().filter(|u| !u.trim().is_empty()) else {
        return Err(ToolError::new("bad_value", "repo needs `url`: a GitHub link", "e.g. generators {\"action\": \"repo\", \"url\": \"https://github.com/owner/repo\"}"));
    };
    let home = s.evaluator.generators.home.clone();
    let link = crate::repo::parse(url)?;
    let got = crate::repo::fetch(&home, &link)?;
    let o = &got.origin;
    let licence = if o.license.is_empty() { "no licence stated".to_string() } else { format!("licence {}", o.license) };
    let mut t = format!("{}/{} at commit {} ({licence}), kept in {}. Nothing was run.", o.owner, o.repo, &o.commit[..12], got.dir.display());
    let mut data = json!({"repo": format!("{}/{}", o.owner, o.repo), "commit": o.commit, "license": o.license, "folder": got.dir});
    if let Some(src) = &i.script {
        let p = crate::repo::save_wrapper(&got.dir, i.name.as_deref().unwrap_or(""), src)?;
        let g = Generator::resolve(&p)?;
        t.push_str(&format!("\nSaved your wrapper as {} (it runs on {}).\nNext: generators {{\"action\": \"add\", \"path\": \"{}\", \"confirm\": true}}, which the user approves, then generate with the same path.", p.display(), g.runs_on(), p.display()));
        data["wrapper"] = json!(p);
        return Ok(ToolOutput::text(t).with_data(data));
    }
    let found = crate::repo::inspect(&got.dir, &got.path);
    if found.candidates.is_empty() {
        t.push_str(&format!("\nNothing in {} runs in only3d as it is.", if got.path.is_empty() { "it" } else { &got.path }));
    } else {
        t.push_str(&format!("\nonly3d can run {}:", if found.total > found.candidates.len() { format!("{} files (the first {})", found.total, found.candidates.len()) } else { format!("{} file{}", found.total, if found.total == 1 { "" } else { "s" }) }));
        for c in &found.candidates {
            let what = match c.kind {
                "openscad" => "OpenSCAD".to_string(),
                "manifest" => format!("generator '{}'", c.name),
                _ => format!("{} script", c.library),
            };
            t.push_str(&format!("\n  {} · {what}, about {} parameter{} · path: {}", c.file, c.params, if c.params == 1 { "" } else { "s" }, c.path.display()));
        }
        if found.total > found.candidates.len() {
            t.push_str(&format!("\n  ... and {} more. A link to one folder or file of the repository lists just that.", found.total - found.candidates.len()));
        }
        if found.candidates.iter().any(|c| c.kind == "script") {
            t.push_str("\nA script runs on only3d's pinned release of its library (named when you add it), not on this repository's own code, so one written for a newer or older version can fail.");
        }
        t.push_str("\nNext, with the file's `path`: an OpenSCAD file runs straight away with generate (it needs OpenSCAD installed); a script or generator is added first with generators {\"action\": \"add\", \"path\": ..., \"confirm\": true}, which the user approves. generators {\"path\": ...} lists a file's real parameters.");
    }
    if !found.looks_like.is_empty() {
        t.push_str(&format!("\nIt also looks like: {}.", found.looks_like.join("; ")));
    }
    if found.candidates.is_empty() {
        t.push_str("\nNext: for a Python library that makes shapes, write a wrapper and send it as `script` with a `name`; otherwise the user uses the tool themselves and you import the file they export. generators {\"action\": \"guide\"} has the steps.");
    }
    data["candidates"] = json!(found.candidates);
    data["total"] = json!(found.total);
    data["looks_like"] = json!(found.looks_like);
    Ok(ToolOutput::text(t).with_data(data))
}

/// Check values against a generator's parameters: names, types, ranges and choices.
fn check_values(s: &Studio, file: &str, decl: &[ScadVar], vals: &BTreeMap<String, Value>) -> Result<(), ToolError> {
    for (k, v) in vals {
        let Some(d) = decl.iter().find(|d| &d.name == k) else {
            return Err(ToolError::new("unknown_variable", format!("{file} has no parameter '{k}' (it has: {})", decl.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join(", ")), "names are case-sensitive; `generators` with its `tool` or `path` lists them"));
        };
        let bad = |why: String| ToolError::new("bad_value", format!("{k}: {why}"), "numbers may be expressions over the project parameters, e.g. \"wall*2\"");
        let number = match (d.kind.as_str(), v) {
            (_, Value::Null) => None,
            ("number", Value::Number(n)) => n.as_f64(),
            ("number", Value::String(e)) => Some(only3d_model::expr::eval(e, &s.project.params).map_err(|e| bad(e.to_string()))?),
            ("boolean", Value::Bool(_)) | ("string", Value::String(_)) => None,
            (kind, _) => return Err(bad(format!("expected a {kind}"))),
        };
        if let Some(x) = number {
            if d.min.is_some_and(|m| x < m) || d.max.is_some_and(|m| x > m) {
                return Err(bad(format!("{x} is outside {}–{}", d.min.map(only3d_model::scad::fmt).unwrap_or_default(), d.max.map(only3d_model::scad::fmt).unwrap_or_default())));
            }
        }
        if !d.options.is_empty() && !v.is_null() && !d.options.iter().any(|(_, o)| o == v || (o.as_f64().is_some() && o.as_f64() == number)) {
            return Err(bad(format!("not one of {}", d.options.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>().join(", "))));
        }
    }
    Ok(())
}

/// `generate` with a .scad path: an import with its customizer variables set.
fn generate_scad(s: &mut Studio, scad: PathBuf, i: GenerateIn) -> Result<ToolOutput, ToolError> {
    let file = scad.display().to_string();
    let decl = s.evaluator.scad_vars(&file)?;
    check_values(s, &file, &decl, &i.params)?;
    let vars: BTreeMap<String, Value> = i.params.into_iter().filter(|(k, v)| !v.is_null() && decl.iter().find(|d| &d.name == k).is_none_or(|d| d.initial != *v && !(d.initial.as_f64().is_some() && d.initial.as_f64() == v.as_f64()))).collect();
    let mut out = crate::tools::t_import(s, ImportIn { path: file, id: i.id, object: None, position: i.position, plate: None, repair: false, vars })?;
    if let Some(id) = out.data.get("id").and_then(Value::as_str) {
        out.text.push_str(&format!("\nTo change it, call set_params with \"object\": \"{id}\" and the new values."));
    }
    if let Some(o) = crate::repo::origin_of(&s.evaluator.generators.home, &scad) {
        if let Some(d) = out.data.as_object_mut() {
            d.insert("from".into(), json!(o.url()));
            d.insert("license".into(), json!(o.license));
        }
    }
    Ok(out)
}

fn t_generate(s: &mut Studio, i: GenerateIn) -> Result<ToolOutput, ToolError> {
    if i.tool.is_none() {
        if let Some(scad) = scad_path(s, &i.path) {
            return generate_scad(s, scad, i);
        }
    }
    let g = locate(s, &i.tool, &i.path)?;
    let host = s.evaluator.generators.clone();
    if !host.approved(&g) || !host.installed(&g) {
        let which = match &i.tool {
            Some(t) => format!("\"tool\": \"{t}\""),
            None => format!("\"path\": \"{}\"", i.path.clone().unwrap_or_default()),
        };
        return Err(ToolError::new(
            "generator_not_added",
            format!("'{}' is {}. It runs on {}", g.title(), state(s, &g), g.runs_on()),
            format!("a generator runs code, so the user adds it once: ask them, then call generators {{\"action\": \"add\", {which}, \"confirm\": true}} and generate again"),
        ));
    }
    let file = g.script.display().to_string();
    let decl = s.evaluator.scad_vars(&file)?;
    check_values(s, &file, &decl, &i.params)?;
    // a value that is the script's own needs no override
    let vars: BTreeMap<String, Value> = i.params.into_iter().filter(|(k, v)| !v.is_null() && decl.iter().find(|d| &d.name == k).is_none_or(|d| d.initial != *v && !(d.initial.as_f64().is_some() && d.initial.as_f64() == v.as_f64()))).collect();
    let mut out = crate::tools::t_import(s, ImportIn { path: file, id: i.id, object: None, position: i.position, plate: None, repair: false, vars: vars.clone() })?;
    let ids: Vec<String> = match (out.data.get("ids").and_then(Value::as_array), out.data.get("id").and_then(Value::as_str)) {
        (Some(a), _) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        (None, Some(id)) => vec![id.to_string()],
        _ => Vec::new(),
    };
    out.text = format!("Generated with '{}'. {}", g.title(), out.text);
    if ids.len() > 1 {
        out.text.push_str(&format!("\nParameters: {}", scad_vars_line(&decl, &vars)));
    }
    if let Some(first) = ids.first() {
        out.text.push_str(&format!("\nTo change it, call set_params with \"object\": \"{first}\" and the new values: it runs again{}.", if ids.len() > 1 { ", and the other results of this run change with it" } else { "" }));
    }
    if let Some(o) = out.data.as_object_mut() {
        o.insert("ids".into(), json!(ids));
        o.insert("generator".into(), info(s, &g, None));
        o.insert("vars".into(), json!(vars));
    }
    Ok(out)
}

pub fn register(r: &mut Registry) {
    r.add(def::<GeneratorsIn>("generators", "Generators", "Parametric generators: vase, lamp, a CadQuery/build123d script by `path`, or a GitHub repository (action repo, when the user gives a link). One runs third-party code, so the user approves `add`.", false, true, t_generators));
    r.add(def::<GenerateIn>("generate", "Generate", "Run an added generator or a .scad file: what it makes comes in as objects (one per part or colour). set_params with `object` runs it again.", true, true, t_generate));
}

#[cfg(test)]
mod tests {
    use crate::tools::Actor;
    use crate::Studio;
    use serde_json::json;

    const LAMP: &str = r##"# Size of the base in mm
base = 30.0  # [10:80]
shade = 20.0  # [10:80]
style = "plain"  # [plain, tall]
_h = 40.0 if style == "tall" else 12.0
def _box(x0, w, h):
    v = [(x0 + x - w / 2, y - w / 2, z) for z in (0, h) for y in (0, w) for x in (0, w)]
    f = [(0, 2, 1), (1, 2, 3), (4, 5, 6), (5, 7, 6), (0, 1, 4), (1, 5, 4), (2, 6, 3), (3, 6, 7), (0, 4, 2), (2, 4, 6), (1, 3, 5), (3, 7, 5)]
    return v, f
show_object(_box(0, base, 10), name="base", options={"color": "#202020"})
show_object(_box(base + shade, shade, _h), name="shade", options={"color": "#F0F0F0"})
"##;

    fn python() -> Option<std::path::PathBuf> {
        ["python3", "python"].into_iter().find(|p| only3d_model::proc::command(p).args(["-c", "import sys; sys.exit(0 if sys.version_info >= (3, 9) else 1)"]).output().is_ok_and(|o| o.status.success())).map(std::path::PathBuf::from)
    }

    /// A session whose generators live in a throwaway folder and run on the machine's Python.
    fn studio(name: &str) -> Option<(Studio, std::path::PathBuf)> {
        let dir = std::env::temp_dir().join(format!("o3d_gentools_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Studio::new();
        s.evaluator.generators = only3d_model::generator::Host { home: dir.join("home"), python: Some(python()?) };
        Some((s, dir))
    }

    #[test]
    fn the_built_in_generators_are_listed_and_not_added() {
        let dir = std::env::temp_dir().join(format!("o3d_gentools_{}_list", std::process::id()));
        let mut s = Studio::new();
        s.evaluator.generators = only3d_model::generator::Host { home: dir.clone(), python: None };
        let r = s.call("generators", json!({}), Actor::Agent).unwrap();
        assert!(r.text.contains("vase: Vase") && r.text.contains("lamp: Table lamp") && r.text.contains("not added"), "{}", r.text);
        assert_eq!(r.data["generators"].as_array().unwrap().len(), 2);
        let r = s.call("generators", json!({"tool": "vase"}), Actor::Agent).unwrap();
        assert!(r.text.contains("height=140 [40–300]") && r.text.contains("build123d=="), "{}", r.text);
        // nothing runs, and nothing is fetched, before it is added
        let e = s.call("generate", json!({"tool": "vase"}), Actor::Agent).unwrap_err();
        assert!(e.code == "generator_not_added" && e.hint.contains("generators {\"action\": \"add\", \"tool\": \"vase\", \"confirm\": true}"), "{e}");
        let plan = s.call("generators", json!({"action": "add", "tool": "vase"}), Actor::Agent).unwrap();
        assert!(plan.text.contains("Nothing was added") && plan.text.contains("not sandboxed") && plan.text.contains("SHA-256"), "{}", plan.text);
        assert!(!dir.join("approved.json").exists() && !dir.join("cache").exists());
        assert_eq!(s.call("generators", json!({"tool": "nope"}), Actor::Agent).unwrap_err().code, "generator_unknown");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_script_is_added_run_and_run_again_with_new_values() {
        let Some((mut s, dir)) = studio("flow") else { return };
        let f = dir.join("lamp.py");
        std::fs::write(&f, LAMP).unwrap();
        // an import of a script that isn't added runs nothing and leaves the project as it was
        let e = s.call("import_file", json!({"path": f}), Actor::Agent).unwrap_err();
        assert_eq!(e.code, "generator_not_added");
        assert!(s.project.objects.is_empty());
        let plan = s.call("generators", json!({"action": "add", "path": f}), Actor::Agent).unwrap();
        assert!(plan.text.contains("The script:") && plan.text.contains("show_object"), "{}", plan.text);
        let r = s.call("generators", json!({"action": "add", "path": f, "confirm": true}), Actor::User).unwrap();
        assert!(r.text.contains("Added 'lamp.py'") && r.text.contains("base=30 [10–80]"), "{}", r.text);

        let e = s.call("generate", json!({"path": f, "params": {"base": 500}}), Actor::Agent).unwrap_err();
        assert!(e.code == "bad_value" && e.message.contains("outside 10–80"), "{e}");
        let e = s.call("generate", json!({"path": f, "params": {"style": "round"}}), Actor::Agent).unwrap_err();
        assert!(e.message.contains("not one of plain, tall"), "{e}");
        assert_eq!(s.call("generate", json!({"path": f, "params": {"nope": 1}}), Actor::Agent).unwrap_err().code, "unknown_variable");

        // two results: two objects, named and coloured as the script says
        let r = s.call("generate", json!({"path": f, "params": {"base": 40}}), Actor::Agent).unwrap();
        let ids: Vec<String> = r.data["ids"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        assert_eq!(ids.len(), 2, "{}", r.text);
        let names: Vec<&str> = s.project.objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["base", "shade"]);
        let colour = |s: &Studio, id: &str| s.project.filaments[s.project.object(id).unwrap().filament as usize - 1].color.clone();
        assert_eq!((colour(&s, &ids[0]), colour(&s, &ids[1])), ("#202020".to_string(), "#F0F0F0".to_string()));
        let size = |s: &mut Studio, id: &str| s.evaluated().unwrap().iter().find(|o| o.id == id).unwrap().report.size;
        assert!((size(&mut s, &ids[0]).x - 40.0).abs() < 1e-3 && (size(&mut s, &ids[1]).z - 12.0).abs() < 1e-3);

        // new values through set_params: the run's other result changes with it
        s.call("set_params", json!({"params": {"h": 25}}), Actor::Agent).unwrap();
        let r = s.call("set_params", json!({"object": ids[1], "params": {"style": "tall", "base": "h*2", "shade": 20}}), Actor::Agent).unwrap();
        assert!(r.text.contains("Changed with it (same run)") && r.data["vars"].get("shade").is_none(), "{}", r.text);
        assert!((size(&mut s, &ids[0]).x - 50.0).abs() < 1e-3 && (size(&mut s, &ids[1]).z - 40.0).abs() < 1e-3);
        // undo brings the old run back
        assert!(s.undo());
        assert!((size(&mut s, &ids[0]).x - 40.0).abs() < 1e-3);

        // removed: it no longer runs, even for values it ran with before
        let r = s.call("generators", json!({"action": "remove", "path": f}), Actor::User).unwrap();
        assert!(r.text.contains("Removed 'lamp.py'"), "{}", r.text);
        assert_eq!(s.evaluated().unwrap_err().code, "generator_not_added");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pasted link, against a stand-in for GitHub (a zip served from a folder): the repository
    /// is fetched at its commit, what runs in it is listed, a script from it still needs the
    /// user, and an agent's wrapper is saved there and marked as such.
    #[test]
    fn a_github_link_is_fetched_pinned_and_sorted() {
        let Some((mut s, dir)) = studio("repo") else { return };
        let commit = "89abcdef0123456789abcdef0123456789abcdef";
        // a CadQuery script as far as its imports say; the machine's Python has no CadQuery, so
        // it makes its boxes by hand
        let lamp = format!("try:\n    import cadquery\nexcept ImportError:\n    pass\n{LAMP}");
        crate::repo::tests::make_zip(&dir.join("gh/acme/widgets/zip/HEAD"), commit, &[("tag.scad", crate::repo::tests::SCAD), ("examples/lamp.py", &lamp), ("LICENSE", "MIT License\n"), ("pyproject.toml", "[project]\n")]);
        // file:// stands in for codeload.github.com; no other test in this process fetches
        std::env::set_var("ONLY3D_GITHUB_ZIP", format!("file:///{}", dir.join("gh").display().to_string().replace('\\', "/").trim_start_matches('/')));
        let r = s.call("generators", json!({"action": "repo", "url": "https://github.com/acme/widgets"}), Actor::Agent);
        std::env::remove_var("ONLY3D_GITHUB_ZIP");
        let r = r.unwrap();
        assert!(r.text.contains("acme/widgets at commit 89abcdef0123 (licence MIT)") && r.text.contains("Nothing was run") && r.text.contains("only3d can run 2 files"), "{}", r.text);
        assert!(r.text.contains("tag.scad · OpenSCAD") && r.text.contains("pinned release") && !r.text.contains("Python package"), "{}", r.text);
        let cands = r.data["candidates"].as_array().unwrap();
        let script = cands.iter().find(|c| c["kind"] == "script").unwrap()["path"].as_str().unwrap().to_string();
        assert!(script.contains("acme--widgets@89abcdef0123"), "{script}");
        assert!(s.project.objects.is_empty());

        // the script is third-party code: fetched, listed, and still not run until added
        assert_eq!(s.call("generate", json!({"path": script}), Actor::Agent).unwrap_err().code, "generator_not_added");
        let plan = s.call("generators", json!({"action": "add", "path": script}), Actor::Agent).unwrap();
        assert!(plan.text.contains("from github.com/acme/widgets at commit 89abcdef0123 (licence: MIT)") && plan.text.contains("does not list"), "{}", plan.text);
        s.call("generators", json!({"action": "add", "path": script, "confirm": true}), Actor::User).unwrap();
        let r = s.call("generate", json!({"path": script, "params": {"base": 40}}), Actor::Agent).unwrap();
        assert_eq!(r.data["ids"].as_array().unwrap().len(), 2, "{}", r.text);

        // a wrapper an agent wrote lands in the repository and says so when the user is asked
        std::env::set_var("ONLY3D_GITHUB_ZIP", format!("file:///{}", dir.join("gh").display().to_string().replace('\\', "/").trim_start_matches('/')));
        let w = s.call("generators", json!({"action": "repo", "url": "https://github.com/acme/widgets", "name": "box", "script": LAMP}), Actor::Agent);
        std::env::remove_var("ONLY3D_GITHUB_ZIP");
        let w = w.unwrap();
        let wrapper = w.data["wrapper"].as_str().unwrap().to_string();
        assert!(wrapper.ends_with("only3d_box.py") && w.text.contains("which the user approves"), "{}", w.text);
        // same contents as the script added above, so the hash is approved already; a changed one is not
        std::fs::write(&wrapper, format!("{LAMP}\n# changed\n")).unwrap();
        let plan = s.call("generators", json!({"action": "add", "path": wrapper}), Actor::Agent).unwrap();
        assert!(plan.text.contains("a wrapper an agent wrote") && plan.text.contains("Nothing was added"), "{}", plan.text);

        assert_eq!(s.call("generators", json!({"action": "repo", "url": "https://example.com/x/y"}), Actor::Agent).unwrap_err().code, "bad_value");
        assert_eq!(s.call("generators", json!({"action": "repo"}), Actor::Agent).unwrap_err().code, "bad_value");
        let g = s.call("generators", json!({"action": "guide"}), Actor::Agent).unwrap();
        assert!(g.text.contains("\"action\": \"repo\"") && g.text.contains("wrapper"), "{}", g.text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An OpenSCAD file needs no adding: generate runs it with its variables.
    #[test]
    fn generate_runs_an_openscad_file_with_its_variables() {
        if only3d_model::proc::command(only3d_model::scad::exe()).arg("--version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("o3d_gentools_{}_scad", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("tag.scad");
        std::fs::write(&f, crate::repo::tests::SCAD).unwrap();
        let mut s = Studio::new();
        s.evaluator.generators = only3d_model::generator::Host { home: dir.join("home"), python: None };
        let l = s.call("generators", json!({"path": f}), Actor::Agent).unwrap();
        assert!(l.text.contains("needs no adding") && l.text.contains("width=40"), "{}", l.text);
        assert_eq!(s.call("generate", json!({"path": f, "params": {"width": 500}}), Actor::Agent).unwrap_err().code, "bad_value");
        let r = s.call("generate", json!({"path": f, "params": {"width": 60}}), Actor::Agent).unwrap();
        let id = r.data["id"].as_str().unwrap().to_string();
        let size = s.evaluated().unwrap().iter().find(|o| o.id == id).unwrap().report.size;
        assert!((size.x - 60.0).abs() < 1e-3, "{size:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real thing: fetches uv, Python and build123d (hundreds of MB), then runs the
    /// built-in vase and lamp. Set ONLY3D_TEST_GENERATORS=1 to run it.
    #[test]
    fn the_built_in_generators_run_on_the_fetched_build123d() {
        if std::env::var_os("ONLY3D_TEST_GENERATORS").is_none() {
            return;
        }
        // one folder for every run of this test, so the download happens once
        let home = std::env::temp_dir().join("o3d_generators_e2e");
        let mut s = Studio::new();
        s.evaluator.generators = only3d_model::generator::Host { home, python: None };
        s.call("generators", json!({"action": "add", "tool": "vase", "confirm": true}), Actor::User).unwrap();
        s.call("generators", json!({"action": "add", "tool": "lamp", "confirm": true}), Actor::User).unwrap();
        let r = s.call("generate", json!({"tool": "vase", "params": {"height": 100, "sides": 6, "twist": 45}}), Actor::Agent).unwrap();
        let id = r.data["ids"][0].as_str().unwrap().to_string();
        let o = s.evaluated().unwrap().iter().find(|o| o.id == id).unwrap().clone();
        assert!(o.report.watertight && (o.report.size.z - 100.0).abs() < 0.1, "{}", r.text);
        let r = s.call("generate", json!({"tool": "lamp", "params": {"socket": "E14"}}), Actor::Agent).unwrap();
        assert_eq!(r.data["ids"].as_array().unwrap().len(), 2, "{}", r.text);
        for o in s.evaluated().unwrap().iter() {
            assert!(o.report.watertight, "{} is not watertight", o.id);
        }
    }
}
