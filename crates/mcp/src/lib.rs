//! A server for the Model Context Protocol, over standard input and output.
//! Coding agents describe a design; every number they get back is simulated.

mod answer;
mod design;
mod guide;
mod judge;
mod save;
mod stress;

pub use answer::check_answer;
pub use design::{fill, read, Loaded};
pub use guide::{all_explained, defaults, explained, guide};
pub use judge::{passes, share, short, summary};
pub use save::{lay_out, save};
pub use stress::{failure_drill, find_limit};

use archsim_engine::report::simulate_many_until;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::service::RequestContext;
use rmcp::{schemars, tool, tool_handler, tool_router, transport::stdio, RoleServer, ServerHandler, ServiceExt};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

/// Agents give up on a tool after a while; Codex does after 60 seconds.
const PATIENCE: Duration = Duration::from_secs(45);

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// A design file (.json), such as one saved from the Arch Simulator app. Give this or `design`.
    #[serde(default)]
    pub path: Option<String>,
    /// The design itself: {"name", "design": {"nodes", "edges", "groups", "faults"}, "targets", "run"}. Call `guide` first for the format.
    #[serde(default)]
    pub design: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct SimulateArgs {
    /// A design file (.json), such as one saved from the Arch Simulator app. Give this or `design`.
    #[serde(default)]
    path: Option<String>,
    /// The design itself: {"name", "design": {"nodes", "edges", "groups", "faults"}, "targets", "run"}. Call `guide` first for the format.
    #[serde(default)]
    design: Option<Map<String, Value>>,
    /// Repeats with different random seeds, 1 to 30. More repeats give tighter ranges. Default: what the design says, or 5.
    #[serde(default)]
    runs: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExampleArgs {
    /// The name of an example. Leave out to list them.
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    /// Where to save it. Must end in .json.
    path: String,
    /// The design, in the format of `guide`.
    design: Map<String, Value>,
    /// Replace the file if it already holds a design. Default: false.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct AnswerArgs {
    /// The untouched problem: a design file (.json). Give this or `problem`.
    #[serde(default)]
    problem_path: Option<String>,
    /// The problem itself, in the format of `guide`.
    #[serde(default)]
    problem: Option<Map<String, Value>>,
    /// The changed version: a design file (.json). Give this or `answer`.
    #[serde(default)]
    answer_path: Option<String>,
    /// The changed version itself, in the format of `guide`.
    #[serde(default)]
    answer: Option<Map<String, Value>>,
}

#[derive(Clone)]
struct Simulator;

/// Runs `work` beside the server, and stops it when time is up or the agent
/// cancels. What it returns after being stopped is its own decision.
async fn timed(
    context: RequestContext<RoleServer>,
    work: impl FnOnce(&AtomicBool) -> Result<Value, String> + Send + 'static,
) -> CallToolResult {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let mut job = tokio::task::spawn_blocking(move || work(&flag));
    let done = tokio::select! {
        done = &mut job => done,
        _ = tokio::time::sleep(PATIENCE) => { stop.store(true, Relaxed); job.await }
        _ = context.ct.cancelled() => { stop.store(true, Relaxed); job.await }
    };
    match done {
        Ok(Ok(value)) => CallToolResult::structured(value),
        Ok(Err(message)) => CallToolResult::error(vec![ContentBlock::text(message)]),
        Err(_) => CallToolResult::error(vec![ContentBlock::text("The simulation stopped unexpectedly.")]),
    }
}

#[tool_router]
impl Simulator {
    #[tool(
        description = "How to write a design: the format, every kind of part with its settings and defaults, ready-made parts, faults, and how to read results. Read this before writing or changing a design.",
        annotations(title = "Design guide", read_only_hint = true, open_world_hint = false)
    )]
    async fn guide(&self) -> CallToolResult {
        CallToolResult::success(vec![ContentBlock::text(guide())])
    }

    #[tool(
        description = "Working designs to learn from or start from. Without a name it lists them; with a name it returns that design.",
        annotations(title = "Example designs", read_only_hint = true, open_world_hint = false)
    )]
    async fn examples(&self, Parameters(args): Parameters<ExampleArgs>) -> CallToolResult {
        match guide::examples(args.name.as_deref()) {
            Ok(v) => CallToolResult::structured(v),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e)]),
        }
    }

    #[tool(
        description = "Send the design's traffic and faults through it and report what happened: whether it meets its goal, success rate, response times, what failed and why, the bottleneck, how busy each part was, and a timeline.",
        annotations(title = "Run a simulation", read_only_hint = true, open_world_hint = false)
    )]
    async fn simulate(
        &self,
        Parameters(args): Parameters<SimulateArgs>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        timed(context, move |stop| {
            let mut d = read(&Source { path: args.path, design: args.design })?;
            if let Some(runs) = args.runs {
                d.runs = runs.clamp(1, 30);
            }
            let study = simulate_many_until(&d.design, &d.run, d.runs, stop).map_err(|i| design::told(&i))?;
            if stop.load(Relaxed) {
                return Err(format!("This run would take longer than {} seconds, so it was stopped and there is no result. Shorten run.duration_s, ask for fewer runs, or scale all traffic and capacity down together.", PATIENCE.as_secs()));
            }
            Ok(summary(&d, &study))
        })
        .await
    }

    #[tool(
        description = "Find how far traffic can grow before the design misses its goal, as a multiple of its own traffic, and what gives way first.",
        annotations(title = "Find the traffic limit", read_only_hint = true, open_world_hint = false)
    )]
    async fn find_limit(
        &self,
        Parameters(args): Parameters<Source>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        timed(context, move |stop| find_limit(&read(&args)?, stop)).await
    }

    #[tool(
        description = "Break each part in turn (down, ten times slower, one instance lost, database primary lost, machine lost) and report how many requests still succeed and how long recovery takes. Worst first. Faults planned in the design are left out.",
        annotations(title = "Failure drill", read_only_hint = true, open_world_hint = false)
    )]
    async fn failure_drill(
        &self,
        Parameters(args): Parameters<Source>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        timed(context, move |stop| failure_drill(&read(&args)?, stop)).await
    }

    #[tool(
        description = "Practice problems: check whether a changed design solves the problem it started from. Simulates both under the problem's goal, faults, duration and seed. Says whether it is solved, whether traffic, faults or outside services were changed to make it easier, and lists every change. Read \"Practice problems\" in `guide` before setting one.",
        annotations(title = "Check an answer", read_only_hint = true, open_world_hint = false)
    )]
    async fn check_answer(
        &self,
        Parameters(args): Parameters<AnswerArgs>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        timed(context, move |stop| {
            let problem = read(&Source { path: args.problem_path, design: args.problem });
            let problem = problem.map_err(|e| format!("The problem: {e}"))?;
            let answer = read(&Source { path: args.answer_path, design: args.answer });
            check_answer(&problem, answer.map_err(|e| format!("The answer: {e}"))?, stop)
        })
        .await
    }

    #[tool(
        description = "Check a design and save it as a file that a person can open in the Arch Simulator app. Places the parts on the board when they have no positions.",
        annotations(
            title = "Save a design",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn save_design(&self, Parameters(args): Parameters<SaveArgs>) -> CallToolResult {
        match save(&args.path, args.design, args.overwrite) {
            Ok(path) => {
                CallToolResult::structured(json!({ "saved": path, "open_with": "File > Open in Arch Simulator" }))
            }
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e)]),
        }
    }
}

#[tool_handler(
    name = "arch-simulator",
    instructions = "Design software architectures and test them with a discrete-event simulator. Call `guide` first. Then write a design, `simulate` it, change what breaks and simulate again; `find_limit` and `failure_drill` test it further, and `save_design` hands it to the person. People can also practise: set them a broken design to repair, and judge it with `check_answer`. Quote only numbers these tools return. They are as good as the settings: say which settings came from measurements and which are guesses, and do not present results as a promise about production."
)]
impl ServerHandler for Simulator {}

/// Serves one agent until it closes the connection. Nothing else may write to
/// standard output meanwhile.
pub fn run() -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let server = Simulator.serve(stdio()).await.map_err(|e| e.to_string())?;
        server.waiting().await.map_err(|e| e.to_string())?;
        Ok(())
    })
}
