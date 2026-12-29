//! `archsim run design.json`: simulate a saved design, for example in CI.
//! `archsim mcp`: let a coding agent use the simulator.

use archsim_engine::report::{too_many, Estimate, Reason};
use archsim_engine::{simulate_many, Design, RunConfig};
use serde::Deserialize;
use std::process::ExitCode;

const HELP: &str = "Simulate a design saved from the app.

  archsim run <design.json> [options]
  archsim mcp         serve a coding agent over standard input and output

  --runs <n>          repeat with n seeds, 1 to 30 (default 5)
  --seed <n>          first seed
  --duration <s>      simulated seconds
  --json              print the full result as JSON
  --max-p99 <ms>      fail unless p99 stays at or below this
  --min-success <%>   fail unless this share of requests succeeds

Without these limits, the goals saved in the design count.
Limits are judged on the cautious end of the 95% interval. With several
traffic sources, each has to meet them, except that scheduled jobs have no
limit on time.
Exit code: 0 passed, 1 a limit was missed, 2 the design could not be run.";

#[derive(Deserialize)]
struct Saved {
    design: Design,
    #[serde(default)]
    run: RunConfig,
    #[serde(default)]
    targets: Targets,
}

/// Only what the engine does not need to know.
#[derive(Deserialize)]
struct Looks {
    design: Parts,
}
#[derive(Deserialize)]
struct Parts {
    nodes: Vec<Part>,
}
#[derive(Deserialize)]
struct Part {
    id: String,
    #[serde(default)]
    look: Option<String>,
}

/// The goals set in the app. `success` is a share, not a percentage.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Targets {
    success: Option<f64>,
    p99_ms: Option<f64>,
}

fn main() -> ExitCode {
    match go(std::env::args().skip(1).collect()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

fn go(args: Vec<String>) -> Result<bool, String> {
    if args == ["mcp"] {
        return archsim_mcp::run().map(|()| true);
    }
    let mut args = args.into_iter();
    if args.next().as_deref() != Some("run") {
        return Err(HELP.into());
    }
    let (mut path, mut runs, mut seed, mut duration, mut json) = (None, 5u32, None, None, false);
    let (mut max_p99, mut min_success) = (None, None);
    while let Some(a) = args.next() {
        let mut value = || {
            let v = args.next().ok_or(format!("{a} needs a value"))?;
            v.parse::<f64>().map_err(|_| format!("{a}: \"{v}\" is not a number"))
        };
        match a.as_str() {
            "--runs" => runs = value()? as u32,
            "--seed" => seed = Some(value()? as u64),
            "--duration" => duration = Some(value()?),
            "--max-p99" => max_p99 = Some(value()?),
            "--min-success" => min_success = Some(value()?),
            "--json" => json = true,
            _ if a.starts_with('-') || path.is_some() => return Err(format!("Unknown option {a}\n\n{HELP}")),
            _ => path = Some(a),
        }
    }
    let path = path.ok_or(HELP)?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let looks: Looks = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    let mut file: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    if let Some(drawing) = file.get_mut("design").and_then(serde_json::Value::as_object_mut) {
        archsim_mcp::fill(drawing);
    }
    let mut saved: Saved = serde_json::from_value(file).map_err(|e| format!("{path}: {e}"))?;
    saved.run.seed = seed.unwrap_or(saved.run.seed);
    saved.run.duration_s = duration.unwrap_or(saved.run.duration_s);
    let study = simulate_many(&saved.design, &saved.run, runs)
        .map_err(|issues| issues.iter().map(|i| i.message.as_str()).collect::<Vec<_>>().join("\n"))?;

    if json {
        println!("{}", serde_json::to_string(&study).unwrap());
    } else {
        let show = |name: &str, e: &Option<Estimate>, scale: f64, unit: &str| match e {
            Some(e) => println!(
                "{name:<14}{:>10.2}{unit}   (95%: {:.2} to {:.2})",
                e.mean * scale,
                e.low * scale,
                e.high * scale
            ),
            None => println!("{name:<14}{:>10}", "no data"),
        };
        println!("{} runs, seeds {} to {}", study.runs, saved.run.seed, saved.run.seed + study.runs as u64 - 1);
        show("success", &study.success_rate, 100.0, " %");
        show("answered", &study.goodput_rps, 1.0, " /s");
        show("p50", &study.p50_ms, 1.0, " ms");
        show("p95", &study.p95_ms, 1.0, " ms");
        show("p99", &study.p99_ms, 1.0, " ms");
        for s in &study.sources {
            show(&format!("  {}", s.id), &s.success_rate, 100.0, " %");
        }
        for f in study.first.summary.failures.iter().take(5) {
            let why = match f.reason {
                Reason::Timeout => "timed out waiting for",
                Reason::Overloaded => "turned away by",
                Reason::Crashed => "hit a crashed",
                Reason::Error => "got an error from",
                Reason::Limited => "went over the rate limit of",
                Reason::Full => "were held back by the limit on calls to",
                Reason::Blocked => "were stopped by a circuit breaker before",
            };
            println!("  first run: {} {why} {}", f.count, f.node);
        }
        if let Some(b) = &study.first.bottleneck {
            let state = if b.saturated { "is the bottleneck" } else { "is closest to its limit" };
            println!("  first run: {} {state} ({:.0}% busy)", b.node, b.utilisation * 100.0);
        }
        if study.first.truncated {
            println!("  stopped early at the event limit, {:.1} s in", study.first.simulated_s);
        }
    }
    let max_p99 = max_p99.or(saved.targets.p99_ms);
    let min_success = min_success.or(saved.targets.success.map(|s| s * 100.0));
    let mut passed = true;
    for s in &study.sources {
        let job = looks.design.nodes.iter().any(|n| n.id == s.id && n.look.as_deref() == Some("job"));
        if let (Some(limit), Some(e), false) = (max_p99, &s.p99_ms, job) {
            if e.high > limit {
                eprintln!("FAILED: p99 of {} is not reliably within {limit} ms", s.id);
                passed = false;
            }
        }
        if let Some(limit) = min_success {
            if too_many(s.failed, s.failed + s.succeeded, 1.0 - limit / 100.0) {
                eprintln!("FAILED: success of {} is below {limit}%", s.id);
                passed = false;
            }
        }
    }
    if let (Some(limit), true) = (max_p99, study.sources.is_empty()) {
        if study.p99_ms.as_ref().is_none_or(|e| e.high > limit) {
            eprintln!("FAILED: p99 is not reliably within {limit} ms");
            passed = false;
        }
    }
    if let Some(limit) = min_success {
        if study.success_rate.as_ref().is_none_or(|e| e.low * 100.0 < limit) {
            eprintln!("FAILED: success is not reliably at least {limit}%");
            passed = false;
        }
    }
    Ok(passed)
}
