//! `when = "os == 'linux'"`: what a pipeline says of where a step runs, or of how the build was asked
//! for, worked out as the build gets to it.
//!
//! # Its role
//!
//! One pipeline runs on more than one machine since the queue may move a build (#1216). A step that
//! only makes sense on one of them says so, and the others go past it. A pipeline is read before its
//! machine is known, so the condition cannot be decided there: it goes in the flow, in a node of the
//! kind [`WHEN`], and the machine the build runs on works it out.
//!
//! # How it works
//!
//! - [`Condition::parse`] reads it in the criteria language of the house. The names are few and need
//!   no brackets: `os`, `arch`, `machine`, `cpus` and `params.NAME`. Any other name is an error, said
//!   when the file is read and not as a step that silently never runs.
//! - The node [`When`] sends the items to `true` or `false`. The machine is what the build's
//!   environment says (`RPW_OS`, `RPW_ARCH`, `RPW_MACHINE`, `RPW_CPUS`), the same a script sees; the
//!   parameters are in the items that reach it.
//! - A step that runs or not by its machine has [`BY_MACHINE_KEY`], and the core asks nothing of a
//!   machine for it: an `xcodebuild` under `when = "os == 'macos'"` does not keep the build off Linux.

use std::collections::BTreeMap;

use ravenrs_criteria::{Criteria, Environment, Scope, Value as Criterion};
use ravenrs_flows::{Item, NodeContext, NodeError, NodeKind, NodeSpec, Ports};
use serde_json::{Map, Value, json};

use crate::BuildScope;

/// The kind of the node that works a [`Condition`] out, in its parameter `condition`.
pub const WHEN: &str = "when";

/// The parameter of a step that runs or not by what its machine is.
pub const BY_MACHINE_KEY: &str = "$by_machine";

/// What a condition can ask of the machine, with the variable of the build that has it.
const MACHINE: [(&str, &str); 4] =
    [("os", "RPW_OS"), ("arch", "RPW_ARCH"), ("machine", "RPW_MACHINE"), ("cpus", "RPW_CPUS")];

/// Where the parameters of the build are.
const PARAMS: &str = "params";

/// A condition read. See the [module](self).
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    criteria: Criteria,
    text: String,
    by_machine: bool,
}

impl Condition {
    /// Reads `text`; the error says what is wrong with it, for who wrote it.
    ///
    /// ```
    /// use rpw_plugin_api::Condition;
    ///
    /// assert!(Condition::parse("os == 'linux' && cpus >= 4").unwrap().by_machine());
    /// assert!(!Condition::parse("params.E2E").unwrap().by_machine());
    /// assert!(Condition::parse("sistema == 'linux'").is_err());
    /// ```
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = bracketed(text.trim());
        if text.is_empty() {
            return Err("a condição está vazia".to_owned());
        }
        let criteria = Criteria::parse(&text).map_err(|e| format!("não entendi a condição: {e}"))?;
        let mut by_machine = false;
        let mut unknown = None;
        criteria.walk(&mut |part| match part {
            Criteria::Property(path) => match path.as_slice() {
                [fact] if MACHINE.iter().any(|(name, _)| name == fact) => by_machine = true,
                [params, _] if params == PARAMS => {}
                other => unknown = Some(other.join(".")),
            },
            Criteria::Parameter(name) | Criteria::Custom(name, _) => unknown = Some(name.clone()),
            _ => {}
        });
        match unknown {
            Some(name) => Err(format!(
                "a condição não conhece {name}; use os, arch, machine, cpus ou params.NOME (textos entre aspas simples)"
            )),
            None => Ok(Self { criteria, text, by_machine }),
        }
    }

    /// The condition as the node has it, names in brackets.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether it asks something of the machine.
    pub fn by_machine(&self) -> bool {
        self.by_machine
    }

    /// Whether it holds for `params` on the machine whose build has `environment`.
    pub fn holds(&self, params: &Value, environment: &BTreeMap<String, String>) -> bool {
        let mut facts = Map::new();
        for (name, variable) in MACHINE {
            let said = environment.get(variable).map(String::as_str);
            let value = match name {
                "cpus" => said.and_then(|n| n.parse::<u32>().ok()).map_or(Value::Null, |n| json!(n)),
                _ => said.map_or(Value::Null, |text| json!(text)),
            };
            facts.insert(name.to_owned(), value);
        }
        facts.insert(PARAMS.to_owned(), params.clone());
        let env = Environment::new();
        match Scope::new(&env).row(&Value::Object(facts)).evaluate(&self.criteria) {
            Ok(Criterion::Bool(holds)) => holds,
            Ok(Criterion::Number(n)) => n != 0.0,
            Ok(Criterion::Text(text)) => !text.is_empty() && text != "false",
            Ok(Criterion::Null) | Err(_) => false,
            Ok(_) => true,
        }
    }
}

/// `text` with the names a condition knows in the brackets the criteria language wants, out of what
/// is quoted or already in brackets.
fn bracketed(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '\'' | '"' | '[' => {
                let close = if c == '[' { ']' } else { c };
                out.push(c);
                for (_, inside) in chars.by_ref() {
                    out.push(inside);
                    if inside == close {
                        break;
                    }
                }
            }
            c if c.is_alphabetic() || c == '_' => {
                let mut end = at + c.len_utf8();
                while let Some((next, _)) =
                    chars.next_if(|(_, c)| c.is_alphanumeric() || *c == '_' || *c == '.')
                {
                    end = next + text[next..].chars().next().map_or(0, char::len_utf8);
                }
                let word = &text[at..end];
                let known = MACHINE.iter().any(|(name, _)| *name == word)
                    || word.strip_prefix(PARAMS).is_some_and(|rest| rest.len() > 1 && rest.starts_with('.'));
                if known {
                    out.push('[');
                    out.push_str(word);
                    out.push(']');
                } else {
                    out.push_str(word);
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// The node that sends what reaches it to `true` or `false` by its [`Condition`]. See the
/// [module](self).
#[derive(Clone, Copy, Debug, Default)]
pub struct When;

impl NodeKind for When {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new(WHEN, 1)
            .title("Quando")
            .input("main")
            .output("true")
            .output("false")
            .requires("condition")
            .chooses()
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let text = cx.parameter("condition").and_then(Value::as_str).unwrap_or_default();
        let condition = Condition::parse(text).map_err(NodeError::new)?;
        let scope = BuildScope::of(cx)?;
        let (yes, no): (Vec<Item>, Vec<Item>) = cx
            .input("main")
            .iter()
            .cloned()
            .partition(|item| condition.holds(&item.json[PARAMS], scope.environment()));
        if yes.is_empty() {
            scope.log(&cx.node().id, &format!("não vale nesta máquina: {}", condition.text()));
        }
        Ok(Ports::from([("true".to_owned(), yes), ("false".to_owned(), no)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux() -> BTreeMap<String, String> {
        [("RPW_OS", "linux"), ("RPW_ARCH", "x86_64"), ("RPW_MACHINE", "oficina"), ("RPW_CPUS", "8")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into()
    }

    fn holds(text: &str, params: Value) -> bool {
        Condition::parse(text).unwrap().holds(&params, &linux())
    }

    #[test]
    fn the_names_need_no_brackets_and_what_is_quoted_is_left_alone() {
        assert_eq!(
            bracketed("os == 'os' && params.MODO != \"os\""),
            "[os] == 'os' && [params.MODO] != \"os\""
        );
        assert_eq!(bracketed("[os] = 'x' or cpus > 2"), "[os] = 'x' or [cpus] > 2");
        assert_eq!(bracketed("hosts"), "hosts");
    }

    #[test]
    fn the_machine_and_the_parameters_are_compared() {
        assert!(holds("os == 'linux'", json!({})));
        assert!(!holds("os == 'macos'", json!({})));
        assert!(holds("os != 'windows' && cpus >= 8", json!({})));
        assert!(!holds("cpus > 8", json!({})));
        assert!(holds("machine == 'oficina' || arch == 'arm64'", json!({})));
        assert!(holds("params.E2E", json!({ "E2E": true })));
        assert!(!holds("params.E2E", json!({ "E2E": false })));
        assert!(!holds("params.E2E", json!({})));
        assert!(holds("params.MODO == 'rápido' && os == 'linux'", json!({ "MODO": "rápido" })));
    }

    #[test]
    fn a_machine_that_does_not_say_what_it_is_fails_the_comparison() {
        let condition = Condition::parse("cpus >= 1").unwrap();
        assert!(!condition.holds(&json!({}), &BTreeMap::new()));
    }

    #[test]
    fn what_it_does_not_know_is_an_error_that_says_what_it_knows() {
        for wrong in ["[sistema] == 'linux'", "[params] == 1"] {
            let error = Condition::parse(wrong).unwrap_err();
            assert!(error.contains("os, arch, machine, cpus ou params.NOME"), "{wrong}: {error}");
        }
        assert!(Condition::parse("os ==").unwrap_err().contains("não entendi"));
        assert!(Condition::parse("  ").is_err());
    }

    #[test]
    fn only_what_asks_of_the_machine_is_by_machine() {
        assert!(Condition::parse("params.A && os == 'linux'").unwrap().by_machine());
        assert!(!Condition::parse("params.A == 'os'").unwrap().by_machine());
    }
}
