//! Reads a design strictly. The engine skips settings it does not know, which
//! suits old files, but an agent that misspells one has to hear about it: the
//! result would be about another system than it thinks.

use crate::judge::Targets;
use crate::Source;
use archsim_engine::model::Issue;
use archsim_engine::{Design, RunConfig};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

const MOST_BYTES: u64 = 5_000_000;

pub struct Loaded {
    pub name: String,
    pub design: Design,
    pub run: RunConfig,
    pub runs: u32,
    pub targets: Targets,
    /// Traffic sources that are scheduled jobs. Nobody waits for them.
    pub jobs: Vec<String>,
    /// The whole file, with what was left out filled in.
    pub file: Value,
}

pub fn told(issues: &[Issue]) -> String {
    let lines: Vec<_> = issues
        .iter()
        .take(20)
        .map(|i| match &i.at {
            Some(at) => format!("- {at}: {}", i.message),
            None => format!("- {}", i.message),
        })
        .collect();
    format!("This design cannot run yet:\n{}", lines.join("\n"))
}

/// An agent on Windows may talk to a server in WSL, which knows C:\ as /mnt/c.
pub fn place(path: &str) -> PathBuf {
    let b = path.as_bytes();
    if cfg!(target_os = "linux")
        && b.len() > 2
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && matches!(b[2], b'\\' | b'/')
    {
        return format!("/mnt/{}/{}", (b[0] as char).to_ascii_lowercase(), path[3..].replace('\\', "/")).into();
    }
    path.into()
}

pub fn read(from: &Source) -> Result<Loaded, String> {
    let value = match (&from.path, &from.design) {
        (Some(path), None) => {
            let place = place(path);
            let size = std::fs::metadata(&place).map_err(|e| format!("{path}: {e}"))?.len();
            if size > MOST_BYTES {
                return Err(format!("{path} is too large to be a design."));
            }
            let text = std::fs::read_to_string(&place).map_err(|e| format!("{path}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("{path} is not valid JSON: {e}"))?
        }
        (None, Some(design)) => Value::Object(design.clone()),
        _ => return Err("Give either `path` or `design`.".into()),
    };
    load(value)
}

pub fn load(value: Value) -> Result<Loaded, String> {
    let Value::Object(mut file) = value else {
        return Err("A design is a JSON object. Call `guide` for the format.".into());
    };
    // Only the drawing is fine too.
    if !file.contains_key("design") && file.contains_key("nodes") {
        file = Map::from_iter([("design".to_string(), Value::Object(file))]);
    }
    let Some(Value::Object(drawing)) = file.get_mut("design") else {
        return Err(
            "The design has no \"design\" object with \"nodes\" and \"edges\". Call `guide` for the format.".into()
        );
    };
    fill(drawing);

    let design: Design = serde_json::from_value(Value::Object(drawing.clone()))
        .map_err(|e| format!("This design could not be read: {e}. Call `guide` for the format."))?;
    let run_given = file.get("run").cloned().unwrap_or_else(|| json!({}));
    let run: RunConfig =
        serde_json::from_value(run_given.clone()).map_err(|e| format!("\"run\" could not be read: {e}"))?;
    let targets_given = file.get("targets").cloned().unwrap_or_else(|| json!({}));
    let targets: Targets = serde_json::from_value(targets_given)
        .map_err(|e| format!("\"targets\" could not be read: {e}. Use {{\"success\": 0.99, \"p99_ms\": 500}}."))?;
    if targets.success.is_some_and(|s| !(0.0..=1.0).contains(&s)) {
        return Err("targets.success is a share between 0 and 1, for example 0.99.".into());
    }

    let mut wrong = Vec::new();
    for k in file.keys() {
        if !["version", "name", "about", "design", "run", "runs", "targets", "currency"].contains(&k.as_str()) {
            wrong.push(format!("- \"{k}\" does not belong at the top level"));
        }
    }
    let known = serde_json::to_value(&design).expect("designs always serialise");
    strangers(&file["design"], &known, "design", &mut wrong);
    strangers(&run_given, &serde_json::to_value(&run).expect("settings always serialise"), "run", &mut wrong);
    if !wrong.is_empty() {
        wrong.truncate(20);
        return Err(format!("Some settings do not exist, so nothing was simulated:\n{}", wrong.join("\n")));
    }
    let issues = design.check(&run);
    if !issues.is_empty() {
        return Err(told(&issues));
    }

    let runs = match file.get("runs") {
        None | Some(Value::Null) => 5,
        Some(v) => {
            v.as_u64().filter(|n| (1..=30).contains(n)).ok_or("\"runs\" must be a whole number from 1 to 30.")? as u32
        }
    };
    let jobs = file["design"]["nodes"].as_array().into_iter().flatten();
    let jobs = jobs.filter(|n| n["look"] == "job").filter_map(|n| n["id"].as_str().map(String::from)).collect();
    let name = file.get("name").and_then(Value::as_str).unwrap_or("Untitled design").to_string();
    Ok(Loaded { name, design, run, runs, targets, jobs, file: Value::Object(file) })
}

/// What the app would fill in when it opens the file, so that both see the
/// same design.
pub fn fill(drawing: &mut Map<String, Value>) {
    let defaults = crate::guide::defaults();
    for n in list(drawing, "nodes") {
        let kind = n.get("kind").and_then(Value::as_str).and_then(|k| defaults.iter().find(|d| d.0 == k));
        let config = n.entry("config").or_insert_with(|| json!({}));
        // The engine reads a timeout or retry that is left out as none at all.
        // The guide promises, and the app fills in, the default of the kind.
        if let (Some((_, all)), Some(config)) = (kind, config.as_object_mut()) {
            for (key, _) in crate::guide::WAITING {
                if let (Some(v), false) = (all.get(key), config.contains_key(key)) {
                    config.insert(key.into(), v.clone());
                }
            }
        }
    }
    for e in list(drawing, "edges") {
        if !e.contains_key("id") {
            if let (Some(a), Some(b)) = (e.get("from").and_then(Value::as_str), e.get("to").and_then(Value::as_str)) {
                let id = format!("{a}-{b}");
                e.insert("id".into(), id.into());
            }
        }
        e.entry("latency_ms").or_insert_with(|| json!(1));
    }
}
pub fn list<'a>(of: &'a mut Map<String, Value>, key: &str) -> impl Iterator<Item = &'a mut Map<String, Value>> {
    of.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut)
}

/// Where the app keeps what the engine has no use for.
fn drawn(path: &str, key: &str) -> bool {
    let part = path.starts_with("design.nodes[") && path.ends_with(']');
    let boxed = path.starts_with("design.groups[") && path.ends_with(']');
    let wire = path.starts_with("design.edges[") && path.ends_with(']');
    match key {
        "x" | "y" | "cost" | "group" => part || boxed,
        "look" => part,
        "w" | "h" => boxed,
        "limit" => wire,
        _ => false,
    }
}

/// Lists every setting that was given but not understood.
fn strangers(given: &Value, known: &Value, path: &str, out: &mut Vec<String>) {
    match (given, known) {
        (Value::Object(g), Value::Object(k)) => {
            for (key, v) in g {
                match k.get(key) {
                    Some(k) => strangers(v, k, &format!("{path}.{key}"), out),
                    None if drawn(path, key) => {}
                    None => {
                        let names: Vec<_> = k.keys().map(String::as_str).collect();
                        out.push(format!("- {path}: there is no \"{key}\". It has: {}", names.join(", ")));
                    }
                }
            }
        }
        (Value::Array(g), Value::Array(k)) => {
            for (i, (g, k)) in g.iter().zip(k).enumerate() {
                let at = g.get("id").and_then(Value::as_str).map_or_else(|| i.to_string(), String::from);
                strangers(g, k, &format!("{path}[{at}]"), out);
            }
        }
        _ => {}
    }
}
