//! What a user can draw: parts, connections, the boxes around them, and
//! what goes wrong.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Design {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub faults: Vec<Fault>,
    pub groups: Vec<Group>,
}

/// A box around parts, or around other boxes. A fault on it hits everything
/// inside.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: GroupKind,
    /// The box this one sits in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Used by Kubernetes clusters only.
    #[serde(default)]
    pub config: Cluster,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Region,
    Zone,
    #[default]
    Network,
    Cluster,
}

/// Machines that run the instances (pods) of the services in the box. A pod
/// goes to the machine with the most room and waits when none has enough,
/// like the Kubernetes scheduler with its default scoring. Only processor
/// requests are counted.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Cluster {
    pub machines: u32,
    /// Add machines for waiting pods up to this many. Off unless above
    /// `machines`. Added machines stay for the rest of the run.
    pub max_machines: u32,
    /// Processor cores for pods on each machine.
    pub cpu: f64,
    /// From ordering a machine to pods being placed on it.
    pub machine_start_s: f64,
    /// Until a dead machine is noticed and gets no more requests.
    pub notice_s: f64,
    /// And from then until its pods are replaced elsewhere.
    pub replace_s: f64,
}
impl Default for Cluster {
    fn default() -> Self {
        Cluster { machines: 3, max_machines: 0, cpu: 4.0, machine_start_s: 120.0, notice_s: 50.0, replace_s: 300.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// The box it sits in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum Kind {
    Client(Client),
    LoadBalancer(LoadBalancer),
    Service(Service),
    Cache(Cache),
    Database(Database),
    Queue(Queue),
    External(External),
    Dns(Dns),
    Function(Function),
    Stream(Stream),
    Store(Store),
}

/// How a caller waits and tries again. `timeout_ms = 0` waits for ever.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Patience {
    pub timeout_ms: f64,
    pub retries: u32,
    /// Doubles on every attempt; the actual wait is 50-100% of it.
    pub backoff_ms: f64,
    /// Circuit breaker, one per connection: stop calling once this share of
    /// the last 100 calls failed. 0 means no breaker.
    pub breaker: f64,
    /// How long it stays open before 10 trial calls are let through.
    pub breaker_s: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Client {
    pub traffic: Traffic,
    /// Share of requests that write.
    pub write_ratio: f64,
    #[serde(flatten)]
    pub patience: Patience,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Traffic {
    /// Requests keep arriving however slow the system is (Poisson arrivals).
    Open {
        rate: f64,
        #[serde(default)]
        shape: Shape,
    },
    /// Each user waits for an answer, thinks, then sends the next request.
    Closed { users: u32, think_ms: f64 },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Steady,
    Spike {
        multiplier: f64,
        start_s: f64,
        end_s: f64,
    },
    Ramp {
        to_rate: f64,
        start_s: f64,
        end_s: f64,
    },
    /// A burst at every interval, as scheduled jobs make.
    Pulse {
        multiplier: f64,
        every_s: f64,
        for_s: f64,
    },
    /// Rises from this share of the base rate to all of it and back.
    Wave {
        low: f64,
        period_s: f64,
    },
    /// Measured traffic: [second, requests per second], joined by straight
    /// lines and level at both ends. Replaces the base rate.
    Recorded {
        points: Vec<[f64; 2]>,
    },
}

impl Shape {
    pub fn rate_at(&self, base: f64, t: f64) -> f64 {
        match *self {
            Shape::Steady => base,
            Shape::Recorded { ref points } => {
                let n = points.partition_point(|p| p[0] <= t);
                if n == 0 {
                    return points[0][1];
                }
                if n == points.len() {
                    return points[n - 1][1];
                }
                let ([a, x], [b, y]) = (points[n - 1], points[n]);
                x + (y - x) * (t - a) / (b - a)
            }
            Shape::Pulse { multiplier, every_s, for_s } => {
                if t % every_s < for_s {
                    base * multiplier
                } else {
                    base
                }
            }
            Shape::Wave { low, period_s } => {
                let up = 0.5 - 0.5 * libm::cos(std::f64::consts::TAU * t / period_s);
                base * (low + (1.0 - low) * up)
            }
            Shape::Spike { multiplier, start_s, end_s } => {
                if t >= start_s && t < end_s {
                    base * multiplier
                } else {
                    base
                }
            }
            Shape::Ramp { to_rate, start_s, end_s } => {
                if t <= start_s {
                    base
                } else if t >= end_s {
                    to_rate
                } else {
                    base + (to_rate - base) * (t - start_s) / (end_s - start_s)
                }
            }
        }
    }
    pub fn peak(&self, base: f64) -> f64 {
        match *self {
            Shape::Steady | Shape::Wave { .. } => base,
            Shape::Pulse { multiplier, .. } | Shape::Spike { multiplier, .. } => base * multiplier.max(1.0),
            Shape::Ramp { to_rate, .. } => base.max(to_rate),
            Shape::Recorded { ref points } => points.iter().fold(0.0, |m, p| m.max(p[1])),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    #[default]
    RoundRobin,
    LeastOutstanding,
    Random,
    /// By the shares set on the connections.
    Weighted,
    /// The first healthy one, in the order they were connected.
    Failover,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LoadBalancer {
    pub policy: Policy,
    /// Skip targets that are down.
    pub health_checks: bool,
    /// Time between checks of each target. 0 notices everything at once.
    pub check_every_s: f64,
    /// Checks in a row that must fail before a target is skipped, and pass
    /// before it is used again.
    pub fail_after: u32,
    pub pass_after: u32,
    /// Token bucket: this many a second, 0 for no limit.
    pub rate_limit: f64,
    pub burst: f64,
}

/// A request holds its slot while it works and while it waits on the parts it
/// calls. All instances share one first-come-first-served line.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Service {
    pub instances: u32,
    pub concurrency: u32,
    pub service_ms: f64,
    pub cv: f64,
    pub queue_limit: u32,
    /// Call the parts it needs all at once instead of one after another.
    pub parallel: bool,
    /// Autoscaling between `instances` and this, by the rules of the
    /// Kubernetes HorizontalPodAutoscaler. Off unless above `instances`.
    pub max_instances: u32,
    /// Share of slots it aims to keep busy.
    pub scale_target: f64,
    /// Time before a new instance takes traffic.
    pub start_s: f64,
    /// Scale down only to the highest need seen in this long.
    pub shrink_s: f64,
    /// Processor cores each instance asks for. Counts inside a cluster.
    pub cpu: f64,
    /// Processor cores each instance has. Requests beyond this share them and
    /// all slow down. 0 for no limit.
    pub cores: f64,
    /// Share of its own work that needs the processor.
    pub work_cpu: f64,
    #[serde(flatten)]
    pub patience: Patience,
}
impl Service {
    pub fn scales(&self) -> bool {
        self.max_instances > self.instances
    }
}

/// A hit answers at once. A miss, or any write, goes on to the next part.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Cache {
    pub hit_ratio: f64,
    pub latency_ms: f64,
    pub cv: f64,
    pub concurrency: u32,
    pub queue_limit: u32,
    /// When the cache is down, go straight on to the next part.
    pub bypass: bool,
    /// Different things it holds. After a crash it starts empty and fetches
    /// each of them again. 0 means it comes back as full as before.
    pub items: u32,
    /// How unevenly they are asked for: the n-th most popular one is wanted
    /// in proportion to 1 / n^skew (Zipf-like, Breslau et al. 1999).
    pub skew: f64,
}

/// Writes go to the primary. Reads go to the replicas when there are any.
/// Reads never see old data: replication lag only matters when a replica
/// takes over.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Database {
    pub replicas: u32,
    /// Queries each machine can run at once.
    pub connections: u32,
    pub read_ms: f64,
    pub write_ms: f64,
    pub cv: f64,
    pub queue_limit: u32,
    /// Promote a replica when the primary is lost, after this long.
    pub failover: bool,
    pub failover_s: f64,
    /// How far replicas run behind. Writes this fresh are lost on failover.
    pub lag_ms: f64,
    /// Processor cores of each machine. Queries beyond this share them and
    /// all slow down. 0 for no limit.
    pub cores: f64,
    /// Share of the read and write time that needs the processor. The rest is
    /// spent waiting, mostly for the disk.
    pub read_cpu: f64,
    pub write_cpu: f64,
}

/// Accepts a message at once, then workers handle it in the background.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Queue {
    pub max_depth: u32,
    pub workers: u32,
    pub work_ms: f64,
    pub cv: f64,
    #[serde(flatten)]
    pub patience: Patience,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct External {
    pub latency_ms: f64,
    pub cv: f64,
    pub error_rate: f64,
    /// 0 means no limit.
    pub max_concurrent: u32,
    /// Token bucket: this many a second, 0 for no limit.
    pub rate_limit: f64,
    pub burst: f64,
}

/// Tells callers where to go. They remember the answer for `ttl_s`, so a
/// change reaches them late, and an outage only hurts when answers run out.
/// Requests are taken to come from many places, each behind one of
/// `resolvers` caches.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Dns {
    pub policy: Policy,
    pub ttl_s: f64,
    pub lookup_ms: f64,
    pub resolvers: u32,
    pub health_checks: bool,
    pub check_every_s: f64,
    pub fail_after: u32,
    pub pass_after: u32,
}
impl Default for Dns {
    fn default() -> Self {
        Dns {
            policy: Policy::RoundRobin,
            ttl_s: 60.0,
            lookup_ms: 20.0,
            resolvers: 1000,
            health_checks: true,
            check_every_s: 30.0,
            fail_after: 3,
            pass_after: 3,
        }
    }
}

/// Code that runs in copies made on demand, one request in each. A request
/// that finds no idle copy starts a new one and waits for it (cold start).
/// Copies are limited in number, and in how fast they grow: 1,000 at once,
/// then 100 a second, as for AWS Lambda (1,000 every 10 seconds).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Function {
    pub max_copies: u32,
    pub service_ms: f64,
    pub cv: f64,
    pub cold_ms: f64,
    /// An idle copy is dropped after this long.
    pub keep_s: f64,
    /// Copies kept ready whatever happens.
    pub ready: u32,
    pub parallel: bool,
    #[serde(flatten)]
    pub patience: Patience,
}
impl Default for Function {
    fn default() -> Self {
        Function {
            max_copies: 1000,
            service_ms: 50.0,
            cv: 0.5,
            cold_ms: 400.0,
            keep_s: 300.0,
            ready: 0,
            parallel: false,
            patience: Patience { timeout_ms: 3000.0, retries: 0, backoff_ms: 100.0, ..NO_BREAKER },
        }
    }
}

/// A log split into partitions. Each partition is read in order by one
/// consumer, so consumers beyond the number of partitions have no work.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Stream {
    pub partitions: u32,
    pub consumers: u32,
    pub work_ms: f64,
    pub cv: f64,
    /// Share of messages with the same, busiest key: all in one partition.
    pub hot: f64,
    pub max_depth: u32,
    #[serde(flatten)]
    pub patience: Patience,
}
impl Default for Stream {
    fn default() -> Self {
        Stream {
            partitions: 12,
            consumers: 4,
            work_ms: 5.0,
            cv: 0.5,
            hot: 0.0,
            max_depth: 1_000_000,
            patience: Patience { timeout_ms: 5000.0, retries: 3, backoff_ms: 200.0, ..NO_BREAKER },
        }
    }
}
impl Stream {
    pub fn lanes(&self) -> u32 {
        self.consumers.min(self.partitions)
    }
}

/// Data split over partitions (shards) by key. Each has its own limits, so
/// one popular key can overload its partition while the others are idle.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub partitions: u32,
    /// Requests a partition works on at once. 0 for no limit.
    pub concurrency: u32,
    pub queue_limit: u32,
    pub read_ms: f64,
    pub write_ms: f64,
    pub cv: f64,
    /// Requests a second for each partition, with a second's worth of
    /// burst. 0 for no limit.
    pub read_limit: f64,
    pub write_limit: f64,
    /// Share of requests for the same, busiest key: all in one partition.
    pub hot: f64,
}
impl Default for Store {
    fn default() -> Self {
        Store {
            partitions: 4,
            concurrency: 0,
            queue_limit: 100,
            read_ms: 5.0,
            write_ms: 8.0,
            cv: 0.5,
            read_limit: 3000.0,
            write_limit: 1000.0,
            hot: 0.0,
        }
    }
}

const NO_BREAKER: Patience = Patience { timeout_ms: 0.0, retries: 0, backoff_ms: 0.0, breaker: 0.0, breaker_s: 10.0 };

impl Default for Client {
    fn default() -> Self {
        Client {
            traffic: Traffic::Open { rate: 100.0, shape: Shape::Steady },
            write_ratio: 0.1,
            patience: Patience { timeout_ms: 2000.0, retries: 0, backoff_ms: 100.0, ..NO_BREAKER },
        }
    }
}
impl Default for LoadBalancer {
    fn default() -> Self {
        LoadBalancer {
            policy: Policy::RoundRobin,
            health_checks: true,
            check_every_s: 0.0,
            fail_after: 3,
            pass_after: 1,
            rate_limit: 0.0,
            burst: 100.0,
        }
    }
}
impl Default for Service {
    fn default() -> Self {
        Service {
            instances: 2,
            concurrency: 16,
            service_ms: 10.0,
            cv: 0.5,
            queue_limit: 200,
            parallel: false,
            max_instances: 0,
            scale_target: 0.6,
            start_s: 30.0,
            shrink_s: 300.0,
            cpu: 0.5,
            cores: 0.0,
            work_cpu: 1.0,
            patience: Patience { timeout_ms: 1000.0, retries: 0, backoff_ms: 50.0, ..NO_BREAKER },
        }
    }
}
impl Default for Cache {
    fn default() -> Self {
        Cache {
            hit_ratio: 0.8,
            latency_ms: 1.0,
            cv: 0.5,
            concurrency: 256,
            queue_limit: 1000,
            bypass: false,
            items: 0,
            skew: 0.8,
        }
    }
}
impl Default for Database {
    fn default() -> Self {
        Database {
            replicas: 0,
            connections: 20,
            read_ms: 5.0,
            write_ms: 10.0,
            cv: 0.8,
            queue_limit: 200,
            failover: true,
            failover_s: 30.0,
            lag_ms: 0.0,
            cores: 0.0,
            read_cpu: 1.0,
            write_cpu: 0.1,
        }
    }
}
impl Default for Queue {
    fn default() -> Self {
        Queue {
            max_depth: 10_000,
            workers: 8,
            work_ms: 5.0,
            cv: 0.5,
            patience: Patience { timeout_ms: 5000.0, retries: 3, backoff_ms: 200.0, ..NO_BREAKER },
        }
    }
}
impl Default for External {
    fn default() -> Self {
        External { latency_ms: 120.0, cv: 0.6, error_rate: 0.01, max_concurrent: 0, rate_limit: 0.0, burst: 100.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
    /// One way; the answer takes the same time back.
    #[serde(default)]
    pub latency_ms: f64,
    /// Chance that a request uses this connection. Out of a client it is a
    /// weight instead: exactly one connection is picked.
    #[serde(default = "one")]
    pub probability: f64,
    /// A service or queue carries on without this call when it fails.
    #[serde(default)]
    pub optional: bool,
    /// At most this many calls at once (a bulkhead); more fail right away.
    /// A call counts until its work ends, even when the caller gave up. 0
    /// for no limit.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: u32,
}
fn none(n: &u32) -> bool {
    *n == 0
}
fn one() -> f64 {
    1.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fault {
    /// A part, a box or a connection.
    pub node: String,
    #[serde(flatten)]
    pub effect: Effect,
    pub start_s: f64,
    pub end_s: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum Effect {
    Crash,
    Slow {
        factor: f64,
    },
    /// Answers this share of requests with an error.
    Errors {
        rate: f64,
    },
    /// A service loses this share of its instances, as when a zone fails.
    Lose {
        share: f64,
    },
    /// A database loses its primary. Replicas go on answering reads.
    Primary,
    /// This many machines of a cluster die.
    Machines {
        count: u32,
    },
    /// A new version of a service replaces the old one, a few instances at a
    /// time. This share of the requests it handles fails. A version with
    /// errors is replaced by the old one when the fault ends.
    Release {
        errors: f64,
    },
    /// Nothing gets through a connection.
    Cut,
    /// A connection takes this much longer, each way.
    Delay {
        ms: f64,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RunConfig {
    pub seed: u64,
    pub duration_s: f64,
    /// Left out of the totals, so an empty system does not flatter them.
    pub warmup_s: f64,
    /// A hard stop. Hitting it marks the result as cut short.
    pub max_events: u64,
}
impl Default for RunConfig {
    fn default() -> Self {
        RunConfig { seed: 1, duration_s: 60.0, warmup_s: 5.0, max_events: 20_000_000 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    /// The node or edge at fault, when there is one.
    pub at: Option<String>,
    pub message: String,
}

impl Kind {
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Client(_) => "client",
            Kind::LoadBalancer(_) => "load balancer",
            Kind::Service(_) => "service",
            Kind::Cache(_) => "cache",
            Kind::Database(_) => "database",
            Kind::Queue(_) => "queue",
            Kind::External(_) => "external API",
            Kind::Dns(_) => "DNS",
            Kind::Function(_) => "function",
            Kind::Stream(_) => "stream",
            Kind::Store(_) => "store",
        }
    }
}

const DAY_MS: f64 = 86_400_000.0;

impl Design {
    /// The boxes a part or box sits in, innermost first.
    pub fn around<'a>(&'a self, group: &'a Option<String>) -> Vec<&'a Group> {
        let mut out: Vec<&Group> = Vec::new();
        let mut next = group.as_ref();
        while let Some(g) = next.and_then(|id| self.groups.iter().find(|g| &g.id == id)) {
            if out.iter().any(|x| x.id == g.id) {
                break;
            }
            out.push(g);
            next = g.group.as_ref();
        }
        out
    }
    /// Whether a fault concerns a part, directly or through a box.
    pub fn hits(&self, f: &Fault, n: &Node) -> bool {
        f.node == n.id
            || matches!(f.effect, Effect::Crash | Effect::Slow { .. })
                && self.around(&n.group).iter().any(|g| g.id == f.node)
    }
    /// The cluster whose machines run this part.
    pub fn cluster_of(&self, n: &Node) -> Option<usize> {
        let Kind::Service(_) = n.kind else { return None };
        let g = self.around(&n.group).into_iter().find(|g| g.kind == GroupKind::Cluster)?;
        self.groups.iter().position(|x| x.id == g.id)
    }

    pub fn check(&self, run: &RunConfig) -> Vec<Issue> {
        let mut out = Vec::new();
        let mut bad = |at: Option<&str>, message: String| out.push(Issue { at: at.map(String::from), message });
        if !(run.duration_s > 0.0 && run.duration_s <= 86_400.0) {
            bad(None, "Duration must be between 0 and 86,400 seconds".into());
        }
        if !(run.warmup_s >= 0.0 && run.warmup_s < run.duration_s) {
            bad(None, "Warm-up must be shorter than the run".into());
        }
        if !self.nodes.iter().any(|n| matches!(n.kind, Kind::Client(_))) {
            bad(None, "Add a traffic source, so there is something to simulate".into());
        }
        let find = |id: &str| self.nodes.iter().position(|n| n.id == id);
        for (i, n) in self.nodes.iter().enumerate() {
            let id = Some(n.id.as_str());
            let name = if n.name.is_empty() { &n.id } else { &n.name };
            if find(&n.id) != Some(i) {
                bad(id, format!("Two parts share the id \"{}\"", n.id));
            }
            let mut range = |what: &str, v: f64, lo: f64, hi: f64| {
                if !(v >= lo && v <= hi) {
                    bad(id, format!("{name}: {what} must be between {lo} and {hi}"));
                }
            };
            let patience = |range: &mut dyn FnMut(&str, f64, f64, f64), p: &Patience| {
                range("timeout", p.timeout_ms, 0.0, DAY_MS);
                range("retries", p.retries as f64, 0.0, 20.0);
                range("backoff", p.backoff_ms, 0.0, DAY_MS);
                range("circuit breaker share", p.breaker, 0.0, 1.0);
                if p.breaker > 0.0 {
                    range("circuit breaker pause", p.breaker_s, 0.001, 86_400.0);
                }
            };
            match &n.kind {
                Kind::Client(c) => {
                    range("write share", c.write_ratio, 0.0, 1.0);
                    patience(&mut range, &c.patience);
                    match &c.traffic {
                        Traffic::Open { rate, shape } => {
                            range("requests per second", *rate, 0.0, 1e7);
                            match shape {
                                Shape::Steady => {}
                                Shape::Recorded { points } => {
                                    range("recorded traffic points", points.len() as f64, 1.0, 10_000.0);
                                    for p in points {
                                        range("recorded time", p[0], 0.0, 86_400.0);
                                        range("recorded requests per second", p[1], 0.0, 1e7);
                                    }
                                    let ordered = points.windows(2).all(|w| w[0][0] < w[1][0]);
                                    range("recorded times in order (1 = yes)", ordered as u8 as f64, 1.0, 1.0);
                                }
                                Shape::Spike { multiplier, start_s, end_s } => {
                                    range("spike size", *multiplier, 0.0, 10_000.0);
                                    range("spike start", *start_s, 0.0, 86_400.0);
                                    range("spike end", *end_s, *start_s, 86_400.0);
                                }
                                Shape::Pulse { multiplier, every_s, for_s } => {
                                    range("burst size", *multiplier, 0.0, 10_000.0);
                                    range("time between bursts", *every_s, 0.001, 86_400.0);
                                    range("burst length", *for_s, 0.0, *every_s);
                                }
                                Shape::Wave { low, period_s } => {
                                    range("lowest share", *low, 0.0, 1.0);
                                    range("wave length", *period_s, 0.001, 864_000.0);
                                }
                                Shape::Ramp { to_rate, start_s, end_s } => {
                                    range("ramp target", *to_rate, 0.0, 1e7);
                                    range("ramp start", *start_s, 0.0, 86_400.0);
                                    range("ramp end", *end_s, *start_s, 86_400.0);
                                }
                            }
                        }
                        Traffic::Closed { users, think_ms } => {
                            range("users", *users as f64, 1.0, 1e6);
                            range("think time", *think_ms, 0.0, DAY_MS);
                        }
                    }
                }
                Kind::LoadBalancer(b) => {
                    range("rate limit", b.rate_limit, 0.0, 1e7);
                    range("burst", b.burst, 1.0, 1e7);
                    range("time between health checks", b.check_every_s, 0.0, 86_400.0);
                    range("failed checks", b.fail_after as f64, 1.0, 100.0);
                    range("passed checks", b.pass_after as f64, 1.0, 100.0);
                }
                Kind::Service(s) => {
                    if s.scales() {
                        range("most instances", s.max_instances as f64, 1.0, 100_000.0);
                        range("busy target", s.scale_target, 0.01, 1.0);
                        range("start time", s.start_s, 0.0, 86_400.0);
                        range("scale-down hold", s.shrink_s, 0.0, 86_400.0);
                    }
                    range("instances", s.instances as f64, 1.0, 100_000.0);
                    range("processor cores", s.cpu, 0.001, 1000.0);
                    range("processor limit", s.cores, 0.0, 10_000.0);
                    range("processor share", s.work_cpu, 0.0, 1.0);
                    range("concurrency", s.concurrency as f64, 1.0, 100_000.0);
                    range("service time", s.service_ms, 0.0, DAY_MS);
                    range("variation", s.cv, 0.0, 10.0);
                    patience(&mut range, &s.patience);
                }
                Kind::Cache(c) => {
                    range("hit ratio", c.hit_ratio, 0.0, 1.0);
                    range("latency", c.latency_ms, 0.0, DAY_MS);
                    range("variation", c.cv, 0.0, 10.0);
                    range("concurrency", c.concurrency as f64, 1.0, 1e6);
                    range("different items", c.items as f64, 0.0, 1e6);
                    range("popularity skew", c.skew, 0.0, 3.0);
                }
                Kind::Database(d) => {
                    range("replicas", d.replicas as f64, 0.0, 1000.0);
                    range("connections", d.connections as f64, 1.0, 100_000.0);
                    range("read time", d.read_ms, 0.0, DAY_MS);
                    range("write time", d.write_ms, 0.0, DAY_MS);
                    range("failover time", d.failover_s, 0.0, 86_400.0);
                    range("replication lag", d.lag_ms, 0.0, DAY_MS);
                    range("processor cores", d.cores, 0.0, 10_000.0);
                    range("processor share of reads", d.read_cpu, 0.0, 1.0);
                    range("processor share of writes", d.write_cpu, 0.0, 1.0);
                    range("variation", d.cv, 0.0, 10.0);
                }
                Kind::Queue(q) => {
                    range("workers", q.workers as f64, 1.0, 100_000.0);
                    range("work time", q.work_ms, 0.0, DAY_MS);
                    range("variation", q.cv, 0.0, 10.0);
                    patience(&mut range, &q.patience);
                }
                Kind::External(e) => {
                    range("latency", e.latency_ms, 0.0, DAY_MS);
                    range("variation", e.cv, 0.0, 10.0);
                    range("error rate", e.error_rate, 0.0, 1.0);
                    range("rate limit", e.rate_limit, 0.0, 1e7);
                    range("burst", e.burst, 1.0, 1e7);
                }
                Kind::Dns(d) => {
                    range("time answers are kept", d.ttl_s, 0.0, 864_000.0);
                    range("lookup time", d.lookup_ms, 0.0, DAY_MS);
                    range("resolvers", d.resolvers as f64, 1.0, 1e6);
                    range("time between health checks", d.check_every_s, 0.0, 86_400.0);
                    range("failed checks", d.fail_after as f64, 1.0, 100.0);
                    range("passed checks", d.pass_after as f64, 1.0, 100.0);
                }
                Kind::Function(f) => {
                    range("copies at once", f.max_copies as f64, 1.0, 1e6);
                    range("own work", f.service_ms, 0.0, DAY_MS);
                    range("variation", f.cv, 0.0, 10.0);
                    range("cold start", f.cold_ms, 0.0, DAY_MS);
                    range("time idle copies are kept", f.keep_s, 0.0, 86_400.0);
                    range("copies kept ready", f.ready as f64, 0.0, f.max_copies as f64);
                    patience(&mut range, &f.patience);
                }
                Kind::Stream(s) => {
                    range("partitions", s.partitions as f64, 1.0, 1000.0);
                    range("consumers", s.consumers as f64, 1.0, 100_000.0);
                    range("work time", s.work_ms, 0.0, DAY_MS);
                    range("variation", s.cv, 0.0, 10.0);
                    range("share of the busiest key", s.hot, 0.0, 1.0);
                    patience(&mut range, &s.patience);
                }
                Kind::Store(s) => {
                    range("partitions", s.partitions as f64, 1.0, 1000.0);
                    range("read time", s.read_ms, 0.0, DAY_MS);
                    range("write time", s.write_ms, 0.0, DAY_MS);
                    range("variation", s.cv, 0.0, 10.0);
                    range("read limit", s.read_limit, 0.0, 1e7);
                    range("write limit", s.write_limit, 0.0, 1e7);
                    range("share of the busiest key", s.hot, 0.0, 1.0);
                }
            }
            if n.group.as_ref().is_some_and(|g| !self.groups.iter().any(|x| &x.id == g)) {
                bad(id, format!("{name} sits in a box that does not exist"));
            }
            if let (Kind::Service(s), Some(c)) = (&n.kind, self.cluster_of(n)) {
                let g = &self.groups[c];
                if s.cpu > g.config.cpu {
                    bad(
                        id,
                        format!(
                            "{name}: one instance asks for {} cores, more than a whole machine of {} has",
                            s.cpu, g.name
                        ),
                    );
                }
            }
            let outgoing = self.edges.iter().filter(|e| e.from == n.id).count();
            match n.kind {
                Kind::Client(_) | Kind::LoadBalancer(_) | Kind::Dns(_) if outgoing == 0 => {
                    bad(id, format!("{name} is not connected to anything"))
                }
                Kind::Database(_) | Kind::External(_) | Kind::Store(_) if outgoing > 0 => {
                    bad(id, format!("{name} is a {}, so it cannot call other parts", n.kind.label()))
                }
                _ => {}
            }
        }
        for (i, g) in self.groups.iter().enumerate() {
            let id = Some(g.id.as_str());
            let taken = self.groups.iter().position(|x| x.id == g.id) != Some(i)
                || find(&g.id).is_some()
                || self.edges.iter().any(|e| e.id == g.id);
            if taken {
                bad(id, format!("Something else already has the id \"{}\"", g.id));
            }
            if let Some(p) = &g.group {
                if !self.groups.iter().any(|x| &x.id == p) {
                    bad(id, format!("{} sits in a box that does not exist", g.name));
                } else if self.around(&g.group).iter().any(|x| x.id == g.id) {
                    bad(id, format!("{} cannot sit inside itself", g.name));
                }
            }
            if g.kind == GroupKind::Cluster {
                let c = &g.config;
                for (what, v, lo, hi) in [
                    ("machines", c.machines as f64, 1.0, 10_000.0),
                    ("most machines", c.max_machines as f64, 0.0, 10_000.0),
                    ("cores per machine", c.cpu, 0.001, 10_000.0),
                    ("time to add a machine", c.machine_start_s, 0.0, 86_400.0),
                    ("time to notice a dead machine", c.notice_s, 0.0, 86_400.0),
                    ("time to replace its pods", c.replace_s, 0.0, 86_400.0),
                ] {
                    if !(v >= lo && v <= hi) {
                        bad(id, format!("{}: {what} must be between {lo} and {hi}", g.name));
                    }
                }
            }
        }
        for (i, e) in self.edges.iter().enumerate() {
            let id = Some(e.id.as_str());
            if self.edges.iter().position(|x| x.id == e.id) != Some(i) {
                bad(id, format!("Two connections share the id \"{}\"", e.id));
            }
            if find(&e.from).is_none() || find(&e.to).is_none() {
                bad(id, "A connection leads to a part that does not exist".into());
            }
            if self.nodes.iter().any(|n| n.id == e.to && matches!(n.kind, Kind::Client(_))) {
                bad(id, "A traffic source only sends requests; nothing can call it".into());
            }
            if !(e.latency_ms >= 0.0 && e.latency_ms <= DAY_MS) {
                bad(id, "Connection latency must be zero or more".into());
            }
            if !(e.probability >= 0.0 && e.probability <= 1.0) {
                bad(id, "Connection share must be between 0 and 1".into());
            }
        }
        for f in &self.faults {
            let at = Some(f.node.as_str());
            let kind = self.nodes.iter().find(|n| n.id == f.node).map(|n| &n.kind);
            let group = self.groups.iter().find(|g| g.id == f.node);
            let wire = self.edges.iter().any(|e| e.id == f.node);
            if kind.is_none() && group.is_none() && !wire {
                bad(at, "A fault points at something that does not exist".into());
                continue;
            }
            if matches!(kind, Some(Kind::Client(_))) {
                bad(at, "Faults apply to the system, not to its traffic source".into());
            }
            if wire != matches!(f.effect, Effect::Cut | Effect::Delay { .. }) {
                bad(at, "A connection can be cut or slowed, and only a connection".into());
            }
            if group.is_some() && !matches!(f.effect, Effect::Crash | Effect::Slow { .. } | Effect::Machines { .. }) {
                bad(at, "A box can go down or slow down, and a cluster can lose machines".into());
            }
            if !(f.start_s >= 0.0 && f.end_s >= f.start_s) {
                bad(at, "A fault must end after it starts".into());
            }
            match f.effect {
                Effect::Crash | Effect::Cut => {}
                Effect::Delay { ms } => {
                    if !(0.0..=DAY_MS).contains(&ms) {
                        bad(at, "The extra delay must be zero or more".into());
                    }
                }
                Effect::Machines { .. } => {
                    if group.is_none_or(|g| g.kind != GroupKind::Cluster) {
                        bad(at, "Only a cluster has machines to lose".into());
                    }
                }
                Effect::Release { errors } => {
                    if !(0.0..=1.0).contains(&errors) {
                        bad(at, "The share of errors must be between 0 and 1".into());
                    }
                    if !matches!(kind, Some(Kind::Service(_))) {
                        bad(at, "Only a service can get a new release".into());
                    }
                }
                Effect::Slow { factor } => {
                    if !(factor > 0.0 && factor <= 10_000.0) {
                        bad(at, "Slowdown must be more than 0".into());
                    }
                }
                Effect::Errors { rate } => {
                    if !(0.0..=1.0).contains(&rate) {
                        bad(at, "The share of errors must be between 0 and 1".into());
                    }
                    if matches!(kind, Some(Kind::LoadBalancer(_) | Kind::Queue(_) | Kind::Dns(_) | Kind::Stream(_))) {
                        bad(at, "Errors can be planned for services, functions, caches, databases, stores and external APIs".into());
                    }
                }
                Effect::Primary => {
                    if !matches!(kind, Some(Kind::Database(_))) {
                        bad(at, "Only a database can lose its primary".into());
                    }
                }
                Effect::Lose { share } => {
                    if !(0.0..=1.0).contains(&share) {
                        bad(at, "The share of instances lost must be between 0 and 1".into());
                    }
                    if !matches!(kind, Some(Kind::Service(_))) {
                        bad(at, "Only a service can lose some of its instances".into());
                    }
                }
            }
        }
        // Calls that loop back would never finish.
        let mut state = vec![0u8; self.nodes.len()];
        fn walk(d: &Design, i: usize, state: &mut [u8]) -> Option<usize> {
            state[i] = 1;
            for e in d.edges.iter().filter(|e| e.from == d.nodes[i].id) {
                if let Some(j) = d.nodes.iter().position(|n| n.id == e.to) {
                    if state[j] == 1 {
                        return Some(j);
                    }
                    if state[j] == 0 {
                        if let Some(k) = walk(d, j, state) {
                            return Some(k);
                        }
                    }
                }
            }
            state[i] = 2;
            None
        }
        for i in 0..self.nodes.len() {
            if state[i] == 0 {
                if let Some(j) = walk(self, i, &mut state) {
                    out.push(Issue {
                        at: Some(self.nodes[j].id.clone()),
                        message: "These connections form a loop, so a request would never finish".into(),
                    });
                    break;
                }
            }
        }
        out
    }
}
