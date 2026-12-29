//! Autoscaling, breakers, rate limits, parallel and optional calls, partial
//! outages, recorded traffic and traces.

include!("common.inc");
use archsim_engine::report::Reason;

fn external(ms: f64, cv: f64, error_rate: f64) -> External {
    External { latency_ms: ms, cv, error_rate, max_concurrent: 0, ..External::default() }
}
fn long() -> RunConfig {
    RunConfig { seed: 7, duration_s: 2000.0, warmup_s: 50.0, max_events: u64::MAX }
}
fn get<'a>(r: &'a RunResult, id: &str) -> &'a report::NodeResult {
    r.nodes.iter().find(|n| n.id == id).unwrap()
}
fn near(what: &str, got: f64, want: f64, tol: f64) {
    println!("{what}: want {want:.4}, got {got:.4}");
    assert!((got / want - 1.0).abs() < tol, "{what}: want {want}, got {got}");
}

#[test]
fn rate_limit_matches_renewal_theory() {
    // With a bucket of one token, each accepted request opens a dead time of
    // 1/r, and the next arrival after it is accepted. So one is accepted
    // every 1/r + 1/lambda on average, exactly.
    for (lambda, r) in [(200.0, 100.0), (50.0, 100.0), (1000.0, 100.0)] {
        let d = Design {
            nodes: vec![
                node("c", open(lambda)),
                node("x", Kind::External(External { rate_limit: r, burst: 1.0, ..external(1.0, 0.0, 0.0) })),
            ],
            edges: vec![edge("c", "x")],
            faults: vec![],
            ..Design::default()
        };
        let out = simulate(&d, &long()).unwrap();
        near("accepted", out.summary.goodput_rps, 1.0 / (1.0 / r + 1.0 / lambda), 0.01);
        assert!(out.summary.failures.iter().all(|f| f.reason == Reason::Limited));
        assert_eq!(get(&out, "x").limited, out.summary.failed);
    }
}

#[test]
fn a_big_burst_passes_then_the_rate_holds() {
    let d = Design {
        nodes: vec![
            node("c", open(1000.0)),
            node(
                "lb",
                Kind::LoadBalancer(LoadBalancer { rate_limit: 100.0, burst: 5000.0, ..LoadBalancer::default() }),
            ),
            node("x", Kind::External(external(1.0, 0.0, 0.0))),
        ],
        edges: vec![edge("c", "lb"), edge("lb", "x")],
        faults: vec![],
        ..Design::default()
    };
    let r = simulate(&d, &RunConfig { warmup_s: 0.0, ..RunConfig::default() }).unwrap();
    // 5000 saved up plus 100 a second for 60 s.
    near("let through", get(&r, "x").arrivals as f64, 11_000.0, 0.01);
}

#[test]
fn parallel_calls_take_as_long_as_the_slowest() {
    // Two exponential calls of 10 ms: 20 ms in turn; 10 (1 + 1/2) side by side.
    // With a third used half the time: 15/2 + 10 (1 + 1/2 + 1/3) / 2.
    let d = |parallel, third: bool| {
        let mut d = Design {
            nodes: vec![
                node("c", open(100.0)),
                node("s", Kind::Service(Service { parallel, ..service(100_000, 0.0, 0.0, 0) })),
            ],
            edges: vec![edge("c", "s")],
            faults: vec![],
            ..Design::default()
        };
        for (n, p) in [("x", 1.0), ("y", 1.0), ("z", 0.5)].into_iter().take(2 + third as usize) {
            d.nodes.push(node(n, Kind::External(external(10.0, 1.0, 0.0))));
            d.edges.push(Edge { probability: p, ..edge("s", n) });
        }
        d
    };
    let mean = |d: &Design| simulate(d, &long()).unwrap().summary.mean_ms.unwrap();
    near("in turn", mean(&d(false, false)), 20.0, 0.01);
    near("side by side", mean(&d(true, false)), 15.0, 0.01);
    near("three, in turn", mean(&d(false, true)), 25.0, 0.01);
    near("three, side by side", mean(&d(true, true)), 7.5 + 5.0 * (1.0 + 0.5 + 1.0 / 3.0), 0.01);
}

#[test]
fn parallel_calls_fail_together_and_free_everything() {
    let mut d = Design {
        nodes: vec![
            node("c", open(200.0)),
            node(
                "s",
                Kind::Service(Service {
                    parallel: true,
                    patience: Patience { timeout_ms: 40.0, retries: 1, backoff_ms: 5.0, breaker: 0.5, breaker_s: 1.0 },
                    ..service(50, 1.0, 0.5, 100)
                }),
            ),
            node("x", Kind::External(external(10.0, 1.0, 0.1))),
            node("y", Kind::External(external(20.0, 1.0, 0.1))),
        ],
        edges: vec![edge("c", "s"), edge("s", "x"), edge("s", "y")],
        faults: vec![
            Fault { node: "y".into(), effect: Effect::Crash, start_s: 10.0, end_s: 20.0 },
            Fault { node: "s".into(), effect: Effect::Crash, start_s: 25.0, end_s: 30.0 },
            Fault { node: "s".into(), effect: Effect::Lose { share: 1.0 }, start_s: 35.0, end_s: 36.0 },
        ],
        ..Design::default()
    };
    for seed in 0..20 {
        let r = simulate(&d, &RunConfig { seed, ..RunConfig::default() }).unwrap();
        assert_eq!(r.summary.offered, r.summary.succeeded + r.summary.failed + r.summary.unfinished);
        assert!(r.summary.unfinished < 40, "{}", r.summary.unfinished);
        // Slots are not leaked: the end looks like the beginning.
        let u = &get(&r, "s").pools[0].utilisation_series;
        let part = |a: usize, b: usize| u[a..b].iter().sum::<f64>() / (b - a) as f64;
        assert!((part(90, 120) - part(4, 18)).abs() < 0.05, "{} {}", part(90, 120), part(4, 18));
    }
    // Same chance of failing either way: 1 - 0.9^2, with no retries.
    d.faults.clear();
    if let Kind::Service(s) = &mut d.nodes[1].kind {
        s.patience = Patience::default();
    }
    near("fails", 1.0 - simulate(&d, &long()).unwrap().summary.success_rate.unwrap(), 0.19, 0.02);
}

#[test]
fn optional_calls_are_skipped_when_they_fail() {
    for parallel in [false, true] {
        let mut d = Design {
            nodes: vec![
                node("c", open(200.0)),
                node("s", Kind::Service(Service { parallel, ..service(100, 1.0, 0.5, 100) })),
                node("x", Kind::External(external(5.0, 0.5, 0.3))),
                node("y", Kind::External(external(5.0, 0.5, 0.0))),
            ],
            edges: vec![edge("c", "s"), edge("s", "x"), edge("s", "y")],
            faults: vec![],
            ..Design::default()
        };
        d.edges[1].optional = true;
        let r = simulate(&d, &long()).unwrap();
        assert_eq!(r.summary.failed, 0);
        near("skipped", r.edges[1].skipped as f64, r.summary.offered as f64 * 0.3, 0.02);
    }
}

#[test]
fn a_breaker_spares_a_dead_part_and_closes_again() {
    let d = |breaker| Design {
        nodes: vec![
            node("c", open(500.0)),
            node(
                "s",
                Kind::Service(Service {
                    patience: Patience { timeout_ms: 500.0, retries: 0, backoff_ms: 0.0, breaker, breaker_s: 2.0 },
                    ..service(1000, 1.0, 0.5, 100)
                }),
            ),
            node("x", Kind::External(external(5.0, 0.5, 0.0))),
        ],
        edges: vec![edge("c", "s"), edge("s", "x")],
        faults: vec![Fault { node: "x".into(), effect: Effect::Crash, start_s: 20.0, end_s: 31.0 }],
        ..Design::default()
    };
    let r = simulate(&d(0.5), &RunConfig::default()).unwrap();
    let reached: f64 = get(&r, "x").arrivals_series[41..61].iter().sum::<f64>() * r.window_s;
    // Ten trials every two seconds, instead of 5000 calls.
    assert!((40.0..=60.0).contains(&reached), "{reached}");
    assert!(r.edges[1].blocked > 4500);
    assert!(r.series.failed_rps[68..].iter().all(|&f| f == 0.0), "closed again within a pause of the recovery");
    let off = simulate(&d(0.0), &RunConfig::default()).unwrap();
    assert_eq!(off.edges[1].blocked, 0);
    // A healthy part never trips it, and results do not change.
    let calm = |b| simulate(&Design { faults: vec![], ..d(b) }, &RunConfig::default()).unwrap().summary;
    assert_eq!(calm(0.5), calm(0.0));
}

#[test]
fn the_autoscaler_reaches_its_target_and_comes_back() {
    let s = Service {
        instances: 4,
        concurrency: 10,
        max_instances: 100,
        scale_target: 0.5,
        start_s: 20.0,
        shrink_s: 60.0,
        ..service(10, 100.0, 1.0, 100_000)
    };
    let d = Design {
        nodes: vec![
            node(
                "c",
                Kind::Client(Client {
                    traffic: Traffic::Open {
                        rate: 200.0,
                        shape: Shape::Spike { multiplier: 5.0, start_s: 100.0, end_s: 400.0 },
                    },
                    write_ratio: 0.0,
                    patience: Patience::default(),
                }),
            ),
            node("s", Kind::Service(s)),
        ],
        edges: vec![edge("c", "s")],
        faults: vec![],
        ..Design::default()
    };
    let r = simulate(&d, &RunConfig { duration_s: 600.0, ..RunConfig::default() }).unwrap();
    let n = &get(&r, "s").instances_series;
    let at = |t: f64| n[(t / r.window_s) as usize];
    // 20 busy slots need 20 / (10 x 0.5) = 4 instances, then 100 need 20.
    assert_eq!(at(95.0), 4.0);
    assert!((18.0..=23.0).contains(&at(380.0)), "{}", at(380.0));
    // Nothing can be ready before one look and one start.
    assert_eq!(at(110.0), 4.0);
    // The first look can double it and no more.
    assert!(n[(120.0 / r.window_s) as usize..(134.0 / r.window_s) as usize].iter().all(|&x| x <= 16.0));
    // It holds for a minute after the crowd leaves, then shrinks.
    assert!(at(440.0) > 17.0, "{}", at(440.0));
    assert!((4.0..=6.0).contains(&at(560.0)), "{}", at(560.0));
    assert_eq!(r.summary.failed, 0);
}

#[test]
fn losing_a_zone_costs_its_share() {
    let d = |max_instances| Design {
        nodes: vec![
            node("c", open(300.0)),
            node(
                "s",
                Kind::Service(Service { instances: 9, max_instances, start_s: 5.0, ..service(10, 100.0, 1.0, 10_000) }),
            ),
        ],
        edges: vec![edge("c", "s")],
        faults: vec![Fault { node: "s".into(), effect: Effect::Lose { share: 1.0 / 3.0 }, start_s: 20.0, end_s: 40.0 }],
        ..Design::default()
    };
    let mut killed = 0;
    for seed in 0..40 {
        let r = simulate(&d(0), &RunConfig { seed, ..RunConfig::default() }).unwrap();
        let n = &get(&r, "s").instances_series;
        assert_eq!((n[30], n[50], n[90]), (9.0, 6.0, 9.0));
        killed += r.summary.failed;
    }
    // 30 requests in progress on average, a third of them on lost instances.
    near("killed", killed as f64 / 40.0, 10.0, 0.15);
    let r = simulate(&d(20), &RunConfig::default()).unwrap();
    let n = &get(&r, "s").instances_series;
    assert!(n[42] == 6.0 && n[60] >= 9.0, "replaced after the start time: {} {}", n[42], n[60]);
}

#[test]
fn planned_errors_hit_their_share() {
    let mut d = Design {
        nodes: vec![node("c", open(200.0)), node("s", Kind::Service(service(100, 1.0, 0.5, 100)))],
        edges: vec![edge("c", "s")],
        faults: vec![Fault { node: "s".into(), effect: Effect::Errors { rate: 0.2 }, start_s: 0.0, end_s: 2000.0 }],
        ..Design::default()
    };
    let r = simulate(&d, &long()).unwrap();
    near("errors", r.summary.failed as f64 / r.summary.offered as f64, 0.2, 0.01);
    d.nodes[1].kind = Kind::Queue(Queue::default());
    assert!(simulate(&d, &long()).is_err());
}

#[test]
fn a_cache_can_be_bypassed_when_it_is_down() {
    let d = |bypass| Design {
        nodes: vec![
            node("c", open(200.0)),
            node("k", Kind::Cache(Cache { bypass, hit_ratio: 0.9, ..Cache::default() })),
            node("x", Kind::External(external(5.0, 0.5, 0.0))),
        ],
        edges: vec![edge("c", "k"), edge("k", "x")],
        faults: vec![Fault { node: "k".into(), effect: Effect::Crash, start_s: 20.0, end_s: 40.0 }],
        ..Design::default()
    };
    let r = simulate(&d(true), &RunConfig::default()).unwrap();
    assert!(r.summary.failed < 5, "only what it was handling: {}", r.summary.failed);
    let reached = &get(&r, "x").arrivals_series;
    assert!(reached[42..78].iter().sum::<f64>() / 36.0 > 185.0);
    assert!(simulate(&d(false), &RunConfig::default()).unwrap().summary.failed > 3500);
}

#[test]
fn recorded_traffic_is_replayed() {
    let d = |points: Vec<[f64; 2]>| {
        let mut d = Design {
            nodes: vec![node("c", open(1.0)), node("x", Kind::External(external(1.0, 0.0, 0.0)))],
            edges: vec![edge("c", "x")],
            faults: vec![],
            ..Design::default()
        };
        if let Kind::Client(c) = &mut d.nodes[0].kind {
            c.traffic = Traffic::Open { rate: 1.0, shape: Shape::Recorded { points } };
        }
        d
    };
    let r = simulate(&d(vec![[10.0, 100.0], [30.0, 900.0], [40.0, 0.0]]), &RunConfig::default()).unwrap();
    let mean = |a: f64, b: f64| {
        let (a, b) = ((a / r.window_s) as usize, (b / r.window_s) as usize);
        r.series.offered_rps[a..b].iter().sum::<f64>() / (b - a) as f64
    };
    near("level before", mean(0.0, 10.0), 100.0, 0.1);
    near("rising", mean(10.0, 30.0), 500.0, 0.05);
    near("falling", mean(30.0, 40.0), 450.0, 0.05);
    assert_eq!(mean(41.0, 60.0), 0.0);
    for bad in [vec![], vec![[5.0, 1.0], [5.0, 2.0]], vec![[0.0, f64::NAN]]] {
        assert!(simulate(&d(bad), &RunConfig::default()).is_err());
    }
}

#[test]
fn traces_are_the_requests_they_claim_to_be() {
    let d = Design {
        nodes: vec![
            node("c", open(300.0)),
            node("lb", Kind::LoadBalancer(LoadBalancer::default())),
            node(
                "s",
                Kind::Service(Service {
                    parallel: true,
                    patience: Patience { timeout_ms: 30.0, retries: 1, backoff_ms: 5.0, ..Patience::default() },
                    ..service(40, 2.0, 0.8, 100)
                }),
            ),
            node("x", Kind::External(external(8.0, 1.0, 0.02))),
            node("d", Kind::Database(Database { connections: 4, ..Database::default() })),
        ],
        edges: vec![
            Edge { latency_ms: 3.0, ..edge("c", "lb") },
            edge("lb", "s"),
            Edge { latency_ms: 1.0, ..edge("s", "x") },
            edge("s", "d"),
        ],
        faults: vec![],
        ..Design::default()
    };
    let c = RunConfig::default();
    let s = simulate(&d, &c).unwrap().summary;
    let t = trace(&d, &c).unwrap();
    assert_eq!(t.iter().map(|t| t.what.as_str()).collect::<Vec<_>>(), ["typical", "slow", "failed"]);
    assert_eq!((t[0].took_ms, t[1].took_ms), (s.p50_ms, s.p99_ms));
    assert_eq!(t[2].spans[0].failure, Some(s.failures[0].reason));
    for t in &t {
        assert!(t.spans.len() >= 4);
        for (i, n) in t.spans.iter().enumerate() {
            assert_eq!(n.parent.is_none(), i == 0);
            assert!(n.parent.is_none_or(|p| p < i && t.spans[p].sent_ms <= n.sent_ms));
            let order = [Some(n.sent_ms), n.reached_ms, n.work_ms, n.worked_ms, n.ended_ms];
            let known: Vec<f64> = order.into_iter().flatten().collect();
            assert!(known.windows(2).all(|w| w[0] <= w[1]), "{known:?}");
        }
    }
}

#[test]
fn random_designs_never_break_the_books() {
    use archsim_engine::rng::Rng;
    let mut finished = 0;
    for seed in 0..1500 {
        let mut r = Rng::new(seed);
        let mut upto = |n: u64| (r.next_u64() % n) as u32;
        let layers = 2 + upto(3);
        let mut d = Design {
            nodes: vec![node(
                "n0",
                Kind::Client(Client {
                    traffic: if upto(4) == 0 {
                        Traffic::Closed { users: 1 + upto(60), think_ms: 50.0 }
                    } else {
                        Traffic::Open {
                            rate: 20.0 + upto(300) as f64,
                            shape: Shape::Spike { multiplier: upto(6) as f64, start_s: 5.0, end_s: 9.0 },
                        }
                    },
                    write_ratio: 0.3,
                    patience: Patience {
                        timeout_ms: upto(400) as f64,
                        retries: upto(3),
                        backoff_ms: 10.0,
                        breaker: upto(3) as f64 * 0.3,
                        breaker_s: 1.0,
                    },
                }),
            )],
            ..Design::default()
        };
        for i in 1..=(layers * 2) {
            let patience = Patience {
                timeout_ms: upto(200) as f64,
                retries: upto(3),
                backoff_ms: upto(20) as f64,
                breaker: upto(4) as f64 * 0.25,
                breaker_s: 0.5,
            };
            let last = i > layers * 2 - 2;
            let kind = match if last { 7 + upto(3) } else { upto(7) } {
                0 => Kind::LoadBalancer(LoadBalancer {
                    policy: [
                        Policy::RoundRobin,
                        Policy::LeastOutstanding,
                        Policy::Random,
                        Policy::Weighted,
                        Policy::Failover,
                    ][upto(5) as usize],
                    health_checks: upto(2) == 0,
                    check_every_s: upto(3) as f64 * 0.7,
                    fail_after: 1 + upto(3),
                    pass_after: 1 + upto(3),
                    rate_limit: upto(3) as f64 * 100.0,
                    burst: 1.0 + upto(50) as f64,
                }),
                1 => Kind::Service(Service {
                    instances: 1 + upto(4),
                    parallel: upto(2) == 0,
                    max_instances: upto(12),
                    start_s: upto(4) as f64,
                    shrink_s: upto(10) as f64,
                    cores: upto(3) as f64 * 0.7,
                    work_cpu: upto(3) as f64 * 0.5,
                    patience,
                    ..service(1 + upto(12), upto(20) as f64, 0.7, upto(40))
                }),
                2 => Kind::Cache(Cache {
                    bypass: upto(2) == 0,
                    items: upto(3) * 200,
                    concurrency: 1 + upto(9),
                    queue_limit: upto(30),
                    ..Cache::default()
                }),
                3 => Kind::Queue(Queue { workers: 1 + upto(9), max_depth: upto(200), patience, ..Queue::default() }),
                4 => Kind::Dns(Dns {
                    policy: [Policy::RoundRobin, Policy::Weighted, Policy::Failover][upto(3) as usize],
                    ttl_s: upto(5) as f64,
                    resolvers: 1 + upto(20),
                    check_every_s: upto(3) as f64 * 0.7,
                    ..Dns::default()
                }),
                5 => Kind::Function(Function {
                    max_copies: 1 + upto(30),
                    service_ms: upto(30) as f64,
                    cold_ms: upto(200) as f64,
                    keep_s: upto(4) as f64,
                    ready: upto(2),
                    parallel: upto(2) == 0,
                    patience,
                    ..Function::default()
                }),
                6 => Kind::Stream(Stream {
                    partitions: 1 + upto(6),
                    consumers: 1 + upto(8),
                    hot: upto(3) as f64 * 0.4,
                    max_depth: upto(300),
                    patience,
                    ..Stream::default()
                }),
                8 => Kind::Store(Store {
                    partitions: 1 + upto(5),
                    concurrency: upto(4),
                    queue_limit: upto(20),
                    read_limit: upto(3) as f64 * 40.0,
                    write_limit: upto(3) as f64 * 20.0,
                    hot: upto(3) as f64 * 0.4,
                    ..Store::default()
                }),
                7 => Kind::Database(Database {
                    replicas: upto(3),
                    failover: upto(4) > 0,
                    failover_s: upto(6) as f64,
                    lag_ms: upto(300) as f64,
                    connections: 1 + upto(9),
                    queue_limit: upto(30),
                    cores: upto(4) as f64 * 0.6,
                    write_cpu: upto(3) as f64 * 0.5,
                    ..Database::default()
                }),
                _ => Kind::External(External {
                    rate_limit: upto(3) as f64 * 80.0,
                    burst: 5.0,
                    max_concurrent: upto(9),
                    ..external(15.0, 0.6, 0.05)
                }),
            };
            d.nodes.push(node(&format!("n{i}"), kind));
        }
        let n = d.nodes.len();
        for i in 0..n - 2 {
            for _ in 0..1 + upto(3) {
                let to = i + 1 + upto((n - i - 1) as u64) as usize;
                let e = edge(&format!("n{i}"), &format!("n{to}"));
                if d.edges.iter().all(|x| x.id != e.id) {
                    d.edges.push(Edge {
                        limit: upto(3) * 4,
                        latency_ms: upto(3) as f64,
                        optional: upto(3) == 0,
                        probability: [1.0, 0.5][upto(2) as usize],
                        ..e
                    });
                }
            }
        }
        for _ in 0..upto(5) {
            let i = 1 + upto((n - 1) as u64) as usize;
            let effect = match (upto(4), &d.nodes[i].kind) {
                (0 | 1, Kind::Database(_)) => Effect::Primary,
                (0, Kind::Service(_)) => Effect::Lose { share: upto(5) as f64 / 4.0 },
                (1, Kind::Service(_) | Kind::Cache(_) | Kind::External(_)) => Effect::Errors { rate: 0.4 },
                (2, Kind::Service(_)) => Effect::Release { errors: upto(3) as f64 * 0.3 },
                (2, _) => Effect::Slow { factor: 6.0 },
                _ => Effect::Crash,
            };
            let start_s = upto(14) as f64;
            d.faults.push(Fault { node: format!("n{i}"), effect, start_s, end_s: start_s + upto(8) as f64 });
        }
        if upto(2) == 0 {
            // A cluster in a zone, with a few of the parts in either.
            let config = Cluster {
                machines: 1 + upto(3),
                max_machines: upto(6),
                cpu: 2.0,
                machine_start_s: upto(5) as f64,
                notice_s: upto(4) as f64,
                replace_s: upto(4) as f64,
            };
            let group = |id: &str, kind, inside: Option<&str>| Group {
                id: id.into(),
                name: String::new(),
                kind,
                group: inside.map(String::from),
                config: config.clone(),
            };
            d.groups = vec![group("zone", GroupKind::Zone, None), group("cluster", GroupKind::Cluster, Some("zone"))];
            for n in &mut d.nodes[1..] {
                n.group = [None, Some("zone"), Some("cluster")][upto(3) as usize].map(String::from);
            }
            for _ in 0..upto(3) {
                let wire = d.edges[upto(d.edges.len() as u64) as usize].id.clone();
                let (node, effect) = match upto(4) {
                    0 => ("zone".into(), Effect::Crash),
                    1 => (wire, Effect::Cut),
                    2 => (wire, Effect::Delay { ms: 30.0 }),
                    _ => ("cluster".into(), Effect::Machines { count: 1 + upto(3) }),
                };
                let start_s = upto(14) as f64;
                d.faults.push(Fault { node, effect, start_s, end_s: start_s + upto(8) as f64 });
            }
        }
        let c = RunConfig { seed, duration_s: 20.0, warmup_s: 1.0, max_events: 300_000 };
        let out = simulate(&d, &c).unwrap_or_else(|e| panic!("seed {seed}: {e:?}"));
        let s = &out.summary;
        assert_eq!(s.offered, s.succeeded + s.failed + s.unfinished, "seed {seed}");
        finished += s.succeeded;
        for n in &out.nodes {
            for p in &n.pools {
                assert!((0.0..=1.0 + 1e-9).contains(&p.utilisation), "seed {seed} {} {}", n.id, p.utilisation);
                assert!(p.utilisation_series.iter().all(|u| (0.0..=1.0 + 1e-9).contains(u)), "seed {seed} {}", n.id);
                assert!(p.waiting_series.iter().all(|u| *u >= 0.0 && u.is_finite()), "seed {seed} {}", n.id);
            }
        }
        let text = serde_json::to_string(&out).unwrap();
        assert!(!text.contains("NaN") && !text.contains("inf"));
        for t in trace(&d, &c).unwrap() {
            let want = match t.what.as_str() {
                "typical" => s.p50_ms,
                "slow" => s.p99_ms,
                _ => continue,
            };
            assert_eq!(t.took_ms, want, "seed {seed}");
        }
    }
    assert!(finished > 100_000);
}
