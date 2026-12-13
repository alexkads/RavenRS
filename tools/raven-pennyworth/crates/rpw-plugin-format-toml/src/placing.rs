//! Where a build runs, as `.rpw.toml` says it: `pipeline.agent`, the table `[placement]` and the
//! `when` of text (#1216).
//!
//! # Its role
//!
//! The core places a build by what its pipeline wants ([`Wants`](https://github.com/alexkads/RavenRS/blob/master/tools/raven-pennyworth/crates/rpw-core/src/placement.rs)),
//! read from the settings of `Pipeline::agent`. This module writes those settings from the file,
//! with every mistake on its line.
//!
//! # How it works
//!
//! - `agent = { requires = […], prefers = […], pin = true }` is what the machine has to have, what is
//!   better if it has, and whether the build may be moved. `label` keeps meaning a label.
//! - `[placement]` is how to choose among the machines that serve. It goes in the same settings, under
//!   `placement`, so a pipeline that only has it still runs anywhere.
//! - `docker` and `kubernetes` bring a machine up for the build: nothing is chosen, so nothing here
//!   goes with them.

use ravenrs_flows::NodeDef;
use rpw_plugin_api::{BY_MACHINE_KEY, Condition, STAGE_KEY, Use, WHEN};
use serde_json::{Map, Value, json};
use toml::de::DeValue;

use crate::read::{Node, Reader, json_of};

/// The id of an agent that is any machine serving, with no launcher nor label.
pub(crate) const MACHINE: &str = "machine";

pub(crate) const AGENT: &[&str] =
    &["label", "requires", "prefers", "pin", "redistribute", "docker", "kubernetes"];
pub(crate) const PLACEMENT: &[&str] =
    &["strategy", "min_gain", "min_gain_secs", "max_moves", "max_wait", "avoid", "weights", "decide"];
pub(crate) const WEIGHTS: &[&str] = &["memory", "cpu", "warm"];
pub(crate) const STRATEGIES: &[&str] = &["fastest", "local-first", "spread", "stay"];

/// What brings a machine up, or names one: one of them at most.
const KINDS: [&str; 3] = ["label", "docker", "kubernetes"];

/// The agent of a pipeline: `agent`, of `[pipeline]`, and the table `[placement]`.
pub(crate) fn agent_of(
    reader: &mut Reader<'_>,
    agent: Option<&Node<'_>>,
    placement: Option<&Node<'_>>,
) -> Option<Use> {
    let said = agent.and_then(|node| asked_of(reader, node));
    let Some(node) = placement else { return said };
    let how = placement_of(reader, node);
    match said {
        None => Some(machine(json!({ "placement": how }))),
        Some(mut agent) if agent.plugin.is_none() => {
            if let Some(settings) = agent.settings.as_object_mut() {
                settings.insert("placement".to_owned(), how);
            }
            Some(agent)
        }
        Some(agent) => {
            reader.error(
                &node.span(),
                format!(
                    "[placement] não vale com agent = {{ {} = … }}, que sobe a própria máquina",
                    agent.id
                ),
            );
            Some(agent)
        }
    }
}

fn machine(settings: Value) -> Use {
    Use { id: MACHINE.to_owned(), plugin: None, settings }
}

fn asked_of(reader: &mut Reader<'_>, node: &Node<'_>) -> Option<Use> {
    let table = match node.get_ref() {
        DeValue::String(text) if text.as_ref() == "any" => return None,
        DeValue::Table(table) => table,
        _ => {
            reader.error(&node.span(), "agent é \"any\" ou uma tabela, como { requires = [\"os:linux\"] }");
            return None;
        }
    };
    let fields = reader.fields(table, AGENT, "agent");
    let kinds: Vec<&str> = KINDS.into_iter().filter(|kind| fields.contains_key(*kind)).collect();
    if fields.is_empty() || kinds.len() > 1 {
        reader.error(
            &node.span(),
            "agent diz no máximo um de label, docker ou kubernetes, ou o que a máquina precisa ter, como requires",
        );
        return None;
    }
    if let Some(launcher) = kinds.first().filter(|kind| **kind != "label") {
        if let Some(other) = fields.iter().find(|(name, _)| name.as_str() != *launcher) {
            reader.error(
                &other.1.span(),
                format!("agent.{} não vale com {launcher}, que sobe a própria máquina", other.0),
            );
        }
        return Some(Use::new(*launcher, *launcher, json_of(fields[*launcher])));
    }
    let mut settings = Map::new();
    for (name, value) in fields {
        let what = format!("agent.{name}");
        let read = match name.as_str() {
            "label" => reader.text(value, &what).map(|label| json!(label)),
            "requires" | "prefers" => Some(json!(tags(reader, value, &what))),
            _ => reader.boolean(value, &what).map(|on| json!(on)),
        };
        if let Some(read) = read {
            settings.insert(name, read);
        }
    }
    let id = if settings.contains_key("label") { "label" } else { MACHINE };
    Some(Use { id: id.to_owned(), plugin: None, settings: Value::Object(settings) })
}

/// `["os:linux", "tool:cargo"]`: the tags of a machine.
fn tags(reader: &mut Reader<'_>, node: &Node<'_>, what: &str) -> Vec<String> {
    let tags = reader.texts(node, what);
    if tags.iter().any(|tag| tag.trim().is_empty()) {
        reader.error(&node.span(), format!("{what} tem um item vazio"));
    }
    tags
}

fn placement_of(reader: &mut Reader<'_>, node: &Node<'_>) -> Value {
    let Some(table) = reader.table(node, "placement") else { return json!({}) };
    let mut how = Map::new();
    for (name, value) in reader.fields(table, PLACEMENT, "placement") {
        let what = format!("placement.{name}");
        let (key, read) = match name.as_str() {
            "strategy" => ("strategy", strategy(reader, value)),
            "min_gain" => ("min_gain", percent(reader, value)),
            "min_gain_secs" => ("min_gain_ms", whole(reader, value, &what).map(|n| json!(n * 1000))),
            "max_moves" => ("max_moves", whole(reader, value, &what).map(|n| json!(n))),
            "max_wait" => ("max_wait_ms", reader.duration(value, &what).map(|ms| json!(ms))),
            "avoid" => ("avoid", Some(json!(tags(reader, value, &what)))),
            "weights" => ("weights", weights(reader, value)),
            _ => ("decide", reader.text(value, &what).map(|script| json!(script))),
        };
        if let Some(read) = read {
            how.insert(key.to_owned(), read);
        }
    }
    Value::Object(how)
}

fn strategy(reader: &mut Reader<'_>, node: &Node<'_>) -> Option<Value> {
    let word = reader.text(node, "placement.strategy")?;
    if !STRATEGIES.contains(&word.as_str()) {
        let known = STRATEGIES.join(", ");
        reader.error(&node.span(), format!("placement.strategy: {word} não existe; use {known}"));
        return None;
    }
    Some(json!(word))
}

/// `"20%"`, as 0.2.
fn percent(reader: &mut Reader<'_>, node: &Node<'_>) -> Option<Value> {
    let text = reader.text(node, "placement.min_gain")?;
    let read = text.trim().strip_suffix('%').and_then(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 100);
    if read.is_none() {
        reader
            .error(&node.span(), format!("placement.min_gain: {text:?} não serve; use de \"0%\" a \"99%\""));
    }
    read.map(|n| json!(f64::from(n) / 100.0))
}

/// A whole number from 0 to a million.
fn whole(reader: &mut Reader<'_>, node: &Node<'_>, what: &str) -> Option<i64> {
    let read = reader.integer(node, what)?;
    if !(0..=1_000_000).contains(&read) {
        reader.error(&node.span(), format!("{what}: {read} está fora; use de 0 a 1000000"));
        return None;
    }
    Some(read)
}

fn weights(reader: &mut Reader<'_>, node: &Node<'_>) -> Option<Value> {
    let table = reader.table(node, "placement.weights")?;
    let mut read = Map::new();
    for (name, value) in reader.fields(table, WEIGHTS, "placement.weights") {
        match json_of(value).as_f64().filter(|weight| (0.0..=10.0).contains(weight)) {
            Some(weight) => {
                read.insert(name, json!(weight));
            }
            None => reader.error(&value.span(), format!("placement.weights.{name}: o peso vai de 0 a 10")),
        }
    }
    Some(Value::Object(read))
}

/// The condition of `when = "os == 'linux'"`.
pub(crate) fn condition(reader: &mut Reader<'_>, node: &Node<'_>) -> Option<Condition> {
    let text = reader.text(node, "when")?;
    match Condition::parse(&text) {
        Ok(condition) => Some(condition),
        Err(why) => {
            reader.error(&node.span(), format!("when: {why}"));
            None
        }
    }
}

/// The node that goes before what `condition` holds back, in `stage`.
pub(crate) fn gate(id: &str, condition: &Condition, stage: &str) -> NodeDef {
    let words = condition.text().replace(['[', ']'], "");
    NodeDef::new(id, WHEN)
        .title(format!("Quando {words}"))
        .parameter("condition", json!(condition.text()))
        .parameter(STAGE_KEY, json!(stage))
}

/// Marks `def` as a step that runs or not by its machine, when `by_machine`.
pub(crate) fn marked(def: NodeDef, by_machine: bool) -> NodeDef {
    if by_machine { def.parameter(BY_MACHINE_KEY, json!(true)) } else { def }
}
