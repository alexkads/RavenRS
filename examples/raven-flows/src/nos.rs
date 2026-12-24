//! The kinds of node of `Catalog::builtin`, as the app shows them: a name in Portuguese, an
//! icon, a group and the fields of its form, and the `FlowToolbox` they are dragged from, whose
//! cards are the bridge's (`ravenrs_flows::card`), so a node dragged in has the ports `to_graph`
//! would give it, and the values its form shows.

use ravenrs::prelude::*;
use ravenrs_flows::{Catalog, GRAPH_KEY, NodeDef};
use serde_json::{Map, Value as Json, json};

/// How a kind shows: its name, its icon and its group in the toolbox.
pub fn look(kind: &str) -> (&'static str, IconName, &'static str) {
    match kind {
        "manual" => ("Início manual", IconName::Play, "Gatilhos"),
        "if" => ("Se", IconName::Split, "Lógica"),
        "switch" => ("Escolher caminho", IconName::GitBranch, "Lógica"),
        "merge" => ("Juntar", IconName::Merge, "Lógica"),
        "batches" => ("Em lotes", IconName::Layers, "Lógica"),
        "wait" => ("Esperar", IconName::Timer, "Tempo"),
        "delay" => ("Esperar, mesmo fechado", IconName::Clock, "Tempo"),
        "wait_event" => ("Esperar aprovação", IconName::Bell, "Tempo"),
        "set" => ("Definir campos", IconName::FileText, "Dados"),
        "filter" => ("Filtrar", IconName::Filter, "Dados"),
        "sort" => ("Ordenar", IconName::ListOrdered, "Dados"),
        "group" => ("Agrupar", IconName::Sigma, "Dados"),
        "split" => ("Separar lista", IconName::Split, "Dados"),
        "join" => ("Juntar em lista", IconName::Layers, "Dados"),
        "validate" => ("Validar", IconName::CircleCheck, "Dados"),
        "codex" => ("Codex CLI", IconName::Terminal, "Agentes"),
        "claude" => ("Claude CLI", IconName::Sparkles, "Agentes"),
        "code_review" => ("Revisão de código", IconName::Eye, "Agentes"),
        _ => ("Nó", IconName::Square, "Outros"),
    }
}

/// The one field of a kind the app does not know: all its parameters.
const WHOLE: &str = "parameters";

/// The parameters of a kind as a schema for the `ParameterForm`. Every kind of [`catalog`] has one
/// of its own; one the app does not know, as in a flow brought from elsewhere, has all its
/// parameters in a field of JSON.
///
/// The default of a field is what the node does without the key, as the form shows it for a node
/// that lacks it. A value only a new node starts with is not a default: the cards of [`models`]
/// bring it.
pub fn schema(kind: &str) -> Vec<ParamField> {
    own_schema(kind).unwrap_or_else(|| vec![ParamField::new(WHOLE, "Parâmetros", ParamKind::Json)])
}

fn own_schema(kind: &str) -> Option<Vec<ParamField>> {
    let condition = || {
        ParamField::new("condition", "Condição", ParamKind::Text)
            .required()
            .hint("Na linguagem de critérios, como [valor] > 100")
    };
    Some(match kind {
        "manual" => vec![
            ParamField::new("items", "Itens", ParamKind::Json)
                .hint(r#"Uma lista, como [{ "valor": 10 }]. Em branco, começa com um item sem campos"#),
        ],
        "if" | "filter" => vec![condition()],
        "switch" => vec![
            ParamField::new("value", "Valor", ParamKind::Text)
                .required()
                .hint("Na linguagem de critérios, como [estado]"),
            ParamField::new(
                "cases",
                "Casos",
                ParamKind::List(vec![ParamField::new("case", "Caso", ParamKind::Text).required()]),
            ),
        ],
        "merge" => {
            let by_key =
                |name: &str, label: &str, kind| ParamField::new(name, label, kind).shown_when("mode", "key");
            vec![
                ParamField::new(
                    "mode",
                    "Como juntar",
                    choice(&[
                        ("append", "Os itens de a, depois os de b"),
                        ("position", "Cada item de a com o da mesma posição em b"),
                        ("key", "Os itens que têm a mesma chave"),
                        ("first", "Só a primeira entrada que tiver itens"),
                    ]),
                )
                .default("append"),
                by_key("key", "Chave", ParamKind::Text).hint("Na linguagem de critérios, como [cpf]"),
                by_key("key_a", "Chave em a, se for outra", ParamKind::Text),
                by_key("key_b", "Chave em b, se for outra", ParamKind::Text),
                by_key("keep_unmatched", "Deixar passar os itens de a sem par", ParamKind::Boolean),
            ]
        }
        "batches" => {
            vec![ParamField::new("size", "Itens por lote", ParamKind::Number).required().default(1)]
        }
        "set" => vec![
            ParamField::new(
                "fields",
                "Campos",
                ParamKind::pairs("Campo", ParamField::new("value", "Valor", ParamKind::Text).required()),
            )
            .required()
            .hint("Cada valor é uma expressão, como [valor] * 2, ou um texto, como Olá {{ nome }}"),
            ParamField::new("keep_only", "Ficar só com estes campos", ParamKind::Boolean),
        ],
        "sort" => vec![ParamField::new(
            "by",
            "Ordenar por",
            ParamKind::List(vec![
                ParamField::new("field", "Campo", ParamKind::Text).required(),
                ParamField::new("descending", "Decrescente", ParamKind::Boolean),
            ]),
        )],
        "group" => vec![
            ParamField::new(
                "by",
                "Agrupar por",
                ParamKind::List(vec![ParamField::new("field", "Campo", ParamKind::Text).required()]),
            ),
            ParamField::new(
                "aggregates",
                "Cálculos",
                ParamKind::List(vec![
                    ParamField::new(
                        "op",
                        "Cálculo",
                        choice(&[
                            ("count", "Contagem"),
                            ("sum", "Soma"),
                            ("avg", "Média"),
                            ("min", "Menor"),
                            ("max", "Maior"),
                            ("list", "Lista"),
                        ]),
                    )
                    .default("count"),
                    ParamField::new("field", "Campo", ParamKind::Text),
                    ParamField::new("as", "Nome", ParamKind::Text),
                ]),
            ),
        ],
        "split" => vec![
            ParamField::new("field", "Campo com a lista", ParamKind::Text)
                .required()
                .hint("Cada entrada da lista vira um item"),
        ],
        "join" => vec![
            ParamField::new("as", "Campo que recebe a lista", ParamKind::Text).default("items"),
            ParamField::new("field", "Só este campo de cada item", ParamKind::Text)
                .hint("Em branco, a lista leva os itens inteiros"),
        ],
        "validate" => vec![
            ParamField::new("schema", "Esquema", ParamKind::Json)
                .required()
                .hint("Em JSON Schema. O item que não cabe nele vai para a saída de erro"),
        ],
        "wait" | "delay" => vec![ParamField::new("ms", "Espera (ms)", ParamKind::Number).required()],
        "wait_event" => vec![
            ParamField::new("event", "Evento", ParamKind::Text)
                .required()
                .hint("O nome que o app usa para aprovar"),
            ParamField::new("keep", "Deixar passar os itens que esperavam", ParamKind::Boolean),
            ParamField::new("as", "Campo do evento em cada item", ParamKind::Text)
                .default("event")
                .shown_when("keep", true),
        ],
        "codex" | "claude" => vec![
            ParamField::new("prompt", "Instruções", ParamKind::LongText)
                .required()
                .hint("Texto com expressões, como Liste os arquivos de {{ pasta }}"),
            ParamField::new("dir", "Pasta de trabalho", ParamKind::Text),
            ParamField::new("read_only", "Só ler os arquivos", ParamKind::Boolean)
                .default(true)
                .hint("Desligado, o agente pode mudar arquivos da pasta"),
            ParamField::new("timeout_ms", "Tempo limite (ms)", ParamKind::Number).default(600_000),
        ],
        "code_review" => vec![
            ParamField::new("prompt", "O que revisar", ParamKind::LongText)
                .required()
                .hint("O diff ou os arquivos; a revisão só lê"),
            ParamField::new("dir", "Pasta de trabalho", ParamKind::Text),
        ],
        _ => return None,
    })
}

/// The options of a choice, each its value and the words shown.
fn choice(options: &[(&str, &str)]) -> ParamKind {
    ParamKind::Choice(options.iter().map(|&(value, words)| (value.to_owned(), words.to_owned())).collect())
}

/// The parameters a new node of this kind is born with: the defaults its form shows, and the values
/// the app starts some kinds with, so what the form shows is there before anyone opens it.
fn starting(kind: &str) -> Map<String, Json> {
    let own = match kind {
        "wait" | "delay" => vec![("ms", json!(1000))],
        "wait_event" => vec![("keep", json!(true)), ("as", json!("evento"))],
        _ => Vec::new(),
    };
    let defaults = schema(kind).into_iter().filter_map(|field| Some((field.name, field.default?)));
    let mut parameters: Map<String, Json> = defaults.collect();
    parameters.extend(own.into_iter().map(|(name, value)| (name.to_owned(), value)));
    parameters
}

/// The parameters of a node of this kind as its form has them: a list of plain values opens as rows
/// of one field, and what the node only takes as text opens as text.
pub fn to_form(kind: &str, mut parameters: Map<String, Json>) -> Map<String, Json> {
    match kind {
        "set" => {
            if let Some(Json::Object(fields)) = parameters.get_mut("fields") {
                for value in fields.values_mut().filter(|v| !v.is_string()) {
                    *value = Json::String(value.to_string());
                }
            }
        }
        "sort" => as_rows(&mut parameters, "by", "field"),
        "group" => {
            as_rows(&mut parameters, "by", "field");
            // The node counts when the calculation is not said.
            for calculation in calculations(&mut parameters) {
                calculation.entry("op").or_insert_with(|| "count".into());
            }
        }
        "switch" => as_rows(&mut parameters, "cases", "case"),
        _ if own_schema(kind).is_none() => {
            return Map::from_iter([(WHOLE.to_owned(), Json::Object(parameters))]);
        }
        _ => {}
    }
    parameters
}

/// The parameters of a node of this kind from what its form gives back, the way back of
/// [`to_form`]. A key or a name left blank goes out, as the node would take the blank for one.
pub fn from_form(kind: &str, mut values: Map<String, Json>) -> Json {
    match kind {
        "merge" => without_blank(&mut values, &["key", "key_a", "key_b"]),
        "join" => without_blank(&mut values, &["as", "field"]),
        "group" => {
            as_values(&mut values, "by", "field");
            for calculation in calculations(&mut values) {
                without_blank(calculation, &["as"]);
            }
        }
        "switch" => as_values(&mut values, "cases", "case"),
        _ if own_schema(kind).is_none() => return values.remove(WHOLE).unwrap_or_else(|| json!({})),
        _ => {}
    }
    Json::Object(values)
}

/// Turns each plain value of the list `name` into a row whose `field` holds it.
fn as_rows(parameters: &mut Map<String, Json>, name: &str, field: &str) {
    if let Some(Json::Array(list)) = parameters.get_mut(name) {
        for entry in list.iter_mut().filter(|e| !e.is_object()) {
            *entry = json!({ field: entry.take() });
        }
    }
}

/// Turns each row of the list `name` into the value of its `field`.
fn as_values(values: &mut Map<String, Json>, name: &str, field: &str) {
    if let Some(Json::Array(rows)) = values.get_mut(name) {
        for row in rows {
            *row = row.get_mut(field).map_or(Json::Null, Json::take);
        }
    }
}

/// The calculations of a node that groups.
fn calculations(parameters: &mut Map<String, Json>) -> impl Iterator<Item = &mut Map<String, Json>> {
    let list = parameters.get_mut("aggregates").and_then(Json::as_array_mut);
    list.into_iter().flatten().filter_map(Json::as_object_mut)
}

/// Takes out the ones among `names` that are blank text.
fn without_blank(values: &mut Map<String, Json>, names: &[&str]) {
    values.retain(|name, value| {
        !names.contains(&name.as_str()) || value.as_str().is_none_or(|text| !text.trim().is_empty())
    });
}

/// The kinds of node of the app: the built-in ones, the one that checks the items against a
/// schema and the coding agents installed on the computer, whose login stays with each CLI.
pub fn catalog() -> Catalog {
    use ravenrs_agent_cli::{Agent, Cli};
    ravenrs_agent_cli::with_agents(
        ravenrs_data_validation::with_validation(Catalog::builtin()),
        Cli::new(Agent::Codex),
        Cli::new(Agent::Claude),
        Cli::new(Agent::Codex),
    )
}

/// The groups of the toolbox, in order.
const GROUPS: [&str; 6] = ["Gatilhos", "Lógica", "Dados", "Tempo", "Agentes", "Outros"];

/// The toolbox, a group per kind of work, with the [`models`] of `catalog`.
pub fn toolbox(catalog: &Catalog) -> FlowToolbox {
    let models = models(catalog);
    let mut toolbox = FlowToolbox::new().title("Nós").searchable(true);
    for group in GROUPS {
        let mut any = false;
        for (name, card) in models.iter().filter(|(_, card)| look(&card.kind).2 == group) {
            if !any {
                toolbox = toolbox.group(group);
                any = true;
            }
            toolbox = toolbox.model(name, card.clone());
        }
    }
    toolbox
}

/// `flow` drawn for the canvas, each node the catalog names in English called by its name in
/// Portuguese; a title the person gave stays.
pub fn drawn(flow: &ravenrs_flows::FlowDefinition, catalog: &Catalog) -> FlowGraph {
    let mut graph = flow.to_graph(catalog);
    let specs = catalog.specs();
    for card in &mut graph.nodes {
        if specs.iter().any(|s| s.kind == card.kind && s.title == card.title) {
            card.title = look(&card.kind).0.to_owned();
        }
    }
    graph
}

/// Every kind of `catalog` as the card of a new node, with its name in Portuguese and the values it
/// starts with: what the toolbox offers and what a connection let go in the open can lead to.
pub fn models(catalog: &Catalog) -> Vec<(String, FlowNode)> {
    catalog
        .specs()
        .iter()
        .map(|spec| {
            let (name, _, _) = look(&spec.kind);
            let mut node = NodeDef::new(&spec.kind, &spec.kind).version(spec.version);
            node.parameters = starting(&spec.kind);
            let mut card = ravenrs_flows::card(spec, &spec.kind, name);
            card.data = json!({ GRAPH_KEY: node });
            (name.to_owned(), card)
        })
        .collect()
}

/// The canvas with every kind of `catalog` drawn with its icon and name.
pub fn kinds(mut canvas: FlowCanvas, catalog: &Catalog) -> FlowCanvas {
    for spec in catalog.specs() {
        let (name, icon, group) = look(&spec.kind);
        let tone = if group == "Gatilhos" { Semantic::Warning } else { Semantic::Accent };
        canvas = canvas.kind(spec.kind.as_str(), FlowKind::new(icon, name).tone(tone));
    }
    canvas
}
