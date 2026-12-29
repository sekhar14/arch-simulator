//! The event loop.
//!
//! Every request, and every call one part makes to another, is a `Call`. A
//! part works on a call, may make calls of its own in turn, and answers its
//! caller. A caller that gives up stops listening, but the work it asked for
//! carries on and still uses capacity, as it does in a real system.

use crate::model::*;
use crate::report::*;
use crate::rng::Rng;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub(crate) const WINDOWS: usize = 120;
const NS: f64 = 1e9;

fn ms(v: f64) -> u64 {
    (v * 1e6).round() as u64
}
fn secs(v: f64) -> u64 {
    (v * NS).round() as u64
}

/// Points at a call. The generation makes a stale pointer harmless.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    at: u32,
    gen: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Travelling,
    Waiting,
    Working,
    Calling,
}

type Outcome = Result<(), Failure>;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Failure {
    reason: Reason,
    node: usize,
}

#[derive(Clone, Debug)]
struct Call {
    gen: u32,
    live: bool,
    node: usize,
    parent: Option<Key>,
    via: Option<usize>,
    write: bool,
    phase: Phase,
    pool: usize,
    holds: bool,
    /// Bumped when pending work is cancelled, so its event is ignored.
    token: u32,
    step: usize,
    attempt: u32,
    child: Option<Key>,
    /// When this call reached its node, or when a client request began.
    since: u64,
    queued_at: u64,
    /// One of several calls made side by side. It lives at the caller's node,
    /// holds no slot, and reports to the call that made it.
    branch: bool,
    /// Branches still to answer.
    forks: usize,
    /// The connection last used, and the breaker's epoch at the time.
    sent: (usize, u32),
    /// Position of a client request in the order of arrival.
    order: u32,
    /// Where this call is written down, plus one. 0 when nobody is watching.
    span: u32,
    /// The item a cache is fetching again, plus one.
    item: u32,
    /// When its own work began, until that has been counted.
    began: Option<u64>,
    /// Whether it is sharing the processor right now.
    on_cpu: bool,
}

#[derive(Clone, Copy, Debug)]
enum Ev {
    /// The autoscaler looks at a service.
    Rescale(usize),
    /// A load balancer checks the target at the end of this connection.
    Probe(usize),
    /// An instance has started.
    PodUp(usize, u32),
    /// The cluster looks for pods without room, and orders machines.
    Order(usize),
    MachineUp(usize),
    /// Machines that died are noticed, and later their pods replaced.
    Notice(usize, u32),
    Replace(usize, u32),
    /// Clears away a call that never got through a cut connection.
    Lost(Key),
    /// A replica takes over, unless the primary came back meanwhile.
    Promote(usize, u32),
    /// New instances are ready.
    Ready(usize, u32),
    NextArrival(usize),
    UserSends(usize),
    Reach(Key),
    WorkDone(Key, u32),
    /// The part of the work that only waits is over; the rest needs the
    /// processor, for this long if it had one to itself.
    Compute(Key, u32, u64),
    /// The next one sharing this processor is done, unless that has changed.
    Turn(usize, usize, u32),
    Answer {
        parent: Key,
        child: Key,
        node: usize,
        outcome: Outcome,
    },
    GiveUp {
        parent: Key,
        child: Key,
        node: usize,
    },
    TryAgain(Key, u32),
    Faults,
}

struct Item {
    at: u64,
    seq: u64,
    ev: Ev,
}
impl PartialEq for Item {
    fn eq(&self, o: &Self) -> bool {
        self.at == o.at && self.seq == o.seq
    }
}
impl Eq for Item {}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Item {
    fn cmp(&self, o: &Self) -> Ordering {
        // BinaryHeap pops the largest; we want the earliest.
        (o.at, o.seq).cmp(&(self.at, self.seq))
    }
}

/// Refills steadily up to `burst`; every request takes one token.
struct Bucket {
    rate: f64,
    burst: f64,
    tokens: f64,
    at: u64,
    refused: u64,
    refused_win: Vec<u32>,
}
impl Bucket {
    fn new(rate: f64, burst: f64) -> Self {
        Bucket { rate, burst, tokens: burst, at: 0, refused: 0, refused_win: vec![0; WINDOWS] }
    }
    fn take(&mut self, now: u64) -> bool {
        if self.rate <= 0.0 {
            return true;
        }
        self.tokens = (self.tokens + (now - self.at) as f64 / NS * self.rate).min(self.burst);
        self.at = now;
        let ok = self.tokens >= 1.0;
        if ok {
            self.tokens -= 1.0;
        }
        ok
    }
}

/// A circuit breaker with the states and defaults of Resilience4j: a window
/// of 100 calls, all needed before it judges, and 10 trial calls.
#[derive(Default)]
struct Breaker {
    state: Gate,
    /// Answers to calls sent before the last change of state do not count.
    epoch: u32,
    seen: VecDeque<bool>,
    bad: usize,
}
#[derive(Default, Clone, Copy, PartialEq)]
enum Gate {
    #[default]
    Closed,
    Open {
        until: u64,
    },
    Half {
        sent: usize,
        since: u64,
    },
}
const WINDOW: usize = 100;
const TRIALS: usize = 10;

impl Breaker {
    fn go(&mut self, state: Gate) {
        self.state = state;
        self.epoch += 1;
        self.seen.clear();
        self.bad = 0;
    }
    fn lets_through(&mut self, now: u64, pause: u64) -> bool {
        match self.state {
            Gate::Closed => return true,
            Gate::Open { until } if now < until => return false,
            // Trials whose caller died never report; try afresh after a pause.
            Gate::Half { sent, since } if sent >= TRIALS && now < since + pause => return false,
            Gate::Half { sent, .. } if sent < TRIALS => {}
            _ => self.go(Gate::Half { sent: 0, since: now }),
        }
        if let Gate::Half { sent, .. } = &mut self.state {
            *sent += 1;
        }
        true
    }
    fn record(&mut self, epoch: u32, failed: bool, share: f64, now: u64, pause: u64) {
        if epoch != self.epoch {
            return;
        }
        let size = if self.state == Gate::Closed { WINDOW } else { TRIALS };
        self.seen.push_back(failed);
        self.bad += failed as usize;
        if self.seen.len() > size {
            self.bad -= self.seen.pop_front().unwrap() as usize;
        }
        if self.seen.len() < size {
            return;
        }
        if self.bad as f64 >= share * size as f64 {
            self.go(Gate::Open { until: now + pause });
        } else if self.state != Gate::Closed {
            self.go(Gate::Closed);
        }
    }
}

/// How often the autoscaler looks, and how far off target it lets pass.
/// Both are the defaults of the Kubernetes HorizontalPodAutoscaler.
const LOOK: u64 = 15_000_000_000;
const TOLERANCE: f64 = 0.1;

/// How often a cluster looks for pods without room: the default of the
/// Kubernetes cluster autoscaler.
const ORDER: u64 = 10_000_000_000;
/// A caller without a timeout gives up on a silent connection after this.
const SILENCE: u64 = 60_000_000_000;
/// New copies of a function: this many at once, and this many a second.
const COPIES: (f64, f64) = (1000.0, 100.0);
const NOWHERE: usize = usize::MAX;
const TOLD: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// No machine has room.
    Waiting,
    Starting,
    Ready,
    /// Its machine is gone. Until that is noticed, requests still go there.
    Dead {
        noticed: bool,
    },
}
struct Pod {
    id: u32,
    state: State,
    machine: usize,
    version: usize,
}
/// Instances followed one by one: those in a cluster, and those of a service
/// that gets a new release. All others are only counted, in `Fleet`.
struct Pods {
    list: Vec<Pod>,
    next: u32,
    want: u32,
    /// Share of requests that fail, for each version so far.
    versions: Vec<f64>,
    rolling: bool,
    /// Rolling back, not forward.
    back: bool,
}
impl Pods {
    fn count(&self, f: impl Fn(&Pod) -> bool) -> u32 {
        self.list.iter().filter(|p| f(p)).count() as u32
    }
    fn add(&mut self, n: u32) {
        let version = self.versions.len() - 1;
        for _ in 0..n {
            self.list.push(Pod { id: self.next, state: State::Waiting, machine: NOWHERE, version });
            self.next += 1;
        }
    }
}

/// A value followed over the windows of a run.
/// Processor cores shared by everything that is running, each getting an equal
/// part and never more than one core (processor sharing). `done` is how much
/// work each has had since the processor was last idle.
#[derive(Clone)]
struct Cores {
    /// Cores for each slot, so that they grow with the instances.
    per_slot: f64,
    done: f64,
    speed: f64,
    since: u64,
    epoch: u32,
    /// By the value of `done` at which each finishes.
    running: Vec<(f64, Key)>,
    used: f64,
    used_win: Vec<f64>,
    /// Since the start, warm-up included, and as the autoscaler last saw it.
    used_all: f64,
    seen: f64,
}
impl Cores {
    fn new(cores: f64, slots: u32) -> Self {
        Cores {
            per_slot: cores / slots as f64,
            done: 0.0,
            speed: 0.0,
            since: 0,
            epoch: 0,
            running: Vec::new(),
            used: 0.0,
            used_win: vec![0.0; WINDOWS],
            used_all: 0.0,
            seen: 0.0,
        }
    }
}

struct Gauge {
    value: f64,
    since: u64,
    win: Vec<f64>,
}
impl Gauge {
    fn new() -> Self {
        Gauge { value: 0.0, since: 0, win: vec![0.0; WINDOWS] }
    }
    fn set(&mut self, now: u64, win: u64, value: f64) {
        while self.since < now {
            let w = ((self.since / win) as usize).min(WINDOWS - 1);
            let stop = if w == WINDOWS - 1 { now } else { now.min((w as u64 + 1) * win) };
            self.win[w] += self.value * (stop - self.since) as f64;
            self.since = stop;
        }
        self.value = value;
    }
}
struct Machine {
    alive: bool,
    /// Thousandths of a core that pods have asked for.
    used: u64,
}
struct Rack {
    config: Cluster,
    machines: Vec<Machine>,
    coming: u32,
    /// Machines taken by a fault.
    lost: Vec<usize>,
    epoch: u32,
    short: bool,
    count: Gauge,
    used: Gauge,
    waiting: Gauge,
}
fn cores(v: f64) -> u64 {
    (v * 1000.0).round() as u64
}

/// The instances of a service whose number can change.
#[derive(Default)]
struct Fleet {
    ready: u32,
    starting: u32,
    /// Taken by a fault, to be given back when it ends.
    lost: u32,
    share: f64,
    /// Dead because of the fault, whether replaced or not.
    gone: u32,
    /// Busy time at the last look.
    mark: f64,
    /// What each look asked for.
    asked: VecDeque<(u64, u32)>,
}

/// What a cache has fetched again since it came back empty.
struct Refill {
    /// Running total of popularity, for picking an item.
    upto: Vec<f64>,
    held: Vec<bool>,
}
impl Refill {
    fn new(items: u32, skew: f64) -> Self {
        let mut sum = 0.0;
        let upto = (1..=items)
            .map(|n| {
                sum += libm::pow(n as f64, -skew);
                sum
            })
            .collect();
        Refill { upto, held: vec![false; items as usize] }
    }
    fn pick(&self, u: f64) -> usize {
        let x = u * self.upto[self.upto.len() - 1];
        self.upto.partition_point(|&s| s <= x).min(self.upto.len() - 1)
    }
}

/// Which machine of a database takes the writes.
#[derive(Default)]
struct Primary {
    lost: bool,
    /// A replica has taken over and the old primary is still away.
    promoted: bool,
    /// Bumped at every change, so a failover that is not needed is ignored.
    epoch: u32,
    since: u64,
    gaps: Vec<(u64, u64)>,
    /// When recent writes were confirmed.
    recent: VecDeque<u64>,
    at_risk: u64,
    gone_writes: u64,
}

/// One call of a watched request.
struct Note {
    node: usize,
    parent: Option<usize>,
    sent: u64,
    reached: Option<u64>,
    work: Option<u64>,
    worked: Option<u64>,
    ended: Option<u64>,
    gave_up: Option<u64>,
    failure: Option<Reason>,
}

#[derive(Clone)]
struct Pool {
    name: &'static str,
    /// Whether `slots` can change during the run.
    flex: bool,
    /// Slot and busy time since the start, warm-up included.
    slot_win: Vec<f64>,
    slot_area: f64,
    busy_all: f64,
    slots: u32,
    limit: usize,
    busy: u32,
    line: VecDeque<Key>,
    touched: u64,
    busy_area: f64,
    line_area: f64,
    busy_win: Vec<f64>,
    line_win: Vec<f64>,
    line_max: usize,
    rejected: u64,
    rejected_win: Vec<u32>,
    wait_sum: f64,
    wait_n: u64,
    work_sum: f64,
    cores: Option<Cores>,
}

struct NodeRt {
    kind: Kind,
    patience: Patience,
    pools: Vec<Pool>,
    out: Vec<usize>,
    down: bool,
    slow: f64,
    errors: f64,
    bucket: Bucket,
    fleet: Fleet,
    pods: Option<Pods>,
    rack: Option<usize>,
    /// Errors of the release now under way, while its fault lasts.
    release: Option<f64>,
    /// Target and expiry of what each DNS resolver remembers.
    answers: Vec<(usize, u64)>,
    lookups: u64,
    /// When each idle copy of a function was last used, oldest first.
    idle: VecDeque<u64>,
    grow: Bucket,
    cold: u64,
    cold_win: Vec<u32>,
    /// Read and write limits of each partition.
    limits: Vec<[Bucket; 2]>,
    primary: Primary,
    refill: Option<Box<Refill>>,
    keys: Rng,
    /// Reads, and reads answered, in each window; only for a cache that can
    /// lose its contents.
    looked_win: Vec<u32>,
    hit_win: Vec<u32>,
    misrouted: u64,
    turn: usize,
    /// Who arrives, when and wanting what. Kept apart from `choice`, so a
    /// change that causes more retries still faces the same crowd.
    crowd: Rng,
    work: Rng,
    choice: Rng,
    came: u64,
    done: u64,
    failed: u64,
    wasted: u64,
    stay_sum: f64,
    stay_n: u64,
    came_win: Vec<u32>,
    done_win: Vec<u32>,
    failed_win: Vec<u32>,
    down_win: Vec<bool>,
}

/// What a load balancer believes about a target.
struct Watch {
    every: u64,
    fail_after: u32,
    pass_after: u32,
    up: bool,
    /// Checks in a row that disagree with `up`.
    streak: u32,
    /// Dead instances it has stopped using.
    seen_gone: u32,
    gone_streak: u32,
}

struct EdgeRt {
    from: usize,
    to: usize,
    watch: Option<Watch>,
    latency: u64,
    probability: f64,
    optional: bool,
    limit: u32,
    full: u64,
    cut: bool,
    /// Added by a fault.
    extra: u64,
    breaker: Breaker,
    blocked: u64,
    blocked_win: Vec<u32>,
    skipped: u64,
    pending: u32,
    calls: u64,
    failed: u64,
    calls_win: Vec<u32>,
    failed_win: Vec<u32>,
}

/// What became of requests: of all of them, or of one source of traffic.
struct Tally {
    offered: u64,
    ok: u64,
    bad: u64,
    attempts: u64,
    /// Why, where, how many, and the first such request.
    failures: Vec<(Reason, usize, u64, u32)>,
    times: Vec<(u64, u32)>,
    offered_win: Vec<u32>,
    ok_win: Vec<u32>,
    bad_win: Vec<u32>,
    times_win: Vec<Vec<u64>>,
}
impl Tally {
    fn new() -> Self {
        Tally {
            offered: 0,
            ok: 0,
            bad: 0,
            attempts: 0,
            failures: Vec::new(),
            times: Vec::new(),
            offered_win: vec![0; WINDOWS],
            ok_win: vec![0; WINDOWS],
            bad_win: vec![0; WINDOWS],
            times_win: vec![Vec::new(); WINDOWS],
        }
    }

    fn ended(&mut self, outcome: Outcome, took: u64, order: u32, w: usize, measured: bool) {
        match outcome {
            Ok(()) => {
                self.ok_win[w] += 1;
                self.times_win[w].push(took);
                if measured {
                    self.ok += 1;
                    self.times.push((took, order));
                }
            }
            Err(f) => {
                self.bad_win[w] += 1;
                if measured {
                    self.bad += 1;
                    match self.failures.iter_mut().find(|x| x.0 == f.reason && x.1 == f.node) {
                        Some(x) => x.2 += 1,
                        None => self.failures.push((f.reason, f.node, 1, order)),
                    }
                }
            }
        }
    }

    /// `measured` and `win` are in nanoseconds.
    fn report(mut self, design: &Design, measured: f64, win: u64) -> (Summary, Series) {
        let per_s = |n: u64| if measured > 0.0 { n as f64 / (measured / NS) } else { 0.0 };
        let rate = |v: &[u32]| v.iter().map(|&n| n as f64 / (win as f64 / NS)).collect::<Vec<_>>();
        self.times.sort_unstable();
        let mut p50 = Vec::new();
        let mut p99 = Vec::new();
        for t in &mut self.times_win {
            t.sort_unstable();
            p50.push(percentile(t, 0.5, |&t| t));
            p99.push(percentile(t, 0.99, |&t| t));
        }
        let mut failures: Vec<FailureGroup> = self
            .failures
            .iter()
            .map(|&(reason, n, count, _)| FailureGroup { reason, node: design.nodes[n].id.clone(), count })
            .collect();
        failures.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.node.cmp(&b.node)));
        let total: f64 = self.times.iter().map(|&t| t.0 as f64).sum();
        let answered = self.ok + self.bad;
        let summary = Summary {
            offered: self.offered,
            succeeded: self.ok,
            failed: self.bad,
            unfinished: self.offered - answered,
            attempts: self.attempts,
            offered_rps: per_s(self.offered),
            goodput_rps: per_s(self.ok),
            success_rate: (answered > 0).then(|| self.ok as f64 / answered as f64),
            mean_ms: (!self.times.is_empty()).then(|| total / self.times.len() as f64 / 1e6),
            p50_ms: percentile(&self.times, 0.5, |t| t.0),
            p95_ms: percentile(&self.times, 0.95, |t| t.0),
            p99_ms: percentile(&self.times, 0.99, |t| t.0),
            max_ms: self.times.last().map(|&t| t.0 as f64 / 1e6),
            failures,
        };
        let series = Series {
            offered_rps: rate(&self.offered_win),
            succeeded_rps: rate(&self.ok_win),
            failed_rps: rate(&self.bad_win),
            p50_ms: p50,
            p99_ms: p99,
        };
        (summary, series)
    }
}

struct Sim<'a> {
    design: &'a Design,
    racks: Vec<Rack>,
    told: Vec<Happening>,
    now: u64,
    end: u64,
    warm: u64,
    win: u64,
    seq: u64,
    heap: BinaryHeap<Item>,
    calls: Vec<Call>,
    free: Vec<u32>,
    nodes: Vec<NodeRt>,
    edges: Vec<EdgeRt>,
    total: Tally,
    /// One for each client, when there are several.
    sources: Vec<(usize, Tally)>,
    orders: u32,
    /// Requests to write down, by order of arrival.
    watch: Vec<u32>,
    notes: Vec<Note>,
}

pub fn simulate(design: &Design, run: &RunConfig) -> Result<RunResult, Vec<Issue>> {
    simulate_until(design, run, &AtomicBool::new(false))
}

/// Ends early once `stop` is set. What it returns then is of no use.
pub(crate) fn simulate_until(design: &Design, run: &RunConfig, stop: &AtomicBool) -> Result<RunResult, Vec<Issue>> {
    let issues = design.check(run);
    if !issues.is_empty() {
        return Err(issues);
    }
    let mut sim = Sim::new(design, run);
    let (events, cut) = sim.run(run, stop);
    Ok(sim.finish_up(run, events, cut))
}

/// Follows a typical, a slow and a failed request. The first run finds which
/// ones they are; the second, identical one writes down where they went.
pub fn trace(design: &Design, run: &RunConfig) -> Result<Vec<Trace>, Vec<Issue>> {
    trace_until(design, run, &AtomicBool::new(false))
}

pub(crate) fn trace_until(design: &Design, run: &RunConfig, stop: &AtomicBool) -> Result<Vec<Trace>, Vec<Issue>> {
    let issues = design.check(run);
    if !issues.is_empty() {
        return Err(issues);
    }
    let mut sim = Sim::new(design, run);
    sim.run(run, stop);
    sim.total.times.sort_unstable();
    let mut found: Vec<(&str, u32)> = Vec::new();
    if !sim.total.times.is_empty() {
        for (what, p) in [("typical", 0.5), ("slow", 0.99)] {
            found.push((what, sim.total.times[rank(sim.total.times.len(), p)].1));
        }
    }
    if let Some(f) = sim.total.failures.iter().max_by_key(|f| f.2) {
        found.push(("failed", f.3));
    }
    let mut again = Sim::new(design, run);
    again.watch = found.iter().map(|f| f.1).collect();
    again.run(run, stop);
    let mut roots: Vec<(u32, usize)> = Vec::new();
    for (i, n) in again.notes.iter().enumerate() {
        if n.parent.is_none() {
            // The order is kept in `worked`, which a client never uses.
            roots.push((n.worked.unwrap_or(0) as u32, i));
        }
    }
    Ok(found
        .into_iter()
        .filter_map(|(what, order)| {
            let root = roots.iter().find(|r| r.0 == order)?.1;
            let zero = again.notes[root].sent;
            let mut keep = vec![root];
            for (i, n) in again.notes.iter().enumerate().skip(root + 1) {
                if n.parent.is_some_and(|p| keep.contains(&p)) {
                    keep.push(i);
                }
            }
            let ms = |t: u64| (t - zero) as f64 / 1e6;
            let spans: Vec<Span> = keep
                .iter()
                .map(|&i| {
                    let n = &again.notes[i];
                    Span {
                        node: design.nodes[n.node].id.clone(),
                        parent: n.parent.and_then(|p| keep.iter().position(|&k| k == p)),
                        sent_ms: ms(n.sent),
                        reached_ms: n.reached.map(ms),
                        work_ms: n.work.map(ms),
                        worked_ms: if i == root { None } else { n.worked.map(ms) },
                        ended_ms: n.ended.map(ms),
                        gave_up_ms: n.gave_up.map(ms),
                        failure: n.failure,
                    }
                })
                .collect();
            Some(Trace { what: what.into(), began_s: zero as f64 / NS, took_ms: spans[0].ended_ms, spans })
        })
        .collect())
}

impl<'a> Sim<'a> {
    fn new(design: &'a Design, run: &RunConfig) -> Self {
        let end = secs(run.duration_s);
        let clients: Vec<usize> =
            (0..design.nodes.len()).filter(|&i| matches!(design.nodes[i].kind, Kind::Client(_))).collect();
        let index = |id: &str| design.nodes.iter().position(|n| n.id == id).unwrap();
        let pool = |name, slots: u32, limit: u32| Pool {
            name,
            flex: false,
            slot_win: Vec::new(),
            slot_area: 0.0,
            busy_all: 0.0,
            slots,
            limit: limit as usize,
            busy: 0,
            line: VecDeque::new(),
            touched: 0,
            busy_area: 0.0,
            line_area: 0.0,
            busy_win: vec![0.0; WINDOWS],
            line_win: vec![0.0; WINDOWS],
            line_max: 0,
            rejected: 0,
            rejected_win: vec![0; WINDOWS],
            wait_sum: 0.0,
            wait_n: 0,
            work_sum: 0.0,
            cores: None,
        };
        // Position of each box's machines, for the boxes that are clusters.
        let mut racks = vec![NOWHERE; design.groups.len()];
        let mut all: Vec<Rack> = Vec::new();
        for (g, group) in design.groups.iter().enumerate().filter(|(_, g)| g.kind == GroupKind::Cluster) {
            racks[g] = all.len();
            all.push(Rack {
                config: group.config.clone(),
                machines: (0..group.config.machines).map(|_| Machine { alive: true, used: 0 }).collect(),
                coming: 0,
                lost: Vec::new(),
                epoch: 0,
                short: false,
                count: Gauge::new(),
                used: Gauge::new(),
                waiting: Gauge::new(),
            });
        }
        let nodes = design
            .nodes
            .iter()
            .map(|n| {
                let (mut pools, patience) = match &n.kind {
                    Kind::Client(c) => (vec![], c.patience),
                    Kind::LoadBalancer(_) => (vec![], Patience::default()),
                    Kind::Service(s) => {
                        (vec![pool("slots", s.instances.saturating_mul(s.concurrency), s.queue_limit)], s.patience)
                    }
                    Kind::Cache(c) => (vec![pool("slots", c.concurrency, c.queue_limit)], Patience::default()),
                    Kind::Database(d) => {
                        let mut p = vec![pool("primary", d.connections, d.queue_limit)];
                        if d.replicas > 0 {
                            p.push(pool(
                                "replicas",
                                d.connections.saturating_mul(d.replicas),
                                d.queue_limit.saturating_mul(d.replicas),
                            ));
                        }
                        (p, Patience::default())
                    }
                    Kind::Queue(q) => (vec![pool("workers", q.workers, q.max_depth)], q.patience),
                    Kind::External(e) => {
                        let slots = if e.max_concurrent == 0 { u32::MAX } else { e.max_concurrent };
                        (vec![pool("slots", slots, 0)], Patience::default())
                    }
                    Kind::Dns(_) => (vec![], Patience::default()),
                    Kind::Function(f) => (vec![pool("copies", f.max_copies, 0)], f.patience),
                    Kind::Stream(s) => {
                        let n = s.lanes();
                        ((0..n).map(|_| pool("consumer", 1, s.max_depth / n)).collect(), s.patience)
                    }
                    Kind::Store(s) if s.concurrency == 0 => (vec![pool("requests", u32::MAX, 0)], Patience::default()),
                    Kind::Store(s) => (
                        (0..s.partitions).map(|_| pool("partition", s.concurrency, s.queue_limit)).collect(),
                        Patience::default(),
                    ),
                };
                match &n.kind {
                    Kind::Service(s) if s.cores > 0.0 => pools[0].cores = Some(Cores::new(s.cores, s.concurrency)),
                    Kind::Database(d) if d.cores > 0.0 => {
                        pools.iter_mut().for_each(|p| p.cores = Some(Cores::new(d.cores, d.connections)));
                    }
                    _ => {}
                }
                let mut fleet = Fleet::default();
                let rack = design.cluster_of(n).map(|g| racks[g]);
                let released =
                    design.faults.iter().any(|f| f.node == n.id && matches!(f.effect, Effect::Release { .. }));
                let mut pods = None;
                if let Kind::Service(s) = &n.kind {
                    fleet.ready = s.instances;
                    fleet.asked.push_back((0, s.instances));
                    let hit = |f: &Fault| f.node == n.id && matches!(f.effect, Effect::Lose { .. });
                    if rack.is_some() || released {
                        let mut p = Pods {
                            list: Vec::new(),
                            next: 0,
                            want: s.instances,
                            versions: vec![0.0],
                            rolling: false,
                            back: false,
                        };
                        p.add(s.instances);
                        pods = Some(p);
                    }
                    if s.scales() || pods.is_some() || design.faults.iter().any(hit) {
                        pools[0].flex = true;
                        pools[0].slot_win = vec![0.0; WINDOWS];
                    }
                }
                let hit = |f: &Fault| f.node == n.id && matches!(f.effect, Effect::Primary);
                if matches!(n.kind, Kind::Database(_)) && design.faults.iter().any(hit) {
                    for p in &mut pools {
                        p.flex = true;
                        p.slot_win = vec![0.0; WINDOWS];
                    }
                }
                let crashes = design.faults.iter().any(|f| matches!(f.effect, Effect::Crash) && design.hits(f, n));
                let empties = crashes && matches!(&n.kind, Kind::Cache(c) if c.items > 0);
                let (rate, burst) = match &n.kind {
                    Kind::LoadBalancer(b) => (b.rate_limit, b.burst),
                    Kind::External(e) => (e.rate_limit, e.burst),
                    _ => (0.0, 0.0),
                };
                NodeRt {
                    errors: 0.0,
                    bucket: Bucket::new(rate, burst),
                    fleet,
                    pods,
                    rack,
                    release: None,
                    answers: match &n.kind {
                        Kind::Dns(d) => vec![(0, 0); d.resolvers as usize],
                        _ => Vec::new(),
                    },
                    lookups: 0,
                    idle: match &n.kind {
                        Kind::Function(f) => vec![0; f.ready as usize].into(),
                        _ => VecDeque::new(),
                    },
                    grow: Bucket::new(COPIES.1, COPIES.0),
                    cold: 0,
                    cold_win: vec![0; WINDOWS],
                    limits: match &n.kind {
                        Kind::Store(s) => (0..s.partitions)
                            .map(|_| [s.read_limit, s.write_limit].map(|r| Bucket::new(r, r.max(1.0))))
                            .collect(),
                        _ => Vec::new(),
                    },
                    primary: Primary::default(),
                    refill: None,
                    keys: Rng::stream(run.seed, &n.id, "keys"),
                    looked_win: vec![0; if empties { WINDOWS } else { 0 }],
                    hit_win: vec![0; if empties { WINDOWS } else { 0 }],
                    misrouted: 0,
                    kind: n.kind.clone(),
                    patience,
                    pools,
                    out: design.edges.iter().enumerate().filter(|(_, e)| e.from == n.id).map(|(i, _)| i).collect(),
                    down: false,
                    slow: 1.0,
                    turn: 0,
                    crowd: Rng::stream(run.seed, &n.id, "crowd"),
                    work: Rng::stream(run.seed, &n.id, "work"),
                    choice: Rng::stream(run.seed, &n.id, "choice"),
                    came: 0,
                    done: 0,
                    failed: 0,
                    wasted: 0,
                    stay_sum: 0.0,
                    stay_n: 0,
                    came_win: vec![0; WINDOWS],
                    done_win: vec![0; WINDOWS],
                    failed_win: vec![0; WINDOWS],
                    down_win: vec![false; WINDOWS],
                }
            })
            .collect();
        let edges = design
            .edges
            .iter()
            .map(|e| EdgeRt {
                from: index(&e.from),
                watch: match &design.nodes[index(&e.from)].kind {
                    Kind::LoadBalancer(b) if b.health_checks && b.check_every_s > 0.0 => Some(Watch {
                        every: secs(b.check_every_s).max(1),
                        fail_after: b.fail_after,
                        pass_after: b.pass_after,
                        up: true,
                        streak: 0,
                        seen_gone: 0,
                        gone_streak: 0,
                    }),
                    Kind::Dns(d) if d.health_checks && d.check_every_s > 0.0 => Some(Watch {
                        every: secs(d.check_every_s).max(1),
                        fail_after: d.fail_after,
                        pass_after: d.pass_after,
                        up: true,
                        streak: 0,
                        seen_gone: 0,
                        gone_streak: 0,
                    }),
                    _ => None,
                },
                to: index(&e.to),
                latency: ms(e.latency_ms),
                probability: e.probability,
                optional: e.optional,
                limit: e.limit,
                full: 0,
                cut: false,
                extra: 0,
                breaker: Breaker::default(),
                blocked: 0,
                blocked_win: vec![0; WINDOWS],
                skipped: 0,
                pending: 0,
                calls: 0,
                failed: 0,
                calls_win: vec![0; WINDOWS],
                failed_win: vec![0; WINDOWS],
            })
            .collect();
        Sim {
            design,
            now: 0,
            end,
            warm: secs(run.warmup_s),
            win: (end / WINDOWS as u64).max(1),
            seq: 0,
            heap: BinaryHeap::new(),
            calls: Vec::new(),
            free: Vec::new(),
            nodes,
            edges,
            racks: all,
            told: Vec::new(),
            total: Tally::new(),
            sources: if clients.len() > 1 {
                clients.into_iter().map(|i| (i, Tally::new())).collect()
            } else {
                Vec::new()
            },
            orders: 0,
            watch: Vec::new(),
            notes: Vec::new(),
        }
    }

    fn run(&mut self, run: &RunConfig, stop: &AtomicBool) -> (u64, bool) {
        let max_events = run.max_events;
        let mut marks: Vec<u64> = self.design.faults.iter().flat_map(|f| [secs(f.start_s), secs(f.end_s)]).collect();
        marks.sort_unstable();
        marks.dedup();
        for t in marks {
            self.at(t, Ev::Faults);
        }
        for c in 0..self.racks.len() {
            self.place(Some(c), NOWHERE, true);
            if self.racks[c].config.max_machines > self.racks[c].config.machines {
                self.at(ORDER, Ev::Order(c));
            }
        }
        for i in 0..self.nodes.len() {
            if self.nodes[i].pods.is_some() {
                if self.nodes[i].rack.is_none() {
                    self.place(None, i, true);
                }
                self.sync(i);
            }
        }
        for e in 0..self.edges.len() {
            // Each target is checked on its own beat.
            if let Some(every) = self.edges[e].watch.as_ref().map(|w| w.every) {
                let beat = Rng::stream(run.seed, &self.design.edges[e].id, "checks").uniform();
                self.at((beat * every as f64) as u64, Ev::Probe(e));
            }
        }
        for i in 0..self.nodes.len() {
            if matches!(&self.nodes[i].kind, Kind::Service(s) if s.scales()) {
                self.at(LOOK, Ev::Rescale(i));
            }
            if let Kind::Client(c) = &self.nodes[i].kind {
                match c.traffic {
                    Traffic::Open { .. } => self.next_arrival(i),
                    Traffic::Closed { users, think_ms } => {
                        // Users start spread over their think time.
                        for _ in 0..users {
                            let wait = ms(think_ms * self.nodes[i].crowd.exp1());
                            self.at(wait, Ev::UserSends(i));
                        }
                    }
                }
            }
        }
        let mut events = 0;
        while let Some(item) = self.heap.pop() {
            if item.at >= self.end {
                break;
            }
            if events >= max_events || events % 4096 == 0 && stop.load(Relaxed) {
                self.end = item.at.max(1);
                self.now = self.end;
                return (events, true);
            }
            events += 1;
            self.now = item.at;
            self.handle(item.ev);
        }
        self.now = self.end;
        (events, false)
    }

    fn at(&mut self, at: u64, ev: Ev) {
        self.seq += 1;
        self.heap.push(Item { at, seq: self.seq, ev });
    }

    /// Notes something about a request of client `i`, in all tallies it is in.
    fn count(&mut self, i: usize, mut f: impl FnMut(&mut Tally)) {
        f(&mut self.total);
        if let Some((_, t)) = self.sources.iter_mut().find(|s| s.0 == i) {
            f(t);
        }
    }

    fn w(&self) -> usize {
        ((self.now / self.win) as usize).min(WINDOWS - 1)
    }

    fn get(&self, k: Key) -> Option<&Call> {
        let c = &self.calls[k.at as usize];
        (c.live && c.gen == k.gen).then_some(c)
    }

    fn call(&mut self, k: Key) -> &mut Call {
        &mut self.calls[k.at as usize]
    }

    fn new_call(&mut self, node: usize, parent: Option<Key>, via: Option<usize>, write: bool) -> Key {
        let at = self.free.pop().unwrap_or_else(|| {
            self.calls.push(Call {
                gen: 0,
                live: false,
                node: 0,
                parent: None,
                via: None,
                write: false,
                phase: Phase::Travelling,
                pool: 0,
                holds: false,
                token: 0,
                step: 0,
                attempt: 0,
                child: None,
                since: 0,
                queued_at: 0,
                branch: false,
                forks: 0,
                sent: (0, 0),
                order: 0,
                span: 0,
                item: 0,
                began: None,
                on_cpu: false,
            });
            (self.calls.len() - 1) as u32
        });
        let gen = self.calls[at as usize].gen.wrapping_add(1);
        self.calls[at as usize] = Call {
            gen,
            live: true,
            node,
            parent,
            via,
            write,
            phase: Phase::Travelling,
            pool: 0,
            holds: false,
            token: 0,
            step: 0,
            attempt: 0,
            child: None,
            since: self.now,
            queued_at: 0,
            branch: false,
            forks: 0,
            sent: (0, 0),
            order: 0,
            span: 0,
            item: 0,
            began: None,
            on_cpu: false,
        };
        Key { at, gen }
    }

    fn handle(&mut self, ev: Ev) {
        match ev {
            Ev::NextArrival(i) => {
                let Kind::Client(c) = &self.nodes[i].kind else { return };
                let Traffic::Open { rate, shape } = &c.traffic else { return };
                let share = shape.rate_at(*rate, self.now as f64 / NS) / shape.peak(*rate);
                if self.nodes[i].crowd.chance(share) {
                    self.start_request(i);
                }
                self.next_arrival(i);
            }
            Ev::UserSends(i) => self.start_request(i),
            Ev::Reach(k) => self.reach(k),
            Ev::WorkDone(k, token) => {
                if self.get(k).is_some_and(|c| c.token == token) {
                    self.work_done(k);
                }
            }
            Ev::Compute(k, token, work) => {
                if self.get(k).is_some_and(|c| c.token == token) {
                    self.compute(k, work);
                }
            }
            Ev::Turn(i, p, epoch) => self.turn(i, p, epoch),
            Ev::Answer { parent, child, node, outcome } => {
                if self.get(parent).is_some_and(|p| p.child == Some(child)) {
                    self.call(parent).child = None;
                    self.report(parent, outcome.is_err());
                    let p = self.call(parent);
                    match outcome {
                        Ok(()) => {
                            p.step += 1;
                            p.attempt = 0;
                            self.advance(parent);
                        }
                        Err(f) => self.child_failed(parent, f),
                    }
                } else if outcome.is_ok() {
                    // The answer came after the caller had gone.
                    self.nodes[node].wasted += (self.now >= self.warm) as u64;
                }
            }
            Ev::GiveUp { parent, child, node } => {
                if self.get(parent).is_some_and(|p| p.child == Some(child)) {
                    self.call(parent).child = None;
                    self.report(parent, true);
                    if let Some(e) = self.get(child).and_then(|c| c.via) {
                        self.edge_failed(e);
                    }
                    let now = self.now;
                    if let Some(n) = self.get(child).map(|c| c.span).and_then(|s| self.note(s)) {
                        n.gave_up = Some(now);
                    }
                    self.child_failed(parent, Failure { reason: Reason::Timeout, node });
                }
            }
            Ev::TryAgain(k, token) => {
                if self.get(k).is_some_and(|c| c.token == token) {
                    self.advance(k);
                }
            }
            Ev::Faults => self.apply_faults(),
            Ev::Rescale(i) => self.rescale(i),
            Ev::Probe(e) => self.probe(e),
            Ev::Promote(i, epoch) => self.promote(i, epoch),
            Ev::PodUp(i, id) => self.pod_up(i, id),
            Ev::Order(c) => self.order(c),
            Ev::MachineUp(c) => {
                self.racks[c].coming -= 1;
                self.racks[c].machines.push(Machine { alive: true, used: 0 });
                self.tell_rack(c, What::MachineAdded, 1);
                self.place(Some(c), NOWHERE, false);
            }
            Ev::Notice(c, epoch) => self.notice(c, epoch),
            Ev::Replace(c, epoch) => self.replace(c, epoch),
            Ev::Lost(k) => {
                if self.get(k).is_some_and(|c| c.phase == Phase::Travelling) {
                    let c = self.call(k);
                    c.live = false;
                    let via = c.via.take();
                    self.free.push(k.at);
                    if let Some(e) = via {
                        self.edges[e].pending -= 1;
                    }
                }
            }
            Ev::Ready(i, n) => {
                let f = &mut self.nodes[i].fleet;
                f.starting -= n;
                f.ready += n;
                self.resize(i);
            }
        }
    }

    fn note(&mut self, span: u32) -> Option<&mut Note> {
        (span > 0).then(|| &mut self.notes[span as usize - 1])
    }

    /// Tell the circuit breaker how the caller's last call went.
    fn report(&mut self, parent: Key, failed: bool) {
        let (i, (e, epoch)) = (self.call(parent).node, self.call(parent).sent);
        let p = self.nodes[i].patience;
        if p.breaker > 0.0 {
            let was = self.edges[e].breaker.state;
            self.edges[e].breaker.record(epoch, failed, p.breaker, self.now, secs(p.breaker_s));
            let what = match (was, self.edges[e].breaker.state) {
                (Gate::Closed, Gate::Open { .. }) => What::BreakerOpened,
                (Gate::Half { .. }, Gate::Closed) => What::BreakerClosed,
                _ => return,
            };
            self.tell(self.design.edges[e].id.clone(), what, 0);
        }
    }

    /// Poisson arrivals. Changing rates use thinning: draw at the peak rate
    /// and keep each arrival with probability rate/peak.
    fn next_arrival(&mut self, i: usize) {
        let Kind::Client(c) = &self.nodes[i].kind else { return };
        let Traffic::Open { rate, shape } = &c.traffic else { return };
        let peak = shape.peak(*rate);
        if peak > 0.0 {
            let gap = self.nodes[i].crowd.exp1() / peak;
            let t = self.now.saturating_add((gap * NS).round() as u64);
            self.at(t, Ev::NextArrival(i));
        }
    }

    fn start_request(&mut self, i: usize) {
        let Kind::Client(c) = &self.nodes[i].kind else { return };
        let ratio = c.write_ratio;
        let write = self.nodes[i].crowd.chance(ratio);
        // A client makes one call, to one connection picked by weight.
        let total: f64 = self.nodes[i].out.iter().map(|&e| self.edges[e].probability).sum();
        let mut pick = self.nodes[i].crowd.uniform() * total;
        let mut step = self.nodes[i].out.len() - 1;
        for (n, &e) in self.nodes[i].out.iter().enumerate() {
            pick -= self.edges[e].probability;
            if pick < 0.0 {
                step = n;
                break;
            }
        }
        let k = self.new_call(i, None, None, write);
        self.call(k).step = step;
        let order = self.orders;
        self.orders += 1;
        self.call(k).order = order;
        if self.watch.contains(&order) {
            self.notes.push(Note {
                node: i,
                parent: None,
                sent: self.now,
                reached: Some(self.now),
                work: None,
                worked: Some(order as u64),
                ended: None,
                gave_up: None,
                failure: None,
            });
            self.call(k).span = self.notes.len() as u32;
        }
        let w = self.w();
        let measured = (self.now >= self.warm) as u64;
        self.count(i, |t| {
            t.offered_win[w] += 1;
            t.offered += measured;
        });
        let e = self.nodes[i].out[step];
        self.send(k, e);
    }

    fn send(&mut self, parent: Key, e: usize) {
        self.send_after(parent, e, 0);
    }

    /// Call the part at the other end of a connection.
    fn send_after(&mut self, parent: Key, e: usize, wait: u64) {
        let (from, write) = (self.call(parent).node, self.call(parent).write);
        let to = self.edges[e].to;
        let w = self.w();
        let patience = self.nodes[from].patience;
        let above = self.call(parent).span;
        if above > 0 {
            self.notes.push(Note {
                node: to,
                parent: Some(above as usize - 1),
                sent: self.now,
                reached: None,
                work: None,
                worked: None,
                ended: None,
                gave_up: None,
                failure: None,
            });
        }
        if self.edges[e].limit > 0 && self.edges[e].pending >= self.edges[e].limit {
            self.edges[e].full += (self.now >= self.warm) as u64;
            let now = self.now;
            if let Some(n) = (above > 0).then(|| self.notes.last_mut().unwrap()) {
                n.ended = Some(now);
                n.failure = Some(Reason::Full);
            }
            self.call(parent).phase = Phase::Calling;
            return self.child_failed(parent, Failure { reason: Reason::Full, node: to });
        }
        if patience.breaker > 0.0 && !self.edges[e].breaker.lets_through(self.now, secs(patience.breaker_s)) {
            self.edges[e].blocked += (self.now >= self.warm) as u64;
            self.edges[e].blocked_win[w] += 1;
            let now = self.now;
            if let Some(n) = (above > 0).then(|| self.notes.last_mut().unwrap()) {
                n.ended = Some(now);
                n.failure = Some(Reason::Blocked);
            }
            self.call(parent).phase = Phase::Calling;
            return self.child_failed(parent, Failure { reason: Reason::Blocked, node: to });
        }
        let child = self.new_call(to, Some(parent), Some(e), write);
        if above > 0 {
            self.call(child).span = self.notes.len() as u32;
        }
        let epoch = self.edges[e].breaker.epoch;
        let p = self.call(parent);
        p.phase = Phase::Calling;
        p.child = Some(child);
        p.sent = (e, epoch);
        let measured = (self.now >= self.warm) as u64;
        let edge = &mut self.edges[e];
        edge.pending += 1;
        edge.calls += measured;
        edge.calls_win[w] += 1;
        let reach = self.now + edge.latency + edge.extra + wait;
        let cut = edge.cut;
        if matches!(self.nodes[from].kind, Kind::Client(_)) {
            self.count(from, |t| t.attempts += measured);
        }
        if !cut {
            self.at(reach, Ev::Reach(child));
        }
        let timeout = patience.timeout_ms;
        if timeout > 0.0 {
            self.at(self.now + ms(timeout).max(1), Ev::GiveUp { parent, child, node: to });
        }
        if cut {
            let end = self.now + if timeout > 0.0 { ms(timeout).max(1) } else { SILENCE };
            if timeout <= 0.0 {
                self.at(end, Ev::GiveUp { parent, child, node: to });
            }
            self.at(end, Ev::Lost(child));
        }
    }

    fn reach(&mut self, k: Key) {
        let i = self.call(k).node;
        let w = self.w();
        self.call(k).since = self.now;
        self.nodes[i].came += (self.now >= self.warm) as u64;
        self.nodes[i].came_win[w] += 1;
        let now = self.now;
        let span = self.call(k).span;
        if let Some(n) = self.note(span) {
            n.reached = Some(now);
        }
        if matches!(self.nodes[i].kind, Kind::Dns(_)) {
            return self.resolve(k);
        }
        if self.nodes[i].down {
            if matches!(&self.nodes[i].kind, Kind::Cache(c) if c.bypass) {
                return self.advance(k);
            }
            return self.finish(k, Err(Failure { reason: Reason::Crashed, node: i }));
        }
        if !self.nodes[i].bucket.take(now) {
            self.nodes[i].bucket.refused += (now >= self.warm) as u64;
            self.nodes[i].bucket.refused_win[w] += 1;
            return self.finish(k, Err(Failure { reason: Reason::Limited, node: i }));
        }
        match self.nodes[i].kind {
            Kind::Client(_) => unreachable!("nothing can call a client"),
            Kind::LoadBalancer(_) => self.balance(k),
            Kind::Function(Function { keep_s, ready, .. }) => {
                let keep = secs(keep_s);
                let n = &mut self.nodes[i];
                let (busy, slots) = (n.pools[0].busy, n.pools[0].slots);
                while n.idle.front().is_some_and(|&t| t + keep <= now) && n.idle.len() as u32 + busy > ready {
                    n.idle.pop_front();
                }
                if busy < slots && n.idle.is_empty() && !n.grow.take(now) {
                    return self.refuse(k);
                }
                self.take_slot(k, 0);
            }
            Kind::Stream(ref s) => {
                let (partitions, lanes, hot) = (s.partitions, s.lanes(), s.hot);
                let lane = self.partition(i, partitions, hot) % lanes as usize;
                let p = &self.nodes[i].pools[lane];
                if p.busy >= p.slots && p.line.len() >= p.limit {
                    return self.reject(k, lane);
                }
                self.answer(k, Ok(()));
                self.take_slot(k, lane);
            }
            Kind::Store(Store { partitions, hot, .. }) => {
                let p = self.partition(i, partitions, hot);
                let write = self.call(k).write as usize;
                if !self.nodes[i].limits[p][write].take(now) {
                    return self.refuse(k);
                }
                let pool = if self.nodes[i].pools.len() == 1 { 0 } else { p };
                self.take_slot(k, pool);
            }
            Kind::Queue(_) => {
                let p = &self.nodes[i].pools[0];
                if p.busy >= p.slots && p.line.len() >= p.limit {
                    return self.reject(k, 0);
                }
                // Accepted: the sender is answered now, the work happens later.
                self.answer(k, Ok(()));
                self.take_slot(k, 0);
            }
            Kind::Database(_) => {
                let write = self.call(k).write;
                let n = &self.nodes[i];
                // The only replica may have become the primary.
                let replica = !write && n.pools.get(1).is_some_and(|p| p.slots > 0);
                if n.primary.lost && !replica {
                    return self.finish(k, Err(Failure { reason: Reason::Crashed, node: i }));
                }
                self.take_slot(k, usize::from(replica));
            }
            Kind::Service(_) => {
                // Until its checks catch up, a load balancer goes on sending
                // a fair share to instances that are gone.
                if let Some(e) = self.call(k).via {
                    let f = &self.nodes[i].fleet;
                    // Without checks a loss is known at once, except that of
                    // a machine, which the cluster has to notice first.
                    let unseen = if self.nodes[i].rack.is_some() { 0 } else { f.gone };
                    let known = self.edges[e].watch.as_ref().map_or(unseen, |w| w.seen_gone);
                    let dead = f.gone.saturating_sub(known);
                    if dead > 0 {
                        let share = dead as f64 / (f.ready + dead) as f64;
                        if self.nodes[i].choice.chance(share) {
                            let lb = self.edges[e].from;
                            self.nodes[lb].misrouted += (now >= self.warm) as u64;
                            return self.finish(k, Err(Failure { reason: Reason::Crashed, node: i }));
                        }
                    }
                }
                if self.empty(i) {
                    return self.finish(k, Err(Failure { reason: Reason::Crashed, node: i }));
                }
                self.take_slot(k, 0)
            }
            _ => self.take_slot(k, 0),
        }
    }

    /// Whether the part at the end of a connection answers a health check.
    fn answers(&self, e: usize) -> bool {
        let to = self.edges[e].to;
        !self.nodes[to].down && !self.edges[e].cut && !self.empty(to)
    }
    /// A service in a cluster can be left without a single instance.
    fn empty(&self, i: usize) -> bool {
        self.nodes[i].pods.is_some() && self.nodes[i].fleet.ready == 0
    }

    /// Picks one of the connections of a load balancer or DNS.
    fn choose(&mut self, i: usize, policy: Policy, checks: bool) -> Option<usize> {
        let n = self.nodes[i].out.len();
        let fine = |s: &Self, j: usize| {
            let e = s.nodes[i].out[j];
            !checks || s.edges[e].watch.as_ref().map_or(s.answers(e), |w| w.up)
        };
        // When no target passes its checks, all of them are tried, as AWS
        // network load balancers and Route 53 do.
        let open = self.edges[self.nodes[i].out[0]].watch.is_some() && !(0..n).any(|j| fine(self, j));
        let up = |s: &Self, j: usize| open || fine(s, j);
        let start = self.nodes[i].turn;
        let pick = match policy {
            Policy::RoundRobin => (0..n).map(|d| (start + d) % n).find(|&j| up(self, j)),
            Policy::LeastOutstanding => (0..n)
                .map(|d| (start + d) % n)
                .filter(|&j| up(self, j))
                .min_by_key(|&j| self.edges[self.nodes[i].out[j]].pending),
            Policy::Random => {
                let live: Vec<usize> = (0..n).filter(|&j| up(self, j)).collect();
                let u = self.nodes[i].choice.uniform();
                (!live.is_empty()).then(|| live[(u * live.len() as f64) as usize])
            }
            Policy::Failover => (0..n).find(|&j| up(self, j)),
            Policy::Weighted => {
                let live: Vec<usize> = (0..n).filter(|&j| up(self, j)).collect();
                let share = |s: &Self, j: usize| s.edges[s.nodes[i].out[j]].probability;
                let total: f64 = live.iter().map(|&j| share(self, j)).sum();
                let mut u = self.nodes[i].choice.uniform() * total;
                live.iter()
                    .copied()
                    .find(|&j| {
                        u -= share(self, j);
                        u < 0.0
                    })
                    .or(live.last().copied())
            }
        };
        if let Some(j) = pick {
            self.nodes[i].turn = (j + 1) % n;
        }
        pick
    }

    fn balance(&mut self, k: Key) {
        let i = self.call(k).node;
        let Kind::LoadBalancer(LoadBalancer { policy, health_checks, .. }) = self.nodes[i].kind else { return };
        match self.choose(i, policy, health_checks) {
            Some(j) => {
                let e = self.nodes[i].out[j];
                if self.nodes[self.edges[e].to].down {
                    self.nodes[i].misrouted += (self.now >= self.warm) as u64;
                }
                self.send(k, e);
            }
            None => {
                let to = self.edges[self.nodes[i].out[0]].to;
                self.finish(k, Err(Failure { reason: Reason::Crashed, node: to }));
            }
        }
    }

    /// The caller's resolver knows where to go, or asks and remembers.
    fn resolve(&mut self, k: Key) {
        let i = self.call(k).node;
        let Kind::Dns(Dns { policy, ttl_s, lookup_ms, health_checks, .. }) = self.nodes[i].kind else { return };
        let now = self.now;
        let measured = (now >= self.warm) as u64;
        let r = (self.nodes[i].keys.uniform() * self.nodes[i].answers.len() as f64) as usize;
        let (mut j, until) = self.nodes[i].answers[r];
        let mut wait = 0;
        if until <= now {
            if self.nodes[i].down {
                return self.finish(k, Err(Failure { reason: Reason::Crashed, node: i }));
            }
            let Some(new) = self.choose(i, policy, health_checks) else {
                let to = self.edges[self.nodes[i].out[0]].to;
                return self.finish(k, Err(Failure { reason: Reason::Crashed, node: to }));
            };
            j = new;
            // Resolvers were busy before the run began, so their first answers
            // run out at different times.
            let age = if until == 0 { self.nodes[i].keys.uniform() } else { 1.0 };
            self.nodes[i].answers[r] = (j, (now + secs(ttl_s * age)).max(1));
            self.nodes[i].lookups += measured;
            wait = ms(lookup_ms);
        }
        let e = self.nodes[i].out[j];
        if self.nodes[self.edges[e].to].down {
            self.nodes[i].misrouted += measured;
        }
        self.send_after(k, e, wait);
    }

    /// The partition a request belongs to. The busiest key is in the first.
    fn partition(&mut self, i: usize, n: u32, hot: f64) -> usize {
        let u = self.nodes[i].keys.uniform();
        if u < hot {
            return 0;
        }
        (((u - hot) / (1.0 - hot) * n as f64) as usize).min(n as usize - 1)
    }

    fn refuse(&mut self, k: Key) {
        let (i, w) = (self.call(k).node, self.w());
        self.nodes[i].bucket.refused += (self.now >= self.warm) as u64;
        self.nodes[i].bucket.refused_win[w] += 1;
        self.finish(k, Err(Failure { reason: Reason::Limited, node: i }));
    }

    fn tell(&mut self, at: String, what: What, n: u32) {
        if self.told.len() < TOLD {
            self.told.push(Happening { at_s: self.now as f64 / NS, at, what, n });
        }
    }
    fn tell_node(&mut self, i: usize, what: What, n: u32) {
        self.tell(self.design.nodes[i].id.clone(), what, n);
    }
    fn tell_rack(&mut self, c: usize, what: What, n: u32) {
        let g = self.design.groups.iter().filter(|g| g.kind == GroupKind::Cluster).nth(c).unwrap();
        self.tell(g.id.clone(), what, n);
    }

    fn need(&self, i: usize) -> u64 {
        if let Kind::Service(s) = &self.nodes[i].kind {
            cores(s.cpu)
        } else {
            0
        }
    }
    fn members(&self, c: Option<usize>, i: usize) -> Vec<usize> {
        if c.is_none() {
            return vec![i];
        }
        (0..self.nodes.len()).filter(|&i| self.nodes[i].rack == c).collect()
    }

    /// Gives waiting pods a machine with room: the one with most to spare.
    fn place(&mut self, c: Option<usize>, i: usize, at_start: bool) {
        let mut short = 0;
        for i in self.members(c, i) {
            let need = self.need(i);
            let Kind::Service(s) = &self.nodes[i].kind else { continue };
            let up = self.now + secs(s.start_s);
            let mut begun = Vec::new();
            for pod in self.nodes[i].pods.iter_mut().flat_map(|p| &mut p.list) {
                if pod.state != State::Waiting {
                    continue;
                }
                if let Some(c) = c {
                    let rack = &mut self.racks[c];
                    let size = cores(rack.config.cpu);
                    let room = rack.machines.iter_mut().enumerate();
                    let best =
                        room.filter(|(_, m)| m.alive && m.used + need <= size).min_by_key(|(at, m)| (m.used, *at));
                    let Some((at, m)) = best else {
                        short += 1;
                        continue;
                    };
                    m.used += need;
                    pod.machine = at;
                }
                pod.state = if at_start { State::Ready } else { State::Starting };
                begun.push(pod.id);
            }
            if !at_start {
                for id in begun {
                    self.at(up, Ev::PodUp(i, id));
                }
            }
        }
        if let Some(c) = c {
            let was = std::mem::replace(&mut self.racks[c].short, short > 0);
            if short > 0 && !was {
                self.tell_rack(c, What::NoRoom, short);
            } else if short == 0 && was {
                self.tell_rack(c, What::AllPlaced, 0);
            }
            self.gauge(c);
        }
    }

    fn gauge(&mut self, c: usize) {
        let waiting: u32 = self
            .members(Some(c), 0)
            .iter()
            .filter_map(|&i| self.nodes[i].pods.as_ref())
            .map(|p| p.count(|p| p.state == State::Waiting))
            .sum();
        let (now, win) = (self.now, self.win);
        let r = &mut self.racks[c];
        let alive = || r.machines.iter().filter(|m| m.alive);
        let (n, used) = (alive().count() as f64, alive().map(|m| m.used).sum::<u64>() as f64);
        let all = n * cores(r.config.cpu) as f64;
        r.count.set(now, win, n);
        r.used.set(now, win, if all > 0.0 { used / all } else { 0.0 });
        r.waiting.set(now, win, waiting as f64);
    }

    /// Counts the pods and brings the slots in line.
    fn sync(&mut self, i: usize) {
        let Some(p) = &self.nodes[i].pods else { return };
        let ready = p.count(|p| p.state == State::Ready);
        let starting = p.count(|p| matches!(p.state, State::Starting | State::Waiting));
        let gone = p.count(|p| p.state == State::Dead { noticed: false });
        let f = &mut self.nodes[i].fleet;
        (f.ready, f.starting, f.gone) = (ready, starting, gone);
        self.resize(i);
    }

    fn pod_up(&mut self, i: usize, id: u32) {
        let Some(p) = &mut self.nodes[i].pods else { return };
        let Some(pod) = p.list.iter_mut().find(|p| p.id == id && p.state == State::Starting) else { return };
        pod.state = State::Ready;
        self.sync(i);
        self.roll(i);
    }

    /// Takes pods away, those that do no work first. Requests in progress
    /// are finished.
    fn retire(&mut self, i: usize, n: u32, old: bool) {
        let need = self.need(i);
        let rack = self.nodes[i].rack;
        let Some(p) = &mut self.nodes[i].pods else { return };
        let newest = p.versions.len() - 1;
        for _ in 0..n {
            let rank = |s: State| match s {
                State::Waiting => 0,
                State::Dead { .. } => 1,
                State::Starting => 2,
                State::Ready => 3,
            };
            let pick = (0..p.list.len())
                .filter(|&x| !old || p.list[x].version != newest)
                .min_by_key(|&x| (rank(p.list[x].state), std::cmp::Reverse(p.list[x].id)));
            let Some(x) = pick else { return };
            let gone = p.list.remove(x);
            if let (Some(c), true) = (rack, gone.machine != NOWHERE) {
                self.racks[c].machines[gone.machine].used -= need;
            }
        }
    }

    fn roll_out(&mut self, i: usize, errors: f64, back: bool) {
        let Some(p) = &mut self.nodes[i].pods else { return };
        p.versions.push(errors);
        (p.rolling, p.back) = (true, back);
        self.tell_node(i, if back { What::RollbackBegan } else { What::ReleaseBegan }, 0);
        self.roll(i);
    }

    /// The next steps of a rolling update, by the rules and defaults of a
    /// Kubernetes Deployment: at most a quarter more pods than wanted
    /// (rounded up), at most a quarter not ready (rounded down).
    fn roll(&mut self, i: usize) {
        loop {
            let Some(p) = &mut self.nodes[i].pods else { return };
            if !p.rolling {
                return;
            }
            let newest = p.versions.len() - 1;
            let want = p.want;
            let new = p.count(|x| x.version == newest);
            let unready = p.count(|x| x.version == newest && x.state != State::Ready);
            let total = p.list.len() as u32;
            if new == total && new >= want && unready == 0 {
                p.rolling = false;
                let what = if p.back { What::RollbackDone } else { What::ReleaseDone };
                return self.tell_node(i, what, 0);
            }
            let add = want.saturating_sub(new).min((want + want.div_ceil(4)).saturating_sub(total));
            p.add(add);
            let cut = (total + add).saturating_sub(want - want / 4 + unready + add).min(total - new);
            self.retire(i, cut, true);
            self.place(self.nodes[i].rack, i, false);
            self.sync(i);
            if add == 0 && cut == 0 {
                return;
            }
        }
    }

    /// Instances crash without their machine. In a cluster, or when the
    /// service scales, they start again; otherwise they return with the end
    /// of the fault.
    fn lose_pods(&mut self, i: usize, share: f64, scales: bool, start: u64) {
        let again = scales || self.nodes[i].rack.is_some();
        self.nodes[i].fleet.share = share;
        let Some(p) = &mut self.nodes[i].pods else { return };
        for x in p.list.iter_mut().filter(|x| x.machine == NOWHERE && matches!(x.state, State::Dead { .. })) {
            x.state = State::Ready;
        }
        let before = p.count(|x| x.state == State::Ready);
        let gone = (before as f64 * share).round() as u32;
        let mut begun = Vec::new();
        for x in p.list.iter_mut().filter(|x| x.state == State::Ready).take(gone as usize) {
            x.state = if again { State::Starting } else { State::Dead { noticed: false } };
            if again {
                begun.push(x.id);
            }
        }
        for id in begun {
            self.at(self.now + start, Ev::PodUp(i, id));
        }
        let hit = self.strike(i, gone, before);
        self.drop_calls(i, hit);
        self.sync(i);
        self.roll(i);
    }

    /// Machines die with their pods, or come back empty.
    fn lose_machines(&mut self, c: usize, count: usize) {
        if count == self.racks[c].lost.len() {
            return;
        }
        let back = std::mem::take(&mut self.racks[c].lost);
        self.racks[c].epoch += 1;
        for &m in &back {
            self.racks[c].machines[m].alive = true;
        }
        let gone: Vec<usize> =
            (0..self.racks[c].machines.len()).filter(|&m| self.racks[c].machines[m].alive).take(count).collect();
        for &m in &gone {
            self.racks[c].machines[m].alive = false;
        }
        for i in self.members(Some(c), 0) {
            let Kind::Service(s) = &self.nodes[i].kind else { continue };
            let start = secs(s.start_s);
            let Some(p) = &mut self.nodes[i].pods else { continue };
            let before = p.count(|x| x.state == State::Ready);
            let mut begun = Vec::new();
            for x in &mut p.list {
                if gone.contains(&x.machine) {
                    if !matches!(x.state, State::Dead { .. }) {
                        x.state = State::Dead { noticed: false };
                    }
                } else if back.contains(&x.machine) && matches!(x.state, State::Dead { .. }) {
                    // Not replaced yet, so it starts again where it was.
                    x.state = State::Starting;
                    begun.push(x.id);
                }
            }
            let dead = before - p.count(|x| x.state == State::Ready);
            for id in begun {
                self.at(self.now + start, Ev::PodUp(i, id));
            }
            let hit = self.strike(i, dead, before);
            self.drop_calls(i, hit);
            self.sync(i);
        }
        if !gone.is_empty() {
            self.tell_rack(c, What::MachinesLost, gone.len() as u32);
            let (notice, replace) = (secs(self.racks[c].config.notice_s), secs(self.racks[c].config.replace_s));
            let epoch = self.racks[c].epoch;
            self.at(self.now + notice, Ev::Notice(c, epoch));
            self.at(self.now + notice + replace, Ev::Replace(c, epoch));
        }
        self.racks[c].lost = gone;
        self.place(Some(c), NOWHERE, false);
    }

    fn notice(&mut self, c: usize, epoch: u32) {
        if self.racks[c].epoch != epoch {
            return;
        }
        let mut n = 0;
        for i in self.members(Some(c), 0) {
            for x in self.nodes[i].pods.iter_mut().flat_map(|p| &mut p.list) {
                if x.state == (State::Dead { noticed: false }) {
                    x.state = State::Dead { noticed: true };
                    n += 1;
                }
            }
            self.sync(i);
        }
        self.tell_rack(c, What::MachineNoticed, n);
    }

    fn replace(&mut self, c: usize, epoch: u32) {
        if self.racks[c].epoch != epoch {
            return;
        }
        let mut n = 0;
        for i in self.members(Some(c), 0) {
            let need = self.need(i);
            for x in self.nodes[i].pods.iter_mut().flat_map(|p| &mut p.list) {
                if matches!(x.state, State::Dead { .. }) {
                    self.racks[c].machines[x.machine].used -= need;
                    (x.state, x.machine) = (State::Waiting, NOWHERE);
                    n += 1;
                }
            }
        }
        if n > 0 {
            self.tell_rack(c, What::PodsReplaced, n);
        }
        self.place(Some(c), NOWHERE, false);
        for i in self.members(Some(c), 0) {
            self.sync(i);
        }
    }

    /// Orders as many machines as the waiting pods need.
    fn order(&mut self, c: usize) {
        self.at(self.now + ORDER, Ev::Order(c));
        let size = cores(self.racks[c].config.cpu);
        let mut bins: Vec<u64> = Vec::new();
        for i in self.members(Some(c), 0) {
            let need = self.need(i);
            let n = self.nodes[i].pods.as_ref().map_or(0, |p| p.count(|p| p.state == State::Waiting));
            for _ in 0..n {
                match bins.iter_mut().find(|b| **b + need <= size) {
                    Some(b) => *b += need,
                    None => bins.push(need),
                }
            }
        }
        let r = &mut self.racks[c];
        let have = r.machines.iter().filter(|m| m.alive).count() as u32 + r.coming;
        let n = (bins.len() as u32).saturating_sub(r.coming).min(r.config.max_machines.saturating_sub(have));
        if n > 0 {
            r.coming += n;
            let up = self.now + secs(r.config.machine_start_s);
            for _ in 0..n {
                self.at(up, Ev::MachineUp(c));
            }
            self.tell_rack(c, What::MachineOrdered, n);
        }
    }

    /// Brings a pool's running totals up to now.
    fn touch(&mut self, i: usize, p: usize) {
        let (now, win, warm) = (self.now, self.win, self.warm);
        let pool = &mut self.nodes[i].pools[p];
        let (busy, line) = (pool.busy as f64, pool.line.len() as f64);
        let slots = if pool.flex { pool.slots as f64 } else { 0.0 };
        pool.busy_all += busy * (now - pool.touched) as f64;
        let mut t = pool.touched;
        if now > warm {
            pool.slot_area += slots * (now - t.max(warm)) as f64;
            let dt = (now - t.max(warm)) as f64;
            pool.busy_area += busy * dt;
            pool.line_area += line * dt;
        }
        while t < now {
            let w = ((t / win) as usize).min(WINDOWS - 1);
            let stop = if w == WINDOWS - 1 { now } else { now.min((w as u64 + 1) * win) };
            pool.busy_win[w] += busy * (stop - t) as f64;
            pool.line_win[w] += line * (stop - t) as f64;
            if pool.flex {
                pool.slot_win[w] += slots * (stop - t) as f64;
            }
            t = stop;
        }
        pool.touched = now;
    }

    fn take_slot(&mut self, k: Key, p: usize) {
        let i = self.call(k).node;
        self.touch(i, p);
        let now = self.now;
        let c = self.call(k);
        c.pool = p;
        c.queued_at = now;
        let pool = &mut self.nodes[i].pools[p];
        if pool.busy < pool.slots {
            pool.busy += 1;
            self.start_work(k);
        } else if pool.line.len() < pool.limit {
            pool.line.push_back(k);
            pool.line_max = pool.line_max.max(pool.line.len());
            self.call(k).phase = Phase::Waiting;
        } else {
            self.reject(k, p);
        }
    }

    fn reject(&mut self, k: Key, p: usize) {
        let i = self.call(k).node;
        let w = self.w();
        let pool = &mut self.nodes[i].pools[p];
        pool.rejected += (self.now >= self.warm) as u64;
        pool.rejected_win[w] += 1;
        self.finish(k, Err(Failure { reason: Reason::Overloaded, node: i }));
    }

    fn start_work(&mut self, k: Key) {
        let (i, p, write) = (self.call(k).node, self.call(k).pool, self.call(k).write);
        let node = &mut self.nodes[i];
        let (mean, cv) = match &node.kind {
            Kind::Service(s) => (s.service_ms, s.cv),
            Kind::Cache(c) => (c.latency_ms, c.cv),
            Kind::Database(d) => (if write { d.write_ms } else { d.read_ms }, d.cv),
            Kind::Queue(q) => (q.work_ms, q.cv),
            Kind::External(e) => (e.latency_ms, e.cv),
            Kind::Function(f) => (f.service_ms, f.cv),
            Kind::Stream(s) => (s.work_ms, s.cv),
            Kind::Store(s) => (if write { s.write_ms } else { s.read_ms }, s.cv),
            Kind::Client(_) | Kind::LoadBalancer(_) | Kind::Dns(_) => (0.0, 0.0),
        };
        let mut work = ms(node.work.gamma(mean, cv) * node.slow);
        if let Kind::Function(f) = &node.kind {
            if node.idle.pop_back().is_none() {
                work += ms(f.cold_ms * node.slow);
                node.cold += (self.now >= self.warm) as u64;
                node.cold_win[((self.now / self.win) as usize).min(WINDOWS - 1)] += 1;
            }
        }
        let span = self.calls[k.at as usize].span;
        if span > 0 {
            self.notes[span as usize - 1].work = Some(self.now);
        }
        let (now, warm) = (self.now, self.warm);
        let c = &mut self.calls[k.at as usize];
        c.phase = Phase::Working;
        c.holds = true;
        c.token += 1;
        let token = c.token;
        let pool = &mut node.pools[p];
        if c.queued_at >= warm {
            pool.wait_sum += (now - c.queued_at) as f64;
            pool.wait_n += 1;
        }
        if pool.cores.is_some() {
            let share = match &node.kind {
                Kind::Service(s) => s.work_cpu,
                Kind::Database(d) if write => d.write_cpu,
                Kind::Database(d) => d.read_cpu,
                _ => 0.0,
            };
            c.began = Some(now);
            let busy = (work as f64 * share).round() as u64;
            if busy == 0 {
                self.at(now + work, Ev::WorkDone(k, token));
            } else if busy >= work {
                self.compute(k, work);
            } else {
                self.at(now + work - busy, Ev::Compute(k, token, busy));
            }
            return;
        }
        // Only the part of the work inside the measured time counts.
        let stop = (now + work).min(self.end);
        pool.work_sum += stop.saturating_sub(now.max(warm)) as f64;
        self.at(now + work, Ev::WorkDone(k, token));
    }

    fn release(&mut self, k: Key) {
        if !self.call(k).holds {
            return;
        }
        self.stop_work(k);
        let c = self.call(k);
        c.holds = false;
        let (i, p) = (c.node, c.pool);
        self.touch(i, p);
        if matches!(self.nodes[i].kind, Kind::Function(_)) {
            let now = self.now;
            self.nodes[i].idle.push_back(now);
        }
        // After scaling down, a freed slot may be one too many.
        if self.nodes[i].pools[p].busy > self.nodes[i].pools[p].slots {
            self.nodes[i].pools[p].busy -= 1;
            return;
        }
        match self.nodes[i].pools[p].line.pop_front() {
            Some(next) => self.start_work(next),
            None => self.nodes[i].pools[p].busy -= 1,
        }
    }

    /// Joins the others on the processor.
    fn compute(&mut self, k: Key, work: u64) {
        let (i, p) = (self.call(k).node, self.call(k).pool);
        self.call(k).on_cpu = true;
        self.settle(i, p);
        let Some(c) = &mut self.nodes[i].pools[p].cores else { return };
        c.running.push((c.done + work as f64, k));
        self.reshare(i, p);
    }

    /// Brings the work done so far up to date.
    fn settle(&mut self, i: usize, p: usize) {
        let (now, win, warm) = (self.now, self.win, self.warm);
        let Some(c) = &mut self.nodes[i].pools[p].cores else { return };
        let busy = c.speed * c.running.len() as f64;
        c.done += c.speed * (now - c.since) as f64;
        c.used_all += busy * (now - c.since) as f64;
        c.used += busy * now.saturating_sub(c.since.max(warm)) as f64;
        while c.since < now {
            let w = ((c.since / win) as usize).min(WINDOWS - 1);
            let stop = if w == WINDOWS - 1 { now } else { now.min((w as u64 + 1) * win) };
            c.used_win[w] += busy * (stop - c.since) as f64;
            c.since = stop;
        }
    }

    /// Shares the processor out again, after something joined, left or the
    /// number of instances changed. Call `settle` first.
    fn reshare(&mut self, i: usize, p: usize) {
        let now = self.now;
        let pool = &mut self.nodes[i].pools[p];
        let slots = pool.slots as f64;
        let Some(c) = &mut pool.cores else { return };
        c.epoch = c.epoch.wrapping_add(1);
        let first = c.running.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
        if c.running.is_empty() {
            (c.done, c.speed) = (0.0, 0.0);
            return;
        }
        c.speed = (c.per_slot * slots / c.running.len() as f64).min(1.0);
        if c.speed > 0.0 {
            let wait = ((first - c.done).max(0.0) / c.speed).ceil() as u64;
            let epoch = c.epoch;
            self.at(now.saturating_add(wait), Ev::Turn(i, p, epoch));
        }
    }

    fn turn(&mut self, i: usize, p: usize, epoch: u32) {
        if self.nodes[i].pools[p].cores.as_ref().is_none_or(|c| c.epoch != epoch) {
            return;
        }
        self.settle(i, p);
        let Some(c) = &mut self.nodes[i].pools[p].cores else { return };
        // Rounding can leave the first one a hair short.
        let first = c.running.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
        let line = c.done.max(first);
        let mut over = Vec::new();
        c.running.retain(|r| r.0 > line || (over.push(r.1), false).1);
        self.reshare(i, p);
        for &k in &over {
            self.call(k).on_cpu = false;
        }
        for k in over {
            if self.get(k).is_some_and(|c| c.phase == Phase::Working) {
                self.work_done(k);
            }
        }
    }

    /// Counts its own work, and takes it off the processor if it is on it.
    fn stop_work(&mut self, k: Key) {
        let (now, warm, c) = (self.now, self.warm, self.call(k));
        let (i, p, began, on) = (c.node, c.pool, c.began.take(), std::mem::take(&mut c.on_cpu));
        if let Some(t) = began {
            self.nodes[i].pools[p].work_sum += now.saturating_sub(t.max(warm)) as f64;
        }
        if on {
            self.settle(i, p);
            if let Some(c) = &mut self.nodes[i].pools[p].cores {
                c.running.retain(|r| r.1 != k);
            }
            self.reshare(i, p);
        }
    }

    fn work_done(&mut self, k: Key) {
        self.stop_work(k);
        let i = self.call(k).node;
        let write = self.call(k).write;
        let (now, span) = (self.now, self.call(k).span);
        if let Some(n) = self.note(span) {
            n.worked = Some(now);
        }
        let errors = self.nodes[i].errors;
        if errors > 0.0 && self.nodes[i].choice.chance(errors) {
            return self.finish(k, Err(Failure { reason: Reason::Error, node: i }));
        }
        let bad = self.nodes[i].pods.as_ref().map_or(0.0, |p| {
            let ready = p.count(|p| p.state == State::Ready);
            let sum: f64 = p.list.iter().filter(|x| x.state == State::Ready).map(|x| p.versions[x.version]).sum();
            if ready > 0 {
                sum / ready as f64
            } else {
                0.0
            }
        });
        if bad > 0.0 && self.nodes[i].choice.chance(bad) {
            return self.finish(k, Err(Failure { reason: Reason::Error, node: i }));
        }
        match self.nodes[i].kind {
            Kind::Cache(Cache { hit_ratio, .. }) => {
                let mut hit = self.nodes[i].choice.chance(hit_ratio) && !write;
                let node = &mut self.nodes[i];
                if let Some(r) = node.refill.as_ref().filter(|_| hit) {
                    let item = r.pick(node.keys.uniform());
                    if !r.held[item] {
                        hit = false;
                        self.calls[k.at as usize].item = item as u32 + 1;
                    }
                }
                let w = self.w();
                let node = &mut self.nodes[i];
                if !write && !node.looked_win.is_empty() {
                    node.looked_win[w] += 1;
                    node.hit_win[w] += hit as u32;
                }
                // The cache is free again while a miss is fetched.
                self.release(k);
                if hit {
                    self.finish(k, Ok(()))
                } else {
                    self.advance(k)
                }
            }
            Kind::External(External { error_rate, .. }) => {
                let fails = self.nodes[i].choice.chance(error_rate);
                self.finish(k, if fails { Err(Failure { reason: Reason::Error, node: i }) } else { Ok(()) });
            }
            Kind::Database(_) | Kind::Store(_) => self.finish(k, Ok(())),
            _ => self.advance(k),
        }
    }

    /// Make the next call this part still has to make, or finish.
    fn advance(&mut self, k: Key) {
        let i = self.call(k).node;
        let branch = self.call(k).branch;
        match self.nodes[i].kind {
            _ if branch => {
                let c = self.call(k);
                if c.attempt == 0 {
                    return self.finish(k, Ok(()));
                }
                let step = c.step;
                let e = self.nodes[i].out[step];
                return self.send(k, e);
            }
            Kind::Service(Service { parallel: true, .. }) | Kind::Function(Function { parallel: true, .. })
                if self.nodes[i].out.len() > 1 =>
            {
                return self.fork(k)
            }
            Kind::Client(_) => {
                // `step` moved past the chosen connection once it answered.
                let c = self.call(k);
                if c.attempt == 0 {
                    return self.finish(k, Ok(()));
                }
                let step = c.step;
                let e = self.nodes[i].out[step];
                return self.send(k, e);
            }
            Kind::LoadBalancer(_) | Kind::Dns(_) => return self.finish(k, Ok(())),
            _ => {}
        }
        loop {
            let c = &self.calls[k.at as usize];
            let (step, retrying) = (c.step, c.attempt > 0);
            let Some(&e) = self.nodes[i].out.get(step) else {
                return self.finish(k, Ok(()));
            };
            let p = self.edges[e].probability;
            if retrying || self.nodes[i].choice.chance(p) {
                return self.send(k, e);
            }
            self.call(k).step += 1;
        }
    }

    /// Make every call this request needs at once. It is answered when all
    /// of them are, or fails with the first that fails.
    fn fork(&mut self, k: Key) {
        let i = self.call(k).node;
        let steps: Vec<usize> = (0..self.nodes[i].out.len())
            .filter(|&s| {
                let p = self.edges[self.nodes[i].out[s]].probability;
                self.nodes[i].choice.chance(p)
            })
            .collect();
        if steps.is_empty() {
            return self.finish(k, Ok(()));
        }
        let c = self.call(k);
        c.phase = Phase::Calling;
        c.forks = steps.len();
        let (write, span) = (c.write, c.span);
        for step in steps {
            // An open breaker can fail the request while it is still forking.
            if self.get(k).is_none() {
                return;
            }
            let b = self.new_call(i, Some(k), None, write);
            let c = self.call(b);
            c.branch = true;
            c.phase = Phase::Calling;
            c.step = step;
            c.span = span;
            let e = self.nodes[i].out[step];
            self.send(b, e);
        }
    }

    fn child_failed(&mut self, k: Key, f: Failure) {
        let i = self.call(k).node;
        let Patience { retries, backoff_ms, .. } = self.nodes[i].patience;
        let attempt = self.call(k).attempt;
        let c = self.call(k);
        if c.branch && c.parent.is_none_or(|p| self.get(p).is_none()) {
            // The request has already failed; no point in trying again.
            return self.finish(k, Err(f));
        }
        if attempt >= retries
            && matches!(self.nodes[i].kind, Kind::Service(_) | Kind::Function(_) | Kind::Queue(_) | Kind::Stream(_))
        {
            let step = self.call(k).step;
            let e = self.nodes[i].out[step];
            if self.edges[e].optional {
                self.edges[e].skipped += (self.now >= self.warm) as u64;
                let c = self.call(k);
                c.step += 1;
                c.attempt = 0;
                return self.advance(k);
            }
        }
        if attempt >= retries {
            return self.finish(k, Err(f));
        }
        let wait = backoff_ms * (1u64 << attempt.min(20)) as f64 * (0.5 + 0.5 * self.nodes[i].choice.uniform());
        let c = self.call(k);
        c.attempt += 1;
        c.token += 1;
        let token = c.token;
        self.at(self.now + ms(wait), Ev::TryAgain(k, token));
    }

    fn edge_failed(&mut self, e: usize) {
        let w = self.w();
        self.edges[e].failed += (self.now >= self.warm) as u64;
        self.edges[e].failed_win[w] += 1;
    }

    /// Send the outcome back to the caller, who may no longer be listening.
    fn answer(&mut self, k: Key, outcome: Outcome) {
        let c = self.call(k);
        let (node, via, parent) = (c.node, c.via.take(), c.parent.take());
        let Some(e) = via else { return };
        self.edges[e].pending -= 1;
        if let Some(parent) = parent {
            if self.edges[e].cut {
                // The answer is lost on the way.
                if self.get(parent).is_some_and(|p| p.child == Some(k)) {
                    self.edge_failed(e);
                    let from = self.edges[e].from;
                    if self.nodes[from].patience.timeout_ms <= 0.0 {
                        self.at(self.now + SILENCE, Ev::GiveUp { parent, child: k, node });
                    }
                }
                return;
            }
            if outcome.is_err() && self.get(parent).is_some_and(|p| p.child == Some(k)) {
                self.edge_failed(e);
            }
            self.at(
                self.now + self.edges[e].latency + self.edges[e].extra,
                Ev::Answer { parent, child: k, node, outcome },
            );
        }
    }

    fn finish(&mut self, k: Key, outcome: Outcome) {
        let c = self.call(k);
        if c.branch {
            c.live = false;
            let parent = c.parent;
            self.free.push(k.at);
            let Some(p) = parent.filter(|&p| self.get(p).is_some()) else { return };
            if outcome.is_err() {
                return self.finish(p, outcome);
            }
            self.call(p).forks -= 1;
            if self.call(p).forks == 0 {
                self.finish(p, outcome);
            }
            return;
        }
        let span = c.span;
        let now = self.now;
        if let Some(n) = self.note(span) {
            n.ended = Some(now);
            n.failure = outcome.err().map(|f| f.reason);
        }
        self.release(k);
        self.answer(k, outcome);
        let w = self.w();
        let c = self.call(k);
        c.live = false;
        let (i, since, order, item, write) = (c.node, c.since, c.order, c.item, c.write);
        self.free.push(k.at);
        let measured = since >= self.warm;
        if let Kind::Client(client) = &self.nodes[i].kind {
            let traffic = client.traffic.clone();
            self.count(i, |t| t.ended(outcome, now - since, order, w, measured));
            if let Traffic::Closed { think_ms, .. } = traffic {
                let think = ms(think_ms * self.nodes[i].crowd.exp1());
                self.at(self.now + think, Ev::UserSends(i));
            }
            return;
        }
        let n = &mut self.nodes[i];
        if let (Some(r), Ok(()), true) = (&mut n.refill, outcome, item > 0) {
            r.held[item as usize - 1] = true;
        }
        if let (Kind::Database(d), Ok(()), true) = (&n.kind, outcome, write) {
            let lag = ms(d.lag_ms);
            if lag > 0 && n.pools[0].flex {
                n.primary.recent.push_back(now);
                while n.primary.recent.front().is_some_and(|&t| t + lag <= now) {
                    n.primary.recent.pop_front();
                }
            }
        }
        match outcome {
            Ok(()) => {
                n.done += measured as u64;
                n.done_win[w] += 1;
                if measured {
                    n.stay_sum += (self.now - since) as f64;
                    n.stay_n += 1;
                }
            }
            Err(_) => {
                n.failed += measured as u64;
                n.failed_win[w] += 1;
            }
        }
    }

    fn apply_faults(&mut self) {
        let design = self.design;
        let now = self.now;
        let active = |f: &&Fault| secs(f.start_s) <= now && now < secs(f.end_s);
        for e in 0..self.edges.len() {
            let on = || design.faults.iter().filter(active).filter(|f| f.node == design.edges[e].id);
            self.edges[e].cut = on().any(|f| matches!(f.effect, Effect::Cut));
            self.edges[e].extra = on().map(|f| if let Effect::Delay { ms: d } = f.effect { ms(d) } else { 0 }).sum();
        }
        for (c, g) in design.groups.iter().filter(|g| g.kind == GroupKind::Cluster).enumerate() {
            let count = design.faults.iter().filter(active).filter(|f| f.node == g.id).map(|f| match f.effect {
                Effect::Machines { count } => count,
                _ => 0,
            });
            self.lose_machines(c, count.max().unwrap_or(0) as usize);
        }
        for i in 0..self.nodes.len() {
            let on = design.faults.iter().filter(active).filter(|f| design.hits(f, &design.nodes[i]));
            let (mut down, mut slow, mut errors, mut share) = (false, 1.0, 0.0f64, 0.0f64);
            let mut no_primary = false;
            let mut release = None;
            for f in on {
                match f.effect {
                    Effect::Crash => down = true,
                    Effect::Slow { factor } => slow *= factor,
                    Effect::Errors { rate } => errors = errors.max(rate),
                    Effect::Lose { share: s } => share = share.max(s),
                    Effect::Primary => no_primary = true,
                    Effect::Release { errors } => release = Some(errors),
                    Effect::Machines { .. } | Effect::Cut | Effect::Delay { .. } => {}
                }
            }
            self.nodes[i].slow = slow;
            self.nodes[i].errors = errors;
            if share != self.nodes[i].fleet.share {
                self.lose(i, share);
            }
            if down != self.nodes[i].down {
                self.nodes[i].down = down;
                if down {
                    self.crash(i);
                } else {
                    if let Kind::Cache(c) = &self.nodes[i].kind {
                        self.nodes[i].refill = (c.items > 0).then(|| Box::new(Refill::new(c.items, c.skew)));
                    }
                    self.recover(i);
                }
            }
            if release != self.nodes[i].release {
                let was = std::mem::replace(&mut self.nodes[i].release, release);
                match (was, release) {
                    (_, Some(errors)) => self.roll_out(i, errors, false),
                    // A version that worked stays.
                    (Some(errors), None) if errors > 0.0 => self.roll_out(i, 0.0, true),
                    _ => {}
                }
            }
            let p = &self.nodes[i].primary;
            if no_primary != (p.lost || p.promoted) {
                if no_primary {
                    self.lose_primary(i);
                } else {
                    self.return_primary(i);
                }
            }
        }
    }

    /// The primary goes, with every query it was running or had waiting.
    fn lose_primary(&mut self, i: usize) {
        let Kind::Database(d) = &self.nodes[i].kind else { return };
        let (over, wait, lag) = (d.failover && d.replicas > 0, secs(d.failover_s), ms(d.lag_ms));
        let now = self.now;
        self.touch(i, 0);
        let p = &mut self.nodes[i].primary;
        p.lost = true;
        p.since = now;
        p.epoch += 1;
        p.at_risk = p.recent.iter().filter(|&&t| t + lag > now).count() as u64;
        let epoch = p.epoch;
        if over {
            self.at(now + wait, Ev::Promote(i, epoch));
        }
        let keys: Vec<Key> = (0..self.calls.len())
            .filter(|&n| {
                let c = &self.calls[n];
                c.live && c.node == i && c.pool == 0 && matches!(c.phase, Phase::Waiting | Phase::Working)
            })
            .map(|n| Key { at: n as u32, gen: self.calls[n].gen })
            .collect();
        self.nodes[i].pools[0].busy = 0;
        self.nodes[i].pools[0].line.clear();
        for k in keys {
            self.stop_work(k);
            let c = self.call(k);
            c.holds = false;
            c.token += 1;
            self.finish(k, Err(Failure { reason: Reason::Crashed, node: i }));
        }
    }

    /// One replica becomes the primary, so there is one fewer to read from.
    fn promote(&mut self, i: usize, epoch: u32) {
        let Kind::Database(d) = &self.nodes[i].kind else { return };
        let each = d.connections;
        let now = self.now;
        let p = &mut self.nodes[i].primary;
        if p.epoch != epoch {
            return;
        }
        p.lost = false;
        p.promoted = true;
        p.gaps.push((p.since, now));
        p.recent.clear();
        p.gone_writes += std::mem::take(&mut p.at_risk) * (now >= self.warm) as u64;
        self.tell_node(i, What::Promoted, 0);
        self.touch(i, 1);
        self.settle(i, 1);
        self.nodes[i].pools[1].slots -= each;
        self.reshare(i, 1);
        if self.nodes[i].pools[1].slots == 0 {
            for k in std::mem::take(&mut self.nodes[i].pools[1].line) {
                self.take_slot(k, 0);
            }
        }
    }

    /// The old primary is back: as a replica if another took over.
    fn return_primary(&mut self, i: usize) {
        let Kind::Database(d) = &self.nodes[i].kind else { return };
        let each = d.connections;
        let now = self.now;
        let p = &mut self.nodes[i].primary;
        p.epoch += 1;
        if std::mem::take(&mut p.promoted) {
            self.touch(i, 1);
            self.settle(i, 1);
            self.nodes[i].pools[1].slots += each;
            self.reshare(i, 1);
            if !self.nodes[i].down {
                self.recover(i);
            }
        } else {
            p.lost = false;
            p.gaps.push((p.since, now));
        }
    }

    /// One health check. It fails when the target is down; a target that is
    /// only slow or full still passes.
    fn probe(&mut self, e: usize) {
        let to = self.edges[e].to;
        let (ok, gone) = (self.answers(e), self.nodes[to].fleet.gone);
        let mut turned = false;
        let Some(w) = &mut self.edges[e].watch else { return };
        w.streak = if ok == w.up { 0 } else { w.streak + 1 };
        if w.streak >= if w.up { w.fail_after } else { w.pass_after } {
            w.up = ok;
            w.streak = 0;
            turned = true;
        }
        w.gone_streak = if gone > w.seen_gone { w.gone_streak + 1 } else { 0 };
        if gone < w.seen_gone || w.gone_streak >= w.fail_after {
            w.seen_gone = gone;
            w.gone_streak = 0;
        }
        let next = self.now + w.every;
        self.at(next, Ev::Probe(e));
        if turned {
            self.tell_node(to, if ok { What::CheckedIn } else { What::CheckedOut }, 0);
        }
    }

    /// Brings the slots in line with the instances that are ready.
    fn resize(&mut self, i: usize) {
        let Kind::Service(s) = &self.nodes[i].kind else { return };
        let slots = self.nodes[i].fleet.ready.saturating_mul(s.concurrency);
        self.touch(i, 0);
        self.settle(i, 0);
        self.nodes[i].pools[0].slots = slots;
        self.reshare(i, 0);
        if !self.nodes[i].down {
            self.recover(i);
        }
    }

    /// A share of the instances fails, with the requests they were handling.
    /// An autoscaled service replaces them after the usual start time; others
    /// come back when the fault ends.
    fn lose(&mut self, i: usize, share: f64) {
        let Kind::Service(s) = &self.nodes[i].kind else { return };
        let (scales, start) = (s.scales(), secs(s.start_s));
        if self.nodes[i].pods.is_some() {
            return self.lose_pods(i, share, scales, start);
        }
        let now = self.now;
        let f = &mut self.nodes[i].fleet;
        f.share = share;
        f.ready += std::mem::take(&mut f.lost);
        let before = f.ready;
        let gone = (before as f64 * share).round() as u32;
        f.ready -= gone;
        f.gone = gone;
        if scales && gone > 0 {
            f.starting += gone;
            f.lost = 0;
            self.at(now + start, Ev::Ready(i, gone));
        } else {
            f.lost = gone;
        }
        self.touch(i, 0);
        let hit = self.strike(i, gone, before);
        let Kind::Service(s) = &self.nodes[i].kind else { return };
        let slots = self.nodes[i].fleet.ready.saturating_mul(s.concurrency);
        self.settle(i, 0);
        self.nodes[i].pools[0].slots = slots;
        self.reshare(i, 0);
        self.drop_calls(i, hit);
        self.resize(i);
    }

    /// Picks the requests that were on the instances that died.
    fn strike(&mut self, i: usize, gone: u32, before: u32) -> Vec<Key> {
        let mut hit = Vec::new();
        if gone > 0 {
            for n in 0..self.calls.len() {
                let c = &self.calls[n];
                if c.live && c.node == i && c.holds && self.nodes[i].choice.chance(gone as f64 / before as f64) {
                    hit.push(Key { at: n as u32, gen: c.gen });
                }
            }
        }
        hit
    }
    fn drop_calls(&mut self, i: usize, hit: Vec<Key>) {
        for k in hit {
            self.call(k).child = None;
            self.finish(k, Err(Failure { reason: Reason::Crashed, node: i }));
        }
    }

    /// The Kubernetes HorizontalPodAutoscaler's rule, with busy slots as the
    /// metric: wanted = ceil(instances x busy share / target). Instances that
    /// are still starting count as idle when scaling up. At most doubles, or
    /// adds four if that is more, at each look.
    fn rescale(&mut self, i: usize) {
        self.at(self.now + LOOK, Ev::Rescale(i));
        self.touch(i, 0);
        self.settle(i, 0);
        let now = self.now;
        let node = &mut self.nodes[i];
        let Kind::Service(s) = &node.kind else { return };
        // Instances that the processor alone would ask for.
        let hot = node.pools[0].cores.as_mut().map_or(0.0, |c| {
            let used = (c.used_all - std::mem::replace(&mut c.seen, c.used_all)) / LOOK as f64;
            used / (s.cores * s.scale_target)
        });
        let (all, f) = (node.pools[0].busy_all, &mut node.fleet);
        let busy = (all - f.mark) / LOOK as f64;
        f.mark = all;
        if node.down || f.ready == 0 {
            return;
        }
        let one = s.concurrency as f64 * s.scale_target;
        let current = node.pods.as_ref().map_or(f.ready + f.starting, |p| p.want);
        // With two measures, Kubernetes follows the one that asks for more.
        let need = (busy / one).max(hot);
        let over = |n: u32| need / n as f64;
        let want = need.ceil() as u32;
        let up = over(f.ready) > 1.0 + TOLERANCE && over(current) > 1.0 + TOLERANCE;
        let asked = if up || over(f.ready) < 1.0 - TOLERANCE { want } else { current };
        let asked = asked.clamp(s.instances, s.max_instances);
        f.asked.push_back((now, asked));
        let hold = secs(s.shrink_s);
        while f.asked.front().is_some_and(|a| a.0 + hold < now) {
            f.asked.pop_front();
        }
        if asked > current {
            let n = asked.min((current * 2).max(current + 4)) - current;
            if let Some(p) = &mut node.pods {
                p.want += n;
                p.add(n);
                self.tell_node(i, What::ScaledUp, current + n);
                self.place(self.nodes[i].rack, i, false);
                self.sync(i);
                return self.roll(i);
            }
            f.starting += n;
            let ready = now + secs(s.start_s);
            self.at(ready, Ev::Ready(i, n));
            self.tell_node(i, What::ScaledUp, current + n);
        } else if asked < current {
            let highest = f.asked.iter().map(|a| a.1).max().unwrap_or(asked).min(current);
            if highest < current {
                self.tell_node(i, What::ScaledDown, highest);
            }
            let node = &mut self.nodes[i];
            if let Some(p) = &mut node.pods {
                p.want = highest;
                self.retire(i, current - highest, false);
                self.place(self.nodes[i].rack, i, false);
                self.sync(i);
                return self.roll(i);
            }
            let f = &mut node.fleet;
            f.ready -= (current - highest).min(f.ready - 1);
            self.resize(i);
        }
    }

    /// Everything in progress at the node is lost, except queued messages:
    /// those are stored, and unfinished ones are delivered again later.
    fn crash(&mut self, i: usize) {
        for p in 0..self.nodes[i].pools.len() {
            self.touch(i, p);
        }
        let keys: Vec<Key> = (0..self.calls.len())
            .filter(|&n| {
                let c = &self.calls[n];
                c.live && c.node == i && c.phase != Phase::Travelling
            })
            .map(|n| Key { at: n as u32, gen: self.calls[n].gen })
            .collect();
        if matches!(self.nodes[i].kind, Kind::Dns(_)) {
            // Requests do not pass through it; only new lookups fail.
            return;
        }
        self.nodes[i].idle.clear();
        let stored = matches!(self.nodes[i].kind, Kind::Queue(_) | Kind::Stream(_));
        for pool in &mut self.nodes[i].pools {
            pool.busy = 0;
            if !stored {
                pool.line.clear();
            }
        }
        for e in self.nodes[i].out.clone() {
            self.edges[e].breaker.go(Gate::Closed);
        }
        for &k in &keys {
            self.stop_work(k);
            let c = self.call(k);
            c.holds = false;
            c.token += 1;
            c.child = None;
        }
        for k in keys {
            // Gone already when another branch took its request down.
            if self.get(k).is_none() {
                continue;
            }
            let c = self.call(k);
            if stored {
                if c.phase != Phase::Waiting {
                    c.phase = Phase::Waiting;
                    c.step = 0;
                    c.attempt = 0;
                    let pool = c.pool;
                    self.nodes[i].pools[pool].line.push_front(k);
                }
            } else {
                self.finish(k, Err(Failure { reason: Reason::Crashed, node: i }));
            }
        }
    }

    fn recover(&mut self, i: usize) {
        if let Kind::Function(f) = &self.nodes[i].kind {
            self.nodes[i].idle = vec![self.now; f.ready as usize].into();
        }
        for p in 0..self.nodes[i].pools.len() {
            self.touch(i, p);
            loop {
                let pool = &mut self.nodes[i].pools[p];
                if pool.busy >= pool.slots {
                    break;
                }
                let Some(k) = pool.line.pop_front() else { break };
                pool.busy += 1;
                self.start_work(k);
            }
        }
    }

    fn finish_up(mut self, run: &RunConfig, events: u64, truncated: bool) -> RunResult {
        for n in 0..self.calls.len() {
            if self.calls[n].live {
                self.stop_work(Key { at: n as u32, gen: self.calls[n].gen });
            }
        }
        for i in 0..self.nodes.len() {
            for p in 0..self.nodes[i].pools.len() {
                self.touch(i, p);
                self.settle(i, p);
            }
            if self.nodes[i].primary.lost {
                let since = self.nodes[i].primary.since;
                self.nodes[i].primary.gaps.push((since, self.end));
            }
        }
        for f in &self.design.faults {
            if !matches!(f.effect, Effect::Crash) {
                continue;
            }
            for i in 0..self.nodes.len() {
                if !self.design.hits(f, &self.design.nodes[i]) {
                    continue;
                }
                for w in 0..WINDOWS {
                    let (a, b) = (w as u64 * self.win, (w as u64 + 1) * self.win);
                    self.nodes[i].down_win[w] |= secs(f.start_s) < b && secs(f.end_s) > a;
                }
            }
        }
        let measured = self.end.saturating_sub(self.warm) as f64;
        let per_s = |n: u64| if measured > 0.0 { n as f64 / (measured / NS) } else { 0.0 };
        let win_s = self.win as f64 / NS;
        let rate = |v: &[u32]| v.iter().map(|&n| n as f64 / win_s).collect::<Vec<_>>();
        let mean = |sum: f64, n: u64| (n > 0).then(|| sum / n as f64 / 1e6);
        let (summary, series) =
            std::mem::replace(&mut self.total, Tally::new()).report(self.design, measured, self.win);
        let sources = std::mem::take(&mut self.sources)
            .into_iter()
            .map(|(i, t)| {
                let (summary, series) = t.report(self.design, measured, self.win);
                SourceResult { id: self.design.nodes[i].id.clone(), summary, series }
            })
            .collect();
        let nodes: Vec<NodeResult> = self
            .nodes
            .iter()
            .zip(&self.design.nodes)
            .map(|(n, d)| NodeResult {
                id: d.id.clone(),
                arrivals: n.came,
                completed: n.done,
                failed: n.failed,
                wasted: n.wasted,
                mean_stay_ms: mean(n.stay_sum, n.stay_n),
                throughput_rps: per_s(n.done),
                arrivals_series: rate(&n.came_win),
                completed_series: rate(&n.done_win),
                failed_series: rate(&n.failed_win),
                down_series: n.down_win.clone(),
                limited: n.bucket.refused,
                limited_series: if n.bucket.refused > 0 { rate(&n.bucket.refused_win) } else { Vec::new() },
                instances_series: match &n.kind {
                    Kind::Service(s) if n.pools[0].flex => {
                        n.pools[0].slot_win.iter().map(|a| a / self.win as f64 / s.concurrency as f64).collect()
                    }
                    _ => Vec::new(),
                },
                mean_instances: match &n.kind {
                    Kind::Service(s) if n.pools[0].flex && measured > 0.0 => {
                        Some(n.pools[0].slot_area / measured / s.concurrency as f64)
                    }
                    _ => None,
                },
                misrouted: n.misrouted,
                cold: n.cold,
                cold_series: if n.cold > 0 { rate(&n.cold_win) } else { Vec::new() },
                lookups: n.lookups,
                hit_series: n
                    .looked_win
                    .iter()
                    .zip(&n.hit_win)
                    .map(|(&all, &hit)| (all > 0).then(|| hit as f64 / all as f64))
                    .collect(),
                no_primary_series: if n.primary.gaps.is_empty() {
                    Vec::new()
                } else {
                    (0..WINDOWS as u64)
                        .map(|w| n.primary.gaps.iter().any(|g| g.0 < (w + 1) * self.win && g.1 > w * self.win))
                        .collect()
                },
                lost_writes: n.primary.gone_writes,
                pools: lanes(&n.pools)
                    .iter()
                    .map(|p| {
                        let unlimited = p.slots == u32::MAX;
                        let cap = p.slots as f64;
                        // Requests on instances being retired can briefly
                        // outnumber the slots that are left.
                        let share = |busy: f64, slots: f64| if slots > 0.0 { (busy / slots).min(1.0) } else { 0.0 };
                        PoolResult {
                            name: p.name.into(),
                            slots: (!unlimited).then_some(p.slots),
                            utilisation: if p.flex {
                                share(p.busy_area, p.slot_area)
                            } else if unlimited || measured <= 0.0 {
                                0.0
                            } else {
                                p.busy_area / measured / cap
                            },
                            mean_busy: if measured > 0.0 { p.busy_area / measured } else { 0.0 },
                            mean_waiting: if measured > 0.0 { p.line_area / measured } else { 0.0 },
                            max_waiting: p.line_max as u64,
                            mean_wait_ms: mean(p.wait_sum, p.wait_n),
                            rejected: p.rejected,
                            calling_share: if p.busy_area > 0.0 {
                                (1.0 - p.work_sum / p.busy_area).clamp(0.0, 1.0)
                            } else {
                                0.0
                            },
                            // The last window can be a few nanoseconds longer.
                            utilisation_series: if p.flex {
                                p.busy_win.iter().zip(&p.slot_win).map(|(&b, &s)| share(b, s)).collect()
                            } else {
                                p.busy_win
                                    .iter()
                                    .map(|b| if unlimited { 0.0 } else { (b / self.win as f64 / cap).min(1.0) })
                                    .collect()
                            },
                            processor: p.cores.as_ref().map(|c| {
                                let slots = if p.flex { p.slot_area } else { measured * cap };
                                share(c.used, slots * c.per_slot)
                            }),
                            processor_series: p.cores.as_ref().map_or(Vec::new(), |c| {
                                let slots = |w: usize| if p.flex { p.slot_win[w] } else { self.win as f64 * cap };
                                c.used_win.iter().enumerate().map(|(w, &u)| share(u, slots(w) * c.per_slot)).collect()
                            }),
                            waiting_series: p.line_win.iter().map(|b| b / self.win as f64).collect(),
                            rejected_series: rate(&p.rejected_win),
                        }
                    })
                    .collect(),
            })
            .collect();
        let edges = self
            .edges
            .iter()
            .zip(&self.design.edges)
            .map(|(e, d)| EdgeResult {
                id: d.id.clone(),
                calls: e.calls,
                failed: e.failed,
                calls_series: rate(&e.calls_win),
                failed_series: rate(&e.failed_win),
                blocked: e.blocked,
                blocked_series: if e.blocked > 0 { rate(&e.blocked_win) } else { Vec::new() },
                skipped: e.skipped,
                full: e.full,
            })
            .collect();
        let end = self.end;
        let win = self.win;
        let clusters = self.design.groups.iter().filter(|g| g.kind == GroupKind::Cluster);
        let groups = clusters
            .zip(&mut self.racks)
            .map(|(g, r)| {
                let series = |g: &mut Gauge| {
                    g.set(end, win, 0.0);
                    g.win.iter().map(|v| v / win as f64).collect::<Vec<f64>>()
                };
                GroupResult {
                    id: g.id.clone(),
                    machines_series: series(&mut r.count),
                    used_series: series(&mut r.used),
                    waiting_series: series(&mut r.waiting),
                }
            })
            .collect();
        let bottleneck = find_bottleneck(self.design, &nodes, win_s);
        RunResult {
            seed: run.seed,
            simulated_s: self.end as f64 / NS,
            measured_s: measured / NS,
            window_s: win_s,
            events,
            truncated,
            summary,
            nodes,
            edges,
            series,
            sources,
            bottleneck,
            groups,
            happenings: self.told,
        }
    }
}

/// Partitions and consumers are many alike. The result shows the busiest one
/// by itself and all others together.
fn lanes(pools: &[Pool]) -> std::borrow::Cow<'_, [Pool]> {
    let (one, busiest, others) = match pools.first().map(|p| p.name) {
        Some("partition") => ("partition", "busiest partition", "other partitions"),
        Some("consumer") => ("consumer", "busiest consumer", "other consumers"),
        _ => return pools.into(),
    };
    let mut top = 0;
    for (i, p) in pools.iter().enumerate() {
        if p.busy_all > pools[top].busy_all {
            top = i;
        }
    }
    let mut out = vec![Pool { name: if pools.len() > 1 { busiest } else { one }, ..pools[top].clone() }];
    let mut rest = pools.iter().enumerate().filter(|(i, _)| *i != top).map(|(_, p)| p);
    if let Some(first) = rest.next() {
        let mut sum = Pool { name: others, ..first.clone() };
        for p in rest {
            sum.slots += p.slots;
            sum.busy_area += p.busy_area;
            sum.line_area += p.line_area;
            sum.line_max = sum.line_max.max(p.line_max);
            sum.rejected += p.rejected;
            sum.wait_sum += p.wait_sum;
            sum.wait_n += p.wait_n;
            sum.work_sum += p.work_sum;
            for w in 0..WINDOWS {
                sum.busy_win[w] += p.busy_win[w];
                sum.line_win[w] += p.line_win[w];
                sum.rejected_win[w] += p.rejected_win[w];
            }
        }
        out.push(sum);
    }
    out.into()
}
