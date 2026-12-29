//! Rules that must hold whatever the design.

include!("common.inc");

fn shop(queue: bool) -> Design {
    let mut nodes = vec![
        node(
            "users",
            Kind::Client(Client {
                traffic: Traffic::Open {
                    rate: 300.0,
                    shape: Shape::Spike { multiplier: 6.0, start_s: 20.0, end_s: 30.0 },
                },
                write_ratio: 0.3,
                patience: Patience { timeout_ms: 800.0, retries: 2, backoff_ms: 100.0, ..Patience::default() },
            }),
        ),
        node(
            "lb",
            Kind::LoadBalancer(LoadBalancer {
                policy: Policy::LeastOutstanding,
                health_checks: true,
                ..LoadBalancer::default()
            }),
        ),
        node("a", Kind::Service(Service { queue_limit: 50, ..service(20, 4.0, 0.6, 50) })),
        node(
            "b",
            Kind::Service(Service {
                patience: Patience { timeout_ms: 300.0, retries: 1, backoff_ms: 20.0, ..Patience::default() },
                ..service(20, 4.0, 0.6, 50)
            }),
        ),
        node("cache", Kind::Cache(Cache::default())),
        node("db", Kind::Database(Database { replicas: 1, connections: 8, ..Database::default() })),
        node("pay", Kind::External(External { max_concurrent: 40, error_rate: 0.05, ..External::default() })),
    ];
    let mut edges = vec![
        edge("users", "lb"),
        edge("lb", "a"),
        edge("lb", "b"),
        edge("a", "cache"),
        edge("b", "cache"),
        edge("cache", "db"),
    ];
    let pay = if queue { "q" } else { "pay" };
    edges.push(Edge { probability: 0.2, latency_ms: 2.0, ..edge("a", pay) });
    edges.push(Edge { probability: 0.2, latency_ms: 2.0, ..edge("b", pay) });
    if queue {
        nodes.push(node("q", Kind::Queue(Queue { workers: 30, max_depth: 500, ..Queue::default() })));
        edges.push(edge("q", "pay"));
    }
    let fault = |n: &str, effect, start_s, end_s| Fault { node: n.into(), effect, start_s, end_s };
    let mut faults = vec![
        fault("a", Effect::Crash, 10.0, 14.0),
        fault("db", Effect::Slow { factor: 5.0 }, 24.0, 28.0),
        fault("db", Effect::Crash, 40.0, 42.5),
        fault("pay", Effect::Crash, 45.0, 50.0),
    ];
    if queue {
        faults.push(fault("q", Effect::Crash, 47.0, 48.0));
    }
    Design { nodes, edges, faults, ..Design::default() }
}

#[test]
fn nothing_vanishes_and_nothing_is_impossible() {
    for queue in [false, true] {
        for seed in 0..40 {
            let r = simulate(&shop(queue), &RunConfig { seed, ..RunConfig::default() }).unwrap();
            let s = &r.summary;
            assert_eq!(s.offered, s.succeeded + s.failed + s.unfinished);
            assert_eq!(s.failed, s.failures.iter().map(|f| f.count).sum::<u64>());
            assert!(s.attempts >= s.offered - s.unfinished && s.attempts <= s.offered * 3 + 200);
            assert!(s.unfinished < 3000, "{}", s.unfinished);
            assert!(s.p50_ms <= s.p95_ms && s.p95_ms <= s.p99_ms && s.p99_ms <= s.max_ms);
            for n in &r.nodes {
                for p in &n.pools {
                    assert!((0.0..=1.0 + 1e-9).contains(&p.utilisation), "{} {}", n.id, p.utilisation);
                    assert!(p.utilisation_series.iter().all(|u| (0.0..=1.0 + 1e-9).contains(u)));
                    assert!(p.waiting_series.iter().all(|u| *u >= 0.0 && *u <= p.max_waiting as f64 + 1e-9));
                }
            }
            let text = serde_json::to_string(&r).unwrap();
            assert!(!text.contains("NaN") && !text.contains("inf"));
        }
    }
}

#[test]
fn same_seed_same_result_and_new_seed_new_result() {
    let run = |seed| {
        serde_json::to_string(&simulate(&shop(true), &RunConfig { seed, ..RunConfig::default() }).unwrap()).unwrap()
    };
    assert_eq!(run(5), run(5));
    assert_ne!(run(5), run(6));
}

#[test]
fn before_and_after_face_the_same_crowd() {
    let offered = |d: &Design| simulate(d, &RunConfig::default()).unwrap().series.offered_rps;
    let (a, b) = (offered(&shop(false)), offered(&shop(true)));
    let first = a.iter().zip(&b).position(|(x, y)| x != y);
    assert_eq!(first, None, "the crowds part ways in window {first:?}: {:?} vs {:?}", &a[..4], &b[..4]);
}

#[test]
fn a_caller_that_gives_up_still_costs_capacity() {
    // 100 ms of work, 50 ms of patience: every answer comes too late.
    let mut d = Design {
        nodes: vec![node("c", open(50.0)), node("s", Kind::Service(service(100, 100.0, 0.0, 0)))],
        edges: vec![edge("c", "s")],
        faults: vec![],
        ..Design::default()
    };
    if let Kind::Client(c) = &mut d.nodes[0].kind {
        c.patience.timeout_ms = 50.0
    }
    let r = simulate(&d, &RunConfig::default()).unwrap();
    assert_eq!(r.summary.succeeded, 0);
    assert!(r.summary.failures.iter().all(|f| f.reason == report::Reason::Timeout));
    // 50/s x 0.1 s = 5 slots busy, all of it wasted.
    assert!((r.nodes[1].pools[0].mean_busy - 5.0).abs() < 0.4);
    assert!(r.nodes[1].wasted > 2500);
}

#[test]
fn a_retry_storm_keeps_a_system_down_after_the_spike() {
    let d = |retries| Design {
        nodes: vec![
            node(
                "c",
                Kind::Client(Client {
                    traffic: Traffic::Open {
                        rate: 800.0,
                        shape: Shape::Spike { multiplier: 3.0, start_s: 10.0, end_s: 13.0 },
                    },
                    write_ratio: 0.0,
                    patience: Patience { timeout_ms: 200.0, retries, backoff_ms: 10.0, ..Patience::default() },
                }),
            ),
            node("s", Kind::Service(service(10, 10.0, 0.5, 2000))),
        ],
        edges: vec![edge("c", "s")],
        faults: vec![],
        ..Design::default()
    };
    let late = |r: &RunResult| r.series.succeeded_rps[80..].iter().sum::<f64>() / 40.0;
    let calm = simulate(&d(0), &RunConfig::default()).unwrap();
    let storm = simulate(&d(4), &RunConfig::default()).unwrap();
    assert!(late(&calm) > 780.0, "{}", late(&calm));
    assert!(late(&storm) < 100.0, "{}", late(&storm));
    assert_eq!(storm.bottleneck.unwrap().node, "s");
}

#[test]
fn a_crash_fails_requests_and_a_queue_keeps_its_messages() {
    let base = |mid: Node, faults| Design {
        nodes: vec![
            node("c", open(100.0)),
            mid,
            node(
                "x",
                Kind::External(External {
                    latency_ms: 5.0,
                    cv: 0.0,
                    error_rate: 0.0,
                    max_concurrent: 0,
                    ..External::default()
                }),
            ),
        ],
        edges: vec![edge("c", "m"), edge("m", "x")],
        faults,
        ..Design::default()
    };
    let down = |n: &str| vec![Fault { node: n.into(), effect: Effect::Crash, start_s: 20.0, end_s: 30.0 }];
    let r =
        simulate(&base(node("m", Kind::Service(service(50, 5.0, 0.5, 10))), down("x")), &RunConfig::default()).unwrap();
    let lost = r.summary.failed as f64;
    assert!((lost / 1000.0 - 1.0).abs() < 0.12, "about 10 s of 100/s should fail, got {lost}");
    assert_eq!(r.summary.failures[0].reason, report::Reason::Crashed);

    let q = Queue {
        workers: 20,
        work_ms: 5.0,
        max_depth: 100_000,
        patience: Patience { timeout_ms: 0.0, retries: 20, backoff_ms: 50.0, ..Patience::default() },
        cv: 0.5,
    };
    let r = simulate(&base(node("m", Kind::Queue(q.clone())), down("x")), &RunConfig::default()).unwrap();
    assert_eq!(r.summary.failed, 0);
    assert_eq!(r.nodes[1].failed, 0);
    // Everything accepted was delivered in the end.
    assert!(r.nodes[1].arrivals - r.nodes[1].completed < 25, "{:?}", (r.nodes[1].arrivals, r.nodes[1].completed));
    // Restarting the queue itself loses nothing it had accepted.
    let r = simulate(&base(node("m", Kind::Queue(q)), down("m")), &RunConfig::default()).unwrap();
    assert_eq!(
        r.nodes[1].arrivals,
        r.nodes[1].completed + r.nodes[1].failed + (r.nodes[1].arrivals - r.nodes[1].completed - r.nodes[1].failed)
    );
    assert!(r.nodes[1].arrivals - r.nodes[1].completed - r.nodes[1].failed < 10);
}

#[test]
fn the_bottleneck_is_the_cause_not_the_victim() {
    // The database is too small; the service in front fills up behind it.
    let d = Design {
        nodes: vec![
            node("c", open(500.0)),
            node("s", Kind::Service(service(40, 2.0, 0.5, 100))),
            node(
                "d",
                Kind::Database(Database { connections: 4, read_ms: 10.0, queue_limit: 20, ..Database::default() }),
            ),
        ],
        edges: vec![edge("c", "s"), edge("s", "d")],
        faults: vec![],
        ..Design::default()
    };
    let b = simulate(&d, &RunConfig::default()).unwrap().bottleneck.unwrap();
    assert_eq!((b.node.as_str(), b.saturated), ("d", true));
}

#[test]
fn a_queue_is_a_bottleneck_only_when_it_cannot_catch_up() {
    let d = |rate, max_depth| Design {
        nodes: vec![
            node(
                "c",
                Kind::Client(Client {
                    traffic: Traffic::Open {
                        rate,
                        shape: Shape::Spike { multiplier: 5.0, start_s: 10.0, end_s: 15.0 },
                    },
                    write_ratio: 0.0,
                    patience: Patience::default(),
                }),
            ),
            // 10 workers at 10 ms: 1000 messages a second.
            node("q", Kind::Queue(Queue { workers: 10, work_ms: 10.0, max_depth, ..Queue::default() })),
        ],
        edges: vec![edge("c", "q")],
        faults: vec![],
        ..Design::default()
    };
    let found = |d: &Design| simulate(d, &RunConfig::default()).unwrap().bottleneck.unwrap().saturated;
    assert!(!found(&d(400.0, 1_000_000)), "absorbs the burst and drains");
    assert!(found(&d(1100.0, 1_000_000)), "falls behind for good");
    assert!(found(&d(400.0, 500)), "overflows");
}

#[test]
fn bad_designs_are_explained_not_simulated() {
    let c = RunConfig::default();
    let no_clients = Design { nodes: vec![node("s", Kind::Service(Service::default()))], ..Design::default() };
    assert!(simulate(&no_clients, &c).unwrap_err()[0].message.contains("traffic source"));
    let mut ring = Design {
        nodes: vec![
            node("c", open(1.0)),
            node("a", Kind::Service(Service::default())),
            node("b", Kind::Service(Service::default())),
        ],
        edges: vec![edge("c", "a"), edge("a", "b"), edge("b", "a")],
        faults: vec![],
        ..Design::default()
    };
    assert!(simulate(&ring, &c).unwrap_err()[0].message.contains("loop"));
    ring.edges.pop();
    assert!(simulate(&ring, &c).is_ok());
    if let Kind::Service(s) = &mut ring.nodes[1].kind {
        s.service_ms = f64::NAN
    }
    assert!(!simulate(&ring, &c).unwrap_err().is_empty());
}

#[test]
fn the_event_limit_is_reported() {
    let r = simulate(&shop(false), &RunConfig { max_events: 10_000, ..RunConfig::default() }).unwrap();
    assert!(r.truncated && r.simulated_s < 60.0);
}
