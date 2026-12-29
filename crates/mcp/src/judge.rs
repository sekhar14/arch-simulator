//! Whether a design does what it has to, and a result short enough to read.
//! The rules are those of the app (web/src/results.ts).

use crate::Loaded;
use archsim_engine::report::{too_many, Estimate, NodeResult, SourceStudy};
use archsim_engine::Study;
use serde::Deserialize;
use serde_json::{json, Value};

/// `success` is a share, not a percentage.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Targets {
    pub success: Option<f64>,
    pub p99_ms: Option<f64>,
}

fn serves(d: &Loaded, x: &SourceStudy) -> bool {
    let success = !too_many(x.failed, x.failed + x.succeeded, 1.0 - d.targets.success.unwrap_or(0.99));
    let late = match (d.targets.p99_ms, &x.p99_ms) {
        (Some(most), Some(e)) if !d.jobs.contains(&x.id) => e.high > most,
        _ => false,
    };
    success && !late
}

/// The goal is what the design asks for, or else 99% success. Every group of
/// users has to get it, judged on the cautious end of the range.
pub fn passes(d: &Loaded, study: &Study) -> bool {
    let rate = study.success_rate.as_ref();
    let enough = match d.targets.success {
        None => rate.map_or(0.0, |e| e.mean) >= 0.99,
        Some(least) => rate.is_some_and(|e| e.low >= least),
    };
    if !enough {
        return false;
    }
    if study.sources.is_empty() {
        return d.targets.p99_ms.is_none_or(|most| study.p99_ms.as_ref().is_some_and(|e| e.high <= most));
    }
    study.sources.iter().all(|x| serves(d, x))
}

/// Misses the goal only because the range is wide: the averages do meet it.
/// With few runs and a small group of users, that says little.
pub fn unsure(d: &Loaded, study: &Study) -> bool {
    if passes(d, study) {
        return false;
    }
    let mut at = study.clone();
    let narrow = |e: &mut Option<Estimate>| {
        if let Some(e) = e {
            (e.low, e.high) = (e.mean, e.mean);
        }
    };
    narrow(&mut at.success_rate);
    narrow(&mut at.p99_ms);
    at.sources.iter_mut().for_each(|x| narrow(&mut x.p99_ms));
    passes(d, &at)
}

pub fn goal(d: &Loaded) -> Value {
    json!({
        "success": d.targets.success.unwrap_or(0.99),
        "p99_ms": d.targets.p99_ms,
        "set_by": if d.targets.success.is_some() || d.targets.p99_ms.is_some() { "the design" } else { "default" },
    })
}

/// Four digits say all there is to know.
pub fn short(v: f64) -> Value {
    if v == 0.0 || !v.is_finite() {
        return if v == 0.0 { json!(0) } else { Value::Null };
    }
    let digits = (3 - v.abs().log10().floor() as i32).clamp(0, 9);
    let scale = 10f64.powi(digits);
    let v = (v * scale).round() / scale;
    if v.fract() == 0.0 && v.abs() < 1e15 {
        json!(v as i64)
    } else {
        json!(v)
    }
}
/// Five decimals. Only all is 1 and only none is 0, so that a few failures are
/// never rounded away.
pub fn share(v: f64) -> Value {
    let near = (v * 1e5).round() / 1e5;
    json!(if near == 1.0 && v < 1.0 {
        0.99999
    } else if near == 0.0 && v > 0.0 {
        0.00001
    } else {
        near
    })
}
fn range(e: &Option<Estimate>, f: fn(f64) -> Value) -> Value {
    e.as_ref().map_or(Value::Null, |e| json!({ "mean": f(e.mean), "low": f(e.low), "high": f(e.high) }))
}
fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

pub fn name_of(d: &Loaded, id: &str) -> String {
    let named = |name: &str| if name.is_empty() { id.to_string() } else { name.to_string() };
    if let Some(n) = d.design.nodes.iter().find(|n| n.id == id) {
        return named(&n.name);
    }
    if let Some(g) = d.design.groups.iter().find(|g| g.id == id) {
        return named(&g.name);
    }
    match d.design.edges.iter().find(|e| e.id == id) {
        Some(e) => format!("connection from {} to {}", name_of(d, &e.from), name_of(d, &e.to)),
        None => id.to_string(),
    }
}

fn part(d: &Loaded, n: &NodeResult) -> Option<Value> {
    let kind = &d.design.nodes.iter().find(|x| x.id == n.id)?.kind;
    if matches!(kind, archsim_engine::model::Kind::Client(_)) {
        return None;
    }
    let mut out = json!({ "id": n.id, "name": name_of(d, &n.id), "kind": kind.label(), "per_second": short(n.throughput_rps), "failed": n.failed });
    let put = &mut |key: &str, v: Value| out[key] = v;
    if n.limited > 0 {
        put("over_rate_limit", json!(n.limited));
    }
    if n.wasted > 0 {
        put("finished_too_late", json!(n.wasted));
    }
    if n.misrouted > 0 {
        put("sent_to_something_dead", json!(n.misrouted));
    }
    if let Some(m) = n.mean_instances {
        let (low, high) = n.instances_series.iter().fold((f64::MAX, 0f64), |(a, b), &x| (a.min(x), b.max(x)));
        put("instances", json!({ "mean": short(m), "fewest": low, "most": high }));
    }
    let pools: Vec<Value> = n
        .pools
        .iter()
        .map(|p| {
            let mut v = json!({
                "name": p.name,
                "slots": p.slots,
                "most_waiting": p.max_waiting,
                "mean_wait_ms": p.mean_wait_ms.map(short),
                "turned_away": p.rejected,
            });
            if p.slots.is_some() {
                v["busy"] = share(p.utilisation);
                v["busiest_moment"] = share(p.utilisation_series.iter().copied().fold(0.0, f64::max));
                v["of_that_waiting_for_other_parts"] = share(p.calling_share);
            }
            if let Some(x) = p.processor {
                v["processor"] = share(x);
            }
            v
        })
        .collect();
    put("capacity", json!(pools));
    Some(out)
}

pub fn failures(d: &Loaded, study: &Study) -> Vec<Value> {
    let all = study.first.summary.failures.iter().take(8);
    all.map(|f| json!({ "count": f.count, "reason": f.reason, "at": f.node, "name": name_of(d, &f.node) })).collect()
}
pub fn bottleneck(d: &Loaded, study: &Study) -> Value {
    study.first.bottleneck.as_ref().map_or(Value::Null, |b| {
        json!({
            "part": b.node,
            "name": name_of(d, &b.node),
            "at_its_limit": b.saturated,
            "since_s": b.since_s.map(short),
            "busy": share(b.utilisation),
            "busiest_moment": share(b.peak_utilisation),
            "because_of": if b.processor { "processor" } else { "slots" },
        })
    })
}

pub fn summary(d: &Loaded, study: &Study) -> Value {
    let r = &study.first;
    let groups: Vec<Value> = study
        .sources
        .iter()
        .map(|x| {
            json!({
                "id": x.id, "name": name_of(d, &x.id), "meets_goal": serves(d, x), "success": range(&x.success_rate, share),
                "p50_ms": range(&x.p50_ms, short), "p99_ms": range(&x.p99_ms, short),
            })
        })
        .collect();
    // A dozen moments are enough to see when it happened.
    let s = &r.series;
    let windows = s.offered_rps.len();
    let step = windows.div_ceil(12).max(1);
    let timeline: Vec<Value> = (0..windows)
        .step_by(step)
        .map(|a| {
            let b = (a + step).min(windows);
            let slowest = s.p99_ms[a..b]
                .iter()
                .flatten()
                .copied()
                .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))));
            json!({
                "from_s": short(a as f64 * r.window_s), "sent_rps": short(mean(&s.offered_rps[a..b])),
                "succeeded_rps": short(mean(&s.succeeded_rps[a..b])), "failed_rps": short(mean(&s.failed_rps[a..b])),
                "worst_p99_ms": slowest.map(short),
            })
        })
        .collect();
    let events: Vec<Value> = r
        .happenings
        .iter()
        .take(40)
        .map(|h| json!({ "at_s": short(h.at_s), "what": h.what, "where": h.at, "n": h.n }))
        .collect();
    let mut out = json!({
        "name": d.name,
        "meets_goal": passes(d, study),
        "goal": goal(d),
        "success": range(&study.success_rate, share),
        "succeeded_per_second": range(&study.goodput_rps, short),
        "p50_ms": range(&study.p50_ms, short),
        "p99_ms": range(&study.p99_ms, short),
        "bottleneck": bottleneck(d, study),
        "failures": failures(d, study),
        "user_groups": groups,
        "parts": r.nodes.iter().filter_map(|n| part(d, n)).collect::<Vec<_>>(),
        "events": events,
        "timeline": timeline,
        "about_these_numbers": format!("Averages of {} runs with 95% ranges. failures, bottleneck, parts, events and timeline describe the first run. Response times cover successful requests only.", study.runs),
    });
    if r.truncated {
        out["cut_short"] = json!(format!("The run stopped at {:.1} s of {} s, at the limit on simulated events. Lower the traffic or run.duration_s.", r.simulated_s, d.run.duration_s));
    }
    out
}
