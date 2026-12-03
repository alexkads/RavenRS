//! What Azure Pipelines does with the file before anything runs: `${{ }}`, `${{ if }}`,
//! `${{ each }}`, `${{ insert }}`, the parameters and the local templates.
//!
//! The result is a tree with none of them, where `variables` is always a list of `name` and `value`
//! (or `group`). What came from a template keeps the line of the `template` that brought it and its
//! own line in the template.

use std::collections::BTreeSet;

use rpw_plugin_api::ReadFile;
use serde_json::{Map, Value as Json};

use crate::expression::{Expression, Scope, Stop, Value, map_of};
use crate::yaml::{At, Entry, Kind, Node, Problem, is_directive, parse};

/// How many templates one pipeline may read, as in Azure Pipelines.
const MAX_FILES: usize = 100;
/// How many parts the expanded pipeline may have.
const MAX_NODES: usize = 200_000;
/// How many bytes its texts may add up to.
const MAX_BYTES: usize = 16 * 1024 * 1024;
/// How deep it may go, counting the templates in templates: each level takes some of the stack.
const MAX_OPEN: usize = 100;

/// What the expansion needs to know of outside the file.
pub struct Site<'a> {
    /// The file, from the root of the repository.
    pub file: &'a str,
    /// Reads another file of the same commit.
    pub files: Option<&'a ReadFile<'a>>,
    /// The parameters given with the request.
    pub given: &'a Map<String, Json>,
    /// The variables of Azure with a value before anything runs.
    pub variables: &'a [(String, String)],
    /// Why a variable of Azure has no value here; `None` when the name is not one of Azure's.
    pub missing: &'a dyn Fn(&str) -> Option<String>,
}

impl std::fmt::Debug for Site<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Site").field("file", &self.file).finish_non_exhaustive()
    }
}

/// A parameter a file declares.
#[derive(Clone, Debug)]
pub struct Parameter {
    /// Where it is declared.
    pub at: At,
    /// Its name.
    pub name: String,
    /// Its type: `string` when it says none, `object` when the old form does not say.
    pub kind: String,
    /// What it is worth when nobody gives it.
    pub default: Option<Node>,
    /// The values it takes, when only some.
    pub values: Vec<String>,
    /// What the screen calls it.
    pub label: Option<String>,
}

/// The pipeline with nothing left to expand.
#[derive(Debug)]
pub struct Expanded {
    /// The tree.
    pub root: Node,
    /// The parameters of the main file, each with the value used.
    pub parameters: Vec<(Parameter, Node)>,
    /// What is wrong; with any, the tree is not whole.
    pub problems: Vec<Problem>,
}

/// What the part being expanded is, which says where a template may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    /// The file, a stage, a job or a part of one.
    Body,
    Stages,
    Jobs,
    Steps,
    Variables,
    /// Anything else: no template goes in it.
    Plain,
}

impl Level {
    /// The key whose value is this list.
    fn key(self) -> Option<&'static str> {
        match self {
            Self::Stages => Some("stages"),
            Self::Jobs => Some("jobs"),
            Self::Steps => Some("steps"),
            Self::Variables => Some("variables"),
            Self::Body | Self::Plain => None,
        }
    }

    /// What the value of `key` is, in a part that is this.
    fn of_key(self, key: &str) -> Self {
        match (self, key) {
            (Self::Body, "stages") => Self::Stages,
            (Self::Body, "jobs") => Self::Jobs,
            (Self::Body, "steps") => Self::Steps,
            (
                Self::Body,
                "strategy" | "runOnce" | "rolling" | "canary" | "preDeploy" | "deploy" | "routeTraffic",
            ) => Self::Body,
            (Self::Body, "postRouteTraffic" | "on" | "success" | "failure") => Self::Body,
            _ => Self::Plain,
        }
    }

    /// What an item of this list is.
    fn of_item(self) -> Self {
        match self {
            Self::Stages | Self::Jobs => Self::Body,
            _ => Self::Plain,
        }
    }
}

/// What the names are worth in the file being expanded.
#[derive(Clone, Default)]
struct Frame {
    file: String,
    /// The files that brought this one, and it.
    stack: Vec<String>,
    parameters: Vec<(String, Node)>,
    locals: Vec<(String, Node)>,
    variables: Vec<(String, Value)>,
    /// The parameters of `type: number`, in small letters.
    numbers: BTreeSet<String>,
}

struct Names<'a> {
    frame: &'a Frame,
    missing: &'a dyn Fn(&str) -> Option<String>,
}

impl Scope for Names<'_> {
    fn variable(&self, name: &str) -> Result<Value, Stop> {
        let found = self.frame.variables.iter().rev().find(|(known, _)| known.eq_ignore_ascii_case(name));
        match found {
            Some((_, value)) => Ok(value.clone()),
            None => (self.missing)(name).map_or(Ok(Value::Null), |why| Err(Stop::Unknown(why))),
        }
    }

    fn parameter(&self, name: &str) -> Result<Value, Stop> {
        let found = self.frame.parameters.iter().find(|(known, _)| known.eq_ignore_ascii_case(name));
        let Some((_, value)) = found else {
            return Err(Stop::Wrong(format!("o parâmetro {name} não é declarado em {}", self.frame.file)));
        };
        let is_number = self.frame.numbers.contains(&name.to_lowercase());
        // `3.10` stays as written: it is a version, and not 3.1.
        let number = value.text().map(str::trim).filter(|_| is_number).and_then(|text| {
            text.parse::<f64>().ok().filter(|number| number.is_finite() && number.to_string() == text)
        });
        Ok(number.map_or_else(|| Value::of(value), Value::Number))
    }

    fn parameters(&self) -> Result<Value, Stop> {
        Ok(map_of(self.frame.parameters.iter().cloned()))
    }

    fn local(&self, name: &str) -> Option<Value> {
        let found = self.frame.locals.iter().rev().find(|(known, _)| known.eq_ignore_ascii_case(name));
        found.map(|(_, value)| Value::of(value))
    }

    fn status(&self, _: &str, _: &[String]) -> Option<Result<Value, Stop>> {
        None
    }
}

/// `tree` with everything that is decided before running decided.
pub fn expand(tree: &Node, site: &Site<'_>) -> Expanded {
    let mut work = Work { site, files: 0, nodes: 0, bytes: 0, open: 0, problems: Vec::new() };
    let Some(entries) = tree.map() else {
        work.problems.push(Problem::new(
            &tree.at,
            "o arquivo",
            format!("é {}, e não uma tabela", tree.word()),
        ));
        return Expanded { root: tree.clone(), parameters: Vec::new(), problems: work.problems };
    };
    let declared = tree.get("parameters").map(|node| work.declared(node)).unwrap_or_default();
    let mut frame = Frame {
        file: site.file.to_owned(),
        stack: vec![site.file.to_owned()],
        variables: site.variables.iter().map(|(n, v)| (n.clone(), Value::Text(v.clone()))).collect(),
        numbers: numbers_of(&declared),
        ..Frame::default()
    };
    let mut parameters = Vec::new();
    for parameter in declared {
        let given = site.given.get(&parameter.name).and_then(|value| of_json(value, &parameter.at));
        let value = match (given, &parameter.default) {
            (Some(value), _) if !matches!(parameter.kind.as_str(), "object") => value,
            (_, Some(default)) => default.clone(),
            // With no value, the request is refused by who asks for it; the reading goes on.
            (_, None) => match parameter.values.first() {
                Some(first) => Node::text_at(&parameter.at, first.clone()),
                None => {
                    Node { at: parameter.at.clone(), kind: Kind::Scalar { text: String::new(), plain: true } }
                }
            },
        };
        if let Some(why) = mismatch(&parameter, &value).filter(|_| !value.is_empty()) {
            work.problems.push(Problem::new(&parameter.at, format!("o parâmetro {}", parameter.name), why));
        }
        frame.parameters.push((parameter.name.clone(), value.clone()));
        parameters.push((parameter, value));
    }
    let mut out = Vec::new();
    let entries: Vec<Entry> = entries.iter().filter(|entry| entry.key != "parameters").cloned().collect();
    work.entries(&entries, Level::Body, &mut frame, &mut out);
    Expanded { root: Node::map_at(&tree.at, out), parameters, problems: work.problems }
}

/// The names of the parameters of `type: number`, in small letters.
fn numbers_of(declared: &[Parameter]) -> BTreeSet<String> {
    declared.iter().filter(|one| one.kind == "number").map(|one| one.name.to_lowercase()).collect()
}

/// A parameter given with the request, as a part of the YAML.
fn of_json(value: &Json, at: &At) -> Option<Node> {
    let (text, plain) = match value {
        Json::Bool(yes) => (yes.to_string(), true),
        Json::Number(number) => (number.to_string(), true),
        Json::String(text) => (text.clone(), matches!(text.as_str(), "true" | "false")),
        _ => return None,
    };
    Some(Node { at: at.clone(), kind: Kind::Scalar { text, plain } })
}

/// Why `value` does not go in `parameter`.
fn mismatch(parameter: &Parameter, value: &Node) -> Option<String> {
    let text = value.text();
    let good = match parameter.kind.as_str() {
        "string" => text.is_some(),
        "number" => text.is_some_and(|text| text.trim().parse::<f64>().is_ok()),
        "boolean" => {
            text.is_some_and(|text| text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("false"))
        }
        "step" | "job" | "deployment" | "stage" => value.map().is_some(),
        "stepList" | "jobList" | "deploymentList" | "stageList" | "stringList" => {
            value.list().is_some() || value.is_empty()
        }
        _ => true,
    };
    if !good {
        return Some(format!("é do tipo {} e recebeu {}", parameter.kind, value.word()));
    }
    let text = text.filter(|_| !parameter.values.is_empty())?;
    let known = parameter.values.iter().any(|value| value.eq_ignore_ascii_case(text));
    (!known).then(|| format!("só aceita {}, e recebeu {text}", parameter.values.join(", ")))
}

struct Work<'a> {
    site: &'a Site<'a>,
    files: usize,
    nodes: usize,
    /// How many bytes of text there are so far.
    bytes: usize,
    /// How deep the expansion is.
    open: usize,
    problems: Vec<Problem>,
}

/// Where a `${{` that starts at the start of `text` ends, skipping what is in quotes.
fn end_of(text: &str) -> Option<usize> {
    let mut quoted = false;
    for (at, c) in text.char_indices().skip(3) {
        match c {
            '\'' => quoted = !quoted,
            '}' if !quoted && text[at..].starts_with("}}") => return Some(at + 2),
            _ => {}
        }
    }
    None
}

/// What is inside `text`, when it is one `${{ }}` and nothing else.
fn alone(text: &str) -> Option<&str> {
    let text = text.trim();
    (text.starts_with("${{") && end_of(text) == Some(text.len())).then(|| text[3..text.len() - 2].trim())
}

/// Splits the first word of `text` from the rest.
fn first_word(text: &str) -> (&str, &str) {
    let end = text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len());
    (&text[..end], text[end..].trim())
}

impl Work<'_> {
    /// Says what is wrong. Nothing more is said once the expansion has stopped: what is missing then
    /// would look wrong too.
    fn problem(&mut self, at: &At, what: impl Into<String>, why: impl Into<String>) {
        if self.nodes < MAX_NODES {
            self.problems.push(Problem::new(at, what, why));
        }
    }

    /// Says once why the expansion goes no further.
    fn stop(&mut self, at: &At, why: &str) {
        self.problem(at, "o pipeline", why);
        self.nodes = MAX_NODES;
    }

    /// Counts `more` parts; `false` when there are already too many.
    fn adds(&mut self, more: usize, at: &At) -> bool {
        if self.nodes.saturating_add(more) >= MAX_NODES {
            self.stop(at, "fica grande demais depois de expandido");
        } else {
            self.nodes += more;
        }
        self.nodes < MAX_NODES
    }

    /// Counts one more part; `false` when there are already too many.
    fn counts(&mut self, at: &At) -> bool {
        self.adds(1, at)
    }

    /// Counts `bytes` more of text; `false` when there are already too many.
    fn weighs(&mut self, bytes: usize, at: &At) -> bool {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > MAX_BYTES {
            self.stop(at, "tem texto demais depois de expandido");
        }
        self.nodes < MAX_NODES
    }

    /// Does `inside` one level down, unless it is already too deep.
    fn deeper(&mut self, at: &At, inside: impl FnOnce(&mut Self)) {
        if self.open >= MAX_OPEN {
            return self.stop(at, &format!("passa de {MAX_OPEN} níveis, contando os templates"));
        }
        self.open += 1;
        inside(self);
        self.open -= 1;
    }

    fn evaluate(&mut self, text: &str, at: &At, frame: &Frame) -> Value {
        let names = Names { frame, missing: self.site.missing };
        match Expression::read(text).and_then(|expression| expression.value(&names)) {
            Ok(value) => value,
            Err(stop) => {
                self.problem(at, format!("${{{{ {} }}}}", crate::short(text)), stop.why());
                Value::Null
            }
        }
    }

    /// What `key` says to do with its value, when it is a directive: the times it is taken, each
    /// with the name it gives. `chain` is whether one of the `if` before it was already taken.
    fn directive(
        &mut self,
        key: &str,
        at: &At,
        chain: &mut Option<bool>,
        frame: &Frame,
    ) -> Option<Vec<Option<(String, Node)>>> {
        let once = |yes: bool| if yes { vec![None] } else { Vec::new() };
        let before = chain.take();
        let inner = is_directive(key).then(|| alone(key)).flatten()?;
        let (word, rest) = first_word(inner);
        match word {
            "if" => {
                let yes = self.evaluate(rest, at, frame).truth();
                *chain = Some(yes);
                Some(once(yes))
            }
            "elseif" | "else" => {
                let Some(taken) = before else {
                    self.problem(at, format!("${{{{ {word} }}}}"), "não vem logo depois de um ${{ if }}");
                    return Some(Vec::new());
                };
                if word == "else" {
                    if !rest.is_empty() {
                        *chain = Some(true);
                        let why = "não leva condição; para outra condição, use ${{ elseif }}";
                        self.problem(at, "${{ else }}", why);
                        return Some(Vec::new());
                    }
                    return Some(once(!taken));
                }
                let yes = !taken && self.evaluate(rest, at, frame).truth();
                *chain = Some(taken || yes);
                Some(once(yes))
            }
            "insert" => Some(once(true)),
            "each" => {
                let (name, over) = first_word_of_each(rest);
                let Some(over) = over else {
                    self.problem(at, "${{ each }}", "não diz nome in lista");
                    return Some(Vec::new());
                };
                let times = match self.evaluate(over, at, frame) {
                    Value::Null => Vec::new(),
                    Value::Node(Node { kind: Kind::List(items), .. }) => items,
                    Value::Node(Node { kind: Kind::Map(entries), .. }) => {
                        entries.into_iter().map(pair).collect()
                    }
                    value => {
                        let said = value.text().unwrap_or_default();
                        if !said.is_empty() {
                            self.problem(at, "${{ each }}", format!("{over} é um texto, e não uma lista"));
                        }
                        Vec::new()
                    }
                };
                Some(times.into_iter().map(|item| Some((name.to_owned(), item))).collect())
            }
            _ => None,
        }
    }

    fn node(&mut self, node: &Node, level: Level, frame: &mut Frame) -> Node {
        if !self.counts(&node.at) {
            return Node::text_at(&node.at, "");
        }
        // What is named inside is not seen outside.
        let (locals, variables) = (frame.locals.len(), frame.variables.len());
        let read = match &node.kind {
            Kind::Scalar { text, .. } if text.contains("${{") => self.text(text, &node.at, frame),
            Kind::Scalar { text, .. } if self.weighs(text.len(), &node.at) => node.clone(),
            Kind::Scalar { .. } => Node::text_at(&node.at, ""),
            Kind::Map(entries) => {
                let mut out = Vec::new();
                self.entries(entries, level, frame, &mut out);
                Node::map_at(&node.at, out)
            }
            Kind::List(items) => {
                let mut out = Vec::new();
                self.list(items, level, frame, &mut out);
                Node { at: node.at.clone(), kind: Kind::List(out) }
            }
        };
        frame.locals.truncate(locals);
        frame.variables.truncate(variables);
        read
    }

    /// `text` with each `${{ }}` filled. One alone gives its value, which may be a list or a map.
    fn text(&mut self, text: &str, at: &At, frame: &Frame) -> Node {
        if let Some(inner) = alone(text) {
            return match self.evaluate(inner, at, frame) {
                Value::Node(node) => {
                    let (parts, depth, bytes) = node.measure();
                    if depth > MAX_OPEN {
                        self.stop(at, &format!("passa de {MAX_OPEN} níveis, contando os templates"));
                    }
                    if self.adds(parts, at) && self.weighs(bytes, at) { node } else { Node::text_at(at, "") }
                }
                value => {
                    let text = value.text().unwrap_or_default();
                    let text = if self.weighs(text.len(), at) { text } else { String::new() };
                    let plain = matches!(value, Value::Bool(_) | Value::Null);
                    Node { at: at.clone(), kind: Kind::Scalar { text, plain } }
                }
            };
        }
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find("${{") {
            out.push_str(&rest[..start]);
            let from = &rest[start..];
            let Some(end) = end_of(from) else {
                self.problem(at, crate::short(from), "falta fechar o ${{ com }}");
                return Node::text_at(at, out);
            };
            match self.evaluate(from[3..end - 2].trim(), at, frame).text() {
                Some(value) if self.weighs(value.len(), at) => out.push_str(&value),
                Some(_) => return Node::text_at(at, ""),
                None => self.problem(
                    at,
                    crate::short(&from[..end]),
                    "é uma lista ou uma tabela no meio de um texto",
                ),
            }
            rest = &from[end..];
        }
        out.push_str(rest);
        if self.weighs(text.len(), at) { Node::text_at(at, out) } else { Node::text_at(at, "") }
    }

    /// The entries of a map, into `out`.
    fn entries(&mut self, entries: &[Entry], level: Level, frame: &mut Frame, out: &mut Vec<Entry>) {
        if let Some(first) = entries.first() {
            self.deeper(&first.at, |work| work.each_entry(entries, level, frame, out));
        }
    }

    fn each_entry(&mut self, entries: &[Entry], level: Level, frame: &mut Frame, out: &mut Vec<Entry>) {
        // The variables are known before the rest, wherever they are written.
        let rank = |entry: &Entry| match level {
            Level::Body if entry.key == "variables" => 0,
            Level::Body if is_directive(&entry.key) => 1,
            Level::Body => 2,
            _ => 0,
        };
        let mut ordered: Vec<&Entry> = entries.iter().collect();
        ordered.sort_by_key(|entry| rank(entry));
        let mut chain = None;
        for entry in ordered {
            if !self.weighs(entry.key.len(), &entry.at) {
                return;
            }
            if let Some(times) = self.directive(&entry.key, &entry.at, &mut chain, frame) {
                for local in times {
                    if !self.counts(&entry.at) {
                        return;
                    }
                    let locals = frame.locals.len();
                    frame.locals.extend(local);
                    self.merge(&entry.value, level, frame, out);
                    frame.locals.truncate(locals);
                }
                continue;
            }
            let key = if entry.key.contains("${{") {
                self.text(&entry.key, &entry.at, frame).text().unwrap_or_default().to_owned()
            } else {
                entry.key.clone()
            };
            let value = if level == Level::Body && key == "variables" {
                let mut list = Vec::new();
                self.variables(&entry.value, frame, &mut list);
                Node { at: entry.value.at.clone(), kind: Kind::List(list) }
            } else {
                self.node(&entry.value, level.of_key(&key), frame)
            };
            self.put(Entry { key, at: entry.at.clone(), value }, out);
        }
    }

    fn put(&mut self, entry: Entry, out: &mut Vec<Entry>) {
        if let Some(known) = out.iter().find(|known| known.key == entry.key) {
            // The directives of a body are read first, so the one written last may come first.
            let last = if (known.at.line, known.at.column) > (entry.at.line, entry.at.column) {
                &known.at
            } else {
                &entry.at
            };
            self.problem(&last.clone(), entry.key, "já foi dito na mesma tabela");
        } else {
            out.push(entry);
        }
    }

    /// The value of a directive in a map: its entries go in the map.
    fn merge(&mut self, value: &Node, level: Level, frame: &mut Frame, out: &mut Vec<Entry>) {
        if !self.counts(&value.at) || value.is_empty() {
            return;
        }
        if let Kind::Map(entries) = &value.kind {
            return self.entries(entries, level, frame, out);
        }
        let given = self.node(value, Level::Plain, frame);
        match given.kind {
            Kind::Map(entries) => entries.into_iter().for_each(|entry| self.put(entry, out)),
            _ if given.is_empty() => {}
            _ => self.problem(&value.at, "o valor", format!("é {}, e aqui vai uma tabela", given.word())),
        }
    }

    /// The items of a list, into `out`.
    fn list(&mut self, items: &[Node], level: Level, frame: &mut Frame, out: &mut Vec<Node>) {
        if let Some(first) = items.first() {
            self.deeper(&first.at, |work| work.each_item(items, level, frame, out));
        }
    }

    fn each_item(&mut self, items: &[Node], level: Level, frame: &mut Frame, out: &mut Vec<Node>) {
        let mut chain = None;
        for item in items {
            let directive = match item.map() {
                Some([entry]) => self
                    .directive(&entry.key, &entry.at, &mut chain, frame)
                    .map(|times| (times, &entry.value)),
                _ => {
                    chain = None;
                    None
                }
            };
            let Some((times, value)) = directive else {
                self.item(item, level, frame, out);
                continue;
            };
            let mut merged = Vec::new();
            for local in times {
                if !self.counts(&item.at) {
                    return;
                }
                let locals = frame.locals.len();
                frame.locals.extend(local);
                match &value.kind {
                    Kind::List(inner) => self.list(inner, level, frame, out),
                    Kind::Map(_) => self.merge(value, level.of_item(), frame, &mut merged),
                    Kind::Scalar { .. } if value.is_empty() => {}
                    Kind::Scalar { .. } => self.item(value, level, frame, out),
                }
                frame.locals.truncate(locals);
            }
            if !merged.is_empty() {
                self.place(Node::map_at(&item.at, merged), level, frame, out);
            }
        }
    }

    fn item(&mut self, item: &Node, level: Level, frame: &mut Frame, out: &mut Vec<Node>) {
        let node = self.node(item, level.of_item(), frame);
        if item.text().is_some() {
            // `- ${{ parameters.steps }}`: the items of the list go in this one.
            match node.kind {
                Kind::List(inner) => inner.into_iter().for_each(|node| self.spliced(node, level, frame, out)),
                _ if node.is_empty() && !item.is_empty() => {}
                _ => self.place(node, level, frame, out),
            }
            return;
        }
        let decided = item
            .map()
            .is_some_and(|entries| !entries.is_empty() && entries.iter().all(|e| is_directive(&e.key)));
        if !(decided && node.map().is_some_and(<[Entry]>::is_empty)) {
            self.place(node, level, frame, out);
        }
    }

    /// An item that came in a parameter.
    fn spliced(&mut self, node: Node, level: Level, frame: &mut Frame, out: &mut Vec<Node>) {
        if level.key().is_some() && node.get("template").is_some() {
            // Its path would be of the file that wrote it, which is no longer known.
            return self.problem(&node.at, "um template dentro de um parâmetro", "não é lido");
        }
        self.place(node, level, frame, out);
    }

    /// An item already expanded: itself, or what the template it names has.
    fn place(&mut self, node: Node, level: Level, frame: &mut Frame, out: &mut Vec<Node>) {
        if level.key().is_some() && node.get("template").is_some() {
            self.include(&node, level, frame, out);
        } else if level == Level::Variables {
            self.variable(node, frame, out);
        } else {
            out.push(node);
        }
    }

    /// The variables of `node`, in the order written, each seen by the next ones.
    fn variables(&mut self, node: &Node, frame: &mut Frame, out: &mut Vec<Node>) {
        match &node.kind {
            Kind::Map(entries) => {
                let mut chain = None;
                for entry in entries {
                    if let Some(times) = self.directive(&entry.key, &entry.at, &mut chain, frame) {
                        for local in times {
                            if !self.counts(&entry.at) {
                                return;
                            }
                            let locals = frame.locals.len();
                            frame.locals.extend(local);
                            self.variables(&entry.value, frame, out);
                            frame.locals.truncate(locals);
                        }
                        continue;
                    }
                    let name = self.text(&entry.key, &entry.at, frame);
                    let value = self.node(&entry.value, Level::Plain, frame);
                    let field =
                        |key: &str, value: Node| Entry { key: key.to_owned(), at: entry.at.clone(), value };
                    let item = Node::map_at(&entry.at, vec![field("name", name), field("value", value)]);
                    self.variable(item, frame, out);
                }
            }
            Kind::List(items) => self.list(items, Level::Variables, frame, out),
            Kind::Scalar { .. } if node.is_empty() => {}
            Kind::Scalar { .. } => {
                let given = self.node(node, Level::Plain, frame);
                if given.text().is_some() {
                    self.problem(&node.at, "variables", "é um texto, e não uma lista ou uma tabela");
                } else {
                    self.variables(&given, frame, out);
                }
            }
        }
    }

    fn variable(&mut self, item: Node, frame: &mut Frame, out: &mut Vec<Node>) {
        if let (Some(name), Some(value)) = (item.get("name").and_then(Node::text), item.get("value")) {
            match value.text() {
                Some(text) => frame.variables.push((name.to_owned(), Value::Text(text.to_owned()))),
                None => self.problem(
                    &item.at,
                    name,
                    format!("uma variável é um texto, e esta é {}", value.word()),
                ),
            }
        }
        out.push(item);
    }

    /// The items of the template `node` names, into `out`.
    fn include(&mut self, node: &Node, level: Level, frame: &mut Frame, out: &mut Vec<Node>) {
        let (at, key) = (&node.at, level.key().unwrap_or("steps"));
        for entry in node.map().unwrap_or_default() {
            if !matches!(entry.key.as_str(), "template" | "parameters") {
                self.problem(&entry.at, entry.key.clone(), "não vai junto de template");
            }
        }
        let written = node.get("template").and_then(Node::text).unwrap_or_default();
        let what = format!("o template {written}");
        let path = match resolve(&frame.file, written) {
            Ok(path) => path,
            Err(why) => return self.problem(at, what, why),
        };
        if frame.stack.contains(&path) {
            return self.problem(at, what, "traz a si mesmo");
        }
        self.files += 1;
        if self.files > MAX_FILES {
            if self.files == MAX_FILES + 1 {
                self.problem(at, what, format!("é demais: um pipeline lê até {MAX_FILES} templates"));
            }
            return;
        }
        let Some(files) = self.site.files else {
            return self.problem(
                at,
                what,
                "não foi lido: aqui só se tem o texto do arquivo, e não o repositório",
            );
        };
        let text = match files(&path) {
            Ok(Some(text)) => text,
            Ok(None) => return self.problem(at, what, format!("não existe no repositório: {path}")),
            Err(why) => return self.problem(at, what, format!("não foi lido: {why}")),
        };
        let tree = match parse(&text) {
            Ok(tree) => tree.brought(at, &path),
            Err(mut problem) => {
                problem.at = problem.at.brought(at, &path);
                return self.problems.push(problem);
            }
        };
        let Some(entries) = tree.map() else {
            return self.problem(&tree.at, what, format!("é {}, e não uma tabela", tree.word()));
        };
        let declared = tree.get("parameters").map(|node| self.declared(node)).unwrap_or_default();
        let parameters = self.bound(&what, node, &declared, tree.get("parameters"));
        let mut inner = Frame {
            stack: frame.stack.iter().cloned().chain([path.clone()]).collect(),
            file: path,
            parameters,
            locals: Vec::new(),
            variables: frame.variables.clone(),
            numbers: numbers_of(&declared),
        };
        let mut read = Vec::new();
        let entries: Vec<Entry> = entries.iter().filter(|entry| entry.key != "parameters").cloned().collect();
        self.entries(&entries, Level::Body, &mut inner, &mut read);
        let mut found = false;
        for entry in read {
            if entry.key != key {
                self.problem(&entry.at, entry.key, format!("não vai num template de {key}"));
                continue;
            }
            found = true;
            match entry.value.kind {
                Kind::List(items) if level == Level::Variables => {
                    items.into_iter().for_each(|item| self.variable(item, frame, out));
                }
                Kind::List(items) => out.extend(items),
                _ if entry.value.is_empty() => {}
                _ => self.problem(&entry.at, key, format!("é {}, e não uma lista", entry.value.word())),
            }
        }
        if !found && self.problems.is_empty() {
            self.problem(at, what, format!("não tem {key}"));
        }
    }

    /// The parameters a file declares, in the list form or in the old one, a map.
    fn declared(&mut self, node: &Node) -> Vec<Parameter> {
        let mut out: Vec<Parameter> = Vec::new();
        match &node.kind {
            Kind::Map(entries) => {
                for entry in entries {
                    out.push(Parameter {
                        at: entry.at.clone(),
                        name: entry.key.clone(),
                        kind: "object".to_owned(),
                        default: Some(entry.value.clone()),
                        values: Vec::new(),
                        label: None,
                    });
                }
            }
            Kind::List(items) => {
                for item in items {
                    let said = |key: &str| item.get(key).and_then(Node::text).map(str::to_owned);
                    let Some(name) = said("name") else {
                        self.problem(&item.at, "um parâmetro", "não diz name");
                        continue;
                    };
                    for entry in item.map().unwrap_or_default() {
                        if !matches!(
                            entry.key.as_str(),
                            "name" | "type" | "default" | "values" | "displayName"
                        ) {
                            self.problem(&entry.at, entry.key.clone(), "não é um campo de um parâmetro");
                        }
                    }
                    let kind = said("type").unwrap_or_else(|| "string".to_owned());
                    if !KINDS.contains(&kind.as_str()) {
                        self.problem(
                            &item.at,
                            format!("o parâmetro {name}"),
                            format!("{kind} não é um tipo"),
                        );
                    }
                    let values = item.get("values").and_then(Node::list).unwrap_or_default();
                    let parameter = Parameter {
                        at: item.at.clone(),
                        name,
                        kind,
                        default: item.get("default").cloned(),
                        values: values.iter().filter_map(Node::text).map(str::to_owned).collect(),
                        label: said("displayName"),
                    };
                    if let Some(why) =
                        parameter.default.as_ref().and_then(|value| mismatch(&parameter, value))
                    {
                        self.problem(&item.at, format!("o valor padrão de {}", parameter.name), why);
                    }
                    out.push(parameter);
                }
            }
            Kind::Scalar { .. } if node.is_empty() => {}
            Kind::Scalar { .. } => self.problem(&node.at, "parameters", "é um texto, e não uma lista"),
        }
        for at in 1..out.len() {
            if out[..at].iter().any(|known| known.name.eq_ignore_ascii_case(&out[at].name)) {
                let (place, name) = (out[at].at.clone(), out[at].name.clone());
                self.problem(&place, format!("o parâmetro {name}"), "é declarado duas vezes");
            }
        }
        out
    }

    /// What each parameter of the template `what` is worth, as `by` gives them.
    fn bound(
        &mut self,
        what: &str,
        by: &Node,
        declared: &[Parameter],
        list: Option<&Node>,
    ) -> Vec<(String, Node)> {
        let given = by.get("parameters").and_then(Node::map).unwrap_or_default();
        let mut out = Vec::new();
        for parameter in declared {
            let gave = given.iter().find(|entry| entry.key.eq_ignore_ascii_case(&parameter.name));
            let Some(value) = gave.map(|entry| &entry.value).or(parameter.default.as_ref()) else {
                self.problem(&by.at, what, format!("precisa do parâmetro {}", parameter.name));
                // Known all the same: what uses it has nothing else wrong.
                out.push((parameter.name.clone(), Node::text_at(&by.at, "")));
                continue;
            };
            if let Some(why) = gave.and_then(|entry| mismatch(parameter, &entry.value)) {
                self.problem(&by.at, what, format!("o parâmetro {} {why}", parameter.name));
            }
            out.push((parameter.name.clone(), value.clone()));
        }
        // The old form takes any name.
        let any = list.is_some_and(|node| node.map().is_some());
        for entry in given {
            if declared.iter().any(|parameter| parameter.name.eq_ignore_ascii_case(&entry.key)) {
                continue;
            }
            if any {
                out.push((entry.key.clone(), entry.value.clone()));
            } else {
                self.problem(&entry.at, what, format!("não tem o parâmetro {}", entry.key));
            }
        }
        out
    }
}

/// The types of a parameter.
const KINDS: &[&str] = &[
    "string",
    "stringList",
    "number",
    "boolean",
    "object",
    "step",
    "stepList",
    "job",
    "jobList",
    "deployment",
    "deploymentList",
    "stage",
    "stageList",
];

/// `x in lista`: the name and what it goes over.
fn first_word_of_each(text: &str) -> (&str, Option<&str>) {
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    let over =
        text[end..].trim_start().strip_prefix("in").filter(|rest| rest.starts_with(char::is_whitespace));
    (&text[..end], over.map(str::trim).filter(|over| !over.is_empty() && end > 0))
}

/// An entry as `${{ each }}` gives it: `key` and `value`.
fn pair(entry: Entry) -> Node {
    let key = Node::text_at(&entry.at, entry.key);
    let at = entry.at;
    Node::map_at(
        &at,
        vec![
            Entry { key: "key".to_owned(), at: at.clone(), value: key },
            Entry { key: "value".to_owned(), at: at.clone(), value: entry.value },
        ],
    )
}

/// The file `written` names, from the root of the repository, as seen from the file `from`.
pub fn resolve(from: &str, written: &str) -> Result<String, String> {
    let written = written.trim();
    let written = match written.split_once('@') {
        Some((path, "self")) => path,
        Some((_, other)) => return Err(format!("é do repositório {other}, e só os deste são lidos")),
        None => written,
    };
    if written.is_empty() {
        return Err("não diz o arquivo".to_owned());
    }
    let written = written.replace('\\', "/");
    let from = from.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    if !written.starts_with('/') {
        parts.extend(from.split('/').filter(|part| !matches!(*part, "" | ".")));
        parts.pop();
    }
    for part in written.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err("fica fora do repositório".to_owned());
                }
            }
            part => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(main: &str, others: &[(&str, &str)], given: Json) -> Expanded {
        let files = |path: &str| {
            Ok(others.iter().find(|(name, _)| *name == path).map(|(_, text)| (*text).to_owned()))
        };
        let given = given.as_object().cloned().unwrap_or_default();
        let site = Site {
            file: "ci/azure-pipelines.yml",
            files: Some(&files),
            given: &given,
            variables: &[("Build.SourceBranchName".to_owned(), "main".to_owned())],
            missing: &|name| name.starts_with("Build.").then(|| "só no Azure".to_owned()),
        };
        expand(&parse(main).expect("the YAML is read"), &site)
    }

    /// The tree written short: `{a: [b]}`.
    fn said(node: &Node) -> String {
        match &node.kind {
            Kind::Scalar { text, .. } => text.clone(),
            Kind::List(items) => format!("[{}]", items.iter().map(said).collect::<Vec<_>>().join(", ")),
            Kind::Map(entries) => {
                let entries: Vec<String> =
                    entries.iter().map(|entry| format!("{}: {}", entry.key, said(&entry.value))).collect();
                format!("{{{}}}", entries.join(", "))
            }
        }
    }

    fn whole(main: &str, others: &[(&str, &str)]) -> String {
        let read = read(main, others, Json::Null);
        assert!(read.problems.is_empty(), "{:?}", read.problems);
        said(&read.root)
    }

    #[test]
    fn the_branches_of_an_if_are_taken_once() {
        let main = "\
variables:
  ${{ if eq(variables['Build.SourceBranchName'], 'main') }}:
    onde: producao
  ${{ else }}:
    onde: teste
steps:
- ${{ if eq(variables.onde, 'teste') }}:
  - script: a
- ${{ elseif eq(variables['onde'], 'producao') }}:
  - script: b ${{ variables.onde }}
- ${{ else }}:
  - script: c
- script: d
  ${{ if true }}:
    name: x
";
        assert_eq!(
            whole(main, &[]),
            "{variables: [{name: onde, value: producao}], steps: [{script: b producao}, {script: d, name: x}]}"
        );
    }

    #[test]
    fn each_goes_over_lists_and_maps() {
        let main = "\
parameters:
- name: quais
  type: object
  default: { um: 1, dois: 2 }
- name: passos
  type: stepList
  default:
  - script: z
steps:
- ${{ each par in parameters.quais }}:
  - script: ${{ par.key }}=${{ par.value }}
- ${{ each passo in parameters.passos }}:
  - ${{ each campo in passo }}:
      ${{ campo.key }}: ${{ campo.value }}
    name: de-${{ parameters.quais.um }}
- ${{ parameters.passos }}
";
        assert_eq!(
            whole(main, &[]),
            "{steps: [{script: um=1}, {script: dois=2}, {script: z, name: de-1}, {script: z}]}"
        );
    }

    #[test]
    fn a_template_gets_its_parameters_and_keeps_its_lines() {
        let template = "\
parameters:
- name: oque
- name: ligado
  type: boolean
  default: false
steps:
- script: echo ${{ parameters.oque }}
- ${{ if parameters.ligado }}:
  - template: mais.yml
";
        let others = [("ci/passos/um.yml", template), ("ci/passos/mais.yml", "steps:\n- script: mais\n")];
        let main =
            "steps:\n- script: a\n- template: passos/um.yml\n  parameters:\n    oque: oi\n    ligado: true\n";
        let read = read(main, &others, Json::Null);
        assert!(read.problems.is_empty(), "{:?}", read.problems);
        assert_eq!(said(&read.root), "{steps: [{script: a}, {script: echo oi}, {script: mais}]}");
        let step = &read.root.get("steps").and_then(Node::list).expect("steps")[1];
        assert_eq!(step.at.line, 3);
        let inside = step.at.inside.as_deref().expect("it came from a template");
        assert_eq!((inside.file.as_str(), inside.line), ("ci/passos/um.yml", 7));
    }

    #[test]
    fn a_wrong_template_is_said_on_its_line() {
        let others = [
            ("ci/volta.yml", "steps:\n- template: volta.yml\n"),
            ("ci/jobs.yml", "jobs:\n- job: a\n"),
            ("ci/pede.yml", "parameters:\n- name: x\nsteps:\n- script: ${{ parameters.x }}\n"),
            ("ci/torto.yml", "steps:\n- script: 'a\n"),
        ];
        for (template, why) in [
            ("../../fora.yml", "fora do repositório"),
            ("volta.yml", "traz a si mesmo"),
            ("jobs.yml", "não vai num template de steps"),
            ("pede.yml", "precisa do parâmetro x"),
            ("nada.yml", "não existe"),
            ("um.yml@outro", "do repositório outro"),
            ("torto.yml", "não é válido"),
        ] {
            let read = read(&format!("steps:\n- script: a\n- template: {template}\n"), &others, Json::Null);
            let [problem] = &read.problems[..] else { panic!("{template}: {:?}", read.problems) };
            assert!(problem.why.contains(why), "{template}: {problem:?}");
            assert_eq!(problem.at.line, 3, "{template}");
        }
    }

    #[test]
    fn the_parameters_of_the_request_win() {
        let main = "\
parameters:
- name: ligado
  type: boolean
  default: false
- name: onde
  values: [aqui, la]
  default: aqui
steps:
- ${{ if parameters.ligado }}:
  - script: ${{ parameters.onde }} ${{ parameters.ligado }}
";
        let given = read(main, &[], serde_json::json!({ "ligado": true, "onde": "la" }));
        assert_eq!(said(&given.root), "{steps: [{script: la True}]}");
        assert_eq!(said(&read(main, &[], Json::Null).root), "{steps: []}");
        let wrong = read(main, &[], serde_json::json!({ "onde": "longe" }));
        assert!(wrong.problems[0].why.contains("só aceita aqui, la"), "{:?}", wrong.problems);
    }

    #[test]
    fn a_wrong_expression_is_said_on_its_line() {
        for (main, why) in [
            ("a: 1\nb: ${{ parameters.x }}\n", "não é declarado"),
            ("a: 1\nb: ${{ variables['Build.BuildId'] }}\n", "só no Azure"),
            ("a: 1\nb: x ${{ eq(1, 2)\n", "falta fechar"),
            ("a: 1\n${{ else }}:\n  b: 1\n", "não vem logo depois"),
            ("a: 1\n${{ if true }}:\n  a: 2\n", "já foi dito"),
            ("a: 1\nb: ${{ each }}\n", "não é um nome"),
        ] {
            let read = read(main, &[], Json::Null);
            assert!(
                read.problems.iter().any(|p| p.why.contains(why) && p.at.line >= 2),
                "{main}: {:?}",
                read.problems
            );
        }
    }
}
