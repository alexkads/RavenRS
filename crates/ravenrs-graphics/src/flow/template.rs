//! Diagrams to start from: a graph whose texts hold `{{ key }}` where each person puts their own
//! words, and the list of those keys.
//!
//! The texts of a diagram may hold other expressions, such as `{{ item.name }}`, that only a run of
//! the flow works out. A template fills in the keys it declares and leaves every other expression as
//! it is written, so both live in the same text.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Range;

use ravenrs_criteria::{Criteria, Part, Template};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{FlowGraph, FlowNode, NODE_REFS};

/// A parameter of a [`FlowTemplate`]: what its `{{ key }}` stands for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct FlowParam {
    /// What the texts write between the braces, unique in its template.
    pub key: String,
    /// What a form calls it.
    pub label: String,
    /// What goes in its place when no value is given.
    #[serde(default)]
    pub default: String,
}

/// A text of a diagram that becomes a parameter, for [`FlowTemplate::from_graph`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct FlowMark {
    /// The words to take out of the diagram, as they are written in it. They become the
    /// parameter's default.
    pub text: String,
    /// The parameter's key.
    pub key: String,
    /// What a form calls the parameter.
    pub label: String,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl FlowMark {
    /// Makes `text` the parameter `key`, called by its key until [`Self::label`] says otherwise.
    pub fn new(text: impl Into<String>, key: impl Into<String>) -> Self {
        let key = key.into();
        Self { text: text.into(), label: key.clone(), key }
    }

    /// What a form calls the parameter.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

/// A diagram to start from, with parameters in its texts.
///
/// A parameter stands where a text holds its key alone between braces, `{{ store }}`, in the title
/// and the subtitle of a node, in the names of its ports and in the texts inside its
/// [`data`](FlowNode::data). Keys, ids and what [`NODE_REFS`] points at are never texts. An
/// expression the template does not declare, or one that does more than name a parameter, stays as
/// it is written, for the run of the flow. `\{{` writes two braces and starts nothing.
///
/// ```
/// use std::collections::BTreeMap;
/// use ravenrs_graphics::flow::{FlowGraph, FlowNode, FlowTemplate};
///
/// let welcome = FlowNode::new("hi", "message", "Welcome to {{ store }}, {{ item.name }}", 0.0, 0.0);
/// let template = FlowTemplate::new("Welcome", FlowGraph::new().node(welcome))
///     .describe("Greets whoever writes for the first time")
///     .tag("Sales")
///     .param("store", "Name of the store", "My store");
/// assert_eq!(template.uses("store"), 1);
///
/// let values = BTreeMap::from([("store".to_owned(), "Raven Bakery".to_owned())]);
/// let graph = template.instantiate(&values)?;
/// assert_eq!(graph.nodes[0].title, "Welcome to Raven Bakery, {{ item.name }}");
/// # Ok::<(), ravenrs_graphics::flow::FlowTemplateError>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct FlowTemplate {
    /// What it is called.
    pub name: String,
    /// A line on what it is for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// What a gallery groups and filters it by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    params: Vec<FlowParam>,
    /// The diagram, with the parameters in its texts.
    pub graph: FlowGraph,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl FlowTemplate {
    /// A template of `graph` called `name`, with no parameters yet.
    pub fn new(name: impl Into<String>, graph: FlowGraph) -> Self {
        Self { name: name.into(), graph, ..Self::default() }
    }

    /// With a line on what it is for.
    pub fn describe(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// With one more tag.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Declares the parameter `key`, which a form calls `label` and which is `default` when no
    /// value is given. Declaring a key again replaces it.
    pub fn param(
        mut self,
        key: impl Into<String>,
        label: impl Into<String>,
        default: impl Into<String>,
    ) -> Self {
        let param = FlowParam { key: key.into(), label: label.into(), default: default.into() };
        match self.params.iter_mut().find(|p| p.key == param.key) {
            Some(declared) => *declared = param,
            None => self.params.push(param),
        }
        self
    }

    /// Its parameters, in the order they were declared.
    pub fn params(&self) -> &[FlowParam] {
        &self.params
    }

    /// In how many texts of the diagram `key` stands as a parameter, declared or not yet. A text
    /// that cannot be read counts none.
    pub fn uses(&self, key: &str) -> usize {
        let mut nodes = self.graph.nodes.clone();
        nodes
            .iter_mut()
            .flat_map(texts)
            .filter(|text| {
                expressions(text)
                    .is_ok_and(|found| found.iter().any(|(path, _)| path.as_deref() == Some(key)))
            })
            .count()
    }

    /// The diagram with each parameter's value in its place, or its default when `values` has
    /// none. A value goes in as it is written, so it may hold an expression of the run; a
    /// parameter named inside a value is not filled in.
    ///
    /// # Errors
    ///
    /// When `values` has a key the template does not declare, or when a text cannot be read, as one
    /// whose `{{` is never closed, before or after the values go in.
    pub fn instantiate(&self, values: &BTreeMap<String, String>) -> Result<FlowGraph, FlowTemplateError> {
        if let Some(key) = values.keys().find(|key| !self.params.iter().any(|p| p.key == **key)) {
            return Err(FlowTemplateError::UnknownKey(key.clone()));
        }
        let mut graph = self.graph.clone();
        for node in &mut graph.nodes {
            let id = node.id.clone();
            for text in texts(node) {
                *text = fill(text, &self.params, values).map_err(|message| {
                    FlowTemplateError::Unreadable { node: id.clone(), text: text.clone(), message }
                })?;
            }
        }
        Ok(graph)
    }

    /// Makes a template called `name` of a finished diagram: each mark's words, wherever the texts
    /// of the diagram have them, become its parameter, with those words as its default. So the
    /// template with no values gives `graph` back. Where two marks could both go, the longer one
    /// does. Words inside an expression, or right after a `{` or a `\`, where braces would mean
    /// something else, stay as they are. [`Self::uses`] says how many texts a mark reached.
    ///
    /// # Errors
    ///
    /// When a mark has no words or a key that cannot be written between braces, when two marks
    /// have the same key, when the diagram already uses a key as an expression of its own, or when
    /// a text cannot be read.
    pub fn from_graph(
        name: impl Into<String>,
        mut graph: FlowGraph,
        marks: impl IntoIterator<Item = FlowMark>,
    ) -> Result<Self, FlowTemplateError> {
        let mut params: Vec<FlowParam> = Vec::new();
        // The words of each mark, and what is written in their place.
        let mut holes: Vec<(String, String)> = Vec::new();
        for mark in marks {
            if params.iter().any(|p| p.key == mark.key) {
                return Err(FlowTemplateError::RepeatedKey(mark.key));
            }
            let Some(hole) = hole(&mark.key).filter(|_| !mark.text.is_empty()) else {
                return Err(FlowTemplateError::BadMark(mark.key));
            };
            holes.push((mark.text.clone(), hole));
            params.push(FlowParam { key: mark.key, label: mark.label, default: mark.text });
        }
        holes.sort_by_key(|(words, _)| Reverse(words.len()));
        for node in &mut graph.nodes {
            let id = node.id.clone();
            for text in texts(node) {
                let found = expressions(text).map_err(|message| FlowTemplateError::Unreadable {
                    node: id.clone(),
                    text: text.clone(),
                    message,
                })?;
                if let Some(key) = found
                    .iter()
                    .filter_map(|(path, _)| path.as_ref())
                    .find(|path| params.iter().any(|p| p.key == **path))
                {
                    return Err(FlowTemplateError::KeyInUse { key: key.clone(), node: id });
                }
                *text = open(text, &found, &holes);
            }
        }
        Ok(Self { name: name.into(), params, graph, ..Self::default() })
    }
}

/// Why a [`FlowTemplate`] could not be made or used.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum FlowTemplateError {
    /// A value was given for this key, which the template does not declare.
    UnknownKey(String),
    /// A text of the diagram cannot be read.
    Unreadable {
        /// The node it is in.
        node: String,
        /// The text.
        text: String,
        /// What is wrong with it.
        message: String,
    },
    /// The mark of this key has no words, or its key cannot be written between braces.
    BadMark(String),
    /// Two marks have this key.
    RepeatedKey(String),
    /// The diagram already has an expression that reads as this key.
    KeyInUse {
        /// The key.
        key: String,
        /// The node whose text has it.
        node: String,
    },
}

impl std::fmt::Display for FlowTemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownKey(key) => write!(f, "the template has no parameter \"{key}\""),
            Self::Unreadable { node, text, message } => {
                write!(f, "node \"{node}\" has a text that cannot be read, \"{text}\": {message}")
            }
            Self::BadMark(key) => {
                write!(f, "the mark \"{key}\" has no words, or a key that cannot go between braces")
            }
            Self::RepeatedKey(key) => write!(f, "two marks are called \"{key}\""),
            Self::KeyInUse { key, node } => {
                write!(f, "node \"{node}\" already uses \"{key}\" as an expression of its own")
            }
        }
    }
}

impl std::error::Error for FlowTemplateError {}

/// The texts of a node a template reads and changes: its words, the names of its ports and the
/// texts inside its data, the ids of other nodes aside.
fn texts(node: &mut FlowNode) -> Vec<&mut String> {
    let ids: Vec<String> = match node.data.get(NODE_REFS) {
        Some(Value::Array(list)) => list.iter().filter_map(|p| p.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    };
    let mut found = vec![&mut node.title];
    found.extend(node.subtitle.as_mut());
    found.extend(node.ports.iter_mut().filter_map(|port| port.label.as_mut()));
    data_texts(&mut node.data, "", &ids, &mut found);
    found
}

/// Adds the texts inside `data`, which is at the JSON pointer `at`, except the ones at `ids`.
fn data_texts<'a>(data: &'a mut Value, at: &str, ids: &[String], found: &mut Vec<&'a mut String>) {
    match data {
        Value::String(text) if !ids.iter().any(|id| id == at) => found.push(text),
        Value::Array(items) => {
            for (i, item) in items.iter_mut().enumerate() {
                data_texts(item, &format!("{at}/{i}"), ids, found);
            }
        }
        Value::Object(fields) => {
            for (name, value) in fields.iter_mut() {
                // The list of pointers itself is at the top of the data.
                if !(at.is_empty() && name == NODE_REFS) {
                    let name = name.replace('~', "~0").replace('/', "~1");
                    data_texts(value, &format!("{at}/{name}"), ids, found);
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// An expression of a text and its bytes: the path of one that only names a field, nothing for one
/// that does more.
type Expression = (Option<String>, Range<usize>);

/// The expressions of a text, in order. When the text cannot be read, says why.
fn expressions(text: &str) -> Result<Vec<Expression>, String> {
    let template = Template::parse(text)
        .map_err(|errors| errors.iter().map(|error| error.message.as_str()).collect::<Vec<_>>().join("; "))?;
    let mut found = Vec::new();
    for part in template.parts() {
        match part {
            Part::Expression(Criteria::Property(path), at) => found.push((Some(path.join(".")), at.clone())),
            Part::Expression(_, at) => found.push((None, at.clone())),
            Part::Text(_) => {}
        }
    }
    Ok(found)
}

/// `text` with the value of each of `params` in its place.
fn fill(text: &str, params: &[FlowParam], values: &BTreeMap<String, String>) -> Result<String, String> {
    let mut filled = String::with_capacity(text.len());
    let mut from = 0;
    for (path, at) in expressions(text)? {
        let Some(param) = params.iter().find(|p| path.as_ref() == Some(&p.key)) else { continue };
        filled.push_str(&text[from..at.start]);
        filled.push_str(values.get(&param.key).unwrap_or(&param.default));
        from = at.end;
    }
    filled.push_str(&text[from..]);
    // A value with a `{{` of its own may have broken the text it went into.
    if from > 0 {
        expressions(&filled)?;
    }
    Ok(filled)
}

/// `key` between braces, if it reads back as that key.
fn hole(key: &str) -> Option<String> {
    if key.trim().is_empty() {
        return None;
    }
    [format!("{{{{ {key} }}}}"), format!("{{{{ [{key}] }}}}")]
        .into_iter()
        .find(|hole| expressions(hole).is_ok_and(|found| found == [(Some(key.to_owned()), 0..hole.len())]))
}

/// `text` with the words of each of `holes` replaced by its braces, except inside the expressions
/// `found` in it.
fn open(text: &str, found: &[Expression], holes: &[(String, String)]) -> String {
    let mut opened = String::with_capacity(text.len());
    let mut from = 0;
    // The stretches between the expressions, each with the expression after it; none after the last.
    let ends = found.iter().map(|(_, at)| at.clone()).chain(std::iter::once(text.len()..text.len()));
    for expression in ends {
        let mut rest = &text[from..expression.start];
        while let Some(next) = rest.chars().next() {
            // After these, the braces of a hole would read as something else.
            let clear = !opened.ends_with(['{', '\\']);
            match holes.iter().find(|(words, _)| clear && rest.starts_with(words.as_str())) {
                Some((words, hole)) => {
                    opened.push_str(hole);
                    rest = &rest[words.len()..];
                }
                None => {
                    opened.push(next);
                    rest = &rest[next.len_utf8()..];
                }
            }
        }
        opened.push_str(&text[expression.clone()]);
        from = expression.end;
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{FlowEdge, FlowEndpoint, FlowPort, FlowShelf};
    use serde_json::json;

    fn welcome(title: &str) -> FlowTemplate {
        let graph = FlowGraph::new().node(FlowNode::new("boas-vindas", "message", title, 0.0, 0.0));
        FlowTemplate::new("Boas-vindas", graph).param("loja", "Nome da loja", "Minha loja")
    }

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
    }

    fn title(graph: Result<FlowGraph, FlowTemplateError>) -> String {
        graph.expect("a diagram").nodes[0].title.clone()
    }

    #[test]
    fn a_value_goes_in_the_place_of_its_key_and_the_run_s_expressions_stay() {
        let template = welcome("Bem-vindo à {{ loja }}, {{ item.nome }}");
        assert_eq!(
            title(template.instantiate(&values(&[("loja", "Padaria Corvo")]))),
            "Bem-vindo à Padaria Corvo, {{ item.nome }}"
        );
    }

    #[test]
    fn a_missing_value_is_the_default() {
        let template = welcome("Bem-vindo à {{ loja }}");
        assert_eq!(title(template.instantiate(&values(&[]))), "Bem-vindo à Minha loja");
        let again = template.param("loja", "Loja", "Outra loja");
        assert_eq!(again.params().len(), 1, "declared again, it is replaced");
        assert_eq!(title(again.instantiate(&values(&[]))), "Bem-vindo à Outra loja");
    }

    #[test]
    fn a_key_the_template_does_not_have_is_refused_by_name() {
        let refused = welcome("{{ loja }}").instantiate(&values(&[("lojaa", "x")]));
        assert_eq!(refused, Err(FlowTemplateError::UnknownKey("lojaa".into())));
        assert!(refused.is_err_and(|why| why.to_string().contains("lojaa")));
    }

    #[test]
    fn a_text_that_cannot_be_read_names_its_node_and_gives_nothing() {
        let template = welcome("Bem-vindo à {{ loja");
        let refused = template.instantiate(&values(&[("loja", "Padaria Corvo")]));
        assert!(
            matches!(&refused, Err(FlowTemplateError::Unreadable { node, .. }) if node == "boas-vindas"),
            "{refused:?}"
        );
        // So does a value that breaks the text it goes into.
        let broken = welcome("Bem-vindo à {{ loja }}").instantiate(&values(&[("loja", "{{ x")]));
        assert!(matches!(broken, Err(FlowTemplateError::Unreadable { .. })), "{broken:?}");
    }

    #[test]
    fn only_what_is_declared_and_stands_alone_is_filled_in_once() {
        let template = welcome("{{ Upper([loja]) }} {{ cupom }} \\{{ loja }} {{[loja]}}");
        assert_eq!(
            title(template.instantiate(&values(&[("loja", "{{ loja }}")]))),
            "{{ Upper([loja]) }} {{ cupom }} \\{{ loja }} {{ loja }}"
        );
    }

    /// `{{ loja }}` in a title, a subtitle, the name of a port and two texts of the data.
    fn everywhere() -> FlowTemplate {
        let node = FlowNode {
            data: json!({
                "texto": "Aqui é da {{ loja }}, sim: {{ loja }}",
                "botoes": [{ "rotulo": "Falar com {{ loja }}" }, { "rotulo": "Sair" }],
                "espera": 30,
                "{{ loja }}": "a chave não é texto",
            }),
            ..FlowNode::new("menu", "message", "Menu da {{ loja }}", 0.0, 0.0)
                .subtitle("{{ loja }}")
                .port(FlowPort::output("out").label("Cliente da {{ loja }}"))
                .port(FlowPort::output("nao").label("Outro"))
        };
        FlowTemplate::new("Menu", FlowGraph::new().node(node)).param("loja", "Loja", "Minha loja")
    }

    #[test]
    fn uses_counts_the_texts_of_the_title_the_subtitle_the_ports_and_the_data() {
        let template = everywhere();
        assert_eq!(template.uses("loja"), 5, "a text with the key twice is one text");
        assert_eq!(template.uses("cupom"), 0);
        let graph = template.instantiate(&values(&[("loja", "Corvo")])).expect("a diagram");
        let node = &graph.nodes[0];
        assert_eq!((node.title.as_str(), node.subtitle.as_deref()), ("Menu da Corvo", Some("Corvo")));
        assert_eq!(node.ports[0].label.as_deref(), Some("Cliente da Corvo"));
        assert_eq!(node.data["texto"], json!("Aqui é da Corvo, sim: Corvo"));
        assert_eq!(node.data["botoes"][0]["rotulo"], json!("Falar com Corvo"));
        assert_eq!(
            (&node.data["espera"], &node.data["{{ loja }}"]),
            (&json!(30), &json!("a chave não é texto"))
        );
    }

    #[test]
    fn marked_words_become_parameters_and_their_own_values_give_the_diagram_back() {
        let graph = FlowGraph::new()
            .node(FlowNode {
                data: json!({
                    "texto": "Padaria Corvo: use CORVO10, {{ item.nome }} {{ Upper('Padaria Corvo') }}",
                    "segue": "fim",
                    NODE_REFS: ["/segue"],
                }),
                ..FlowNode::new("oi", "message", "Bem-vindo à Padaria Corvo", 0.0, 0.0)
                    .subtitle("\\Padaria Corvo {Padaria Corvo} \\{{ x")
                    .port(FlowPort::output("out"))
            })
            .node(FlowNode::new("fim", "end", "fim", 0.0, 200.0).port(FlowPort::input("in")))
            .edge(FlowEdge::new("e1", FlowEndpoint::new("oi", "out"), FlowEndpoint::new("fim", "in")));
        let marks = [
            FlowMark::new("Corvo", "marca"),
            FlowMark::new("Padaria Corvo", "loja").label("Nome da loja"),
            FlowMark::new("CORVO10", "cupom"),
            FlowMark::new("fim", "final"),
        ];
        let template = FlowTemplate::from_graph("Boas-vindas", graph.clone(), marks).expect("a template");
        assert_eq!(template.graph.nodes[0].title, "Bem-vindo à {{ loja }}", "the longer words first");
        assert_eq!(
            template.graph.nodes[0].data["texto"],
            json!("{{ loja }}: use {{ cupom }}, {{ item.nome }} {{ Upper('Padaria Corvo') }}")
        );
        assert_eq!(template.graph.nodes[0].data["segue"], json!("fim"), "the id of a node is not a text");
        assert_eq!(template.graph.nodes[1].title, "{{ final }}");
        let loja = template.params().iter().find(|p| p.key == "loja").expect("declared");
        assert_eq!((loja.label.as_str(), loja.default.as_str()), ("Nome da loja", "Padaria Corvo"));

        let same =
            values(&[("loja", "Padaria Corvo"), ("cupom", "CORVO10"), ("final", "fim"), ("marca", "Corvo")]);
        assert_eq!(template.instantiate(&same).as_ref(), Ok(&graph));
        assert_eq!(template.instantiate(&values(&[])).as_ref(), Ok(&graph), "and so do the defaults");
    }

    #[test]
    fn marks_that_would_not_come_back_the_same_are_refused() {
        let graph = || FlowGraph::new().node(FlowNode::new("a", "", "Corvo {{ loja }}", 0.0, 0.0));
        let make = |marks: Vec<FlowMark>| FlowTemplate::from_graph("x", graph(), marks).map(|_| ());
        assert_eq!(
            make(vec![FlowMark::new("Corvo", "loja")]),
            Err(FlowTemplateError::KeyInUse { key: "loja".into(), node: "a".into() })
        );
        assert_eq!(make(vec![FlowMark::new("", "marca")]), Err(FlowTemplateError::BadMark("marca".into())));
        assert_eq!(
            make(vec![FlowMark::new("Corvo", "a}}b")]),
            Err(FlowTemplateError::BadMark("a}}b".into()))
        );
        assert_eq!(
            make(vec![FlowMark::new("Corvo", "marca"), FlowMark::new("orvo", "marca")]),
            Err(FlowTemplateError::RepeatedKey("marca".into()))
        );
        let spaced = FlowTemplate::from_graph("x", graph(), [FlowMark::new("Corvo", "nome da marca")]);
        assert_eq!(spaced.map(|t| t.uses("nome da marca")), Ok(1), "a key of several words");
    }

    #[test]
    fn a_template_is_kept_in_the_shelf_and_an_old_shelf_still_opens() {
        let template = everywhere().describe("Um menu").tag("Vendas");
        let shelf = FlowShelf { templates: vec![template], ..FlowShelf::default() };
        assert_eq!(FlowShelf::from_json(&shelf.to_json()).as_ref(), Ok(&shelf));

        let old = r#"{"documents":[{"id":"d1","name":"Pedidos","graph":{"nodes":[],"edges":[]}}]}"#;
        let opened = FlowShelf::from_json(old).expect("an old shelf");
        assert_eq!(opened.documents.len(), 1);
        assert!(opened.templates.is_empty());
        assert_eq!(opened.to_json(), old, "and is written as it was");
    }
}
