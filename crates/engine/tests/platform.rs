//! DNS, functions, streams, stores, clusters, releases and boxes, checked
//! against formulas or the documented rules they follow.

include!("common.inc");
use archsim_engine::report::{NodeResult, Reason, What};

fn get<'a>(r: &'a RunResult, id: &str) -> &'a NodeResult {
    r.nodes.iter().find(|n| n.id == id).unwrap()
}
fn near(what: &str, got: f64, want: f64, tol: f64) {
    println!("{what}: want {want:.4}, got {got:.4}");
    assert!((got / want - 1.0).abs() < tol, "{what}: want {want}, got {got}");
}
fn traffic(rate: f64, write_ratio: f64) -> Kind {
    Kind::Client(Client {
        traffic: Traffic::Open { rate, shape: Shape::Steady },
        write_ratio,
        patience: Patience::default(),
    })
}
fn fault(n: &str, effect: Effect, start_s: f64, end_s: f64) -> Fault {
    Fault { node: n.into(), effect, start_s, end_s }
}
fn cfg(seed: u64, duration_s: f64) -> RunConfig {
    RunConfig { seed, duration_s, warmup_s: 0.0, ..RunConfig::default() }
}
fn instant() -> Kind {
    Kind::External(External { latency_ms: 0.0, cv: 0.0, error_rate: 0.0, ..External::default() })
}
fn mean(v: &[f64], r: &RunResult, a: f64, b: f64) -> f64 {
    let w = |s: f64| (s / r.window_s).round() as usize;
    v[w(a)..w(b)].iter().sum::<f64>() / (w(b) - w(a)) as f64
}
fn when(r: &RunResult, what: What) -> f64 {
    r.happenings.iter().find(|h| h.what == what).unwrap_or_else(|| panic!("{what:?} never happened")).at_s
}
/// Share of arrivals refused when `a` Erlangs meet `c` slots without a line.
fn erlang_b(a: f64, c: u32) -> f64 {
    (1..=c).fold(1.0, |b, n| a * b / (n as f64 + a * b))
}
/// 2,000 requests a second and one part, with nothing else in the way.
fn alone(rate: f64, writes: f64, kind: Kind) -> Design {
    Design {
        nodes: vec![node("c", traffic(rate, writes)), node("x", kind)],
        edges: vec![edge("c", "x")],
        ..Design::default()
    }
}

fn two_regions(policy: Policy) -> Design {
    Design {
        nodes: vec![
            node("c", traffic(500.0, 0.0)),
            node(
                "dns",
                Kind::Dns(Dns {
                    policy,
                    resolvers: 100,
                    ttl_s: 20.0,
                    check_every_s: 4.0,
                    fail_after: 2,
                    ..Dns::default()
                }),
            ),
            node("a", instant()),
            node("b", instant()),
        ],
        edges: vec![edge("c", "dns"), edge("dns", "a"), edge("dns", "b")],
        ..Design::default()
    }
}

#[test]
fn dns_failover_waits_for_checks_and_for_old_answers() {
    // The checks take (2 - 1/2) x 4 s on average. After that, old answers run
    // out evenly over 20 s, so half of the traffic of those 20 s is lost too.
    let n = 150;
    let mut lost = 0.0;
    for seed in 0..n {
        let mut d = two_regions(Policy::Failover);
        d.faults = vec![fault("a", Effect::Crash, 30.0, 200.0)];
        let r = simulate(&d, &cfg(seed, 80.0)).unwrap();
        lost += r.summary.failed as f64;
        assert_eq!(mean(&get(&r, "b").arrivals_series, &r, 0.0, 28.0), 0.0, "the first target takes everything");
    }
    near("lost requests", lost / n as f64, 500.0 * (6.0 + 10.0), 0.02);
}

#[test]
fn a_dns_outage_hurts_only_as_answers_run_out() {
    let mut d = two_regions(Policy::RoundRobin);
    d.faults = vec![fault("dns", Effect::Crash, 30.0, 40.0)];
    let mut lost = 0.0;
    for seed in 0..150 {
        lost += simulate(&d, &cfg(seed, 60.0)).unwrap().summary.failed as f64;
    }
    // Each of the 100 resolvers is asked 5 times a second, so it sits 0.2 s
    // without an answer after every 20 s with one. When the outage starts,
    // 0.2 of 20.2 s are such gaps, and t seconds later (0.2 + t) of 20.2.
    near("short outage", lost / 150.0, 500.0 * (0.2 * 10.0 + 50.0) / 20.2, 0.03);
}

#[test]
fn weights_share_requests() {
    let mut d = two_regions(Policy::Weighted);
    d.nodes[1] = node("dns", Kind::LoadBalancer(LoadBalancer { policy: Policy::Weighted, ..LoadBalancer::default() }));
    d.edges[1].probability = 0.9;
    d.edges[2].probability = 0.1;
    let r = simulate(&d, &cfg(1, 200.0)).unwrap();
    near("a tenth", get(&r, "b").arrivals as f64 / r.summary.offered as f64, 0.1, 0.03);
}

#[test]
fn functions_refuse_as_erlang_says() {
    // One request per copy and no line is the Erlang loss system.
    let f = Function {
        max_copies: 10,
        service_ms: 100.0,
        cold_ms: 0.0,
        cv: 0.8,
        patience: Patience::default(),
        ..Function::default()
    };
    let r = simulate(&alone(80.0, 0.0, Kind::Function(f)), &cfg(2, 3000.0)).unwrap();
    near("refused", 1.0 - r.summary.success_rate.unwrap(), erlang_b(8.0, 10), 0.03);
    assert_eq!(r.summary.failures[0].reason, Reason::Overloaded);
}

#[test]
fn rare_requests_find_cold_functions() {
    // The only copy is gone when the gap to the next request is over 5 s.
    let f =
        Function { service_ms: 0.0, cold_ms: 1.0, keep_s: 5.0, patience: Patience::default(), ..Function::default() };
    let r = simulate(&alone(0.2, 0.0, Kind::Function(f.clone())), &cfg(3, 80_000.0)).unwrap();
    let n = get(&r, "x");
    near("cold share", n.cold as f64 / n.arrivals as f64, (-0.2f64 * 5.001).exp(), 0.03);
    assert_eq!(r.summary.max_ms, Some(1.0));
    let warm = simulate(&alone(0.2, 0.0, Kind::Function(Function { ready: 1, ..f })), &cfg(3, 80_000.0)).unwrap();
    assert!((get(&warm, "x").cold as f64) < n.cold as f64 * 0.2, "a copy kept ready takes most of them");
}

#[test]
fn functions_grow_no_faster_than_allowed() {
    // Work that never ends within the run: every request needs a new copy.
    let f = Function {
        max_copies: 100_000,
        service_ms: 1e6,
        cv: 0.0,
        patience: Patience::default(),
        ..Function::default()
    };
    let r = simulate(&alone(5000.0, 0.0, Kind::Function(f)), &cfg(4, 20.0)).unwrap();
    near("copies after 20 s", get(&r, "x").cold as f64, 1000.0 + 100.0 * 20.0, 0.01);
    assert_eq!(r.summary.failures[0].reason, Reason::Limited);
}

fn stream(partitions: u32, consumers: u32, hot: f64) -> Kind {
    Kind::Stream(Stream {
        partitions,
        consumers,
        hot,
        work_ms: 10.0,
        cv: 1.0,
        patience: Patience::default(),
        ..Stream::default()
    })
}

#[test]
fn more_consumers_than_partitions_do_nothing() {
    let run = |c| simulate(&alone(300.0, 1.0, stream(4, c, 0.0)), &cfg(5, 60.0)).unwrap();
    assert_eq!(run(4), run(50));
    assert_ne!(run(4), run(3));
}

#[test]
fn each_consumer_is_a_line_of_its_own() {
    // 240/s over 4 consumers of 100/s each: M/M/1 at 60%, waiting
    // 0.6 x 10 ms / 0.4 = 15 ms. One shared line would wait far less.
    let r = simulate(&alone(240.0, 1.0, stream(8, 4, 0.0)), &cfg(6, 4000.0)).unwrap();
    for p in &get(&r, "x").pools {
        near(&p.name, p.mean_wait_ms.unwrap(), 15.0, 0.05);
        near(&p.name, p.utilisation, 0.6, 0.03);
    }
    // Half of all messages have the same key: one consumer gets
    // 0.5 + 0.5 / 4 of them and falls behind, the others are nearly idle.
    let r = simulate(&alone(200.0, 1.0, stream(4, 4, 0.5)), &cfg(6, 100.0)).unwrap();
    let p = &get(&r, "x").pools;
    assert_eq!((p[0].name.as_str(), p[1].name.as_str()), ("busiest consumer", "other consumers"));
    assert!(p[0].utilisation > 0.97);
    near("the others", p[1].utilisation, 200.0 * 0.125 / 100.0, 0.1);
    near("left over", *p[0].waiting_series.last().unwrap(), 25.0 * 100.0, 0.2);
    let b = r.bottleneck.unwrap();
    assert!(b.saturated && b.pool == "busiest consumer");
}

#[test]
fn a_hot_partition_hits_its_limit_alone() {
    let store =
        |hot| Kind::Store(Store { partitions: 10, read_limit: 300.0, write_limit: 0.0, hot, ..Store::default() });
    let even = simulate(&alone(2000.0, 0.0, store(0.0)), &cfg(7, 200.0)).unwrap();
    assert_eq!(even.summary.failed, 0);
    // The busiest one is asked for 2000 x (0.3 + 0.07) = 740 and gives 300.
    let hot = simulate(&alone(2000.0, 0.0, store(0.3)), &cfg(7, 200.0)).unwrap();
    near("refused", hot.summary.failed as f64 / 200.0, 440.0, 0.02);
    assert_eq!(hot.summary.failures[0].reason, Reason::Limited);
}

#[test]
fn a_limit_on_calls_is_an_erlang_loss_system() {
    let mut d = alone(
        80.0,
        0.0,
        Kind::External(External { latency_ms: 100.0, cv: 0.7, error_rate: 0.0, ..External::default() }),
    );
    d.edges[0].limit = 10;
    let r = simulate(&d, &cfg(8, 3000.0)).unwrap();
    near("held back", r.edges[0].full as f64 / r.summary.offered as f64, erlang_b(8.0, 10), 0.03);
    assert_eq!(r.summary.failures[0].reason, Reason::Full);
}

#[test]
fn cut_and_slow_connections() {
    let mut d = alone(100.0, 0.0, instant());
    let Kind::Client(c) = &mut d.nodes[0].kind else { unreachable!() };
    c.patience.timeout_ms = 500.0;
    d.faults = vec![fault("c-x", Effect::Cut, 10.0, 20.0), fault("c-x", Effect::Delay { ms: 40.0 }, 30.0, 40.0)];
    let r = simulate(&d, &cfg(9, 60.0)).unwrap();
    near("lost", r.summary.failed as f64, 1000.0, 0.1);
    assert!(r.summary.failures.iter().all(|f| f.reason == Reason::Timeout));
    assert_eq!(r.series.p50_ms[70], Some(80.0));
    assert_eq!(r.series.p50_ms[90], Some(0.0));
    // A caller without a timeout gives up after a minute, and is not stuck.
    let mut d = alone(100.0, 0.0, instant());
    d.faults = vec![fault("c-x", Effect::Cut, 10.0, 20.0)];
    let r = simulate(&d, &cfg(9, 120.0)).unwrap();
    assert_eq!(r.summary.unfinished, 0);
    near("lost", r.summary.failed as f64, 1000.0, 0.1);
}

#[test]
fn a_box_goes_down_like_everything_in_it() {
    let zone = |id: &str, inside: Option<&str>| Group {
        id: id.into(),
        name: id.into(),
        kind: GroupKind::Zone,
        group: inside.map(String::from),
        config: Cluster::default(),
    };
    let mut d = two_regions(Policy::Failover);
    d.groups = vec![zone("region", None), zone("zone", Some("region"))];
    d.nodes[2].group = Some("zone".into());
    d.nodes[3].group = Some("region".into());
    let both = |ids: &[&str]| {
        let faults = ids.iter().map(|n| fault(n, Effect::Crash, 10.0, 30.0)).collect();
        simulate(&Design { faults, ..d.clone() }, &cfg(1, 60.0)).unwrap()
    };
    assert_eq!(both(&["region"]), both(&["a", "b"]));
    assert_eq!(both(&["zone"]), both(&["a"]));
    d.groups[0].group = Some("zone".into());
    assert!(simulate(&d, &cfg(1, 60.0)).is_err(), "boxes cannot contain each other");
}

fn cluster(instances: u32, config: Cluster, more: Service) -> Design {
    let mut d =
        alone(200.0, 0.0, Kind::Service(Service { instances, cpu: 1.0, start_s: 5.0, ..service(4, 5.0, 0.5, 1000) }));
    if let Kind::Service(s) = &mut d.nodes[1].kind {
        (s.max_instances, s.scale_target, s.service_ms) = (more.max_instances, more.scale_target, more.service_ms);
    }
    d.nodes[1].group = Some("k8s".into());
    d.groups = vec![Group { id: "k8s".into(), name: "Cluster".into(), kind: GroupKind::Cluster, group: None, config }];
    d
}
fn small() -> Service {
    Service { service_ms: 5.0, max_instances: 0, ..Service::default() }
}

#[test]
fn pods_wait_for_room_and_machines_are_added() {
    let config = Cluster { machines: 3, cpu: 4.0, machine_start_s: 25.0, ..Cluster::default() };
    let r = simulate(&cluster(15, config.clone(), small()), &cfg(1, 60.0)).unwrap();
    assert!(get(&r, "x").instances_series.iter().all(|&n| (n - 12.0).abs() < 1e-9));
    assert!(r.groups[0].waiting_series.iter().all(|&n| (n - 3.0).abs() < 1e-9));
    assert!(r.groups[0].used_series.iter().all(|&n| (n - 1.0).abs() < 1e-9));
    // Looked at 10 s, there at 35 s, pods running at 40 s.
    let r = simulate(&cluster(15, Cluster { max_machines: 9, ..config }, small()), &cfg(1, 60.0)).unwrap();
    assert_eq!((when(&r, What::MachineOrdered), when(&r, What::MachineAdded)), (10.0, 35.0));
    assert_eq!(mean(&get(&r, "x").instances_series, &r, 0.0, 40.0).round(), 12.0);
    assert_eq!(mean(&get(&r, "x").instances_series, &r, 40.0, 60.0).round(), 15.0);
    assert!((r.groups[0].machines_series[119] - 4.0).abs() < 1e-9, "one machine is enough for three pods");
}

#[test]
fn a_dead_machine_is_noticed_then_replaced() {
    let config = Cluster { machines: 4, cpu: 4.0, notice_s: 10.0, replace_s: 15.0, ..Cluster::default() };
    let mut lost = 0.0;
    for seed in 0..100 {
        let mut d = cluster(8, config.clone(), small());
        d.faults = vec![fault("k8s", Effect::Machines { count: 1 }, 20.0, 90.0)];
        let r = simulate(&d, &cfg(seed, 120.0)).unwrap();
        lost += r.summary.failed as f64;
        let n = &get(&r, "x").instances_series;
        assert_eq!(
            [mean(n, &r, 0.0, 20.0), mean(n, &r, 20.0, 50.0), mean(n, &r, 50.0, 120.0)].map(f64::round),
            [8.0, 6.0, 8.0]
        );
        assert_eq!((when(&r, What::MachineNoticed), when(&r, What::PodsReplaced)), (30.0, 45.0));
    }
    // Two of eight pods for ten seconds, and a quarter of one in progress.
    near("lost", lost / 100.0, 200.0 * 0.25 * 10.0 + 0.25, 0.02);
    // Back before anyone replaced its pods: they start again where they were.
    let mut d = cluster(8, config, small());
    d.faults = vec![fault("k8s", Effect::Machines { count: 1 }, 20.0, 35.0)];
    let r = simulate(&d, &cfg(1, 120.0)).unwrap();
    assert!(r.happenings.iter().all(|h| h.what != What::PodsReplaced));
    assert_eq!(mean(&get(&r, "x").instances_series, &r, 40.0, 120.0).round(), 8.0);
}

#[test]
fn autoscaling_fills_the_cluster_and_asks_for_machines() {
    let config = Cluster { machines: 1, max_machines: 3, cpu: 4.0, machine_start_s: 20.0, ..Cluster::default() };
    // 200/s x 80 ms = 16 busy; at 50% of 4 slots that needs 8 pods.
    let want = Service { service_ms: 80.0, max_instances: 20, scale_target: 0.5, ..Service::default() };
    let r = simulate(&cluster(3, config, want), &cfg(1, 300.0)).unwrap();
    assert!(when(&r, What::ScaledUp) < when(&r, What::NoRoom) + 1e-9);
    assert!(when(&r, What::NoRoom) < when(&r, What::MachineAdded));
    let end = mean(&get(&r, "x").instances_series, &r, 280.0, 300.0);
    assert!((8.0..=12.0).contains(&end), "{end}");
}

#[test]
fn a_release_keeps_three_quarters_running() {
    for inside in [true, false] {
        let mut d = cluster(8, Cluster { machines: 4, ..Cluster::default() }, small());
        if !inside {
            d.nodes[1].group = None;
        }
        d.faults = vec![fault("x", Effect::Release { errors: 0.0 }, 20.0, 40.0)];
        let r = simulate(&d, &cfg(1, 120.0)).unwrap();
        assert_eq!(r.summary.failed, 0, "nobody notices a good release");
        // Four new pods are ready after 5 s, the other four after 10 s.
        let n = &get(&r, "x").instances_series;
        assert_eq!(
            [mean(n, &r, 0.0, 20.0), mean(n, &r, 20.0, 30.0), mean(n, &r, 30.0, 120.0)].map(f64::round),
            [8.0, 6.0, 8.0]
        );
        assert_eq!((when(&r, What::ReleaseBegan), when(&r, What::ReleaseDone)), (20.0, 30.0));
        assert!(r.happenings.iter().all(|h| h.what != What::RollbackBegan));
    }
}

#[test]
fn a_bad_release_fails_its_share_until_rolled_back() {
    let mut d = cluster(8, Cluster { machines: 4, ..Cluster::default() }, small());
    d.faults = vec![fault("x", Effect::Release { errors: 0.5 }, 20.0, 60.0)];
    let mut failed = [0.0; 4];
    for seed in 0..30 {
        let r = simulate(&d, &cfg(seed, 120.0)).unwrap();
        for (at, (a, b)) in [(20.0, 25.0), (25.0, 30.0), (30.0, 60.0), (70.0, 120.0)].into_iter().enumerate() {
            failed[at] += mean(&r.series.failed_rps, &r, a, b) / 30.0;
        }
        assert_eq!((when(&r, What::RollbackBegan), when(&r, What::RollbackDone)), (60.0, 70.0));
    }
    assert_eq!((failed[0], failed[3]), (0.0, 0.0));
    near("4 of 6 are new", failed[1], 200.0 * 0.5 * 4.0 / 6.0, 0.05);
    near("all are new", failed[2], 100.0, 0.02);
}

#[test]
fn bursts_and_waves() {
    let rate = |shape| {
        let mut d = alone(200.0, 0.0, instant());
        let Kind::Client(c) = &mut d.nodes[0].kind else { unreachable!() };
        c.traffic = Traffic::Open { rate: 200.0, shape };
        simulate(&d, &cfg(1, 600.0)).unwrap()
    };
    // 10 of every 60 seconds are five times as busy.
    let r = rate(Shape::Pulse { multiplier: 5.0, every_s: 60.0, for_s: 10.0 });
    near("bursts", r.summary.offered_rps, 200.0 * (50.0 + 10.0 * 5.0) / 60.0, 0.02);
    near("in one", mean(&r.series.offered_rps, &r, 120.0, 130.0), 1000.0, 0.03);
    let r = rate(Shape::Wave { low: 0.2, period_s: 600.0 });
    near("waves", r.summary.offered_rps, 200.0 * 0.6, 0.02);
    near("top", mean(&r.series.offered_rps, &r, 290.0, 310.0), 200.0, 0.05);
}
