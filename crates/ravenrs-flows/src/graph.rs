//! The bridge to the canvas: a flow drawn as a [`FlowGraph`] for the `FlowCanvas`, the drawing
//! read back into the flow, and the [`FlowRunRules`] its debugger follows. Each node's setup
//! rides in its card's `data` and the flow's name in the graph's, so copying, pasting and undoing
//! on the canvas keep them; the drawing itself reads none of it, so no automation rule goes into
//! the geometry. Above `definition` and `catalog`.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ravenrs_graphics::flow::{
    FlowEdge, FlowEndpoint, FlowGate, FlowGraph, FlowNode, FlowNodeStatus, FlowPort, FlowRunRules,
    PortDirection,
};

use serde_json::{Value, json};

use crate::catalog::{Catalog, NodeKind, NodeSpec};
use crate::definition::{Connection, FORMAT, FlowDefinition, NodeDef, PortRef};

/// The field of a card's `data`, and of the graph's, that holds what a flow keeps there.
pub const GRAPH_KEY: &str = "flow";

/// What the drawing puts before the name of an input that has an output of the same name. On
/// the canvas a port's id is unique within its node, and in a flow an input and an output may
/// share a name (`main`, in most kinds), so the drawn input is `in:main`.
const INPUT_MARK: &str = "in:";

/// The flow's name of a port drawn as `id`: the drawn id without the mark an input takes when
/// an output shares its name.
pub fn port_name(id: &str) -> &str {
    id.strip_prefix(INPUT_MARK).unwrap_or(id)
}

/// The id the drawing gives the input `name` of a kind with these `outputs`.
fn drawn_input(outputs: &[String], name: &str) -> String {
    if outputs.iter().any(|o| o == name) { format!("{INPUT_MARK}{name}") } else { name.to_owned() }
}

/// The card of a node of the kind `spec` says, with its ports: what
/// [`FlowDefinition::to_graph`] draws for each node, and what an app's toolbox offers to drag
/// in, so both name the ports alike. A kind whose outputs depend on how the node is set up shows
/// here the ones it starts with; [`Catalog::refresh_ports`] gives the card the others.
pub fn card(spec: &NodeSpec, id: &str, title: impl Into<String>) -> FlowNode {
    let mut card = FlowNode::new(id, &spec.kind, title, 0.0, 0.0);
    for port in &spec.inputs {
        card = card.port(FlowPort::input(drawn_input(&spec.outputs, port)));
    }
    for port in &spec.outputs {
        // Two cases of a switch with the same name are one way out.
        if card.find_port(port).is_none() {
            card = card.port(FlowPort::output(port));
        }
    }
    card
}

/// The old and the new name of the output that changed its name between these ports of a card:
/// as many outputs as before, and only one, in the same place, is another.
fn renamed_output(before: &[FlowPort], after: &[FlowPort]) -> Option<(String, String)> {
    fn outputs(ports: &[FlowPort]) -> Vec<&str> {
        ports.iter().filter(|p| p.direction == PortDirection::Output).map(|p| p.id.as_str()).collect()
    }
    let (before, after) = (outputs(before), outputs(after));
    if before.len() != after.len() {
        return None;
    }
    let mut changed = before.iter().zip(&after).filter(|(old, new)| old != new);
    let (old, new) = changed.next()?;
    changed.next().is_none().then(|| ((*old).to_owned(), (*new).to_owned()))
}

/// What `kind` says about itself, with the outputs `node` has as it is set up.
fn spec_of(kind: &dyn NodeKind, node: &NodeDef) -> NodeSpec {
    NodeSpec { outputs: kind.outputs(node), ..kind.spec() }
}

/// The node `card` stands for: the setup in its `data`, or none, under the card's id and kind.
fn node_of(card: &FlowNode) -> NodeDef {
    let kept =
        card.data.get(GRAPH_KEY).and_then(|setup| serde_json::from_value::<NodeDef>(setup.clone()).ok());
    let mut node = kept.unwrap_or_else(|| NodeDef::new(&card.id, &card.kind));
    node.id = card.id.clone();
    node.kind = card.kind.clone();
    node
}

/// How far apart [`FlowDefinition::to_graph`] puts the nodes it lays out.
const STEP: (f32, f32) = (260.0, 120.0);

fn title_of(node: &NodeDef, catalog: &Catalog) -> String {
    node.title.clone().unwrap_or_else(|| match catalog.get(&node.kind, node.version) {
        Some(kind) => kind.spec().title,
        None => node.kind.clone(),
    })
}

fn edge_id(c: &Connection) -> String {
    format!("{}.{}>{}.{}", c.from.node, c.from.port, c.to.node, c.to.port)
}

impl FlowDefinition {
    /// The flow drawn for a `FlowCanvas`: a node card per node, with the ports its kind gives it
    /// as it is set up (a switch has an output for each case), titled by its title or its kind's,
    /// shown as disabled when it is, and the node's whole setup in its `data`; one connection per
    /// connection; the flow's id, name and revision in the graph's `data`. The nodes are laid out
    /// in columns by how far they are from a start, which the app then moves as the person draws.
    pub fn to_graph(&self, catalog: &Catalog) -> FlowGraph {
        let depth = depths(self);
        let mut rows: BTreeMap<usize, usize> = BTreeMap::new();
        let mut graph = FlowGraph::new();
        graph.data = json!({ GRAPH_KEY: { "id": self.id, "name": self.name, "revision": self.revision } });
        for node in &self.nodes {
            let col = depth.get(node.id.as_str()).copied().unwrap_or(0);
            let row = rows.entry(col).or_default();
            let mut card = match catalog.get(&node.kind, node.version) {
                Some(kind) => self::card(&spec_of(kind, node), &node.id, title_of(node, catalog)),
                None => FlowNode::new(&node.id, &node.kind, title_of(node, catalog), 0.0, 0.0),
            };
            card.x = col as f32 * STEP.0;
            card.y = *row as f32 * STEP.1;
            *row += 1;
            if node.disabled {
                card.status = FlowNodeStatus::Disabled;
            }
            card.data = json!({ GRAPH_KEY: node });
            graph.nodes.push(card);
        }
        for c in &self.connections {
            let outputs = self
                .nodes
                .iter()
                .find(|n| n.id == c.to.node)
                .and_then(|n| catalog.get(&n.kind, n.version).map(|kind| kind.outputs(n)))
                .unwrap_or_default();
            graph.edges.push(FlowEdge::new(
                edge_id(c),
                FlowEndpoint::new(&c.from.node, &c.from.port),
                FlowEndpoint::new(&c.to.node, drawn_input(&outputs, &c.to.port)),
            ));
        }
        graph
    }

    /// The flow as the person left the drawing: its id, name and revision from the graph's
    /// `data`, its nodes and connections the graph's, in the graph's order. Each node takes its
    /// setup from its card's `data`, so a pasted card brings the setup of the node it was copied
    /// from under its new id; a card with none (drawn from the toolbox) starts with no
    /// parameters. A title the person typed over the kind's is kept, and the disabled look sets
    /// `disabled`. Groups are drawing only, and are left out.
    pub fn from_graph(graph: &FlowGraph, catalog: &Catalog) -> FlowDefinition {
        let head = graph.data.get(GRAPH_KEY);
        let text =
            |key: &str| head.and_then(|h| h.get(key)).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut flow = FlowDefinition::new(text("id"), text("name"));
        flow.format = FORMAT;
        flow.revision = head.and_then(|h| h.get("revision")).and_then(Value::as_u64).unwrap_or(0) as u32;
        for card in graph.nodes.iter().filter(|n| !n.group) {
            let mut node = node_of(card);
            node.title = None;
            if card.title != title_of(&node, catalog) {
                node.title = Some(card.title.clone());
            }
            node.disabled = card.status == FlowNodeStatus::Disabled;
            flow.nodes.push(node);
        }
        let kept: BTreeSet<&str> = flow.nodes.iter().map(|n| n.id.as_str()).collect();
        for edge in &graph.edges {
            if kept.contains(edge.from.node.as_str()) && kept.contains(edge.to.node.as_str()) {
                flow.connections.push(Connection {
                    from: PortRef::new(&edge.from.node, &edge.from.port),
                    to: PortRef::new(&edge.to.node, port_name(&edge.to.port)),
                });
            }
        }
        flow
    }
}

impl Catalog {
    /// Gives the card `id` of `graph` the ports its node has as it is set up now, the same ones
    /// [`FlowDefinition::to_graph`] draws. Call it after changing the setup in the card's `data`:
    /// a switch has an output for each of its cases.
    ///
    /// An output that only changed its name, with as many outputs as before and every other one in
    /// its place, takes its connections, its side and its label to the new name. Otherwise the
    /// connections of an output that is no longer there leave with it; the others stay, and a port
    /// that stays keeps the side and the label the app gave it. A card of a kind the catalog does
    /// not have is left as it is.
    ///
    /// ```
    /// use ravenrs_flows::{Catalog, FlowDefinition, GRAPH_KEY, NodeDef};
    /// use serde_json::json;
    ///
    /// let catalog = Catalog::builtin();
    /// let flow = FlowDefinition::new("f1", "By state").node(NodeDef::new("state", "switch"));
    /// let mut graph = flow.to_graph(&catalog);
    /// graph.nodes[0].data[GRAPH_KEY]["parameters"] = json!({ "value": "[uf]", "cases": ["SP", "RJ"] });
    /// catalog.refresh_ports(&mut graph, "state");
    ///
    /// let ports: Vec<&str> = graph.nodes[0].ports.iter().map(|p| p.id.as_str()).collect();
    /// assert_eq!(ports, ["main", "SP", "RJ", "otherwise"]);
    /// ```
    pub fn refresh_ports(&self, graph: &mut FlowGraph, id: &str) {
        let Some(card) = graph.find_node_mut(id) else { return };
        let node = node_of(card);
        let Some(kind) = self.get(&node.kind, node.version) else { return };
        let spec = spec_of(kind, &node);
        let before = std::mem::take(&mut card.ports);
        card.ports = self::card(&spec, id, "").ports;
        let renamed = renamed_output(&before, &card.ports);
        for port in &mut card.ports {
            let mut name = port_name(&port.id);
            if let Some((old, new)) = &renamed
                && port.direction == PortDirection::Output
                && port.id == *new
            {
                name = old;
            }
            let same = |p: &&FlowPort| p.direction == port.direction && port_name(&p.id) == name;
            if let Some(kept) = before.iter().find(same) {
                *port = FlowPort { id: port.id.clone(), ..kept.clone() };
            }
        }
        if let Some((old, new)) = &renamed {
            for edge in graph.edges.iter_mut().filter(|e| e.from.node == id && e.from.port == *old) {
                edge.from.port.clone_from(new);
            }
        }
        // Only what was an output of the card: a connection from the error output, which no card
        // draws, is not the setup's to take.
        let gone = |port: &str| {
            before.iter().any(|p| p.id == port && p.direction == PortDirection::Output)
                && !spec.outputs.iter().any(|o| o == port)
        };
        graph.edges.retain(|edge| edge.from.node != id || !gone(&edge.from.port));
        // The way in changes its drawn name when an output takes, or gives back, the same one.
        for edge in graph.edges.iter_mut().filter(|edge| edge.to.node == id) {
            edge.to.port = drawn_input(&spec.outputs, port_name(&edge.to.port));
        }
    }

    /// How the `FlowCanvas` debugger moves through `flow`: a trigger starts, a branch chooses
    /// one way out, a node that leads nowhere in the flow ends, any other node passes on; a node
    /// the flow does not have (a note) and connections it does not have are left out.
    ///
    /// The rules are taken from the flow as it is now: when the person changes the flow, ask
    /// for them again.
    pub fn run_rules(&self, flow: &FlowDefinition) -> FlowRunRules {
        let leads: BTreeSet<&str> = flow.connections.iter().map(|c| c.from.node.as_str()).collect();
        let gates: BTreeMap<String, FlowGate> = flow
            .nodes
            .iter()
            .map(|node| {
                let spec = self.get(&node.kind, node.version).map(|k| k.spec());
                let gate = match spec {
                    Some(s) if s.trigger => FlowGate::Start,
                    _ if !leads.contains(node.id.as_str()) => FlowGate::End,
                    Some(s) if s.chooses => FlowGate::Choose,
                    _ => FlowGate::Pass,
                };
                (node.id.clone(), gate)
            })
            .collect();
        let edges: BTreeSet<String> = flow.connections.iter().map(edge_id).collect();
        FlowRunRules {
            gate: Rc::new(move |node: &FlowNode| gates.get(&node.id).copied().unwrap_or(FlowGate::Outside)),
            follows: Rc::new(move |edge: &FlowEdge| {
                edges.contains(&format!(
                    "{}.{}>{}.{}",
                    edge.from.node,
                    edge.from.port,
                    edge.to.node,
                    port_name(&edge.to.port)
                ))
            }),
        }
    }
}

/// How many connections each node is from a node nothing feeds, by the longest way, going
/// round no more than once.
fn depths(flow: &FlowDefinition) -> BTreeMap<&str, usize> {
    let mut depth: BTreeMap<&str, usize> = flow.nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    for _ in 0..flow.nodes.len() {
        let mut moved = false;
        for c in &flow.connections {
            let from = depth.get(c.from.node.as_str()).copied().unwrap_or(0);
            if let Some(to) = depth.get_mut(c.to.node.as_str())
                && *to < from + 1
                && from + 1 < flow.nodes.len()
            {
                *to = from + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    depth
}
