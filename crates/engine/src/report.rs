//! What a run tells you.

use crate::model::{Design, Issue, Kind, RunConfig};
use crate::sim::simulate_until;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The caller gave up waiting.
    Timeout,
    /// Turned away because the waiting line was full.
    Overloaded,
    /// The part was down.
    Crashed,
    /// The part answered with an error.
    Error,
    /// Over the part's rate limit.
    Limited,
    /// Not sent: the caller's circuit breaker was open.
    Blocked,
    /// Not sent: the connection already carried as many calls as allowed.
    Full,
}

fn zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FailureGroup {
    pub reason: Reason,
    pub node: String,
    pub count: u64,
}

/// Counts cover requests that began after the warm-up. Response times cover
/// the successful ones, measured from the client and including its retries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub offered: u64,
    pub succeeded: u64,
    pub failed: u64,
    /// Still in progress when the run ended.
    pub unfinished: u64,
    /// Calls the client made, counting retries.
    pub attempts: u64,
    pub offered_rps: f64,
    pub goodput_rps: f64,
    pub success_rate: Option<f64>,
    pub mean_ms: Option<f64>,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub failures: Vec<FailureGroup>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoolResult {
    pub name: String,
    pub slots: Option<u32>,
    pub utilisation: f64,
    pub mean_busy: f64,
    pub mean_waiting: f64,
    pub max_waiting: u64,
    pub mean_wait_ms: Option<f64>,
    pub rejected: u64,
    /// Share of busy time spent waiting for other parts to answer.
    pub calling_share: f64,
    pub utilisation_series: Vec<f64>,
    /// How busy the processor was, when it has a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processor: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub processor_series: Vec<f64>,
    pub waiting_series: Vec<f64>,
    pub rejected_series: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeResult {
    pub id: String,
    pub arrivals: u64,
    pub completed: u64,
    pub failed: u64,
    /// Finished after the caller had given up.
    pub wasted: u64,
    pub mean_stay_ms: Option<f64>,
    pub throughput_rps: f64,
    pub arrivals_series: Vec<f64>,
    pub completed_series: Vec<f64>,
    pub failed_series: Vec<f64>,
    pub down_series: Vec<bool>,
    pub pools: Vec<PoolResult>,
    /// Turned away by its rate limit.
    #[serde(default, skip_serializing_if = "zero")]
    pub limited: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limited_series: Vec<f64>,
    /// Requests a load balancer sent to something dead before it noticed.
    #[serde(default, skip_serializing_if = "zero")]
    pub misrouted: u64,
    /// Share of reads a cache answered, when it can lose its contents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hit_series: Vec<Option<f64>>,
    /// Windows in which a database had no primary.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_primary_series: Vec<bool>,
    /// Confirmed writes a failover threw away.
    #[serde(default, skip_serializing_if = "zero")]
    pub lost_writes: u64,
    /// Requests that had to wait for a new copy of a function to start.
    #[serde(default, skip_serializing_if = "zero")]
    pub cold: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cold_series: Vec<f64>,
    /// Requests that needed a DNS lookup first.
    #[serde(default, skip_serializing_if = "zero")]
    pub lookups: u64,
    /// Instances taking traffic, when their number can change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances_series: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_instances: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeResult {
    pub id: String,
    pub calls: u64,
    pub failed: u64,
    pub calls_series: Vec<f64>,
    pub failed_series: Vec<f64>,
    /// Not sent, because the circuit breaker was open.
    #[serde(default, skip_serializing_if = "zero")]
    pub blocked: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_series: Vec<f64>,
    /// Not sent, because of the limit on calls at once.
    #[serde(default, skip_serializing_if = "zero")]
    pub full: u64,
    /// Times the caller carried on without an answer.
    #[serde(default, skip_serializing_if = "zero")]
    pub skipped: u64,
}

/// One part's share in one request. Times are in ms since the request began.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub node: String,
    /// Index of the span that made this call.
    pub parent: Option<usize>,
    pub sent_ms: f64,
    pub reached_ms: Option<f64>,
    pub work_ms: Option<f64>,
    pub worked_ms: Option<f64>,
    pub ended_ms: Option<f64>,
    /// When the caller stopped waiting, if it did.
    pub gave_up_ms: Option<f64>,
    pub failure: Option<Reason>,
}

/// One real request from the first run, followed through every part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    /// "typical" (p50), "slow" (p99) or "failed".
    pub what: String,
    pub began_s: f64,
    pub took_ms: Option<f64>,
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub offered_rps: Vec<f64>,
    pub succeeded_rps: Vec<f64>,
    pub failed_rps: Vec<f64>,
    pub p50_ms: Vec<Option<f64>>,
    pub p99_ms: Vec<Option<f64>>,
}

/// What became of the requests of one client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceResult {
    pub id: String,
    pub summary: Summary,
    pub series: Series,
}

/// The part that limits the system. Not saturated means it is only the
/// closest to its limit, and the system coped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bottleneck {
    pub node: String,
    pub pool: String,
    pub saturated: bool,
    pub since_s: Option<f64>,
    pub utilisation: f64,
    /// The busiest moment (one window) of the run.
    pub peak_utilisation: f64,
    pub calling_share: f64,
    /// The processor ran out, not the slots.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub processor: bool,
}

/// The machines of a cluster over time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupResult {
    pub id: String,
    pub machines_series: Vec<f64>,
    /// Share of the processor cores that pods have asked for.
    pub used_series: Vec<f64>,
    /// Pods waiting for room.
    pub waiting_series: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// The autoscaler asked for `n` instances in all.
    ScaledUp,
    ScaledDown,
    /// `n` pods found no room.
    NoRoom,
    /// All pods have a place again.
    AllPlaced,
    MachineOrdered,
    MachineAdded,
    MachinesLost,
    /// A dead machine was noticed: `n` pods get no more requests.
    MachineNoticed,
    /// `n` pods of dead machines are being replaced.
    PodsReplaced,
    ReleaseBegan,
    ReleaseDone,
    RollbackBegan,
    RollbackDone,
    /// A replica became the primary.
    Promoted,
    /// Health checks took this part out of use, or back in.
    CheckedOut,
    CheckedIn,
    /// The circuit breaker of a connection opened, or closed again.
    BreakerOpened,
    BreakerClosed,
}

/// Something that happened by itself during a run, for telling the story.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Happening {
    pub at_s: f64,
    /// A part, a box or a connection.
    pub at: String,
    pub what: What,
    #[serde(default)]
    pub n: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunResult {
    pub seed: u64,
    pub simulated_s: f64,
    pub measured_s: f64,
    pub window_s: f64,
    pub events: u64,
    /// True when the event limit stopped the run early.
    pub truncated: bool,
    pub summary: Summary,
    pub nodes: Vec<NodeResult>,
    pub edges: Vec<EdgeResult>,
    pub series: Series,
    /// Each client by itself, when there are several. A busy one would
    /// otherwise hide what happens to a quiet one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceResult>,
    pub bottleneck: Option<Bottleneck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupResult>,
    /// The first few hundred, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub happenings: Vec<Happening>,
}

/// Nearest rank over sorted nanoseconds, in milliseconds.
pub(crate) fn percentile<T>(sorted: &[T], p: f64, ns: impl Fn(&T) -> u64) -> Option<f64> {
    (!sorted.is_empty()).then(|| ns(&sorted[rank(sorted.len(), p)]) as f64 / 1e6)
}
pub(crate) fn rank(len: usize, p: f64) -> usize {
    ((p * len as f64).ceil() as usize).clamp(1, len) - 1
}

/// A pool is saturated when it turns calls away, or stays full with calls
/// waiting for three windows in a row. When a part and something it calls
/// are both saturated, the one further down is the cause: the callers are
/// only stuck behind it. A queue exists to hold a backlog, so it only counts
/// when it overflows or its backlog is still growing at the end.
pub(crate) fn find_bottleneck(design: &Design, nodes: &[NodeResult], window_s: f64) -> Option<Bottleneck> {
    let onset = |i: usize, p: &PoolResult| {
        let n = p.utilisation_series.len();
        let overflow = (0..n).find(|&w| p.rejected_series[w] > 0.0);
        if matches!(design.nodes[i].kind, Kind::Queue(_) | Kind::Stream(_)) {
            let mean = |from: usize| p.waiting_series[from..from + n / 10].iter().sum::<f64>() / (n / 10) as f64;
            // Up on the middle of the run, and not on its way down again.
            let (middle, late, last) = (mean(n / 2), mean(n - 2 * (n / 10)), mean(n - n / 10));
            let growing = last > 10.0 && last > middle * 1.05 && last > late;
            return overflow
                .or_else(|| growing.then(|| p.waiting_series.iter().rposition(|&x| x < 1.0).map_or(0, |w| w + 1)));
        }
        let hot = |w: usize| p.processor_series.get(w).is_some_and(|&x| x >= 0.98);
        let full = |w: usize| hot(w) || p.utilisation_series[w] >= 0.98 && p.waiting_series[w] > 0.5;
        let stuck = (0..n.saturating_sub(2)).find(|&w| full(w) && full(w + 1) && full(w + 2));
        overflow.into_iter().chain(stuck).min()
    };
    let all: Vec<(usize, &PoolResult, Option<usize>)> = nodes
        .iter()
        .enumerate()
        .flat_map(|(i, n)| n.pools.iter().map(move |p| (i, p)))
        .map(|(i, p)| (i, p, onset(i, p)))
        .collect();
    let calls = |i: usize| {
        let mut seen = vec![false; nodes.len()];
        let mut todo = vec![i];
        while let Some(j) = todo.pop() {
            for e in design.edges.iter().filter(|e| e.from == nodes[j].id) {
                if let Some(k) = nodes.iter().position(|n| n.id == e.to) {
                    if !seen[k] {
                        seen[k] = true;
                        todo.push(k);
                    }
                }
            }
        }
        seen
    };
    let tightest = |p: &PoolResult| p.utilisation.max(p.processor.unwrap_or(0.0));
    let causes = all.iter().filter(|(i, _, on)| {
        let below = calls(*i);
        on.is_some() && !all.iter().any(|(j, _, o)| o.is_some() && below[*j])
    });
    let pick = causes.min_by_key(|(_, _, on)| *on).or_else(|| {
        all.iter().filter(|x| x.1.slots.is_some()).max_by(|a, b| tightest(a.1).total_cmp(&tightest(b.1)))
    })?;
    let top = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
    let (slots, processor) = (top(&pick.1.utilisation_series), top(&pick.1.processor_series));
    Some(Bottleneck {
        node: nodes[pick.0].id.clone(),
        pool: pick.1.name.clone(),
        saturated: pick.2.is_some(),
        since_s: pick.2.map(|w| w as f64 * window_s),
        utilisation: tightest(pick.1),
        peak_utilisation: slots.max(processor),
        calling_share: pick.1.calling_share,
        // When both are full, slots are taken because the processor is slow.
        processor: processor >= 0.98 || pick.1.processor.is_some_and(|x| x > pick.1.utilisation),
    })
}

/// A value over several seeds, with its 95% confidence interval.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

/// One client over all runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceStudy {
    pub id: String,
    /// Requests of all runs together.
    pub succeeded: u64,
    pub failed: u64,
    pub success_rate: Option<Estimate>,
    pub goodput_rps: Option<Estimate>,
    pub p50_ms: Option<Estimate>,
    pub p99_ms: Option<Estimate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Study {
    pub runs: u32,
    pub success_rate: Option<Estimate>,
    pub goodput_rps: Option<Estimate>,
    pub mean_ms: Option<Estimate>,
    pub p50_ms: Option<Estimate>,
    pub p95_ms: Option<Estimate>,
    pub p99_ms: Option<Estimate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceStudy>,
    /// The run with the first seed, in full.
    pub first: RunResult,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traces: Vec<Trace>,
}

/// Whether clearly more than the allowed share failed. In a small group one
/// bad request is a large share, so it has to be more than luck explains:
/// under 5% likely if the group did fail as often as allowed.
pub fn too_many(failed: u64, total: u64, allowed: f64) -> bool {
    if total == 0 || failed as f64 / total as f64 <= allowed {
        return false;
    }
    let mean = total as f64 * allowed;
    if mean > 500.0 {
        return (failed as f64 - mean) / mean.sqrt() > 1.645;
    }
    // Poisson: the chance of fewer failures than these.
    let (mut term, mut fewer) = ((-mean).exp(), 0.0);
    for k in 0..failed {
        fewer += term;
        term *= mean / (k + 1) as f64;
    }
    1.0 - fewer < 0.05
}

/// Two-sided 95% points of Student's t for 1 to 29 degrees of freedom.
const T95: [f64; 29] = [
    12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160, 2.145, 2.131, 2.120,
    2.110, 2.101, 2.093, 2.086, 2.080, 2.074, 2.069, 2.064, 2.060, 2.056, 2.052, 2.048, 2.045,
];

/// None unless every run produced the value.
pub fn estimate(values: &[Option<f64>], floor: f64, ceiling: f64) -> Option<Estimate> {
    let v: Vec<f64> = values.iter().copied().collect::<Option<_>>()?;
    let n = v.len() as f64;
    if v.is_empty() {
        return None;
    }
    let mean = v.iter().sum::<f64>() / n;
    let half = if v.len() < 2 {
        0.0
    } else {
        let var = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1.0);
        T95[(v.len() - 2).min(28)] * (var / n).sqrt()
    };
    Some(Estimate { mean, low: (mean - half).max(floor), high: (mean + half).min(ceiling) })
}

/// Runs the design with `runs` consecutive seeds (1 to 30).
pub fn simulate_many(design: &Design, config: &RunConfig, runs: u32) -> Result<Study, Vec<Issue>> {
    simulate_many_until(design, config, runs, &AtomicBool::new(false))
}

/// The runs in order of their seeds. Each is on its own, so where there are
/// threads they go side by side, with the same results.
fn all_runs(design: &Design, config: &RunConfig, runs: u32, stop: &AtomicBool) -> Vec<Result<RunResult, Vec<Issue>>> {
    let one = |n: u32| {
        simulate_until(design, &RunConfig { seed: config.seed.wrapping_add(n as u64), ..config.clone() }, stop)
    };
    let hands = if cfg!(target_arch = "wasm32") {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(runs as usize)
    };
    if hands < 2 {
        return (0..runs).map(one).collect();
    }
    let next = AtomicU32::new(0);
    let mut done: Vec<_> = std::thread::scope(|s| {
        let work = || {
            let mut mine = Vec::new();
            loop {
                let n = next.fetch_add(1, Relaxed);
                if n >= runs {
                    return mine;
                }
                mine.push((n, one(n)));
            }
        };
        let threads: Vec<_> = (0..hands).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().expect("a run stopped unexpectedly")).collect()
    });
    done.sort_by_key(|x| x.0);
    done.into_iter().map(|x| x.1).collect()
}

/// Ends early once `stop` is set. What it returns then is of no use.
pub(crate) fn simulate_many_until(
    design: &Design,
    config: &RunConfig,
    runs: u32,
    stop: &AtomicBool,
) -> Result<Study, Vec<Issue>> {
    let runs = runs.clamp(1, 30);
    let mut first = None;
    let mut all = Vec::new();
    let mut each: Vec<Vec<Summary>> = Vec::new();
    for r in all_runs(design, config, runs, stop) {
        let r = r?;
        all.push(r.summary.clone());
        each.resize(r.sources.len(), Vec::new());
        for (list, s) in each.iter_mut().zip(&r.sources) {
            list.push(s.summary.clone());
        }
        first.get_or_insert(r);
    }
    let over = |v: &[Summary], f: fn(&Summary) -> Option<f64>, top: f64| {
        estimate(&v.iter().map(f).collect::<Vec<_>>(), 0.0, top)
    };
    let est = |f, top| over(&all, f, top);
    let first: RunResult = first.unwrap();
    let sources = each
        .iter()
        .zip(&first.sources)
        .map(|(v, s)| SourceStudy {
            id: s.id.clone(),
            succeeded: v.iter().map(|s| s.succeeded).sum(),
            failed: v.iter().map(|s| s.failed).sum(),
            success_rate: over(v, |s| s.success_rate, 1.0),
            goodput_rps: over(v, |s| Some(s.goodput_rps), f64::INFINITY),
            p50_ms: over(v, |s| s.p50_ms, f64::INFINITY),
            p99_ms: over(v, |s| s.p99_ms, f64::INFINITY),
        })
        .collect();
    Ok(Study {
        runs,
        success_rate: est(|s| s.success_rate, 1.0),
        goodput_rps: est(|s| Some(s.goodput_rps), f64::INFINITY),
        mean_ms: est(|s| s.mean_ms, f64::INFINITY),
        p50_ms: est(|s| s.p50_ms, f64::INFINITY),
        p95_ms: est(|s| s.p95_ms, f64::INFINITY),
        p99_ms: est(|s| s.p99_ms, f64::INFINITY),
        sources,
        first,
        traces: Vec::new(),
    })
}
