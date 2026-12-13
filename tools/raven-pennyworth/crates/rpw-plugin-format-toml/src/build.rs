//! The flow being made from the stages of a file: its nodes, and where the next one connects from.
//!
//! # How it works
//!
//! A file whose stages follow one another makes the flow it always did: each node after the one
//! before it, ends that meet joined by `merge` nodes, and a failure stops the build. One that says
//! `needs` or `when.result` **follows failures** ([`Builder::follow_failures`]): every step gives its
//! failure on the output `error`, the builder keeps the ends where the steps failed beside the ones
//! where they did not, and the nodes of [`gate`](crate::gate) decide from them.

use std::collections::BTreeMap;

use ravenrs_flows::{ERROR_PORT, ErrorPolicy, FlowDefinition, NodeDef, Together};
use rpw_plugin_api::PLUGIN_KEY;
use serde_json::json;

use crate::gate::{After, GATE, SPLIT};

/// An output of a node: `(node, port)`.
pub(crate) type End = (String, String);

/// Where what was made so far ends.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ends {
    /// The outputs the next node connects from.
    ok: Vec<End>,
    /// The outputs that have something when a step of the stage failed.
    failed: Vec<End>,
    /// When `ok` is the end of steps that ran whatever happened: the outputs that had something
    /// before them if nothing had failed.
    before: Option<Vec<End>>,
}

/// How a stage ended, for the ones that need it.
#[derive(Clone, Debug, Default)]
struct Ended {
    /// What has something when nothing failed up to its end, whether it ran or not.
    good: Vec<End>,
    /// What has something when anything failed up to its end.
    bad: Vec<End>,
    /// What has something when it ran and nothing in it failed.
    own_good: Vec<End>,
    /// What has something when something in it failed.
    own_bad: Vec<End>,
}

/// When a stage starts.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Start {
    /// How what came before has to have ended.
    pub(crate) after: After,
    /// Whether only what the stages it needs did themselves counts.
    pub(crate) only_needs: bool,
    /// Whether its steps are switched off, so that it does not run is nothing to say.
    pub(crate) off: bool,
}

pub(crate) struct Builder {
    flow: FlowDefinition,
    ends: Ends,
    follows: bool,
    /// The node at the start of the stage being made.
    gate: Option<String>,
    /// Whether the stage being made is switched off.
    off: bool,
    /// How each stage ended, by its place in the file.
    stages: BTreeMap<usize, Ended>,
}

fn extend(to: &mut Vec<End>, from: impl IntoIterator<Item = End>) {
    for end in from {
        if !to.contains(&end) {
            to.push(end);
        }
    }
}

impl Builder {
    pub(crate) fn new(job: &str) -> Self {
        let flow = FlowDefinition::new(job, job).node(NodeDef::new("start", "manual").title("Início"));
        Self { flow, ends: Self::start(), follows: false, gate: None, off: false, stages: BTreeMap::new() }
    }

    fn start() -> Ends {
        Ends { ok: vec![("start".to_owned(), "main".to_owned())], ..Ends::default() }
    }

    /// From here on a failure does not stop the build. See the [module](self).
    pub(crate) fn follow_failures(&mut self) {
        self.follows = true;
    }

    pub(crate) fn follows_failures(&self) -> bool {
        self.follows
    }

    /// Whether a step of the stage being made may have failed already.
    pub(crate) fn may_have_failed(&self) -> bool {
        !self.ends.failed.is_empty()
    }

    /// Adds `node` with its input `port` connected from each of `from`.
    fn add(&mut self, node: NodeDef, from: &[(&str, &[End])]) {
        let id = node.id.clone();
        let mut flow = std::mem::replace(&mut self.flow, FlowDefinition::new("", "")).node(node);
        for (port, ends) in from {
            for (node, out) in *ends {
                flow = flow.connect(node, out, &id, port);
            }
        }
        self.flow = flow;
    }

    /// Adds `node` after what there is, when `after` says, and goes on from it.
    pub(crate) fn push(&mut self, node: NodeDef, after: After) {
        if !self.follows {
            self.join();
            let id = node.id.clone();
            let from = std::mem::take(&mut self.ends.ok);
            self.add(node, &[("main", &from)]);
            self.ends.ok = vec![(id, "main".to_owned())];
            return;
        }
        if after != After::Always {
            self.split();
        }
        let id = node.id.clone();
        let node = node.on_error(ErrorPolicy::Route);
        let Ends { ok, failed, before } = std::mem::take(&mut self.ends);
        let (done, broke) = ((id.clone(), "main".to_owned()), (id, ERROR_PORT.to_owned()));
        self.ends = match after {
            After::Success => {
                self.add(node, &[("main", &ok)]);
                Ends { ok: vec![done], failed: failed.into_iter().chain([broke]).collect(), before: None }
            }
            After::Failure => {
                self.add(node, &[("main", &failed)]);
                Ends { ok, failed: vec![done, broke], before: None }
            }
            After::Always => {
                self.add(node, &[("main", &ok), ("main", &failed)]);
                Ends {
                    failed: failed.into_iter().chain([broke]).collect(),
                    before: Some(before.unwrap_or(ok)),
                    ok: vec![done],
                }
            }
        };
    }

    /// After steps that ran whatever happened, tells the ends where nothing failed from the others.
    fn split(&mut self) {
        let Some(before) = self.ends.before.take() else { return };
        let id = format!("separa-{}", self.flow.nodes.len());
        let Ends { ok, failed, .. } = std::mem::take(&mut self.ends);
        self.add(
            NodeDef::new(&id, SPLIT).parameter(PLUGIN_KEY, json!("format-toml")),
            &[("main", &ok), ("ok", &before), ("failed", &failed)],
        );
        self.ends = Ends {
            ok: vec![(id.clone(), "ok".to_owned())],
            failed: vec![(id, "failed".to_owned())],
            before: None,
        };
    }

    /// Joins the ends, two at a time, in `merge` nodes that keep one copy of what reached them.
    fn join(&mut self) {
        while self.ends.ok.len() > 1 {
            let b = self.ends.ok.pop().unwrap_or_default();
            let a = self.ends.ok.pop().unwrap_or_default();
            let id = format!("junta-{}", self.flow.nodes.len());
            self.add(
                NodeDef::new(&id, "merge").title("Junta").parameter("mode", json!("first")),
                &[("a", &[a]), ("b", &[b])],
            );
            self.ends.ok.push((id, "main".to_owned()));
        }
    }

    /// Starts the stage `name`, the `index`th, after the stages of `needs`.
    pub(crate) fn begin(&mut self, index: usize, needs: &[usize], name: &str, start: Start) {
        if !self.follows {
            return;
        }
        self.ends = Self::start();
        self.gate = None;
        self.off = start.off;
        if needs.is_empty() {
            return;
        }
        let (mut good, mut bad, mut earlier) = (Vec::new(), Vec::new(), Vec::new());
        for ended in needs.iter().filter_map(|need| self.stages.get(need)) {
            if start.only_needs {
                extend(&mut good, ended.own_good.iter().cloned());
                extend(&mut bad, ended.own_bad.iter().cloned());
                extend(&mut earlier, ended.bad.iter().cloned());
            } else {
                extend(&mut good, ended.good.iter().cloned());
                extend(&mut bad, ended.bad.iter().cloned());
            }
        }
        let id = format!("porta-{}", index + 1);
        let node = NodeDef::new(&id, GATE)
            .title(format!("Começo de {name}"))
            .parameter("stage", json!(name))
            .parameter("after", json!(start.after.name()))
            .parameter("only_needs", json!(start.only_needs))
            .parameter("off", json!(start.off))
            .parameter(PLUGIN_KEY, json!("format-toml"));
        let base = Self::start().ok;
        self.add(node, &[("base", &base), ("main", &good), ("failed", &bad), ("earlier", &earlier)]);
        self.ends = Ends { ok: vec![(id.clone(), "run".to_owned())], ..Ends::default() };
        self.gate = Some(id);
    }

    /// Goes on from the output `port` of the node just added.
    pub(crate) fn leave_by(&mut self, port: &str) {
        for (_, out) in &mut self.ends.ok {
            port.clone_into(out);
        }
    }

    /// Goes on from `end` too, which goes past the node just added.
    pub(crate) fn pass(&mut self, end: End) {
        self.ends.ok.push(end);
        if !self.follows {
            self.join();
        }
    }

    /// Ends the stage, the `index`th, that `skip` leaves when it does not run.
    pub(crate) fn end(&mut self, index: usize, skip: Option<End>) {
        if !self.follows {
            if let Some(skip) = skip {
                self.join();
                self.pass(skip);
            }
            return;
        }
        let Ends { ok: mut good, failed: mut bad, .. } = std::mem::take(&mut self.ends);
        // A stage switched off passes the build on, but did nothing itself.
        let (own_good, own_bad) =
            if self.off { (Vec::new(), Vec::new()) } else { (good.clone(), bad.clone()) };
        good.extend(skip);
        if let Some(gate) = self.gate.take() {
            good.push((gate.clone(), "skip".to_owned()));
            bad.push((gate, "failed".to_owned()));
        }
        self.stages.insert(index, Ended { good, bad, own_good, own_bad });
    }

    /// Where what was made so far ends, to make something else from there with [`go_to`](Self::go_to).
    pub(crate) fn ends(&self) -> Ends {
        self.ends.clone()
    }

    /// Goes on from `ends`.
    pub(crate) fn go_to(&mut self, ends: Ends) {
        self.ends = ends;
    }

    /// How many nodes were made so far.
    pub(crate) fn made(&self) -> usize {
        self.flow.nodes.len()
    }

    /// The nodes made since there were `before`.
    pub(crate) fn made_since(&self, before: usize) -> Vec<String> {
        self.flow.nodes.iter().skip(before).map(|node| node.id.clone()).collect()
    }

    /// Makes `branches`, the nodes of each, run at the same time; with `fail_fast`, the first that
    /// fails stops the others.
    pub(crate) fn side_by_side(&mut self, branches: Vec<Vec<String>>, fail_fast: bool) {
        let branches: Vec<Vec<String>> = branches.into_iter().filter(|nodes| !nodes.is_empty()).collect();
        if branches.len() > 1 {
            let stop_others = fail_fast.then(|| "outro ramo falhou".to_owned());
            self.flow.together.push(Together { branches, stop_others });
        }
    }

    /// Goes on from where all of `branches` end.
    pub(crate) fn meet(&mut self, branches: Vec<Ends>) {
        let mut all = Ends::default();
        for branch in branches {
            extend(&mut all.ok, branch.ok);
            extend(&mut all.failed, branch.failed);
        }
        self.ends = all;
    }

    /// The flow made.
    pub(crate) fn finish(self) -> FlowDefinition {
        self.flow
    }
}
