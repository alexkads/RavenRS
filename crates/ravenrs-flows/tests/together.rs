//! The acceptance of the branches that run at the same time (#1162), with no window: they overlap,
//! each step is told, a failure stops the others or not, and a run goes on from where it stopped.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ravenrs_flows::{
    CancelToken, Catalog, ERROR_PORT, ErrorPolicy, Executor, FlowDefinition, NodeContext, NodeDef, NodeError,
    NodeKind, NodeSpec, NodeStatus, Plan, Ports, RunOutcome, Step, Together,
};
use serde_json::json;

/// Holds its thread for `ms`, or fails after it, looking at its token; counts how many run at the
/// same time and how many ran.
#[derive(Clone, Default)]
struct Work {
    now: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
    ran: Arc<AtomicUsize>,
}

impl NodeKind for Work {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new("work", 1).input("main").output("main")
    }
    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        self.ran.fetch_add(1, Ordering::SeqCst);
        self.most.fetch_max(self.now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        let ms = cx.node().parameters.get("ms").and_then(serde_json::Value::as_u64).unwrap_or(0);
        let slept = cx.sleep(ms);
        self.now.fetch_sub(1, Ordering::SeqCst);
        slept?;
        if cx.node().parameters.get("fails").is_some() {
            return Err(NodeError::new("broke"));
        }
        Ok(Ports::from([("main".to_owned(), cx.input("main").to_vec())]))
    }
}

fn work(id: &str, ms: u64) -> NodeDef {
    NodeDef::new(id, "work").parameter("ms", json!(ms))
}

fn broken(id: &str, ms: u64) -> NodeDef {
    work(id, ms).parameter("fails", json!(true))
}

/// `start`, two branches of two nodes each and `after`, which both reach.
fn two(a: [NodeDef; 2], b: [NodeDef; 2], stop_others: Option<&str>) -> FlowDefinition {
    let ids = |nodes: &[NodeDef; 2]| nodes.iter().map(|n| n.id.clone()).collect::<Vec<_>>();
    let branches = vec![ids(&a), ids(&b)];
    let [a1, a2] = a;
    let [b1, b2] = b;
    let (ia1, ia2, ib1, ib2) = (a1.id.clone(), a2.id.clone(), b1.id.clone(), b2.id.clone());
    FlowDefinition::new("f", "F")
        .node(NodeDef::new("start", "manual").parameter("items", json!([{ "id": 1 }])))
        .node(a1)
        .node(a2)
        .node(b1)
        .node(b2)
        .node(NodeDef::new("after", "merge").parameter("mode", json!("first")))
        .connect("start", "main", &ia1, "main")
        .connect(&ia1, "main", &ia2, "main")
        .connect("start", "main", &ib1, "main")
        .connect(&ib1, "main", &ib2, "main")
        .connect(&ia2, "main", "after", "a")
        .connect(&ib2, "main", "after", "b")
        .together(Together { branches, stop_others: stop_others.map(str::to_owned) })
}

#[test]
fn branches_overlap_and_every_step_is_told_in_the_thread_of_the_run() {
    let kind = Work::default();
    let catalog = Catalog::builtin().with(kind.clone());
    let flow = two([work("a1", 300), work("a2", 0)], [work("b1", 300), work("b2", 0)], Some("stop"));
    let read = FlowDefinition::from_json(&flow.to_json()).expect("reads");
    assert_eq!(read.together, flow.together, "the JSON carries the branches");
    let plan = Plan::compile(&read, &catalog).expect("compiles");
    let told = RefCell::new(Vec::new());
    let here = std::thread::current().id();
    let began = Instant::now();
    let run = Executor::new(&plan, &catalog)
        .on_step(|step| {
            assert_eq!(std::thread::current().id(), here);
            if let Step::Settled { node, .. } = step {
                told.borrow_mut().push(node.to_owned());
            }
        })
        .run();
    assert_eq!(run.outcome, RunOutcome::Finished);
    assert!(began.elapsed() < Duration::from_millis(550), "{:?}", began.elapsed());
    assert_eq!(kind.most.load(Ordering::SeqCst), 2);
    let told = told.into_inner();
    assert_eq!(told.first().map(String::as_str), Some("start"));
    assert_eq!(told.last().map(String::as_str), Some("after"));
    assert_eq!(told, run.order, "the run keeps the order they settled in");
    assert_eq!(run.output("after", "main").len(), 1);

    // A flow that does not say it runs one after another, as it always did.
    let alone = Work::default();
    let catalog = Catalog::builtin().with(alone.clone());
    let mut flow = two([work("a1", 1), work("a2", 1)], [work("b1", 1), work("b2", 1)], None);
    flow.together.clear();
    let plan = Plan::compile(&flow, &catalog).expect("compiles");
    assert!(Executor::new(&plan, &catalog).run().succeeded());
    assert_eq!(alone.most.load(Ordering::SeqCst), 1);
}

#[test]
fn a_branch_that_fails_stops_the_others_unless_they_may_end() {
    let kind = Work::default();
    let catalog = Catalog::builtin().with(kind.clone());
    let flow = two([broken("a1", 20), work("a2", 0)], [work("b1", 5_000), work("b2", 0)], Some("a failed"));
    let plan = Plan::compile(&flow, &catalog).expect("compiles");
    let began = Instant::now();
    let run = Executor::new(&plan, &catalog).run();
    assert!(began.elapsed() < Duration::from_secs(3));
    assert_eq!(run.outcome, RunOutcome::Stopped { node: "a1".into(), reason: "broke".into() });
    assert_eq!(run.stopped_at.as_deref(), Some("a1"));
    assert_eq!(run.status("b1"), Some(NodeStatus::Failed));
    assert_eq!(run.nodes["b1"].error.as_deref(), Some("a failed"));
    assert_eq!(run.status("b2"), None);
    assert_eq!(run.status("after"), None);

    let flow = two([broken("a1", 0), work("a2", 0)], [work("b1", 80), work("b2", 0)], None);
    let plan = Plan::compile(&flow, &catalog).expect("compiles");
    let run = Executor::new(&plan, &catalog).run();
    assert_eq!(run.outcome, RunOutcome::Stopped { node: "a1".into(), reason: "broke".into() });
    assert_eq!(run.status("b2"), Some(NodeStatus::Done), "the other branch ends");
}

#[test]
fn where_failures_go_on_the_stopped_branch_gives_its_own_and_the_run_goes_on() {
    let kind = Work::default();
    let catalog = Catalog::builtin().with(kind.clone());
    let route = |node: NodeDef| node.on_error(ErrorPolicy::Route);
    let flow = two(
        [route(broken("a1", 20)), route(work("a2", 0))],
        [route(work("b1", 5_000)), route(work("b2", 0))],
        Some("a failed"),
    )
    .node(work("recover", 0))
    .connect("a1", ERROR_PORT, "recover", "main")
    .connect("b1", ERROR_PORT, "recover", "main");
    let plan = Plan::compile(&flow, &catalog).expect("compiles");
    let run = Executor::new(&plan, &catalog).run();
    assert_eq!(run.outcome, RunOutcome::Finished);
    assert_eq!(run.status("b1"), Some(NodeStatus::Failed));
    assert_eq!(run.status("b2"), Some(NodeStatus::Skipped));
    assert_eq!(run.nodes["recover"].inputs["main"].len(), 2);
}

#[test]
fn cancelling_the_run_stops_every_branch_and_a_run_goes_on_from_what_they_settled() {
    let kind = Work::default();
    let catalog = Catalog::builtin().with(kind.clone());
    let flow = two([work("a1", 0), work("a2", 0)], [work("b1", 5_000), work("b2", 0)], Some("stop"));
    let plan = Plan::compile(&flow, &catalog).expect("compiles");
    let token = CancelToken::new();
    let stopper = token.clone();
    // One branch over and the other inside its long node, in whichever order the threads tell it.
    let (over, inside) = (Cell::new(false), Cell::new(false));
    let run = Executor::new(&plan, &catalog)
        .cancel_cooperatively(token)
        .on_step(move |step| {
            match step {
                Step::Settled { node: "a2", .. } => over.set(true),
                Step::Started { node: "b1" } => inside.set(true),
                _ => return,
            }
            if over.get() && inside.get() {
                stopper.cancel("enough");
            }
        })
        .run();
    assert_eq!(run.outcome, RunOutcome::Cancelled { reason: "enough".into() });
    assert_eq!(run.status("b1"), Some(NodeStatus::Cancelled));

    // The branch that ended keeps its part; the one it was in runs.
    let mut kept = run.clone();
    kept.nodes.remove("b1");
    kept.order.retain(|id| id != "b1");
    let mut flow = flow;
    for node in &mut flow.nodes {
        if node.id == "b1" {
            *node = work("b1", 0);
        }
    }
    let plan = Plan::compile(&flow, &catalog).expect("compiles");
    let before = kind.ran.load(Ordering::SeqCst);
    let run = Executor::new(&plan, &catalog).resume(&kept, &BTreeSet::new());
    assert_eq!(run.outcome, RunOutcome::Finished);
    assert_eq!(kind.ran.load(Ordering::SeqCst) - before, 2, "b1 and b2 alone");
}

#[test]
fn a_group_whose_branches_feed_each_other_runs_one_node_at_a_time() {
    let kind = Work::default();
    let catalog = Catalog::builtin().with(kind.clone());
    let mut flow = two([work("a1", 5), work("a2", 5)], [work("b1", 5), work("b2", 5)], Some("stop"));
    flow.connections.retain(|c| c.to.node != "b1");
    let flow = flow.connect("a1", "main", "b1", "main");
    let plan = Plan::compile(&flow, &catalog).expect("compiles");
    assert!(Executor::new(&plan, &catalog).run().succeeded());
    assert_eq!(kind.most.load(Ordering::SeqCst), 1);
}
