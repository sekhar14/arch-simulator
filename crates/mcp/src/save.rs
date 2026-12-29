//! Writes a design as a file for the app, with the parts laid out.

use crate::design::{list, load, place};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Write;

/// The size of a part on the board (web/src/sketch.ts).
const PART: (f64, f64) = (190.0, 116.0);
const STEP: (f64, f64) = (280.0, 160.0);
const EDGE: f64 = 30.0;
const TITLE: f64 = 50.0;

/// Saves a design that can run. Never replaces anything but a design.
pub fn save(path: &str, design: Map<String, Value>, overwrite: bool) -> Result<String, String> {
    let to = place(path);
    if to.extension().is_none_or(|e| !e.eq_ignore_ascii_case("json")) {
        return Err("The file name must end in .json.".into());
    }
    let Value::Object(mut file) = load(Value::Object(design))?.file else { unreachable!("a design is an object") };
    lay_out(&mut file);
    file.insert("version".into(), json!(1));
    file.entry("name").or_insert_with(|| json!("Untitled design"));
    let text = serde_json::to_string_pretty(&file).expect("designs always serialise") + "\n";

    if to.exists() {
        if !overwrite {
            return Err(format!("{path} already exists. Choose another name, or set `overwrite` to replace it."));
        }
        let old: Option<Value> = std::fs::read(&to).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if !old.is_some_and(|v| v["design"]["nodes"].is_array()) {
            return Err(format!("{path} exists and is not a design, so it was left alone."));
        }
        // Beside the old one first, so a full disk never costs the old one.
        let mut part = to.clone().into_os_string();
        part.push(".part");
        std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &to)).map_err(|e| format!("{path}: {e}"))?;
    } else {
        let mut new = std::fs::File::create_new(&to).map_err(|e| format!("{path}: {e}"))?;
        new.write_all(text.as_bytes()).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(std::path::absolute(&to).unwrap_or(to).to_string_lossy().into_owned())
}

/// Requests run from left to right. Each box gets rows of its own, so it
/// never covers a part that is not in it. Positions that are there stay.
pub fn lay_out(file: &mut Map<String, Value>) {
    let Some(Value::Object(d)) = file.get_mut("design") else { return };
    let text = |o: &Map<String, Value>, k: &str| o.get(k).and_then(Value::as_str).map(String::from);
    let placed = |o: &Map<String, Value>, keys: &[&str]| keys.iter().all(|k| o.get(*k).is_some_and(Value::is_number));
    let nodes: Vec<(String, Option<String>)> =
        list(d, "nodes").map(|n| (text(n, "id").unwrap_or_default(), text(n, "group"))).collect();
    let boxes: Vec<(String, Option<String>)> =
        list(d, "groups").map(|g| (text(g, "id").unwrap_or_default(), text(g, "group"))).collect();
    let edges: Vec<(String, String)> =
        list(d, "edges").filter_map(|e| Some((text(e, "from")?, text(e, "to")?))).collect();
    if list(d, "nodes").all(|n| placed(n, &["x", "y"])) && list(d, "groups").all(|g| placed(g, &["x", "y", "w", "h"])) {
        return;
    }

    // Outermost box first. The engine has made sure that nothing loops.
    let path = |group: &Option<String>| {
        let mut out = Vec::new();
        let mut next = group.clone();
        while let Some((id, up)) = next.and_then(|g| boxes.iter().find(|b| b.0 == g)) {
            if out.contains(id) {
                break;
            }
            out.push(id.clone());
            next = up.clone();
        }
        out.reverse();
        out
    };
    let mut column: HashMap<&str, usize> = nodes.iter().map(|n| (n.0.as_str(), 0)).collect();
    for _ in 0..nodes.len() {
        for (a, b) in &edges {
            let next = column.get(a.as_str()).copied().unwrap_or(0) + 1;
            if let Some(c) = column.get_mut(b.as_str()) {
                *c = (*c).max(next);
            }
        }
    }

    // Boxes come in the order in which requests reach them.
    let paths: HashMap<&str, Vec<String>> = nodes.iter().map(|n| (n.0.as_str(), path(&n.1))).collect();
    let mut seen: Vec<Vec<String>> = Vec::new();
    let mut by_column: Vec<&(String, Option<String>)> = nodes.iter().collect();
    by_column.sort_by_key(|n| column[n.0.as_str()]);
    for n in by_column {
        for k in 0..=paths[n.0.as_str()].len() {
            let p = paths[n.0.as_str()][..k].to_vec();
            if !seen.contains(&p) {
                seen.push(p);
            }
        }
    }
    let rank = |p: &[String]| -> Vec<usize> {
        (1..=p.len()).map(|k| seen.iter().position(|s| s == &p[..k]).unwrap_or(0)).collect()
    };
    let mut bands: Vec<Vec<String>> = Vec::new();
    for n in &nodes {
        if !bands.contains(&paths[n.0.as_str()]) {
            bands.push(paths[n.0.as_str()].clone());
        }
    }
    bands.sort_by_key(|b| rank(b));

    let mut at: HashMap<String, (f64, f64)> = HashMap::new();
    let (mut y, mut before): (f64, Vec<String>) = (0.0, Vec::new());
    for band in &bands {
        let same = band.iter().zip(&before).take_while(|(a, b)| a == b).count();
        y += (before.len() - same) as f64 * EDGE + (band.len() - same) as f64 * TITLE;
        let mut rows: HashMap<usize, usize> = HashMap::new();
        for n in nodes.iter().filter(|n| &paths[n.0.as_str()] == band) {
            let c = column[n.0.as_str()];
            let row = rows.entry(c).or_insert(0);
            at.insert(n.0.clone(), (c as f64 * STEP.0, y + *row as f64 * STEP.1));
            *row += 1;
        }
        y += rows.values().max().copied().unwrap_or(0) as f64 * STEP.1;
        before = band.clone();
    }
    for n in list(d, "nodes") {
        if let Some((x, y)) = text(n, "id").and_then(|id| at.get(&id).copied()) {
            n.insert("x".into(), json!(x));
            n.insert("y".into(), json!(y));
        }
    }

    // Around the parts in it, with room for the frames of boxes inside.
    for g in list(d, "groups") {
        let id = text(g, "id").unwrap_or_default();
        let (mut left, mut top, mut right, mut bottom) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (n, p) in &paths {
            let Some(depth) = p.iter().position(|b| *b == id) else { continue };
            let inner = (p.len() - depth) as f64;
            let (x, y) = at[*n];
            left = left.min(x - inner * EDGE);
            top = top.min(y - inner * TITLE);
            right = right.max(x + PART.0 + inner * EDGE);
            bottom = bottom.max(y + PART.1 + inner * EDGE);
        }
        if left > right {
            (left, top, right, bottom) = (0.0, y + TITLE, 560.0, y + TITLE + 320.0);
            y = bottom;
        }
        for (k, v) in [("x", left), ("y", top), ("w", right - left), ("h", bottom - top)] {
            g.insert(k.into(), json!(v));
        }
    }
}
