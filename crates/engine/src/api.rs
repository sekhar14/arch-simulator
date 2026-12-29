//! One request in JSON, one answer in JSON. The app talks to the engine this
//! way, in the browser as well as on the desktop.

use crate::model::Issue;
use crate::report::simulate_many_until;
use crate::sim::trace_until;
use crate::{Design, RunConfig, Study};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[derive(Deserialize)]
struct Request {
    design: Design,
    #[serde(default)]
    run: RunConfig,
    #[serde(default = "one")]
    runs: u32,
    /// Also follow a typical, a slow and a failed request.
    #[serde(default)]
    traces: bool,
}
fn one() -> u32 {
    1
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Answer {
    Study(Box<Study>),
    Issues(Vec<Issue>),
}

fn run(r: &Request, stop: &AtomicBool) -> Result<Study, Vec<Issue>> {
    let follow = || if r.traces { trace_until(&r.design, &r.run, stop) } else { Ok(Vec::new()) };
    let study = || simulate_many_until(&r.design, &r.run, r.runs, stop);
    let (study, traces) = if cfg!(target_arch = "wasm32") {
        (study(), follow())
    } else {
        std::thread::scope(|s| {
            let traces = s.spawn(follow);
            (study(), traces.join().expect("following a request stopped unexpectedly"))
        })
    };
    let mut study = study?;
    study.traces = traces?;
    Ok(study)
}

/// None when `stop` was set before it was done.
pub fn answer(input: &[u8], stop: &AtomicBool) -> Option<Vec<u8>> {
    let result = match serde_json::from_slice::<Request>(input) {
        Ok(r) => run(&r, stop),
        Err(e) => Err(vec![Issue { at: None, message: format!("This design could not be read: {e}") }]),
    };
    if stop.load(Relaxed) {
        return None;
    }
    let answer = match result {
        Ok(study) => Answer::Study(Box::new(study)),
        Err(issues) => Answer::Issues(issues),
    };
    Some(serde_json::to_vec(&answer).expect("results always serialise"))
}
