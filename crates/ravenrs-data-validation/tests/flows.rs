//! The node `validate` in a flow, with the feature `flows`.
#![cfg(feature = "flows")]
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use ravenrs_data_validation::with_validation;
use ravenrs_flows::{
    Catalog, ERROR_PORT, ErrorPolicy, Executor, FixedClock, FlowDefinition, NodeDef, Plan, Run,
};
use serde_json::{Value, json};

fn run(schema: Value) -> Run {
    let catalog = with_validation(Catalog::builtin());
    let items = json!([{ "total": 10 }, { "total": "ten" }, {}]);
    let flow = FlowDefinition::new("f", "validate")
        .node(NodeDef::new("start", "manual").parameter("items", items))
        .node(NodeDef::new("check", "validate").parameter("schema", schema).on_error(ErrorPolicy::Route))
        .connect("start", "main", "check", "main");
    let plan = Plan::compile(&flow, &catalog).expect("a flow the catalog knows");
    Executor::new(&plan, &catalog).clock(FixedClock(0)).run()
}

#[test]
fn what_fits_goes_on_and_the_rest_goes_to_the_error_output_saying_where() {
    let run = run(json!({ "required": ["total"], "properties": { "total": { "type": "number" } } }));
    let of = |port: &str| run.output("check", port).iter().map(|item| item.json.clone()).collect::<Vec<_>>();
    assert_eq!(of("main"), [json!({ "total": 10 })]);
    assert_eq!(
        of(ERROR_PORT),
        [
            json!({ "total": "ten", "error": "/total: must be number, not string" }),
            json!({ "error": "/total: is required" }),
        ]
    );
}

#[test]
fn a_schema_that_cannot_be_read_lets_nothing_through() {
    let run = run(json!({ "format": "date" }));
    assert!(run.output("check", "main").is_empty());
}
