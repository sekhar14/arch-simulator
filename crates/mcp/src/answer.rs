//! Checks somebody's answer to a practice problem: does their version meet the
//! goal of the problem, under the conditions of the problem?

use crate::judge::{bottleneck, failures, name_of, passes, summary};
use crate::Loaded;
use archsim_engine::model::Kind;
use archsim_engine::report::simulate_many_until;
use archsim_engine::Study;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The goal, the length of the run and the seed always come from the problem,
/// so changing those in the answer has no effect.
pub fn check_answer(problem: &Loaded, mut answer: Loaded, stop: &AtomicBool) -> Result<Value, String> {
    answer.targets = problem.targets;
    answer.run = problem.run.clone();
    answer.runs = problem.runs;
    answer.jobs = problem.jobs.clone();
    let run = |d: &Loaded| -> Result<Study, String> {
        let study = simulate_many_until(&d.design, &d.run, d.runs, stop).map_err(|i| crate::design::told(&i))?;
        if stop.load(Relaxed) {
            return Err("Both runs together take too long, so there is no result. Give the problem a shorter run.duration_s, fewer runs or less traffic.".into());
        }
        Ok(study)
    };
    let (before, after) = (run(problem)?, run(&answer)?);
    let conditions = conditions_changed(problem, &answer);
    let met = passes(&answer, &after);
    let mut out = json!({
        "solved": met && conditions.is_empty() && !passes(problem, &before),
        "problem": {
            "meets_goal": passes(problem, &before),
            "bottleneck": bottleneck(problem, &before),
            "failures": failures(problem, &before),
        },
        "conditions_changed": conditions,
        "changes": changes(problem, &answer),
        "answer": summary(&answer, &after),
    });
    if passes(problem, &before) {
        out["note"] = json!("The problem already meets its goal, so there is nothing to solve.");
    } else if met && !conditions.is_empty() {
        out["note"] =
            json!("The answer meets the goal, but under easier or different conditions than the problem sets.");
    }
    Ok(out)
}

fn json_of(v: &impl serde::Serialize) -> Value {
    serde_json::to_value(v).expect("designs always serialise")
}

/// What an answer has to leave alone: who comes, what goes wrong, and how
/// somebody else's service behaves.
fn conditions_changed(problem: &Loaded, answer: &Loaded) -> Vec<String> {
    let mut out = Vec::new();
    for n in &problem.design.nodes {
        let now = answer.design.nodes.iter().find(|x| x.id == n.id).map(|x| &x.kind);
        let name = name_of(problem, &n.id);
        match (&n.kind, now) {
            (Kind::Client(_), None) => out.push(format!("{name} was removed, with its traffic")),
            (Kind::Client(a), Some(Kind::Client(b))) => {
                let (a, b) = (json_of(a), json_of(b));
                for key in ["traffic", "write_ratio"] {
                    compare(&a[key], &b[key], &format!("{name}: {key}"), &mut out);
                }
            }
            (Kind::External(a), Some(Kind::External(b))) => {
                compare(&json_of(a), &json_of(b), &format!("{name}:"), &mut out)
            }
            (Kind::Client(_) | Kind::External(_), Some(other)) => {
                out.push(format!("{name} was turned into a {}", other.label()))
            }
            _ => {}
        }
    }
    let faults = |d: &Loaded| d.design.faults.iter().map(json_of).collect::<Vec<_>>();
    let (a, b) = (faults(problem), faults(answer));
    out.extend(a.iter().filter(|f| !b.contains(f)).map(|f| format!("this fault was removed or changed: {f}")));
    out.extend(b.iter().filter(|f| !a.contains(f)).map(|f| format!("this fault is new: {f}")));
    out
}

/// Everything that is different, in words. Positions and colours are not.
fn changes(a: &Loaded, b: &Loaded) -> Vec<String> {
    let mut out = Vec::new();
    let parts = |d: &Loaded| -> Vec<(String, String, Value)> {
        let nodes = d.design.nodes.iter().map(|n| (n.id.clone(), n.kind.label().to_string(), json_of(n)));
        let boxes = d.design.groups.iter().map(|g| (g.id.clone(), "box".to_string(), json_of(g)));
        nodes.chain(boxes).collect()
    };
    let wires = |d: &Loaded| -> Vec<(String, Value)> {
        let name = |e: &archsim_engine::model::Edge| format!("{} to {}", name_of(d, &e.from), name_of(d, &e.to));
        d.design.edges.iter().map(|e| (name(e), json_of(e))).collect()
    };
    let (was, now) = (parts(a), parts(b));
    for (id, kind, v) in &was {
        match now.iter().find(|x| x.0 == *id) {
            None => out.push(format!("removed {} ({kind})", name_of(a, id))),
            Some((_, k, _)) if k != kind => out.push(format!("{} is now a {k} instead of a {kind}", name_of(a, id))),
            Some((_, _, w)) => compare(v, w, &format!("{}:", name_of(a, id)), &mut out),
        }
    }
    for (id, kind, _) in now.iter().filter(|x| !was.iter().any(|y| y.0 == x.0)) {
        out.push(format!("added {} ({kind})", name_of(b, id)));
    }
    // A connection that was drawn again has another id, but is the same one.
    let same = |x: &Value, y: &Value| x["from"] == y["from"] && x["to"] == y["to"];
    let (was, now) = (wires(a), wires(b));
    for (name, v) in &was {
        match now.iter().find(|x| same(&x.1, v)) {
            None => out.push(format!("removed the connection from {name}")),
            Some((_, w)) => {
                let bare = |v: &Value| {
                    let mut m = v.as_object().cloned().unwrap_or_default();
                    m.remove("id");
                    Value::Object(m)
                };
                compare(&bare(v), &bare(w), &format!("connection from {name}:"), &mut out);
            }
        }
    }
    for (name, _) in now.iter().filter(|x| !was.iter().any(|y| same(&x.1, &y.1))) {
        out.push(format!("added a connection from {name}"));
    }
    out
}

/// Names each setting that differs, with both values.
fn compare(a: &Value, b: &Value, at: &str, out: &mut Vec<String>) {
    if a == b {
        return;
    }
    // Numbers like 3 and 3.0 are the same.
    if let (Some(x), Some(y)) = (a.as_f64(), b.as_f64()) {
        if x == y {
            return;
        }
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys = x.keys().chain(y.keys().filter(|k| !x.contains_key(*k)));
            for k in keys {
                let deeper = if k == "config" { at.to_string() } else { format!("{at} {k}") };
                compare(x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), &deeper, out);
            }
        }
        _ => {
            // 8, not 8.0.
            let plain = |v: &Value| v.as_f64().map_or_else(|| v.to_string(), |x| x.to_string());
            out.push(format!("{at} {} -> {}", plain(a), plain(b)));
        }
    }
}
