//! Failover, caches that come back empty, and health checks that take time.

include!("common.inc");
use archsim_engine::report::Reason;

fn get<'a>(r: &'a RunResult, id: &str) -> &'a report::NodeResult {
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
fn seeded(seed: u64) -> RunConfig {
    RunConfig { seed, ..RunConfig::default() }
}

fn cached(items: u32, skew: f64) -> Design {
    Design {
        nodes: vec![
            node("c", traffic(2000.0, 0.0)),
            node("k", Kind::Cache(Cache { hit_ratio: 0.9, latency_ms: 0.0, cv: 0.0, items, skew, ..Cache::default() })),
            node("x", Kind::External(External { latency_ms: 0.0, cv: 0.0, error_rate: 0.0, ..External::default() })),
        ],
        edges: vec![edge("c", "k"), edge("k", "x")],
        faults: vec![fault("k", Effect::Crash, 5.0, 10.0)],
        ..Design::default()
    }
}

#[test]
fn a_cold_cache_refills_as_theory_says() {
    // Item n is asked for at rate r p(n), a Poisson stream of its own, so it
    // has been fetched by time t with probability 1 - exp(-r p(n) t).
    // Averaged over a window [a, b], the hit rate is therefore
    //   0.9 x sum p(n) (1 - (exp(-r p a) - exp(-r p b)) / (r p (b - a))).
    for (items, skew) in [(20_000u32, 0.8), (5_000, 1.2), (30_000, 0.0)] {
        let weight: Vec<f64> = (1..=items).map(|n| (n as f64).powf(-skew)).collect();
        let total: f64 = weight.iter().sum();
        let r = 2000.0 * 0.9;
        let exact = |a: f64, b: f64| {
            let sum: f64 = weight
                .iter()
                .map(|w| {
                    let q = r * w / total;
                    w / total * (1.0 - ((-q * a).exp() - (-q * b).exp()) / (q * (b - a)))
                })
                .sum();
            0.9 * sum
        };
        let runs: Vec<Vec<Option<f64>>> = (0..150)
            .map(|s| get(&simulate(&cached(items, skew), &seeded(s)).unwrap(), "k").hit_series.clone())
            .collect();
        // Windows of half a second; the cache is back, empty, at window 20.
        let mean = |from: usize, to: usize| {
            let v: Vec<f64> = runs.iter().flat_map(|h| h[from..to].iter().flatten().copied()).collect();
            v.iter().sum::<f64>() / v.len() as f64
        };
        near("before", mean(0, 10), 0.9, 0.01);
        for (from, to) in [(20, 21), (21, 23), (24, 30), (40, 60), (100, 120)] {
            let t = |w: usize| (w as f64 - 20.0) * 0.5;
            near(
                &format!("{items} items, skew {skew}, {}-{} s", t(from), t(to)),
                mean(from, to),
                exact(t(from), t(to)),
                0.02,
            );
        }
        assert!(runs[0][12..18].iter().all(|h| h.is_none()), "nothing is looked up while it is down");
    }
}

#[test]
fn a_cache_that_stays_warm_is_as_it_was() {
    let h = &get(&simulate(&cached(0, 0.8), &seeded(1)).unwrap(), "k").hit_series.clone();
    assert!(h.is_empty());
    // With items but no crash, nothing changes at all.
    let calm = |items| {
        let d = Design { faults: vec![], ..cached(items, 0.8) };
        serde_json::to_string(&simulate(&d, &seeded(1)).unwrap()).unwrap()
    };
    assert_eq!(calm(0), calm(10_000));
}

fn balanced(check_every_s: f64, fail_after: u32, pass_after: u32) -> Design {
    Design {
        nodes: vec![
            node("c", traffic(200.0, 0.0)),
            node(
                "lb",
                Kind::LoadBalancer(LoadBalancer { check_every_s, fail_after, pass_after, ..LoadBalancer::default() }),
            ),
            node("a", Kind::Service(service(100, 5.0, 0.5, 100))),
            node("b", Kind::Service(service(100, 5.0, 0.5, 100))),
        ],
        edges: vec![edge("c", "lb"), edge("lb", "a"), edge("lb", "b")],
        faults: vec![fault("a", Effect::Crash, 20.0, 40.0)],
        ..Design::default()
    }
}

#[test]
fn health_checks_notice_after_the_right_time() {
    // The first check after the crash comes after half an interval on
    // average, and each further one after a whole interval.
    for (every, fails) in [(2.0, 3u32), (4.0, 1), (1.0, 5)] {
        let mut lost = 0.0;
        let n = 300;
        for seed in 0..n {
            let r = simulate(&balanced(every, fails, 1), &seeded(seed)).unwrap();
            lost += r.summary.failed as f64;
            assert_eq!(r.summary.failures.iter().filter(|f| f.reason != Reason::Crashed).count(), 0);
            // Everything lost was sent there by the load balancer, except
            // the few requests the service had in hand.
            assert!(get(&r, "lb").misrouted <= r.summary.failed);
            assert!(r.summary.failed - get(&r, "lb").misrouted < 8);
        }
        // Half of 200 a second goes to the dead one, plus what it had in hand
        // (100/s x 5 ms).
        let noticed = every * (fails as f64 - 0.5);
        near(&format!("{fails} checks every {every} s"), lost / n as f64, 100.0 * noticed + 0.5, 0.02);
    }
    let at_once = simulate(&balanced(0.0, 3, 1), &seeded(1)).unwrap();
    assert!(at_once.summary.failed < 8);
    assert_eq!(get(&at_once, "lb").misrouted, 0);
}

#[test]
fn a_recovered_target_waits_for_its_checks() {
    let mut idle = 0.0;
    for seed in 0..200 {
        let r = simulate(&balanced(2.0, 1, 3), &seeded(seed)).unwrap();
        // Arrivals at `a` between its return and the end of the run.
        let back: f64 = get(&r, "a").arrivals_series[80..].iter().sum::<f64>() * r.window_s;
        idle += 20.0 - back / 100.0;
    }
    near("idle after its return", idle / 200.0, 5.0, 0.05);
}

#[test]
fn when_every_target_fails_all_are_tried() {
    let mut d = balanced(1.0, 1, 5);
    d.faults.push(fault("b", Effect::Crash, 20.0, 30.0));
    let r = simulate(&d, &seeded(1)).unwrap();
    // `b` is back at 30 s but passes its fifth check only at about 35 s.
    // Until then both are tried in turn, so half the requests get through.
    let ok = &r.series.succeeded_rps;
    let mean = |a: usize, b: usize| ok[a..b].iter().sum::<f64>() / (b - a) as f64;
    assert_eq!(mean(44, 60), 0.0);
    near("half gets through", mean(61, 67), 100.0, 0.15);
    near("all gets through", mean(72, 79), 200.0, 0.1);
}

#[test]
fn a_dead_zone_costs_its_share_until_noticed() {
    let mut lost = 0.0;
    for seed in 0..200 {
        let d = Design {
            nodes: vec![
                node("c", traffic(200.0, 0.0)),
                node(
                    "lb",
                    Kind::LoadBalancer(LoadBalancer { check_every_s: 4.0, fail_after: 2, ..LoadBalancer::default() }),
                ),
                node("s", Kind::Service(Service { instances: 4, ..service(50, 5.0, 0.5, 100) })),
            ],
            edges: vec![edge("c", "lb"), edge("lb", "s")],
            faults: vec![fault("s", Effect::Lose { share: 0.25 }, 20.0, 40.0)],
            ..Design::default()
        };
        lost += simulate(&d, &seeded(seed)).unwrap().summary.failed as f64;
    }
    // A quarter of 200 a second for 1.5 checks, and a quarter of one in hand.
    near("lost", lost / 200.0, 50.0 * 6.0 + 0.25, 0.03);
}

fn store(replicas: u32, failover: bool, lag_ms: f64) -> Design {
    Design {
        nodes: vec![
            node("c", traffic(400.0, 0.25)),
            node(
                "d",
                Kind::Database(Database {
                    replicas,
                    failover,
                    failover_s: 8.0,
                    lag_ms,
                    connections: 10,
                    read_ms: 5.0,
                    write_ms: 5.0,
                    ..Database::default()
                }),
            ),
        ],
        edges: vec![edge("c", "d")],
        faults: vec![fault("d", Effect::Primary, 20.0, 45.0)],
        ..Design::default()
    }
}

#[test]
fn writes_stop_until_a_replica_takes_over() {
    let mean = |v: &[f64], a: f64, b: f64| {
        let (a, b) = ((a * 2.0) as usize, (b * 2.0) as usize);
        v[a..b].iter().sum::<f64>() / (b - a) as f64
    };
    let r = simulate(&store(2, true, 0.0), &seeded(3)).unwrap();
    let failed = &r.series.failed_rps;
    // A quarter of the traffic writes; reads never notice.
    near("writes fail", mean(failed, 20.5, 27.5), 100.0, 0.1);
    assert_eq!(mean(failed, 0.0, 20.0) + mean(failed, 28.5, 60.0), 0.0);
    let d = get(&r, "d");
    assert_eq!(d.no_primary_series.iter().filter(|x| **x).count(), 16);
    assert!(d.no_primary_series[40] && d.no_primary_series[55] && !d.no_primary_series[56]);
    // 300 reads a second of 5 ms keep 1.5 of 20 slots busy, then of 10
    // while one replica stands in, then of 20 again.
    let busy = &d.pools[1].utilisation_series;
    near("two replicas", mean(busy, 5.0, 28.0), 0.075, 0.05);
    near("one replica", mean(busy, 28.5, 45.0), 0.15, 0.05);
    near("two again", mean(busy, 45.5, 60.0), 0.075, 0.06);

    // The only replica takes over and answers reads as well.
    let one = simulate(&store(1, true, 0.0), &seeded(3)).unwrap();
    assert_eq!(mean(&one.series.failed_rps, 28.5, 60.0), 0.0);
    near("everything on one machine", mean(&get(&one, "d").pools[0].utilisation_series, 28.5, 45.0), 0.2, 0.05);
    near("reads are shared again", mean(&get(&one, "d").pools[0].utilisation_series, 45.5, 60.0), 0.05, 0.1);

    // Without failover, writes wait for the old primary.
    for d in [store(2, false, 0.0), store(2, true, 0.0)] {
        let long = d.nodes.iter().any(|n| matches!(&n.kind, Kind::Database(d) if !d.failover));
        let f = simulate(&d, &seeded(3)).unwrap().series.failed_rps;
        assert_eq!(mean(&f, 30.0, 44.5) > 0.0, long);
        assert_eq!(mean(&f, 45.5, 60.0), 0.0);
    }
    // Without a replica, nothing works meanwhile.
    let none = simulate(&store(0, true, 0.0), &seeded(3)).unwrap();
    near("all of it fails", mean(&none.series.failed_rps, 20.5, 44.5), 400.0, 0.05);
}

#[test]
fn a_quick_return_cancels_the_failover() {
    let mut d = store(2, true, 500.0);
    d.faults[0].end_s = 25.0;
    let r = simulate(&d, &seeded(3)).unwrap();
    let n = get(&r, "d");
    assert_eq!(n.no_primary_series.iter().filter(|x| **x).count(), 10);
    assert_eq!(n.lost_writes, 0, "the old primary still has them");
    assert_eq!(n.pools[1].slots, Some(20));
}

#[test]
fn failover_loses_the_writes_that_had_not_arrived() {
    let mut lost = 0;
    for seed in 0..1500 {
        lost += get(&simulate(&store(2, true, 200.0), &RunConfig { duration_s: 30.0, ..seeded(seed) }).unwrap(), "d")
            .lost_writes;
    }
    // 100 writes a second, 200 ms behind.
    near("lost writes", lost as f64 / 1500.0, 20.0, 0.02);
    assert_eq!(get(&simulate(&store(2, true, 0.0), &seeded(1)).unwrap(), "d").lost_writes, 0);
}

#[test]
fn only_databases_have_a_primary() {
    let mut d = store(1, true, 0.0);
    d.faults[0].node = "c".into();
    assert!(simulate(&d, &seeded(1)).is_err());
    let mut d = balanced(1.0, 1, 1);
    d.faults[0].effect = Effect::Primary;
    assert!(simulate(&d, &seeded(1)).is_err());
}

fn on_cores(cores: f64, connections: u32, rate: f64, write_ratio: f64) -> RunResult {
    let d = Design {
        nodes: vec![
            node("c", traffic(rate, write_ratio)),
            node(
                "db",
                Kind::Database(Database {
                    connections,
                    cores,
                    read_ms: 5.0,
                    write_ms: 2.4,
                    cv: 0.3,
                    write_cpu: 0.06,
                    queue_limit: 100,
                    ..Database::default()
                }),
            ),
        ],
        edges: vec![edge("c", "db")],
        ..Design::default()
    };
    simulate(&d, &seeded(1)).unwrap()
}

/// As measured with PostgreSQL held to two cores: 2 queries at once and 20 at
/// once finish the same number a second. See validation/postgres.py.
#[test]
fn more_connections_do_not_make_a_processor_faster() {
    let few = on_cores(2.0, 2, 900.0, 0.0).summary.goodput_rps;
    let many = on_cores(2.0, 20, 900.0, 0.0).summary.goodput_rps;
    near("2 connections", few, 400.0, 0.03);
    near("20 connections", many, 400.0, 0.03);
    assert!(on_cores(0.0, 20, 900.0, 0.0).summary.success_rate == Some(1.0), "no limit was asked for");
}

/// The result says that it was the processor, though connections were free.
#[test]
fn a_full_processor_is_named_as_the_limit() {
    let r = on_cores(2.0, 1000, 500.0, 0.0);
    let b = r.bottleneck.clone().unwrap();
    assert!(b.processor && b.saturated, "{b:?}");
    let p = &get(&r, "db").pools[0];
    assert!(p.processor.unwrap() > 0.98, "{:?}", p.processor);
    // Also when every connection is taken, as that is only the consequence.
    assert!(on_cores(2.0, 20, 900.0, 0.0).bottleneck.unwrap().processor);
    let calm = on_cores(2.0, 20, 100.0, 0.0);
    near("processor used", get(&calm, "db").pools[0].processor.unwrap(), 0.25, 0.05);
    assert!(!calm.bottleneck.unwrap().saturated);
}

/// 16 slots a pod but one core: at 70% processor hardly two slots are busy.
/// Autoscaling on slots alone would never notice.
#[test]
fn autoscaling_follows_the_processor() {
    let s = Service {
        instances: 2,
        max_instances: 20,
        concurrency: 16,
        service_ms: 10.0,
        cores: 1.0,
        scale_target: 0.5,
        start_s: 5.0,
        queue_limit: 1000,
        ..Service::default()
    };
    let d = Design {
        nodes: vec![node("c", traffic(400.0, 0.0)), node("s", Kind::Service(s))],
        edges: vec![edge("c", "s")],
        ..Design::default()
    };
    let r = simulate(&d, &RunConfig { seed: 1, duration_s: 300.0, warmup_s: 120.0, max_events: u64::MAX }).unwrap();
    // 4 cores of work at 50% each: 8 pods, give or take the 10% tolerance.
    let pods = get(&r, "s").mean_instances.unwrap();
    assert!((7.0..=10.0).contains(&pods), "{pods}");
    assert_eq!(r.summary.success_rate, Some(1.0));
}

/// Writes that wait for the disk go on side by side.
#[test]
fn writes_mostly_wait_for_the_disk() {
    let r = on_cores(2.0, 20, 2000.0, 1.0);
    assert_eq!(r.summary.success_rate, Some(1.0));
    near("processor used by writes", get(&r, "db").pools[0].processor.unwrap(), 2000.0 * 0.0024 * 0.06 / 2.0, 0.06);
}

/// A thousand easy requests must not hide ten that all fail.
#[test]
fn each_client_is_counted_by_itself() {
    let d = Design {
        nodes: vec![
            node("many", traffic(1000.0, 0.0)),
            node("few", traffic(10.0, 0.0)),
            node("ok", Kind::External(External { latency_ms: 5.0, error_rate: 0.0, ..External::default() })),
            node("bad", Kind::External(External { latency_ms: 50.0, error_rate: 1.0, ..External::default() })),
        ],
        edges: vec![edge("many", "ok"), edge("few", "bad")],
        ..Design::default()
    };
    let study = simulate_many(&d, &seeded(1), 3).unwrap();
    let r = &study.first;
    assert!(r.summary.success_rate.unwrap() > 0.98, "looks fine as a whole");
    let ids: Vec<_> = r.sources.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["many", "few"]);
    let (many, few) = (&r.sources[0].summary, &r.sources[1].summary);
    assert_eq!((many.success_rate, few.success_rate), (Some(1.0), Some(0.0)));
    assert!(many.failures.is_empty() && few.failures[0].node == "bad");
    assert_eq!(few.p99_ms, None);
    // Together they are everyone, in the totals and in every window.
    let sum = |f: fn(&report::Summary) -> u64| f(many) + f(few);
    assert_eq!(sum(|s| s.offered), r.summary.offered);
    assert_eq!(sum(|s| s.succeeded), r.summary.succeeded);
    assert_eq!(sum(|s| s.failed), r.summary.failed);
    assert_eq!(sum(|s| s.attempts), r.summary.attempts);
    for w in 0..r.series.offered_rps.len() {
        let parts: f64 = r.sources.iter().map(|s| s.series.failed_rps[w]).sum();
        near("failures in a window", parts + 1.0, r.series.failed_rps[w] + 1.0, 1e-9);
    }
    assert_eq!(study.sources[1].success_rate.as_ref().unwrap().high, 0.0);
    assert!(study.sources[1].failed > few.failed, "all runs together");
    // One client needs no second list.
    let one = Design {
        nodes: d.nodes[..].iter().filter(|n| n.id != "few").cloned().collect(),
        edges: vec![edge("many", "ok")],
        ..Design::default()
    };
    let one = simulate_many(&one, &seeded(1), 2).unwrap();
    assert!(one.sources.is_empty() && one.first.sources.is_empty());
}

/// The same cases are in web/src/groups.test.ts.
#[test]
fn a_small_group_needs_more_than_bad_luck() {
    use report::too_many;
    for (failed, total, allowed, expected) in [
        (0, 0, 0.01, false),
        (1, 20, 0.01, false),
        (3, 3, 0.01, true),
        (3, 150, 0.01, false),
        (5, 150, 0.01, true),
        (1, 1000, 0.0, true),
        (1100, 100_000, 0.01, true),
        (1010, 100_000, 0.01, false),
        (900, 100_000, 0.01, false),
        (100_000, 100_000, 0.01, true),
    ] {
        assert_eq!(too_many(failed, total, allowed), expected, "{failed} of {total}");
    }
}
