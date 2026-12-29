use archsim_engine::model::*;
use archsim_engine::*;

#[allow(dead_code)]
fn node(id: &str, kind: Kind) -> Node {
    Node { id: id.into(), name: String::new(), group: None, kind }
}
#[allow(dead_code)]
fn edge(from: &str, to: &str) -> Edge {
    Edge { id: format!("{from}-{to}"), from: from.into(), to: to.into(), latency_ms: 0.0, probability: 1.0, optional: false, limit: 0 }
}
/// A client that waits for ever and never retries.
#[allow(dead_code)]
fn open(rate: f64) -> Kind {
    Kind::Client(Client {
        traffic: Traffic::Open { rate, shape: Shape::Steady },
        write_ratio: 0.0,
        patience: Patience::default(),
    })
}
#[allow(dead_code)]
fn service(slots: u32, ms: f64, cv: f64, queue_limit: u32) -> Service {
    Service {
        instances: 1,
        concurrency: slots,
        service_ms: ms,
        cv,
        queue_limit,
        patience: Patience::default(),
        ..Service::default()
    }
}
