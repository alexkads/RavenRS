//! What a job sees of the variables before it runs, and its conditions.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use rpw_plugin_api::{FILL_DEPTH, fill_variables, variable_name};
use rpw_plugin_format_toml::convert::Outcome;

use crate::expression::{Expression, Scope, Stop, Value};
use crate::variables::{OF_THE_BUILD, is_azure, macros};

/// What is known of a variable when the pipeline is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    /// Its value, which may name others.
    Text(String),
    /// A credential of the vault.
    Secret(String),
    /// Only known while the build runs: why.
    Running(String),
}

/// How many bytes the values put in the texts of one pipeline may add up to.
const MAX_FILLED: usize = 64 * 1024 * 1024;

/// The variables a part of the pipeline sees, by name.
#[derive(Clone, Debug)]
pub struct Names {
    known: BTreeMap<String, Known>,
    /// How many bytes the whole pipeline may still put in its texts: every clone shares it.
    left: Rc<Cell<usize>>,
}

impl Default for Names {
    fn default() -> Self {
        Self { known: BTreeMap::new(), left: Rc::new(Cell::new(MAX_FILLED)) }
    }
}

/// What would end the quotes a value is written in, for a shell and for PowerShell.
const ENDS_QUOTES: [char; 8] = ['\'', '"', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}', '\n', '\r'];

/// Why a variable of Azure has no value here.
pub fn missing(name: &str) -> Option<String> {
    is_azure(name).then(|| {
        format!(
            "{name} só o Azure dá; se o valor puder ser fixo, diga em azure.variaveis, nos ajustes do job"
        )
    })
}

impl Names {
    /// Gives `name` what is `known` of it, over what it had.
    pub fn give(&mut self, name: &str, known: Known) {
        self.known.insert(variable_name(name), known);
    }

    /// What is known of `name`.
    pub fn get(&self, name: &str) -> Option<&Known> {
        self.known.get(&variable_name(name))
    }

    /// The credential of the variable with a hyphen that a step sees as `name`, which has none.
    pub fn secret_as(&self, name: &str) -> Option<String> {
        self.known.iter().find_map(|(known, what)| match what {
            Known::Secret(held) if known.contains('-') && known.replace('-', "_") == name => {
                Some(held.clone())
            }
            _ => None,
        })
    }

    /// `text` with every value known now in its place.
    pub fn fill(&self, text: &str) -> String {
        self.fill_with(text, &|name| match self.get(name) {
            Some(Known::Text(value)) => Some(value.clone()),
            _ => None,
        })
    }

    /// `text` with what `value` says of each variable, within what the pipeline may still fill.
    pub fn fill_with(&self, text: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
        fill_variables(text, &|name| value(name).map(|held| (held, true)), &self.left)
    }

    /// Whether the values already put in the texts are too many.
    pub fn is_spent(&self) -> bool {
        self.left.get() == 0
    }

    /// Whether what `name` is worth can be written between quotes of a script: known now, the same
    /// in every branch, and with nothing in it that ends the quotes.
    pub fn goes_in_quotes(&self, name: &str) -> bool {
        self.quotable(name, 0, &mut BTreeSet::new())
    }

    fn quotable(&self, name: &str, depth: usize, seen: &mut BTreeSet<String>) -> bool {
        let key = variable_name(name);
        if matches!(key.as_str(), "WORKSPACE" | "BUILD_NUMBER" | "GIT_COMMIT") || !seen.insert(key) {
            return true;
        }
        depth < FILL_DEPTH
            && !of_the_branch(name)
            && match self.get(name) {
                Some(Known::Text(value)) => {
                    !value.contains(ENDS_QUOTES)
                        && macros(value).iter().all(|name| self.quotable(name, depth + 1, seen))
                }
                _ => false,
            }
    }

    /// `text` with its variables filled, when every one is known now; or else why it is not.
    pub fn decided(&self, text: &str) -> Result<String, String> {
        let filled = self.fill(text);
        match macros(&filled).first() {
            None => Ok(filled),
            Some(name) => Err(match self.get(name) {
                Some(Known::Running(why)) => format!("{name} só se sabe com o build rodando: {why}"),
                Some(Known::Secret(_)) => {
                    format!("{name} é uma credencial, que só se abre com o build rodando")
                }
                Some(Known::Text(_)) => {
                    format!("{name} chama a si mesma, ou leva a um texto grande demais")
                }
                _ if OF_THE_BUILD.contains(name) => "o valor só se sabe com o build rodando".to_owned(),
                _ => missing(name).unwrap_or_else(|| undefined(name)),
            }),
        }
    }
}

impl Names {
    /// [`decided`](Self::decided) of a path, which may be in the folder of the build.
    pub fn decided_path(&self, text: &str) -> Result<String, String> {
        const HERE: &str = "$(WORKSPACE)";
        let filled = self.fill(text);
        let rest = filled.strip_prefix(HERE).unwrap_or(&filled);
        let start = if rest.len() < filled.len() { HERE } else { "" };
        self.decided(rest).map(|rest| format!("{start}{rest}"))
    }
}

/// What to say of a variable that is nowhere.
pub fn undefined(name: &str) -> String {
    format!(
        "{name} não está no arquivo; se é uma variável da tela do Azure, diga o valor em azure.variaveis, nos ajustes do job"
    )
}

/// Where a condition is: what ran before it, and whether something failed.
struct Place<'a> {
    names: &'a Names,
    /// Whether everything before it runs when nothing fails.
    whole: bool,
    /// The world: whether something before it failed.
    failed: bool,
    /// Whether it looked at what is being built.
    branch: &'a Cell<bool>,
}

/// Whether the variable says what is being built: the branch, or that it is a pull request.
fn of_the_branch(name: &str) -> bool {
    let name = variable_name(name);
    name.starts_with("BUILD_SOURCEBRANCH") || name == "BUILD_REASON" || name.starts_with("SYSTEM_PULLREQUEST")
}

impl Scope for Place<'_> {
    fn variable(&self, name: &str) -> Result<Value, Stop> {
        if of_the_branch(name) {
            self.branch.set(true);
        }
        match self.names.get(name) {
            None => missing(name).map_or(Ok(Value::Null), |why| Err(Stop::Unknown(why))),
            Some(_) => self.names.decided(&format!("$({name})")).map(Value::Text).map_err(Stop::Unknown),
        }
    }

    fn parameter(&self, name: &str) -> Result<Value, Stop> {
        Err(Stop::Wrong(format!("um parâmetro se usa com ${{{{ parameters.{name} }}}}")))
    }

    fn parameters(&self) -> Result<Value, Stop> {
        self.parameter("nome")
    }

    fn local(&self, _: &str) -> Option<Value> {
        None
    }

    fn status(&self, name: &str, arguments: &[String]) -> Option<Result<Value, Stop>> {
        if !arguments.is_empty() {
            return Some(Err(Stop::Unknown(format!(
                "{name}('{}') olha um job só, e aqui a condição olha tudo o que veio antes",
                arguments.join("', '")
            ))));
        }
        let value = match name {
            "succeeded" => !self.failed && self.whole,
            "failed" => self.failed,
            "always" | "succeededorfailed" => true,
            "canceled" => false,
            _ => return None,
        };
        Some(Ok(Value::Bool(value)))
    }
}

/// When a part runs, as `condition` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decided {
    /// Whether it runs when nothing before it failed.
    pub clean: bool,
    /// Whether it runs when something before it failed.
    pub broken: bool,
    /// Whether the branch decided it.
    pub branch: bool,
}

impl Decided {
    /// The outcome it waits for; `None` when it never runs.
    pub fn outcome(self) -> Option<Outcome> {
        match (self.clean, self.broken) {
            (true, false) => Some(Outcome::Success),
            (false, true) => Some(Outcome::Failure),
            (true, true) => Some(Outcome::Always),
            (false, false) => None,
        }
    }
}

/// Reads `condition` of a part that sees `names`; `whole` says whether everything before it runs
/// when nothing fails.
pub fn decide(condition: &str, names: &Names, whole: bool) -> Result<Decided, String> {
    let expression = Expression::read(condition).map_err(|stop| stop.why().to_owned())?;
    let branch = Cell::new(false);
    let world = |failed: bool| {
        let place = Place { names, whole, failed, branch: &branch };
        expression.value(&place).map(|value| value.truth()).map_err(|stop| stop.why().to_owned())
    };
    let (clean, broken) = (world(false)?, world(true)?);
    Ok(Decided { clean, broken, branch: branch.get() })
}

/// What the expression of a variable (`$[ … ]`) is worth.
pub fn worth(expression: &str, names: &Names) -> Result<String, String> {
    let place = Place { names, whole: true, failed: false, branch: &Cell::new(false) };
    let value = Expression::read(expression)
        .and_then(|read| read.value(&place))
        .map_err(|stop| stop.why().to_owned())?;
    value.text().ok_or_else(|| "o valor não é um texto".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        let mut names = Names::default();
        names.give("Build.SourceBranch", Known::Text("refs/heads/main".into()));
        names.give("Build.BuildId", Known::Text("$(BUILD_NUMBER)".into()));
        names.give("onde", Known::Text("casa".into()));
        names.give("testado", Known::Running("um passo dá o valor".into()));
        names
    }

    #[test]
    fn a_text_is_filled_up_to_a_limit() {
        let mut names = Names::default();
        names.give("a", Known::Text("1$(b)".into()));
        names.give("b", Known::Text("2$(a)".into()));
        assert_eq!(names.fill("$(a) $(c) $("), "12$(a) $(c) $(");
        assert!(names.decided("$(a)").is_err_and(|why| why.contains("a si mesma")));
        for at in 0..60 {
            names.give(&format!("v{at}"), Known::Text(format!("$(v{0})$(v{0})", at + 1)));
        }
        names.give("v30", Known::Text("x".repeat(64)));
        assert!(!names.is_spent());
        assert!(names.fill("$(v0)").len() < 2 * MAX_FILLED);
        assert!(names.is_spent(), "every clone and every text share the limit");
    }

    #[test]
    fn what_goes_in_quotes_is_known_now_and_the_same_in_every_branch() {
        let mut names = names();
        names.give("aspa", Known::Text("d'água".into()));
        names.give("de longe", Known::Text("x$(aspa)".into()));
        names.give("senha", Known::Secret("cofre".into()));
        for yes in ["onde", "Build.BuildId", "WORKSPACE"] {
            assert!(names.goes_in_quotes(yes), "{yes}");
        }
        for no in ["aspa", "de longe", "senha", "testado", "Build.SourceBranch", "nada"] {
            assert!(!names.goes_in_quotes(no), "{no}");
        }
    }

    #[test]
    fn a_condition_says_when_the_part_runs() {
        let outcome = |condition: &str| decide(condition, &names(), true).map(Decided::outcome);
        assert_eq!(outcome("succeeded()"), Ok(Some(Outcome::Success)));
        assert_eq!(outcome("failed()"), Ok(Some(Outcome::Failure)));
        assert_eq!(outcome("always()"), Ok(Some(Outcome::Always)));
        assert_eq!(outcome("succeededOrFailed()"), Ok(Some(Outcome::Always)));
        // With no status function it runs whatever failed, as in Azure.
        assert_eq!(outcome("eq(variables.onde, 'Casa')"), Ok(Some(Outcome::Always)));
        assert_eq!(
            outcome("and(succeeded(), eq(variables['Build.SourceBranch'], 'refs/heads/dev'))"),
            Ok(None)
        );
        assert_eq!(outcome("and(succeeded(), ne(variables['nada'], 'true'))"), Ok(Some(Outcome::Success)));
        assert!(outcome("eq(variables.testado, 'true')").is_err_and(|why| why.contains("rodando")));
        assert!(outcome("eq(variables['Build.BuildId'], '1')").is_err_and(|why| why.contains("rodando")));
        assert!(outcome("succeeded('outro')").is_err());
        assert!(
            outcome("eq(variables['Build.QueuedBy'], 'x')").is_err_and(|why| why.contains("azure.variaveis"))
        );
    }

    #[test]
    fn what_was_left_out_before_it_counts() {
        let after = |condition: &str| decide(condition, &names(), false).map(Decided::outcome);
        assert_eq!(after("succeeded()"), Ok(None));
        assert_eq!(after("always()"), Ok(Some(Outcome::Always)));
        assert!(
            decide("eq(variables['build.sourcebranch'], 'x')", &names(), true).is_ok_and(|read| read.branch)
        );
    }

    #[test]
    fn an_expression_of_a_variable_is_worked_out() {
        assert_eq!(
            worth("eq(variables['Build.SourceBranch'], 'refs/heads/main')", &names()),
            Ok("True".into())
        );
        assert!(worth("dependencies.a.outputs['p.x']", &names()).is_err());
    }
}
