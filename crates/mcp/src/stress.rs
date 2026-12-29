//! Questions that take many simulations. The rules are those of the app
//! (web/src/tests.ts), so both give the same answers.

use crate::design::told;
use crate::judge::{bottleneck, failures, goal, name_of, passes, share, short, unsure};
use crate::Loaded;
use archsim_engine::model::{Client, Effect, Fault, GroupKind, Kind, Shape, Traffic};
use archsim_engine::report::{simulate_many_until, RunResult, Series};
use archsim_engine::{Design, Study};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

/// Runs designs side by side. None where it was stopped first.
fn all(d: &Loaded, designs: &[Design], runs: u32, stop: &AtomicBool) -> Result<Vec<Option<Study>>, String> {
    let hands =
        (std::thread::available_parallelism().map_or(1, |n| n.get()) / runs as usize).clamp(1, designs.len().max(1));
    let next = AtomicUsize::new(0);
    let done = Mutex::new((0..designs.len()).map(|_| None).collect::<Vec<_>>());
    std::thread::scope(|s| {
        for _ in 0..hands {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Relaxed);
                if i >= designs.len() || stop.load(Relaxed) {
                    return;
                }
                let study = simulate_many_until(&designs[i], &d.run, runs, stop);
                if !stop.load(Relaxed) {
                    done.lock().unwrap()[i] = Some(study);
                }
            });
        }
    });
    let done = done.into_inner().unwrap();
    done.into_iter().map(|s| s.transpose().map_err(|i| told(&i))).collect()
}

fn scaled(design: &Design, times: f64) -> Design {
    let mut out = design.clone();
    for n in &mut out.nodes {
        let Kind::Client(Client { traffic, .. }) = &mut n.kind else { continue };
        match traffic {
            Traffic::Closed { users, .. } => *users = ((*users as f64 * times).round() as u32).max(1),
            Traffic::Open { rate, shape } => {
                *rate *= times;
                match shape {
                    Shape::Ramp { to_rate, .. } => *to_rate *= times,
                    Shape::Recorded { points } => points.iter_mut().for_each(|p| p[1] *= times),
                    _ => {}
                }
            }
        }
    }
    out
}

/// The success rate and p99 of the group of users that fares worst.
fn shown(study: &Study) -> (Option<f64>, Option<f64>) {
    let mean = |e: &Option<archsim_engine::report::Estimate>| e.as_ref().map(|e| e.mean);
    let worst = study.sources.iter().filter(|x| x.failed + x.succeeded > 0);
    let worst =
        worst.min_by(|a, b| mean(&a.success_rate).unwrap_or(0.0).total_cmp(&mean(&b.success_rate).unwrap_or(0.0)));
    match worst {
        Some(x) => (mean(&x.success_rate), mean(&x.p99_ms)),
        None => (mean(&study.success_rate), mean(&study.p99_ms)),
    }
}

/// Climbs until the goal is missed, then narrows the gap to about 5%.
pub fn find_limit(d: &Loaded, stop: &AtomicBool) -> Result<Value, String> {
    const WIDTH: usize = 3;
    let runs = d.runs.clamp(2, 3);
    let mut points: Vec<(f64, bool, Value)> = Vec::new();
    let mut missed: Vec<(f64, Study)> = Vec::new();
    let mut capped = false;
    let mut look = |times: &[f64], points: &mut Vec<(f64, bool, Value)>, capped: &mut bool| -> Result<bool, String> {
        let designs: Vec<_> = times.iter().map(|&t| scaled(&d.design, t)).collect();
        let mut studies = all(d, &designs, runs, stop)?;
        // More runs where the first few cannot tell.
        for (study, design) in studies.iter_mut().zip(&designs) {
            if study.as_ref().is_some_and(|s| unsure(d, s)) {
                *study = all(d, std::slice::from_ref(design), 10, stop)?.pop().flatten();
            }
        }
        let whole = studies.iter().all(Option::is_some);
        for (&t, study) in times.iter().zip(studies) {
            let Some(study) = study else { continue };
            if study.first.truncated {
                *capped = true;
                continue;
            }
            let ok = passes(d, &study);
            let (success, p99) = shown(&study);
            points.push((
                t,
                ok,
                json!({ "times": t, "meets_goal": ok, "success": success.map(share), "p99_ms": p99.map(short) }),
            ));
            if !ok {
                missed.push((t, study));
            }
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(whole)
    };
    // Less traffic can fare worse, for example while everything is cold. Only a
    // miss above a level that passes is a limit.
    let failed = |p: &[(f64, bool, Value)]| {
        let from = p.iter().position(|p| p.1).unwrap_or(0);
        p[from..].iter().find(|p| !p.1).map(|p| p.0)
    };
    let held = |p: &[(f64, bool, Value)]| {
        let hi = failed(p).unwrap_or(f64::INFINITY);
        p.iter().rfind(|p| p.1 && p.0 < hi).map(|p| p.0)
    };
    let mut on = true;
    for batch in [0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0].chunks(WIDTH) {
        if !on || failed(&points).is_some() || capped {
            break;
        }
        on = look(batch, &mut points, &mut capped)?;
    }
    for batch in [0.25, 0.1, 0.05, 0.02, 0.01].chunks(WIDTH) {
        if !on || points.iter().any(|p| p.1) {
            break;
        }
        on = look(batch, &mut points, &mut capped)?;
    }
    for _ in 0..5 {
        let (Some(lo), Some(hi)) = (held(&points), failed(&points)) else { break };
        if !on || hi / lo < 1.06 {
            break;
        }
        let step = (hi / lo).powf(1.0 / (WIDTH as f64 + 1.0));
        let next: Vec<f64> = (1..=WIDTH).map(|i| (lo * step.powi(i as i32) * 1000.0).round() / 1000.0).collect();
        on = look(&next, &mut points, &mut capped)?;
    }
    let (holds, breaks) = (held(&points), failed(&points));
    let mut out = json!({
        "goal": goal(d),
        "holds_up_to_times": holds,
        "misses_goal_from_times": breaks,
        "meaning": "Multiples of the traffic in the design: 2 is twice as much of every traffic source.",
        "what_gives_way": missed.iter().find(|m| Some(m.0) == breaks).map(|(times, s)| json!({ "at_times": times, "bottleneck": bottleneck(d, s), "failures": failures(d, s) })),
        "tried": points.into_iter().map(|p| p.2).collect::<Vec<_>>(),
    });
    if on && !capped && holds.is_none() {
        out["note"] = json!("Even a hundredth of the traffic misses the goal, so traffic is not the cause. Look at the planned faults, a part that fails by itself, or a goal for time that the parts cannot reach.");
    }
    if capped {
        out["note"] = json!("More traffic would take too many events to simulate, so the search ended there. Shorten run.duration_s to look further.");
    }
    if !on {
        out["incomplete"] = json!("Time ran out. The limit is somewhere between the two figures above; a missing one was not found yet. Shorten run.duration_s for a full answer.");
    }
    Ok(out)
}

struct Plan {
    part: String,
    what: &'static str,
    fault: Fault,
    /// What was lost does not come back by itself.
    stays: bool,
}

fn plans(d: &Loaded, from: f64, to: f64) -> Vec<Plan> {
    let end = d.run.duration_s;
    let mut out = Vec::new();
    let mut plan = |id: &str, what, effect, stays: bool| {
        let fault = Fault { node: id.into(), effect, start_s: from, end_s: if stays { end } else { to } };
        out.push(Plan { part: id.into(), what, fault, stays });
    };
    for n in &d.design.nodes {
        if matches!(n.kind, Kind::Client(_)) {
            continue;
        }
        plan(&n.id, "down", Effect::Crash, false);
        match &n.kind {
            Kind::Service(s) if s.instances > 1 => {
                plan(&n.id, "loses one instance", Effect::Lose { share: 1.0 / s.instances as f64 }, false)
            }
            Kind::Database(b) if b.replicas > 0 => plan(&n.id, "loses its primary", Effect::Primary, true),
            _ => {}
        }
        if !matches!(n.kind, Kind::LoadBalancer(_) | Kind::Dns(_)) {
            plan(&n.id, "ten times slower", Effect::Slow { factor: 10.0 }, false);
        }
    }
    for g in &d.design.groups {
        let holds = |n: &&archsim_engine::model::Node| {
            !matches!(n.kind, Kind::Client(_)) && d.design.around(&n.group).iter().any(|x| x.id == g.id)
        };
        if d.design.nodes.iter().any(|n| holds(&n)) {
            plan(&g.id, "down, with everything in it", Effect::Crash, false);
        }
        if g.kind == GroupKind::Cluster {
            plan(&g.id, "loses one machine", Effect::Machines { count: 1 }, true);
        }
    }
    out
}

/// Breaks one part at a time for a sixth of the run, starting at a third.
pub fn failure_drill(d: &Loaded, stop: &AtomicBool) -> Result<Value, String> {
    let (from, to) = (d.run.duration_s / 3.0, d.run.duration_s / 2.0);
    let mut calm = d.design.clone();
    calm.faults.clear();
    let plans = plans(d, from, to);
    let mut designs = vec![calm.clone()];
    designs.extend(plans.iter().map(|p| Design { faults: vec![p.fault.clone()], ..calm.clone() }));
    let mut studies = all(d, &designs, 1, stop)?.into_iter();
    let Some(usual) = studies.next().flatten().map(|s| s.first) else {
        return Err("Time ran out before the first run was done. Shorten run.duration_s.".into());
    };
    if usual.truncated {
        return Err("One run reaches the limit on simulated events, so parts would be broken after it stopped. Lower the traffic or run.duration_s.".into());
    }
    let mut rows: Vec<(f64, Option<f64>, Value)> = Vec::new();
    let mut missing = Vec::new();
    for (p, study) in plans.iter().zip(studies) {
        match study {
            Some(s) if !s.first.truncated => {
                let (during, back) = effect(&usual, &s.first, from, to, p.stays);
                rows.push((during, back, json!({ "part": p.part, "name": name_of(d, &p.part), "what": p.what, "success_during": share(during), "recovers_after_s": back.map(short) })));
            }
            _ => missing.push(format!("{}: {}", p.part, p.what)),
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.unwrap_or(1e9).total_cmp(&a.1.unwrap_or(1e9))));
    let mut out = json!({
        "broken_from_s": short(from), "broken_until_s": short(to),
        "meaning": "success_during is for the group of users that fares worst while the fault lasts. recovers_after_s is counted from the end of the fault, or from the loss of a primary or machine; null means things were not normal again by the end of the run.",
        "drills": rows.into_iter().map(|r| r.2).collect::<Vec<_>>(),
    });
    if !missing.is_empty() {
        out["incomplete"] = json!({ "why": "Time or the limit on events ran out. Shorten run.duration_s for a full answer.", "not_tried": missing });
    }
    Ok(out)
}

fn effect(usual: &RunResult, r: &RunResult, from: f64, to: f64, stays: bool) -> (f64, Option<f64>) {
    let window = usual.window_s;
    let s = &r.series;
    let last = s.offered_rps.len();
    let (w0, w1) = ((from / window).floor() as usize, ((to / window).ceil() as usize).min(last));
    let share = |s: &Series| {
        let good: f64 = s.succeeded_rps[w0..w1].iter().sum();
        let bad: f64 = s.failed_rps[w0..w1].iter().sum();
        (good + bad > 0.0).then(|| good / (good + bad))
    };
    let during = if r.sources.is_empty() {
        share(s)
    } else {
        r.sources.iter().filter_map(|g| share(&g.series)).min_by(f64::total_cmp)
    };
    // One failure more than usual is luck in a small group.
    let calm = |w: usize| {
        r.sources.iter().zip(&usual.sources).all(|(g, u)| {
            g.series.failed_rps[w] <= u.series.failed_rps[w] + 0.01 * g.series.offered_rps[w] + 1.5 / window
        })
    };
    let fine = |w: usize| {
        calm(w)
            && s.failed_rps[w] <= usual.series.failed_rps[w] + 0.01 * s.offered_rps[w]
            && s.p99_ms[w].unwrap_or(f64::INFINITY) <= usual.series.p99_ms[w].unwrap_or(0.0).max(1.0) * 2.0 + 5.0
    };
    // A lost machine does not come back, so its clock starts at the loss.
    let (start, zero) = if stays { (w0 + 1, w0) } else { (w1, w1) };
    let back = (start..last.saturating_sub(2))
        .find(|&w| (s.offered_rps[w] == 0.0 || fine(w)) && fine(w + 1) && fine(w + 2))
        .map(|w| (w - zero) as f64 * window);
    (during.unwrap_or(0.0), back)
}
