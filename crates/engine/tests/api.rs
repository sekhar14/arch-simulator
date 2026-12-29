//! The JSON the app sends, and stopping halfway.

use archsim_engine::{api, simulate, simulate_many, Design, RunConfig};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

fn design(rate: f64) -> Design {
    serde_json::from_value(serde_json::json!({
        "nodes": [
            { "id": "u", "kind": "client", "config": { "traffic": { "mode": "open", "rate": rate, "shape": { "type": "steady" } }, "timeout_ms": 1000 } },
            { "id": "d", "kind": "database", "config": { "connections": 20, "read_ms": 5 } }
        ],
        "edges": [{ "id": "e", "from": "u", "to": "d", "latency_ms": 1 }]
    }))
    .unwrap()
}
fn ask(design: &Design, run: &RunConfig, runs: u32, stop: &AtomicBool) -> Option<Vec<u8>> {
    let request = serde_json::json!({ "design": design, "run": run, "runs": runs, "traces": true });
    api::answer(&serde_json::to_vec(&request).unwrap(), stop)
}

#[test]
fn runs_side_by_side_give_what_single_runs_give() {
    let (d, run) = (design(500.0), RunConfig { duration_s: 20.0, ..RunConfig::default() });
    let study = simulate_many(&d, &run, 12).unwrap();
    assert_eq!(study.first, simulate(&d, &run).unwrap());
    let alone: f64 = (0..12)
        .map(|n| simulate(&d, &RunConfig { seed: run.seed + n, ..run.clone() }).unwrap().summary.goodput_rps)
        .sum::<f64>()
        / 12.0;
    assert!((study.goodput_rps.unwrap().mean - alone).abs() < 1e-9);
    let stop = AtomicBool::new(false);
    let once = ask(&d, &run, 5, &stop).unwrap();
    assert_eq!(once, ask(&d, &run, 5, &stop).unwrap(), "the same bytes every time");
}

#[test]
fn stops_soon_after_it_is_told_to() {
    let run = RunConfig { duration_s: 80_000.0, max_events: u64::MAX, ..RunConfig::default() };
    let (d, stop) = (design(2000.0), AtomicBool::new(false));
    std::thread::scope(|s| {
        let work = s.spawn(|| ask(&d, &run, 4, &stop));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!work.is_finished());
        stop.store(true, Relaxed);
        let asked = Instant::now();
        assert!(work.join().unwrap().is_none());
        assert!(asked.elapsed() < Duration::from_secs(3), "{:?}", asked.elapsed());
    });
}

#[test]
fn explains_what_it_cannot_read() {
    let stop = AtomicBool::new(false);
    let text = |input: &[u8]| String::from_utf8(api::answer(input, &stop).unwrap()).unwrap();
    assert!(text(b"nonsense").contains("could not be read"));
    assert!(text(br#"{"design":{"nodes":[],"edges":[]}}"#).starts_with(r#"{"issues":["#));
}
