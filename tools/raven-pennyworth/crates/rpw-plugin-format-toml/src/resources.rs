//! How much of a machine a build takes, as `.rpw.toml` says it: `pipeline.weight` and
//! `pipeline.resources` (#1162).

use rpw_plugin_api::{Condition, Resources, parse_size};
use toml::de::DeValue;

use crate::read::{Node, RESOURCES, Reader};

/// The most cores a build may ask for: more is a mistake of who wrote it.
const MOST_CORES: i64 = 1024;

/// What `weight` (only the cores) or `resources` say: one table, or a list of them of which the
/// first whose `when` holds counts.
pub(crate) fn of(
    reader: &mut Reader<'_>,
    weight: Option<&Node<'_>>,
    resources: Option<&Node<'_>>,
) -> Vec<Resources> {
    match (weight, resources) {
        (Some(weight), Some(_)) => {
            reader.error(&weight.span(), "pipeline diz weight e resources; diga um só");
            Vec::new()
        }
        (Some(weight), None) => {
            let cpu = cores(reader, weight, "pipeline.weight");
            vec![Resources { cpu, ..Resources::default() }]
        }
        (None, Some(node)) => match node.get_ref() {
            DeValue::Array(list) => {
                if list.is_empty() {
                    reader.error(&node.span(), "pipeline.resources é uma lista vazia");
                }
                list.iter().filter_map(|one| line(reader, one)).collect()
            }
            _ => line(reader, node).into_iter().collect(),
        },
        (None, None) => Vec::new(),
    }
}

fn line(reader: &mut Reader<'_>, node: &Node<'_>) -> Option<Resources> {
    let table = reader.table(node, "pipeline.resources")?;
    let fields = reader.fields(table, RESOURCES, "pipeline.resources");
    if !fields.contains_key("cpu") && !fields.contains_key("memory") {
        reader.error(&node.span(), "pipeline.resources diz cpu, memory ou os dois");
    }
    let memory_bytes = fields.get("memory").and_then(|memory| {
        let text = reader.text(memory, "pipeline.resources.memory")?;
        let bytes = parse_size(&text);
        if bytes.is_none() {
            let what = "pipeline.resources.memory é um tamanho, como \"6G\" ou \"512M\"";
            reader.error(&memory.span(), format!("{what}: {text}"));
        }
        bytes
    });
    let when = fields.get("when").and_then(|when| condition(reader, when));
    Some(Resources {
        when,
        cpu: fields.get("cpu").and_then(|cpu| cores(reader, cpu, "pipeline.resources.cpu")),
        memory_bytes,
    })
}

/// `"params.MODO == 'lint'"`, or `{ parameter = "E2E" }` for one that has to be true.
fn condition(reader: &mut Reader<'_>, node: &Node<'_>) -> Option<String> {
    let text = match node.get_ref() {
        DeValue::Table(table) => {
            let fields = reader.fields(table, &["parameter"], "pipeline.resources.when");
            let name = reader.text(fields.get("parameter")?, "pipeline.resources.when.parameter")?;
            format!("params.{name}")
        }
        _ => reader.text(node, "pipeline.resources.when")?,
    };
    match Condition::parse(&text) {
        Ok(condition) if condition.by_machine() => {
            let why = "é decidido quando o build é pedido, antes de ele ter uma máquina: use só params.NOME";
            reader.error(&node.span(), format!("pipeline.resources.when {why}"));
            None
        }
        Ok(condition) => Some(condition.text().to_owned()),
        Err(why) => {
            reader.error(&node.span(), format!("pipeline.resources.when: {why}"));
            None
        }
    }
}

fn cores(reader: &mut Reader<'_>, node: &Node<'_>, what: &str) -> Option<u32> {
    let number = node.get_ref().as_integer().and_then(|n| n.as_str().replace('_', "").parse::<i64>().ok());
    match number.filter(|cores| (1..=MOST_CORES).contains(cores)).and_then(|cores| u32::try_from(cores).ok())
    {
        Some(cores) => Some(cores),
        None => {
            reader.error(
                &node.span(),
                format!("{what} é um número de núcleos, de 1 a {MOST_CORES}, sem aspas"),
            );
            None
        }
    }
}
