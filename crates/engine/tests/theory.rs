//! The engine against exact queueing theory.
//!
//! Markovian cases are checked against the steady state solved numerically
//! from the balance equations (rate up = rate down between neighbouring
//! states), not against a formula typed from memory. Two published formulas
//! are used on top: Erlang B's recursion, and Pollaczek-Khinchine for
//! general service times. Each case averages independent seeds and must land
//! within 5 standard errors of the exact value AND within a fixed tolerance,
//! so neither noise nor a loose bound can hide a mistake.

include!("common.inc");

const NEVER: u32 = u32::MAX;

/// Steady state of a birth-death chain.
fn steady(n: usize, up: impl Fn(usize) -> f64, down: impl Fn(usize) -> f64) -> Vec<f64> {
    let mut p = vec![1.0f64];
    for i in 1..=n {
        p.push(p[i - 1] * up(i - 1) / down(i));
    }
    let sum: f64 = p.iter().sum();
    p.iter().map(|x| x / sum).collect()
}

fn runs(d: &Design, seconds: f64, n: u64) -> Vec<RunResult> {
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..n)
            .map(|i| {
                s.spawn(move || {
                    let c = RunConfig {
                        seed: 100 + i,
                        duration_s: seconds,
                        warmup_s: seconds * 0.05,
                        max_events: u64::MAX,
                    };
                    simulate(d, &c).unwrap()
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

fn agree(what: &str, rs: &[RunResult], tol: f64, exact: f64, f: impl Fn(&RunResult) -> f64) {
    let v: Vec<f64> = rs.iter().map(f).collect();
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let se = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0) / n).sqrt();
    println!(
        "{what:<46} exact {exact:>10.4}  simulated {mean:>10.4}  off {:>6.2}%  {:>5.1} se",
        100.0 * (mean / exact - 1.0),
        (mean - exact) / se
    );
    assert!((mean / exact - 1.0).abs() < tol, "{what}: exact {exact}, simulated {mean}");
    assert!((mean - exact).abs() < 5.0 * se + 1e-9, "{what}: exact {exact}, simulated {mean} +/- {se}");
}

fn single(rate: f64, s: Service) -> Design {
    Design {
        nodes: vec![node("c", open(rate)), node("s", Kind::Service(s))],
        edges: vec![edge("c", "s")],
        faults: vec![],
        ..Design::default()
    }
}
fn pool(r: &RunResult, id: &str) -> archsim_engine::report::PoolResult {
    r.nodes.iter().find(|n| n.id == id).unwrap().pools[0].clone()
}

#[test]
fn one_server_mm1() {
    // 70 requests/s, 10 ms each: 70% busy.
    let rs = runs(&single(70.0, service(1, 10.0, 1.0, NEVER)), 40_000.0, 10);
    let (l, m) = (0.07, 0.1); // per ms
    agree("M/M/1 mean response", &rs, 0.01, 1.0 / (m - l), |r| r.summary.mean_ms.unwrap());
    // Response time is exponential with rate mu - lambda.
    for (q, name) in [(0.5, "p50"), (0.95, "p95"), (0.99, "p99")] {
        let exact = -(1.0f64 - q).ln() / (m - l);
        agree(&format!("M/M/1 {name}"), &rs, 0.02, exact, |r| match name {
            "p50" => r.summary.p50_ms.unwrap(),
            "p95" => r.summary.p95_ms.unwrap(),
            _ => r.summary.p99_ms.unwrap(),
        });
    }
    agree("M/M/1 utilisation", &rs, 0.01, 0.7, |r| pool(r, "s").utilisation);
}

#[test]
fn many_servers_mmc() {
    for (c, rate) in [(2u32, 150.0), (5, 400.0), (16, 1440.0)] {
        let rs = runs(&single(rate, service(c, 10.0, 1.0, NEVER)), 12_000.0, 10);
        let (l, m) = (rate / 1000.0, 0.1);
        let p = steady(4000, |_| l, |n| m * (n as f64).min(c as f64));
        let line: f64 = p.iter().enumerate().map(|(n, p)| p * (n as f64 - c as f64).max(0.0)).sum();
        agree(&format!("M/M/{c} mean wait"), &rs, 0.025, line / l, |r| pool(r, "s").mean_wait_ms.unwrap());
        // The same number again from Erlang B's published recursion.
        let a = l / m;
        let b = (1..=c).fold(1.0, |b, j| a * b / (a * b + j as f64));
        let wait_chance = b / (1.0 - a / c as f64 * (1.0 - b));
        assert!((wait_chance / (c as f64 * m - l) / (line / l) - 1.0).abs() < 1e-9);
    }
}

#[test]
fn uneven_service_times_mg1() {
    // Pollaczek-Khinchine: wait = (rho + lambda mu Var S) / 2(mu - lambda).
    for cv in [0.0, 0.5, 2.0] {
        let rs = runs(&single(60.0, service(1, 10.0, cv, NEVER)), 40_000.0, 10);
        let (l, m) = (0.06, 0.1);
        let var = (cv * 10.0f64).powi(2);
        let exact = (l / m + l * m * var) / (2.0 * (m - l));
        agree(&format!("M/G/1 mean wait, variation {cv}"), &rs, 0.02, exact, |r| pool(r, "s").mean_wait_ms.unwrap());
    }
}

#[test]
fn full_lines_turn_requests_away() {
    // Overloaded on purpose: 3 slots, 5 waiting places, 400/s offered, 300/s capacity.
    let (c, k, l, m) = (3usize, 8usize, 0.4, 0.1);
    let rs = runs(&single(400.0, service(3, 10.0, 1.0, 5)), 5_000.0, 10);
    let p = steady(k, |_| l, |n| m * n.min(c) as f64);
    agree("M/M/3/8 share turned away", &rs, 0.01, p[k], |r| 1.0 - r.summary.success_rate.unwrap());
    let inside: f64 = p.iter().enumerate().map(|(n, p)| n as f64 * p).sum();
    agree("M/M/3/8 mean response", &rs, 0.01, inside / (l * (1.0 - p[k])), |r| r.summary.mean_ms.unwrap());

    // No waiting room at all: Erlang B, which holds for any spread of times.
    let a = 8.0;
    let b = (1..=10).fold(1.0, |b, j| a * b / (a * b + j as f64));
    for cv in [0.0, 1.0, 2.0] {
        let rs = runs(&single(800.0, service(10, 10.0, cv, 0)), 5_000.0, 10);
        agree(&format!("Erlang B, variation {cv}"), &rs, 0.015, b, |r| 1.0 - r.summary.success_rate.unwrap());
    }
}

#[test]
fn users_who_wait_closed_loop() {
    // 30 users think for 200 ms, then need one of 2 slots for 20 ms.
    let (n, think, work, c) = (30usize, 200.0, 20.0, 2usize);
    let d = Design {
        nodes: vec![
            node(
                "c",
                Kind::Client(Client {
                    traffic: Traffic::Closed { users: n as u32, think_ms: think },
                    write_ratio: 0.0,
                    patience: Patience::default(),
                }),
            ),
            node("s", Kind::Service(service(c as u32, work, 1.0, NEVER))),
        ],
        edges: vec![edge("c", "s")],
        faults: vec![],
        ..Design::default()
    };
    let p = steady(n, |i| (n - i) as f64 / think, |i| i.min(c) as f64 / work);
    let through: f64 = p.iter().enumerate().map(|(i, p)| p * i.min(c) as f64 / work).sum();
    let inside: f64 = p.iter().enumerate().map(|(i, p)| p * i as f64).sum();
    let rs = runs(&d, 10_000.0, 10);
    agree("closed loop requests/s", &rs, 0.01, through * 1000.0, |r| r.summary.goodput_rps);
    agree("closed loop mean response", &rs, 0.015, inside / through, |r| r.summary.mean_ms.unwrap());
}

#[test]
fn parts_in_a_row_and_splits() {
    // Cache (always misses, frees its slot) then database: by Burke's theorem
    // each stage behaves as if it were alone, so the response times add up.
    let d = Design {
        nodes: vec![
            node("c", open(80.0)),
            node(
                "k",
                Kind::Cache(Cache {
                    hit_ratio: 0.0,
                    latency_ms: 10.0,
                    cv: 1.0,
                    concurrency: 1,
                    queue_limit: NEVER,
                    ..Cache::default()
                }),
            ),
            node(
                "d",
                Kind::Database(Database {
                    replicas: 0,
                    connections: 2,
                    read_ms: 20.0,
                    write_ms: 20.0,
                    cv: 1.0,
                    queue_limit: NEVER,
                    ..Database::default()
                }),
            ),
        ],
        edges: vec![edge("c", "k"), Edge { latency_ms: 3.0, ..edge("k", "d") }],
        faults: vec![],
        ..Design::default()
    };
    let l = 0.08;
    let p = steady(4000, |_| l, |n| 0.05 * (n as f64).min(2.0));
    let second: f64 = p.iter().enumerate().map(|(n, p)| n as f64 * p).sum::<f64>() / l;
    let rs = runs(&d, 30_000.0, 10);
    agree("two parts in a row + 6 ms of network", &rs, 0.015, 1.0 / (0.1 - l) + second + 6.0, |r| {
        r.summary.mean_ms.unwrap()
    });

    // A cache with 75% hits thins the stream the database sees to a quarter.
    let mut d = d;
    d.nodes[1].kind = Kind::Cache(Cache {
        hit_ratio: 0.75,
        latency_ms: 1.0,
        cv: 0.0,
        concurrency: NEVER,
        queue_limit: 0,
        ..Cache::default()
    });
    if let Kind::Cache(c) = &mut d.nodes[1].kind {
        c.concurrency = 1_000_000
    }
    if let Kind::Client(c) = &mut d.nodes[0].kind {
        c.traffic = Traffic::Open { rate: 320.0, shape: Shape::Steady }
    }
    let rs = runs(&d, 8_000.0, 10);
    agree("database behind a 75% cache", &rs, 0.015, second, |r| r.nodes[2].mean_stay_ms.unwrap());
}

#[test]
fn retries_multiply_load_as_predicted() {
    // A dependency that fails 30% of calls, with up to 3 retries.
    let mut d = Design {
        nodes: vec![
            node("c", open(500.0)),
            node(
                "x",
                Kind::External(External {
                    latency_ms: 5.0,
                    cv: 0.0,
                    error_rate: 0.3,
                    max_concurrent: 0,
                    ..External::default()
                }),
            ),
        ],
        edges: vec![edge("c", "x")],
        faults: vec![],
        ..Design::default()
    };
    if let Kind::Client(c) = &mut d.nodes[0].kind {
        c.patience.retries = 3
    }
    let rs = runs(&d, 500.0, 10);
    let f: f64 = 0.3;
    agree("calls per request with retries", &rs, 0.01, 1.0 + f + f * f + f * f * f, |r| {
        r.summary.attempts as f64 / r.summary.offered as f64
    });
    agree("failures left after retries", &rs, 0.05, f.powi(4), |r| 1.0 - r.summary.success_rate.unwrap());
}

#[test]
fn littles_law_holds_inside_a_messy_system() {
    // Items present = arrival rate x time spent, measured independently.
    let d = Design {
        nodes: vec![
            node("c", open(300.0)),
            node(
                "s",
                Kind::Service(Service {
                    instances: 2,
                    concurrency: 8,
                    service_ms: 5.0,
                    cv: 0.7,
                    queue_limit: NEVER,
                    patience: Patience::default(),
                    ..Service::default()
                }),
            ),
            node(
                "d",
                Kind::Database(Database {
                    replicas: 0,
                    connections: 10,
                    read_ms: 25.0,
                    write_ms: 25.0,
                    cv: 1.3,
                    queue_limit: NEVER,
                    ..Database::default()
                }),
            ),
        ],
        edges: vec![edge("c", "s"), edge("s", "d")],
        faults: vec![],
        ..Design::default()
    };
    for r in runs(&d, 3_000.0, 4) {
        for n in &r.nodes[1..] {
            let inside = n.pools[0].mean_busy + n.pools[0].mean_waiting;
            let predicted = n.throughput_rps / 1000.0 * n.mean_stay_ms.unwrap();
            assert!((inside / predicted - 1.0).abs() < 0.005, "{}: {inside} vs {predicted}", n.id);
        }
    }
}

/// Processor sharing: everything that runs gets an equal part of the cores.
/// Kleinrock (Queueing Systems, vol. 2): with one core the mean time is
/// S / (1 - busy), whatever the spread of the work. That is what sets it
/// apart from a waiting line, where the spread matters.
#[test]
fn shared_processor_mg1_ps() {
    for cv in [0.0, 0.5, 2.0] {
        let s = Service { cores: 1.0, ..service(100_000, 10.0, cv, NEVER) };
        let rs = runs(&single(70.0, s), 20_000.0, 10);
        agree(&format!("M/G/1-PS mean, variation {cv}"), &rs, 0.015, 10.0 / 0.3, |r| r.summary.mean_ms.unwrap());
        agree(&format!("M/G/1-PS processor, variation {cv}"), &rs, 0.01, 0.7, |r| pool(r, "s").processor.unwrap());
    }
}

/// With several cores and exponential work, the number of requests present
/// follows the same balance equations as with a waiting line.
#[test]
fn shared_processor_several_cores() {
    let s = Service { instances: 2, cores: 2.0, ..service(100_000, 10.0, 1.0, NEVER) };
    let rs = runs(&single(320.0, s), 10_000.0, 10);
    let p = steady(400, |_| 0.32, |n| (n.min(4) as f64) * 0.1);
    let present: f64 = p.iter().enumerate().map(|(n, x)| n as f64 * x).sum();
    agree("M/M/4-PS mean response", &rs, 0.015, present / 0.32, |r| r.summary.mean_ms.unwrap());
}

/// Slots and cores together: at most 5 run, on 2 cores, and 20 wait.
#[test]
fn shared_processor_with_limited_slots() {
    let s = Service { cores: 2.0, ..service(5, 10.0, 1.0, 20) };
    let rs = runs(&single(190.0, s), 10_000.0, 10);
    let p = steady(25, |_| 0.19, |n| (n.min(2) as f64) * 0.1);
    agree("5 slots on 2 cores, turned away", &rs, 0.04, p[25], |r| {
        let s = &r.summary;
        s.failed as f64 / (s.failed + s.succeeded) as f64
    });
    let through: f64 = 0.19 * (1.0 - p[25]);
    let present: f64 = p.iter().enumerate().map(|(n, x)| n as f64 * x).sum();
    agree("5 slots on 2 cores, mean response", &rs, 0.015, present / through, |r| r.summary.mean_ms.unwrap());
}

/// Work that only waits does not compete for the processor.
#[test]
fn waiting_work_leaves_the_processor_free() {
    let s = Service { cores: 1.0, work_cpu: 0.1, ..service(100_000, 10.0, 0.0, NEVER) };
    let rs = runs(&single(700.0, s), 2_000.0, 10);
    agree("a tenth of the work on 1 core", &rs, 0.015, 9.0 + 1.0 / 0.3, |r| r.summary.mean_ms.unwrap());
}
