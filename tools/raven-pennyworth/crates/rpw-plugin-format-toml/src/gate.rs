//! The nodes that take a build where the failures before it say (#1250): the one at the start of a
//! stage that needs others, and the one after a step that runs whatever happened.
//!
//! # Their role
//!
//! A flow stops at the first node that fails. A pipeline that says `needs` or `when.result` goes on:
//! a stage that does not need the one that failed still runs, and so does one that runs only then.
//! There, each step gives its failure on the output `error`, and these nodes read it.
//!
//! # How they work
//!
//! What they know comes by the **input** a token arrives on, never by what it says, so a step of any
//! plugin can give what it likes. They log what they decided, run nothing and can run again.
//!
//! - [`Gate`] (`stage-gate`) starts a stage: `main` gets the good ends of the stages it needs,
//!   `failed` the bad ones, `base` the start of the build. It gives `run` or `skip`, and `failed`
//!   besides when anything before it failed, which the next ones have to know whatever this stage does.
//!   With `only_needs`, `main` and `failed` get what the stages it needs did themselves, and `earlier`
//!   what failed before them: it does not count for the stage, and is passed on.
//! - [`Split`] (`after-always`) follows a step that ran whatever happened: it tells the steps after
//!   it, on `ok` or on `failed`, how the ones before it ended.

use ravenrs_flows::{Item, NodeContext, NodeError, NodeKind, NodeSpec, Ports, Reconciled};
use rpw_plugin_api::BuildScope;
use serde_json::Value;

/// The kind of the node at the start of a stage.
pub(crate) const GATE: &str = "stage-gate";
/// The kind of the node after a step that runs whatever happened.
pub(crate) const SPLIT: &str = "after-always";

/// How what came before a stage or a step has to have ended for it to run: `when.result`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum After {
    /// Nothing failed.
    #[default]
    Success,
    /// Something failed.
    Failure,
    /// Whatever happened.
    Always,
}

impl After {
    /// The one a file calls `name`.
    pub(crate) fn named(name: &str) -> Option<Self> {
        match name {
            "success" => Some(Self::Success),
            "failure" => Some(Self::Failure),
            "always" => Some(Self::Always),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Always => "always",
        }
    }
}

/// The first item of the first of `ports` that has one.
fn first(cx: &NodeContext<'_>, ports: &[&str]) -> Vec<Item> {
    ports.iter().find_map(|port| cx.input(port).first()).cloned().into_iter().collect()
}

/// The node at the start of a stage. See the [module](self).
pub(crate) struct Gate;

impl NodeKind for Gate {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new(GATE, 1)
            .title("Começo do estágio")
            .input("base")
            .input("main")
            .input("failed")
            .input("earlier")
            .output("run")
            .output("skip")
            .output("failed")
            .requires("after")
    }

    fn reconcile(&self, _: &NodeContext<'_>) -> Reconciled {
        Reconciled::NotDone
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let said = |name: &str| cx.parameter(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let after = After::named(&said("after"))
            .ok_or_else(|| NodeError::new(format!("o estágio não roda depois de {:?}", said("after"))))?;
        let failed = !cx.input("failed").is_empty();
        let alone = cx.parameter("only_needs").and_then(Value::as_bool).unwrap_or(false);
        // What did not run is neither well nor badly ended: alone, the stage waits for one that ran.
        let ran = !alone || failed || !cx.input("main").is_empty();
        let runs = match after {
            After::Success => ran && !failed,
            After::Failure => failed,
            After::Always => ran,
        };
        let token = first(cx, &["base", "main", "failed"]);
        let off = cx.parameter("off").and_then(Value::as_bool).unwrap_or(false);
        if !runs
            && !off
            && let Ok(build) = BuildScope::of(cx)
        {
            let why = match (failed, ran) {
                (true, _) => "algo antes dele falhou",
                (false, true) => "nada antes dele falhou",
                (false, false) => "nada do que ele espera rodou",
            };
            build.log("", &format!("o estágio {} não roda: {why}", said("stage")));
        }
        let mut ports = Ports::from([((if runs { "run" } else { "skip" }).to_owned(), token.clone())]);
        if failed || !cx.input("earlier").is_empty() {
            ports.insert("failed".to_owned(), token);
        }
        Ok(ports)
    }
}

/// The node after a step that ran whatever happened. See the [module](self).
pub(crate) struct Split;

impl NodeKind for Split {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new(SPLIT, 1)
            .title("Depois de um passo que sempre roda")
            .input("main")
            .input("ok")
            .input("failed")
            .output("ok")
            .output("failed")
    }

    fn reconcile(&self, _: &NodeContext<'_>) -> Reconciled {
        Reconciled::NotDone
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let (port, token) = if cx.input("failed").is_empty() {
            ("ok", first(cx, &["ok", "main"]))
        } else {
            ("failed", first(cx, &["failed"]))
        };
        Ok(Ports::from([(port.to_owned(), token)]))
    }
}
