//! The node `validate` of a flow.

use ravenrs_flows::nodes::MAIN;
use ravenrs_flows::{Catalog, ERROR_PORT, Item, NodeContext, NodeError, NodeKind, NodeSpec, Ports};

use crate::Schema;

/// The node `validate`: the items that fit its parameter `schema` go on as they came. The
/// others go to the error output, each saying under `error` what is wrong and where, so a flow
/// never goes on with wrong data. A schema that cannot be read fails the node.
#[derive(Clone, Copy, Debug, Default)]
pub struct Validate;

impl NodeKind for Validate {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new("validate", 1).title("Validate").input(MAIN).output(MAIN).requires("schema")
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let Some(schema) = cx.parameter("schema") else {
            return Err(NodeError::new("the parameter schema is missing"));
        };
        let schema =
            Schema::new(schema).map_err(|error| NodeError::new(format!("the parameter schema: {error}")))?;
        let (mut fits, mut wrong): (Vec<Item>, Vec<Item>) = (Vec::new(), Vec::new());
        for item in cx.input(MAIN) {
            cx.check()?;
            match schema.validate(&item.json) {
                Ok(()) => fits.push(item.clone()),
                Err(violations) => {
                    let said: Vec<String> = violations.iter().map(ToString::to_string).collect();
                    wrong.push(item.failed(&said.join("; ")));
                }
            }
        }
        Ok(Ports::from([(MAIN.to_owned(), fits), (ERROR_PORT.to_owned(), wrong)]))
    }
}

/// `catalog` with the node `validate`.
pub fn with_validation(catalog: Catalog) -> Catalog {
    catalog.with(Validate)
}
