use archsim_mcp::{check_answer, failure_drill, find_limit, guide, read, save, summary, Loaded, Source};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;

fn load(v: Value) -> Result<Loaded, String> {
    read(&Source { path: None, design: Some(v.as_object().unwrap().clone()) })
}
fn wrong(v: Value) -> String {
    load(v).err().expect("this design must be refused")
}
fn small() -> Value {
    json!({
        "name": "Small", "run": {"duration_s": 30, "warmup_s": 3},
        "design": {
            "nodes": [
                {"id": "users", "name": "People", "kind": "client", "config": {"traffic": {"mode": "open", "rate": 50}}},
                {"id": "app", "kind": "service", "config": {"instances": 2}},
                {"id": "db", "kind": "database"}
            ],
            "edges": [{"from": "users", "to": "app"}, {"from": "app", "to": "db"}]
        }
    })
}
fn go() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn what_is_left_out_is_filled_in_and_the_result_is_readable() {
    let d = load(small()).unwrap();
    let study = archsim_engine::simulate_many(&d.design, &d.run, d.runs).unwrap();
    let s = summary(&d, &study);
    assert_eq!(s["meets_goal"], true);
    assert_eq!(s["parts"].as_array().unwrap().len(), 2);
    assert!(s["p99_ms"]["mean"].as_f64().unwrap() > 0.0);
    assert!(s["timeline"].as_array().unwrap().len() <= 12);
    assert_eq!(d.design.edges[0].id, "users-app");
    // As the app does for a connection without a delay.
    assert_eq!(d.design.edges[0].latency_ms, 1.0);
}

#[test]
fn a_setting_that_does_not_exist_is_named() {
    let mut v = small();
    v["design"]["nodes"][2]["config"] = json!({"conections": 5});
    let e = wrong(v);
    assert!(e.contains("design.nodes[db].config: there is no \"conections\"") && e.contains("connections"), "{e}");

    let mut v = small();
    v["design"]["nodes"][1]["instances"] = json!(9);
    assert!(wrong(v).contains("there is no \"instances\""));
    let mut v = small();
    v["design"]["nodes"][0]["config"]["traffic"]["shape"] =
        json!({"type": "spike", "multiplier": 2, "start_s": 5, "end_s": 9, "size": 3});
    assert!(wrong(v).contains("shape: there is no \"size\""));
    let mut v = small();
    v["target"] = json!({"success": 0.9});
    assert!(wrong(v).contains("\"target\" does not belong"));
    let mut v = small();
    v["targets"] = json!({"p99": 100});
    assert!(wrong(v).contains("targets"));
    let mut v = small();
    v["run"]["duration"] = json!(10);
    assert!(wrong(v).contains("run: there is no \"duration\""));
}

#[test]
fn a_design_that_cannot_run_says_why() {
    let mut v = small();
    v["design"]["edges"][1]["to"] = json!("nowhere");
    assert!(wrong(v).contains("does not exist"));
    let mut v = small();
    v["design"]["nodes"][1]["kind"] = json!("server");
    assert!(wrong(v).contains("server"));
    assert!(wrong(json!({"name": "x"})).contains("guide"));
    let mut v = small();
    v["targets"] = json!({"success": 99});
    assert!(wrong(v).contains("between 0 and 1"));
    assert!(read(&Source::default()).err().unwrap().contains("either"));
}

#[test]
fn every_example_loads_and_every_setting_is_explained() {
    let list = archsim_mcp::guide();
    for (kind, all) in archsim_mcp::defaults() {
        for key in all.as_object().unwrap().keys() {
            assert!(archsim_mcp::explained(kind, key), "{kind}.{key} has no explanation");
        }
    }
    for (kind, key) in archsim_mcp::all_explained() {
        let all = archsim_mcp::defaults();
        assert!(all.iter().any(|d| d.0 == kind && d.1.get(key).is_some()), "{kind}.{key} does not exist");
    }
    assert!(list.len() < 25_000, "the guide has grown to {} characters", list.len());
    for f in std::fs::read_dir("../../examples").unwrap() {
        let path = f.unwrap().path().to_string_lossy().into_owned();
        read(&Source { path: Some(path.clone()), design: None }).unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    // The example in the guide itself has to work.
    let text = guide();
    let example = text.split("```json").nth(1).unwrap().split("```").next().unwrap();
    load(serde_json::from_str(example).unwrap()).unwrap();
    // And so do the ready-made parts.
    let parts: Vec<Value> = serde_json::from_str(include_str!("../src/parts.json")).unwrap();
    for p in parts {
        let mut v = small();
        let config = if p["config"].is_object() { p["config"].clone() } else { json!({}) };
        if p["kind"] == "client" {
            v["design"]["nodes"][0] = json!({"id": "users", "kind": "client", "look": p["look"], "config": config});
        } else {
            v["design"]["nodes"][2] = json!({"id": "db", "kind": p["kind"], "look": p["look"], "config": config});
            if !["database", "store", "external"].contains(&p["kind"].as_str().unwrap()) {
                v["design"]["nodes"].as_array_mut().unwrap().push(json!({"id": "end", "kind": "service"}));
                v["design"]["edges"].as_array_mut().unwrap().push(json!({"from": "db", "to": "end"}));
            }
        }
        load(v).unwrap_or_else(|e| panic!("{}: {e}", p["look"]));
    }
}

#[test]
fn the_limit_and_the_drill_find_the_weak_part() {
    let mut v = small();
    v["design"]["nodes"][2]["config"] = json!({"connections": 1, "read_ms": 5, "write_ms": 5, "queue_limit": 20});
    let d = load(v).unwrap();
    let limit = find_limit(&d, &go()).unwrap();
    let (lo, hi) = (limit["holds_up_to_times"].as_f64().unwrap(), limit["misses_goal_from_times"].as_f64().unwrap());
    // One query at a time of 5 ms is 200 a second, four times the traffic.
    assert!(lo > 2.5 && hi < 4.5 && hi / lo < 1.1, "{lo} {hi}");
    assert_eq!(limit["what_gives_way"]["bottleneck"]["part"], "db");

    let drill = failure_drill(&d, &go()).unwrap();
    let rows = drill["drills"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["what"], "down");
    assert!(rows[0]["success_during"].as_f64().unwrap() < 0.05);
}

/// Found by the first agent that used this: at half the traffic a small group
/// of users sends so little that two or three runs say nothing about it.
#[test]
fn a_small_group_does_not_make_up_a_limit() {
    let d = load(serde_json::from_str(include_str!("shortener.json")).unwrap()).unwrap();
    let limit = find_limit(&d, &go()).unwrap();
    assert!(limit["holds_up_to_times"].as_f64().unwrap() >= 1.5, "{limit:#}");
    if let Some(hi) = limit["misses_goal_from_times"].as_f64() {
        assert_eq!(limit["what_gives_way"]["at_times"], hi);
    }
}

#[test]
fn out_of_time_is_said_and_never_dressed_up() {
    let stop = AtomicBool::new(true);
    let d = load(small()).unwrap();
    assert!(find_limit(&d, &stop).unwrap()["incomplete"].is_string());
    assert!(failure_drill(&d, &stop).unwrap_err().contains("Time ran out"));
}

#[test]
fn a_saved_design_is_laid_out_and_nothing_else_is_overwritten() {
    let folder = std::env::temp_dir().join(format!("archsim-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = |n: &str| folder.join(n).to_string_lossy().into_owned();
    let mut v = small();
    v["design"]["groups"] = json!([
        {"id": "aws", "name": "AWS", "kind": "region"},
        {"id": "eks", "name": "EKS", "kind": "cluster", "group": "aws"}
    ]);
    v["design"]["nodes"][1]["group"] = json!("eks");
    v["design"]["nodes"][2]["group"] = json!("aws");
    let v = v.as_object().unwrap().clone();
    save(&path("a.json"), v.clone(), false).unwrap();

    let file: Value = serde_json::from_str(&std::fs::read_to_string(path("a.json")).unwrap()).unwrap();
    let rect = |v: &Value, w: f64, h: f64| {
        let n = |k: &str, or: f64| v[k].as_f64().unwrap_or(or);
        (n("x", f64::NAN), n("y", f64::NAN), n("x", f64::NAN) + n("w", w), n("y", f64::NAN) + n("h", h))
    };
    let d = &file["design"];
    let (users, app, db) =
        (rect(&d["nodes"][0], 190., 116.), rect(&d["nodes"][1], 190., 116.), rect(&d["nodes"][2], 190., 116.));
    let (aws, eks) = (rect(&d["groups"][0], 0., 0.), rect(&d["groups"][1], 0., 0.));
    let within = |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| a.0 > b.0 && a.1 > b.1 && a.2 < b.2 && a.3 < b.3;
    let apart = |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| a.2 <= b.0 || b.2 <= a.0 || a.3 <= b.1 || b.3 <= a.1;
    assert!(within(app, eks) && within(eks, aws) && within(db, aws), "{file:#}");
    assert!(apart(users, aws) && apart(db, eks) && apart(users, app));

    assert!(save(&path("a.json"), v.clone(), false).unwrap_err().contains("already exists"));
    save(&path("a.json"), v.clone(), true).unwrap();
    std::fs::write(path("package.json"), "{\"name\": \"mine\"}").unwrap();
    assert!(save(&path("package.json"), v.clone(), true).unwrap_err().contains("left alone"));
    assert_eq!(std::fs::read_to_string(path("package.json")).unwrap(), "{\"name\": \"mine\"}");
    assert!(save(&path("run.sh"), v, true).unwrap_err().contains(".json"));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn numbers_are_short_but_failures_never_vanish() {
    use archsim_mcp::{share, short};
    assert_eq!(
        [share(1.0), share(0.0), share(0.9999999), share(0.0000001), share(0.316049)],
        [json!(1.0), json!(0.0), json!(0.99999), json!(0.00001), json!(0.31605)]
    );
    assert_eq!(
        [short(0.0), short(431.3789), short(2.34567), short(0.0123456), short(695685.4), short(f64::NAN)],
        [json!(0), json!(431.4), json!(2.346), json!(0.01235), json!(695685), Value::Null]
    );
}

/// Two connections of 10 ms each answer 200 a second; 400 arrive.
fn problem() -> Value {
    let mut v = small();
    v["targets"] = json!({"success": 0.99});
    v["design"]["nodes"][0]["config"]["traffic"]["rate"] = json!(400);
    v["design"]["nodes"][2]["config"] = json!({"connections": 2, "read_ms": 10, "write_ms": 10});
    v["design"]["nodes"].as_array_mut().unwrap().push(
        json!({"id": "pay", "name": "Payments", "kind": "external", "config": {"latency_ms": 20, "error_rate": 0}}),
    );
    v["design"]["edges"].as_array_mut().unwrap().push(json!({"from": "app", "to": "pay"}));
    v["design"]["faults"] = json!([{"node": "pay", "effect": "slow", "factor": 2, "start_s": 10, "end_s": 15}]);
    v
}
fn checked(answer: Value) -> Value {
    check_answer(&load(problem()).unwrap(), load(answer).unwrap(), &go()).unwrap()
}

#[test]
fn a_repair_solves_the_problem_and_is_described() {
    let mut v = problem();
    v["design"]["nodes"][2]["config"]["connections"] = json!(20);
    v["design"]["nodes"].as_array_mut().unwrap().push(json!({"id": "c", "name": "Cache", "kind": "cache"}));
    v["design"]["edges"][1] = json!({"id": "drawn-again", "from": "app", "to": "db", "latency_ms": 1});
    v["design"]["edges"].as_array_mut().unwrap().push(json!({"from": "c", "to": "db"}));
    v["design"]["edges"].as_array_mut().unwrap().push(json!({"from": "app", "to": "c"}));
    let r = checked(v);
    assert_eq!(r["solved"], true, "{r:#}");
    assert_eq!(r["problem"]["meets_goal"], false);
    assert_eq!(r["conditions_changed"], json!([]));
    assert_eq!(
        r["changes"],
        json!([
            "db: connections 2 -> 20",
            "added Cache (cache)",
            "added a connection from Cache to db",
            "added a connection from app to Cache"
        ])
    );
}

#[test]
fn an_unchanged_problem_is_not_solved() {
    let r = checked(problem());
    assert_eq!((&r["solved"], &r["changes"], &r["conditions_changed"]), (&json!(false), &json!([]), &json!([])));
}

#[test]
fn making_the_problem_easier_does_not_solve_it() {
    let mut v = problem();
    v["design"]["nodes"][0]["config"]["traffic"]["rate"] = json!(20);
    let r = checked(v);
    assert_eq!((&r["solved"], &r["answer"]["meets_goal"]), (&json!(false), &json!(true)), "{r:#}");
    assert_eq!(r["conditions_changed"], json!(["People: traffic rate 400 -> 20"]));

    // The goal and the run are those of the problem, whatever the answer says.
    let mut v = problem();
    v["targets"] = json!({"success": 0.01});
    v["run"] = json!({"duration_s": 10, "warmup_s": 1, "seed": 9});
    assert_eq!(checked(v)["solved"], false);

    let mut v = problem();
    v["design"]["nodes"][2]["config"]["connections"] = json!(20);
    v["design"]["nodes"][3]["config"] = json!({"latency_ms": 1, "error_rate": 0});
    v["design"]["faults"] = json!([]);
    let r = checked(v);
    assert_eq!((&r["solved"], r["conditions_changed"].as_array().unwrap().len()), (&json!(false), 2), "{r:#}");
}

/// What is left out has to be the default the guide names, also next to
/// settings that are given.
#[test]
fn a_timeout_or_retry_that_is_left_out_gets_its_default() {
    for (kind, all) in archsim_mcp::defaults() {
        if kind == "cluster" {
            continue;
        }
        let known = all.as_object().unwrap();
        let (key, value) = known.iter().find(|(_, v)| v.is_number()).unwrap();
        let mut nodes =
            vec![json!({"id": "x", "kind": kind, "config": {key: value}}), json!({"id": "end", "kind": "database"})];
        let mut edges = vec![json!({"from": "x", "to": "end"})];
        if kind != "client" {
            nodes.push(json!({"id": "users", "kind": "client"}));
            edges.push(json!({"from": "users", "to": "x"}));
        }
        if matches!(kind, "database" | "store" | "external") {
            edges.remove(0);
            nodes.remove(1);
        }
        let d = load(json!({"design": {"nodes": nodes, "edges": edges}})).unwrap_or_else(|e| panic!("{kind}: {e}"));
        let read = serde_json::to_value(&d.design.nodes[0]).unwrap();
        assert_eq!(read["config"], all, "{kind}");
    }
}
