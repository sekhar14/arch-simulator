//! What an agent has to know to write a design. Settings and defaults come
//! from the engine, and a test makes sure that none lacks an explanation.

use archsim_engine::model::*;
use serde_json::{json, Value};
use std::fmt::Write;

macro_rules! examples {
    ($($file:literal),* $(,)?) => { [$(include_str!(concat!("../../../examples/", $file, ".json"))),*] };
}
const EXAMPLES: [&str; 15] = examples![
    "ticket-site",
    "ticket-site-queue",
    "retry-storm",
    "cache-aside",
    "checkout",
    "autoscaling-race",
    "product-page",
    "cold-cache",
    "lost-primary",
    "region-failover",
    "machine-failure",
    "bad-release",
    "viral-post",
    "online-shop",
    "ride-hailing",
];

pub fn examples(name: Option<&str>) -> Result<Value, String> {
    let all = EXAMPLES.map(|t| serde_json::from_str::<Value>(t).expect("examples are valid"));
    match name {
        None => Ok(
            json!({ "examples": all.iter().map(|e| json!({ "name": e["name"], "about": e["about"] })).collect::<Vec<_>>() }),
        ),
        Some(name) => {
            let found = all.iter().find(|e| e["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name.trim())));
            found.cloned().ok_or_else(|| {
                let names: Vec<_> = all.iter().filter_map(|e| e["name"].as_str()).collect();
                format!("There is no example called \"{name}\". There are: {}.", names.join(", "))
            })
        }
    }
}

/// Ready-made parts, the same as in the app. web/src/mcp.test.ts compares them.
const PARTS: &str = include_str!("parts.json");

pub const WAITING: [(&str, &str); 5] = [
    ("timeout_ms", "gives up on a call after this; 0 waits for ever"),
    ("retries", "tries again this many times"),
    ("backoff_ms", "wait before a retry, doubling each time"),
    ("breaker", "circuit breaker: stop calling once this share (0-1) of the last 100 calls failed; 0 is off"),
    ("breaker_s", "how long the breaker stays open"),
];

/// Kind, what it does, its settings, and whether it also has WAITING.
type About = (&'static str, &'static str, &'static [(&'static str, &'static str)], bool);
const KINDS: [About; 11] = [
    ("client", "Traffic. Every design needs at least one. With several outgoing connections, each request takes exactly one, by `probability` as weight. Each client is a group of users that is judged by itself.", &[
        ("traffic", "see Traffic below"),
        ("write_ratio", "share of requests that write (0-1)"),
    ], true),
    ("dns", "Sends callers to one address. They remember the answer.", &[
        ("policy", "round_robin, random, weighted (by `probability` of the connections) or failover (first healthy, in order of the connections)"),
        ("ttl_s", "how long callers keep an answer"),
        ("lookup_ms", "time of a lookup"),
        ("resolvers", "caches that ask it, each for many callers"),
        ("health_checks", "skip targets that are down"),
        ("check_every_s", "time between checks"),
        ("fail_after", "failed checks in a row before a target is skipped"),
        ("pass_after", "passed checks in a row before it is used again"),
    ], false),
    ("load_balancer", "Shares requests between its connections. Also for gateways.", &[
        ("policy", "round_robin, least_outstanding, random, weighted or failover"),
        ("health_checks", "skip targets that are down"),
        ("check_every_s", "time between checks; 0 notices at once, which no real one does"),
        ("fail_after", "failed checks in a row before a target is skipped"),
        ("pass_after", "passed checks in a row before it is used again"),
        ("rate_limit", "requests a second let through; 0 is no limit"),
        ("burst", "requests let through at once before the rate limit bites"),
    ], false),
    ("service", "Your code. A request holds a slot while it works and while it waits for the parts it calls.", &[
        ("instances", "copies"),
        ("concurrency", "slots: requests each instance handles at once"),
        ("service_ms", "its own work, without waiting for other parts"),
        ("cv", "variation of that time: 0 always the same, 1 very uneven"),
        ("queue_limit", "waiting line for all instances together; more are turned away"),
        ("parallel", "call its parts all at once instead of in turn"),
        ("max_instances", "autoscaling up to this many; 0 is off"),
        ("scale_target", "share of slots or processor the autoscaler aims for"),
        ("start_s", "time before a new instance takes traffic"),
        ("shrink_s", "how long it waits before scaling down"),
        ("cpu", "cores a pod asks for; matters in a cluster box"),
        ("cores", "processor cores each instance has; 0 is no limit"),
        ("work_cpu", "share of its own work that needs the processor (0-1)"),
    ], true),
    ("function", "Serverless code: one request per copy, copies made on demand.", &[
        ("max_copies", "copies at once; more requests are turned away"),
        ("service_ms", "its own work"),
        ("cv", "variation of that time"),
        ("cold_ms", "extra time for the first request to a new copy"),
        ("keep_s", "how long an idle copy is kept"),
        ("ready", "copies that are always ready"),
        ("parallel", "call its parts all at once"),
    ], true),
    ("cache", "Answers hits. Misses and all writes go on to its connection.", &[
        ("hit_ratio", "share of reads it answers (0-1)"),
        ("latency_ms", "time to answer"),
        ("cv", "variation of that time"),
        ("concurrency", "requests at once"),
        ("queue_limit", "waiting line"),
        ("bypass", "go straight on when the cache is down"),
        ("items", "different things it holds: after a crash it starts empty and refills; 0 comes back full"),
        ("skew", "how unevenly items are asked for (Zipf); only with items"),
    ], false),
    ("database", "Writes go to the primary, reads to the replicas if there are any.", &[
        ("replicas", "read replicas"),
        ("connections", "queries each machine runs at once"),
        ("read_ms", "one read alone, at a quiet moment"),
        ("write_ms", "one write alone, at a quiet moment"),
        ("cv", "variation of those times"),
        ("queue_limit", "waiting line"),
        ("failover", "a replica takes over when the primary is lost"),
        ("failover_s", "how long that takes"),
        ("lag_ms", "how far replicas run behind; such writes are lost on failover"),
        ("cores", "processor cores of each machine; 0 is no limit"),
        ("read_cpu", "share of read time that needs the processor (0-1)"),
        ("write_cpu", "share of write time that needs the processor (0-1)"),
    ], false),
    ("store", "Data split over partitions, each with its own limits (NoSQL, object storage, search).", &[
        ("partitions", "number of partitions"),
        ("concurrency", "requests at once in each partition; 0 is no limit"),
        ("queue_limit", "waiting line of each partition"),
        ("read_ms", "time of a read"),
        ("write_ms", "time of a write"),
        ("cv", "variation of those times"),
        ("read_limit", "reads a second for each partition; 0 is no limit"),
        ("write_limit", "writes a second for each partition; 0 is no limit"),
        ("hot", "share of requests for the one busiest key (0-1)"),
    ], false),
    ("queue", "Says yes at once; its workers pass messages on to its connections later.", &[
        ("max_depth", "messages it holds; more are turned away"),
        ("workers", "messages handled at once"),
        ("work_ms", "a worker's own work for each message"),
        ("cv", "variation of that time"),
    ], true),
    ("stream", "Like a queue, but in order: one consumer reads each partition.", &[
        ("partitions", "number of partitions"),
        ("consumers", "more than there are partitions do nothing"),
        ("work_ms", "a consumer's own work for each message"),
        ("cv", "variation of that time"),
        ("hot", "share of messages with the one busiest key (0-1)"),
        ("max_depth", "messages it holds"),
    ], true),
    ("external", "Someone else's service.", &[
        ("latency_ms", "time to answer"),
        ("cv", "variation of that time"),
        ("error_rate", "share of calls that fail (0-1)"),
        ("max_concurrent", "calls at once; 0 is no limit"),
        ("rate_limit", "calls a second; 0 is no limit"),
        ("burst", "calls at once before the rate limit bites"),
    ], false),
];
const CLUSTER: [(&str, &str); 6] = [
    ("machines", "machines at the start"),
    ("max_machines", "add machines for waiting pods up to this many; 0 is off"),
    ("cpu", "cores for pods on each machine"),
    ("machine_start_s", "time to get a new machine"),
    ("notice_s", "time until a dead machine is noticed"),
    ("replace_s", "time from then until its pods are replaced"),
];

pub fn defaults() -> Vec<(&'static str, Value)> {
    fn v(x: impl serde::Serialize) -> Value {
        serde_json::to_value(x).expect("defaults always serialise")
    }
    vec![
        ("client", v(Client::default())),
        ("dns", v(Dns::default())),
        ("load_balancer", v(LoadBalancer::default())),
        ("service", v(Service::default())),
        ("function", v(Function::default())),
        ("cache", v(Cache::default())),
        ("database", v(Database::default())),
        ("store", v(Store::default())),
        ("queue", v(Queue::default())),
        ("stream", v(Stream::default())),
        ("external", v(External::default())),
        ("cluster", v(Cluster::default())),
    ]
}

/// Every setting the guide explains.
pub fn all_explained() -> Vec<(&'static str, &'static str)> {
    let parts = KINDS.iter().flat_map(|(kind, _, fields, waits)| {
        let calls = WAITING.iter().filter(|_| *waits);
        fields.iter().chain(calls).map(|(key, _)| (*kind, *key))
    });
    parts.chain(CLUSTER.iter().map(|(key, _)| ("cluster", *key))).collect()
}
pub fn explained(kind: &str, key: &str) -> bool {
    all_explained().contains(&(kind, key))
}

const START: &str = r#"# Writing a design for Arch Simulator

A design is JSON. Unknown settings are refused, and settings you leave out get their default.

```json
{
  "name": "Ticket site",
  "about": "One or two sentences for the person who opens it",
  "targets": {"success": 0.99, "p99_ms": 500},
  "run": {"duration_s": 60, "warmup_s": 5, "seed": 1},
  "runs": 5,
  "design": {
    "nodes": [
      {"id": "users", "name": "Fans", "kind": "client", "config": {"traffic": {"mode": "open", "rate": 200}}},
      {"id": "app", "name": "App", "kind": "service", "config": {"instances": 4, "service_ms": 8}},
      {"id": "db", "name": "Orders", "kind": "database", "config": {"connections": 20}}
    ],
    "edges": [{"from": "users", "to": "app", "latency_ms": 20}, {"from": "app", "to": "db", "latency_ms": 1}],
    "groups": [],
    "faults": []
  }
}
```

- All times are in the unit of the name: `_ms` or `_s`. Shares are 0 to 1.
- `targets` is the goal. Without it the goal is 99% success. Ask the person for their goal and traffic when you do not know them.
- The warm-up is left out of the totals. Do not plan faults or spikes in it.
- Positions (`x`, `y`) can be left out; `save_design` places the parts.

## Connections (edges)
`from`, `to`, and optionally: `id` (default "from-to"; faults use it), `latency_ms` (one way, default 1), `probability` (share of requests that use it, default 1; out of a client, a weight), `optional` (true: the caller, a service, function or queue, carries on when this call fails), `limit` (calls at once; 0 is no limit). They must not form a loop. Clients, DNS and load balancers must lead somewhere. A service calls all its connections for each request, in the order they are listed, unless `parallel` is on.

## Traffic
`{"mode": "open", "rate": <per second>, "shape": ...}` keeps coming however slow the system is; use it for people on the internet. `{"mode": "closed", "users": n, "think_ms": ms}` is a fixed group that waits for answers.
Shapes: `{"type": "steady"}`, `{"type": "spike", "multiplier": 10, "start_s": 20, "end_s": 30}`, `{"type": "ramp", "to_rate": 500, "start_s": 10, "end_s": 50}`, `{"type": "pulse", "multiplier": 40, "every_s": 30, "for_s": 3}`, `{"type": "wave", "low": 0.2, "period_s": 60}`, `{"type": "recorded", "points": [[0, 100], [60, 300]]}` (second, requests a second).

## Boxes (groups)
`{"id", "name", "kind": "region" | "zone" | "network" | "cluster", "group": <id of the box around it>, "config"}`. Put a part or box inside with `"group": "<box id>"`. A `cluster` is Kubernetes: its machines run the pods of the services inside. Only a cluster has a config.

## Faults
`{"node": <id of a part, box or connection>, "effect": ..., "start_s", "end_s"}` with one of:
`crash` (parts, boxes), `slow` + `factor` (parts, boxes), `errors` + `rate` (services, functions, caches, databases, stores, external), `lose` + `share` of instances (services), `primary` (databases), `machines` + `count` (clusters), `release` + `errors` share (services: a rolling release), `cut` and `delay` + `ms` (connections).
"#;

const END: &str = r#"
## Reading results
- `meets_goal` is judged on the cautious end of the 95% range, for every group of users.
- `bottleneck.at_its_limit` false means it is only the busiest part and coped.
- `of_that_waiting_for_other_parts` near 1: the slots are full because something further on is slow. Fix that part, not this one.
- Failure reasons: `timeout` (the caller gave up waiting for that part), `overloaded` (its waiting line was full), `limited` (over its rate limit), `crashed`, `error`, `blocked` (circuit breaker open), `full` (limit of a connection).
- A queue answers before the work is done, so also look at how many messages are waiting.

## Working well
1. Write the design with the person's real numbers. List every number you guessed.
2. `simulate`. Fix the cause it names, one change at a time, and simulate again with the same seed.
3. `find_limit` and `failure_drill` once it meets the goal. Use a `run.duration_s` of at least 60 for the drill.
4. `save_design`, so the person can open and change it in the app.

## Practice problems
When somebody wants to learn or practise, set a problem: a design that misses its goal, for them to repair in the app.
1. Ask for their level and what they want to practise, unless they said so. One cause for a beginner, two that hide each other for somebody experienced.
2. Write a believable system and story with `targets`, and one real cause: too few connections, no timeout on a slow service, retries that pile up, a cache that starts cold, one instance where a crash hurts, a hot partition.
3. `simulate` it. It must miss its goal, and for the reason you meant.
4. Repair it yourself and pass both to `check_answer`. Only set the problem if that says `solved`: an outside service with 1% errors and no retries, for example, can never reach 99.9%.
5. `save_design` it twice: `<name>.json` to work on, and `<name>.original.json` to compare with. Names, `about` and what you tell them describe what users notice, never the cause or the repair. Say that a solution exists, what the goal is, and what must stay as it is: traffic, faults and outside services.
6. When they ask for help, first ask what they see. Then give one hint at a time: where to look, then what it means, and the repair only if they ask for it.
7. When they are done, `check_answer` with both files. `solved` decides, not your opinion. Still look at `changes`: a database that became ten times faster by itself, or a call that was dropped, meets the goal but repairs nothing. Say so kindly, and ask how they would do that in reality.
8. Afterwards explain why it broke, using the numbers. Offer a next step: `find_limit` or `failure_drill` on their version, or a harder problem.

It does not simulate memory, disk, network bandwidth, or locks between writes to the same row.
"#;

pub fn guide() -> String {
    let mut out = String::from(START);
    out.push_str("\n## Kinds of parts\nEach setting with its default.\n");
    let defaults = defaults();
    let default = |kind: &str, key: &str| -> String {
        let all = &defaults.iter().find(|d| d.0 == kind).expect("every kind has defaults").1;
        // Said once under Traffic; the rest is short.
        if key == "traffic" {
            "open, 100 a second, steady".into()
        } else {
            all[key].to_string()
        }
    };
    for (kind, what, fields, waits) in KINDS {
        let _ = write!(out, "\n### {kind}\n{what}\n");
        for (key, help) in fields {
            let _ = writeln!(out, "- `{key}` ({}): {help}", default(kind, key));
        }
        if waits {
            let each: Vec<_> = WAITING.iter().map(|(k, _)| format!("`{k}` ({})", default(kind, k))).collect();
            let _ = writeln!(out, "- for its calls: {}", each.join(", "));
        }
    }
    out.push_str("\n### For the calls of clients, services, functions, queues and streams\n");
    for (key, help) in WAITING {
        let _ = writeln!(out, "- `{key}`: {help}");
    }
    out.push_str("\n### Config of a cluster box\n");
    for (key, help) in CLUSTER {
        let _ = writeln!(out, "- `{key}` ({}): {help}", default("cluster", key));
    }
    out.push_str(
        "\n## Ready-made parts\nSet `look` next to `kind` for the right drawing, and start from the config given.\n",
    );
    let parts: Vec<Value> = serde_json::from_str(PARTS).expect("parts.json is valid");
    for p in parts {
        let _ = write!(
            out,
            "- {} (`\"look\": {}`, kind `{}`; {}): {}",
            p["title"].as_str().unwrap_or(""),
            p["look"],
            p["kind"].as_str().unwrap_or(""),
            p["also"].as_str().unwrap_or(""),
            p["watch"].as_str().unwrap_or("")
        );
        if p["config"].is_object() {
            let _ = write!(out, " Config: `{}`.", p["config"]);
        }
        if let Some(g) = p["guess"].as_str() {
            let _ = write!(out, " {g}");
        }
        out.push('\n');
    }
    out.push_str(END);
    out
}
