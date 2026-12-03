//! The expressions of Azure Pipelines: `condition:`, `${{ }}` and `$[ ]`.
//!
//! An expression is read into an [`Expression`] and evaluated in a [`Scope`], which says what each
//! name is worth. What is only known while the build runs (a variable a step sets, the output of
//! another job) is not a value: the evaluation ends with [`Stop::Unknown`] and why. `and` and `or`
//! still decide when another part settles it.

use crate::yaml::{Entry, Kind, Node};

/// How deep the parentheses of an expression may go, as in Azure Pipelines.
const MAX_DEPTH: usize = 50;
/// How long a text made by an expression may be.
const MAX_TEXT: usize = 1024 * 1024;
/// How many parts `split` may give.
const MAX_PARTS: usize = 10_000;

/// The value of an expression, or of a part of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Nothing: a variable that does not exist.
    Null,
    /// `True` or `False`.
    Bool(bool),
    /// A number.
    Number(f64),
    /// A text.
    Text(String),
    /// A list or a map: a parameter of the type `object`, a list of steps.
    Node(Node),
}

/// Why an expression has no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// It is only known while the build runs, or the house has nothing to answer it with: why.
    Unknown(String),
    /// It is written wrong: how.
    Wrong(String),
}

impl Stop {
    /// The reason, to say in a note.
    pub fn why(&self) -> &str {
        match self {
            Self::Unknown(why) | Self::Wrong(why) => why,
        }
    }
}

fn wrong<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Wrong(why.into()))
}

/// Refuses a text of `size` bytes when it is too long.
fn fits(size: usize) -> Result<(), Stop> {
    if size > MAX_TEXT { wrong("o texto da expressão passa de 1 MiB") } else { Ok(()) }
}

impl Value {
    /// The value of a part of the YAML.
    pub fn of(node: &Node) -> Self {
        match &node.kind {
            Kind::Scalar { text, plain: true } => match text.to_ascii_lowercase().as_str() {
                "true" => Self::Bool(true),
                "false" => Self::Bool(false),
                _ if node.is_empty() => Self::Null,
                _ => Self::Text(text.clone()),
            },
            Kind::Scalar { text, .. } => Self::Text(text.clone()),
            Kind::List(_) | Kind::Map(_) => Self::Node(node.clone()),
        }
    }

    /// Whether it counts as true.
    pub fn truth(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(yes) => *yes,
            Self::Number(number) => *number != 0.0,
            Self::Text(text) => !text.is_empty(),
            Self::Node(_) => true,
        }
    }

    /// It as a text, when it is not a list or a map.
    pub fn text(&self) -> Option<String> {
        match self {
            Self::Null => Some(String::new()),
            Self::Bool(true) => Some("True".to_owned()),
            Self::Bool(false) => Some("False".to_owned()),
            Self::Number(number) => Some(number.to_string()),
            Self::Text(text) => Some(text.clone()),
            Self::Node(_) => None,
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Self::Null => Some(0.0),
            Self::Bool(yes) => Some(f64::from(u8::from(*yes))),
            Self::Number(number) => Some(*number),
            Self::Text(text) if text.trim().is_empty() => Some(0.0),
            Self::Text(text) => text.trim().parse().ok().filter(|n: &f64| n.is_finite()),
            Self::Node(_) => None,
        }
    }

    /// Whether it is the same as `other`, which is read as what this one is.
    fn same(&self, other: &Self) -> bool {
        match self {
            Self::Null => other.text().is_some_and(|text| text.is_empty()),
            Self::Bool(yes) => *yes == other.truth(),
            Self::Number(number) => other.number() == Some(*number),
            Self::Text(text) => other.text().is_some_and(|other| folded(text) == folded(&other)),
            Self::Node(node) => matches!(other, Self::Node(other) if node.kind == other.kind),
        }
    }

    /// How it compares with `other`, read as what this one is.
    fn order(&self, other: &Self) -> Option<std::cmp::Ordering> {
        match self {
            Self::Text(text) => Some(folded(text).cmp(&folded(&other.text()?))),
            Self::Node(_) => None,
            _ => self.number()?.partial_cmp(&other.number()?),
        }
    }
}

/// `text` as it is compared: the case does not count.
fn folded(text: &str) -> String {
    text.to_lowercase()
}

/// What the names and the status functions of an expression are worth.
pub trait Scope {
    /// The variable `name`; [`Value::Null`] when there is none.
    fn variable(&self, name: &str) -> Result<Value, Stop>;

    /// The parameter `name`.
    fn parameter(&self, name: &str) -> Result<Value, Stop>;

    /// Every parameter, as a map.
    fn parameters(&self) -> Result<Value, Stop>;

    /// The name a `${{ each }}` gave to what it goes over.
    fn local(&self, name: &str) -> Option<Value>;

    /// A status function (`succeeded`, `failed`…) with the names of its arguments; `None` when it
    /// is not one, or has no sense where the expression is.
    fn status(&self, name: &str, arguments: &[String]) -> Option<Result<Value, Stop>>;
}

/// An expression read.
#[derive(Clone, Debug, PartialEq)]
pub enum Expression {
    /// A value written in it.
    Value(Value),
    /// A name: `variables`, `parameters`…
    Name(String),
    /// A field of another: `a.b`, `a['b']`.
    Field(Box<Self>, Box<Self>),
    /// A function, by its name in small letters, with its arguments.
    Call(String, Vec<Self>),
}

impl Expression {
    /// The expression `text` says.
    pub fn read(text: &str) -> Result<Self, Stop> {
        let mut reader = Reader { tokens: tokens(text)?, at: 0, depth: 0 };
        let expression = reader.expression()?;
        match reader.tokens.get(reader.at) {
            None => Ok(expression),
            Some(token) => wrong(format!("sobrou {} depois da expressão", token.say())),
        }
    }

    /// What it is worth in `scope`.
    pub fn value(&self, scope: &dyn Scope) -> Result<Value, Stop> {
        match self {
            Self::Value(value) => Ok(value.clone()),
            Self::Name(name) => match folded(name).as_str() {
                "parameters" => scope.parameters(),
                "variables" => {
                    Err(Stop::Unknown("a lista de todas as variáveis não é dada; use uma pelo nome".into()))
                }
                _ => scope.local(name).map_or_else(|| context(name), Ok),
            },
            Self::Field(of, field) => self.field(of, field, scope),
            Self::Call(name, arguments) => call(name, arguments, scope),
        }
    }

    fn field(&self, of: &Self, field: &Self, scope: &dyn Scope) -> Result<Value, Stop> {
        let field = field.value(scope)?;
        if let Self::Name(name) = of
            && let Some(asked) = field.text()
        {
            match folded(name).as_str() {
                "variables" => return scope.variable(&asked),
                "parameters" => return scope.parameter(&asked),
                _ => {}
            }
        }
        let Value::Node(node) = of.value(scope)? else { return Ok(Value::Null) };
        Ok(match (&node.kind, field.text()) {
            (Kind::Map(entries), Some(asked)) => entries
                .iter()
                .find(|entry| folded(&entry.key) == folded(&asked))
                .map_or(Value::Null, |entry| Value::of(&entry.value)),
            (Kind::List(items), _) => field
                .number()
                .filter(|n| *n >= 0.0 && n.fract() == 0.0)
                .and_then(|n| items.get(n as usize))
                .map_or(Value::Null, Value::of),
            _ => Value::Null,
        })
    }
}

/// A name that is no local: one of the contexts only known while the build runs, or a mistake.
fn context(name: &str) -> Result<Value, Stop> {
    match folded(name).as_str() {
        "dependencies" | "stagedependencies" => Err(Stop::Unknown(format!(
            "{name} traz o que outro job deixou, que só se sabe com o build rodando"
        ))),
        "pipeline" | "resources" | "environment" | "strategy" => {
            Err(Stop::Unknown(format!("{name} é do Azure e não tem equivalente aqui")))
        }
        _ => wrong(format!("{name} não é um nome que o Azure Pipelines conhece")),
    }
}

/// The functions that look at what ran before, in small letters.
pub const STATUS: &[&str] = &["succeeded", "succeededorfailed", "failed", "always", "canceled"];

fn call(name: &str, arguments: &[Expression], scope: &dyn Scope) -> Result<Value, Stop> {
    if STATUS.contains(&name) {
        let mut names = Vec::new();
        for argument in arguments {
            names.push(argument.value(scope)?.text().unwrap_or_default());
        }
        return scope.status(name, &names).unwrap_or_else(|| wrong(format!("{name}() só vale em condition")));
    }
    // `and` and `or` decide with what is known, even when another part is not.
    if matches!(name, "and" | "or") {
        if arguments.len() < 2 {
            return wrong(format!("{name} precisa de dois argumentos ou mais"));
        }
        let settles = name == "or";
        let mut unknown = None;
        for argument in arguments {
            match argument.value(scope) {
                Ok(value) if value.truth() == settles => return Ok(Value::Bool(settles)),
                Ok(_) => {}
                Err(stop @ Stop::Wrong(_)) => return Err(stop),
                Err(stop) => unknown = unknown.or(Some(stop)),
            }
        }
        return unknown.map_or(Ok(Value::Bool(!settles)), Err);
    }
    let (least, most) = match name {
        "not" | "lower" | "upper" | "trim" | "length" => (1, 1),
        "eq" | "ne" | "gt" | "ge" | "lt" | "le" | "xor" | "contains" | "containsvalue" | "startswith"
        | "endswith" | "join" | "split" => (2, 2),
        "replace" | "iif" => (3, 3),
        "in" | "notin" => (2, usize::MAX),
        "coalesce" | "format" => (1, usize::MAX),
        "counter" => {
            return Err(Stop::Unknown("counter é guardado pelo Azure e não tem equivalente aqui".into()));
        }
        _ => return wrong(format!("a função {name} não é lida")),
    };
    if arguments.len() < least || arguments.len() > most {
        return wrong(format!("{name} recebeu {} argumento(s)", arguments.len()));
    }
    let values = arguments.iter().map(|a| a.value(scope)).collect::<Result<Vec<_>, _>>()?;
    let text = |at: usize| {
        values[at].text().map_or_else(|| wrong(format!("{name} precisa de um texto, e não de uma lista")), Ok)
    };
    Ok(match name {
        "not" => Value::Bool(!values[0].truth()),
        "xor" => Value::Bool(values[0].truth() != values[1].truth()),
        "eq" => Value::Bool(values[0].same(&values[1])),
        "ne" => Value::Bool(!values[0].same(&values[1])),
        "gt" => Value::Bool(values[0].order(&values[1]).is_some_and(std::cmp::Ordering::is_gt)),
        "ge" => Value::Bool(values[0].order(&values[1]).is_some_and(std::cmp::Ordering::is_ge)),
        "lt" => Value::Bool(values[0].order(&values[1]).is_some_and(std::cmp::Ordering::is_lt)),
        "le" => Value::Bool(values[0].order(&values[1]).is_some_and(std::cmp::Ordering::is_le)),
        "in" => Value::Bool(values[1..].iter().any(|value| values[0].same(value))),
        "notin" => Value::Bool(!values[1..].iter().any(|value| values[0].same(value))),
        "lower" => Value::Text(text(0)?.to_lowercase()),
        "upper" => Value::Text(text(0)?.to_uppercase()),
        "trim" => Value::Text(text(0)?.trim().to_owned()),
        "contains" => Value::Bool(folded(&text(0)?).contains(&folded(&text(1)?))),
        "startswith" => Value::Bool(folded(&text(0)?).starts_with(&folded(&text(1)?))),
        "endswith" => Value::Bool(folded(&text(0)?).ends_with(&folded(&text(1)?))),
        "replace" => {
            let (whole, from, to) = (text(0)?, text(1)?, text(2)?);
            fits(whole.len().saturating_add(whole.matches(from.as_str()).count().saturating_mul(to.len())))?;
            Value::Text(whole.replace(&from, &to))
        }
        "iif" => values[if values[0].truth() { 1 } else { 2 }].clone(),
        "coalesce" => values
            .iter()
            .find(|value| !matches!(value, Value::Null) && value.text().is_none_or(|text| !text.is_empty()))
            .cloned()
            .unwrap_or(Value::Null),
        "length" => Value::Number(match &values[0] {
            Value::Node(Node { kind: Kind::List(items), .. }) => items.len() as f64,
            Value::Node(Node { kind: Kind::Map(entries), .. }) => entries.len() as f64,
            value => value.text().unwrap_or_default().chars().count() as f64,
        }),
        "containsvalue" => match &values[0] {
            Value::Node(Node { kind: Kind::List(items), .. }) => {
                Value::Bool(items.iter().any(|item| Value::of(item).same(&values[1])))
            }
            Value::Node(Node { kind: Kind::Map(entries), .. }) => {
                Value::Bool(entries.iter().any(|entry| Value::of(&entry.value).same(&values[1])))
            }
            _ => Value::Bool(false),
        },
        "join" => {
            let between = text(0)?;
            match &values[1] {
                Value::Node(Node { kind: Kind::List(items), .. }) => {
                    let items: Vec<String> =
                        items.iter().map(|item| Value::of(item).text().unwrap_or_default()).collect();
                    let size: usize = items.iter().map(String::len).sum();
                    fits(size.saturating_add(between.len().saturating_mul(items.len())))?;
                    Value::Text(items.join(&between))
                }
                _ => Value::Text(text(1)?),
            }
        }
        "split" => {
            let (whole, by) = (text(0)?, text(1)?);
            if !by.is_empty() && whole.matches(by.as_str()).count() >= MAX_PARTS {
                return wrong(format!("split dá até {MAX_PARTS} partes"));
            }
            let at = crate::yaml::At::default();
            let parts: Vec<Node> = if by.is_empty() {
                vec![Node::text_at(&at, whole)]
            } else {
                whole.split(by.as_str()).map(|part| Node::text_at(&at, part)).collect()
            };
            Value::Node(Node { at, kind: Kind::List(parts) })
        }
        _ => Value::Text(formatted(&text(0)?, &values[1..])?),
    })
}

/// `format('{0} de {1}', …)`: `{{` and `}}` are the braces themselves.
fn formatted(pattern: &str, values: &[Value]) -> Result<String, Stop> {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let from = &rest[at..];
        if from.starts_with("{{") || from.starts_with("}}") {
            out.push_str(&from[..1]);
            rest = &from[2..];
            continue;
        }
        let end = from.find('}').filter(|_| from.starts_with('{'));
        let value = end.and_then(|end| from[1..end].trim().parse::<usize>().ok()).and_then(|n| values.get(n));
        let (Some(end), Some(value)) = (end, value) else {
            return wrong("format tem uma chave { } sem um argumento com esse número");
        };
        out.push_str(&value.text().unwrap_or_default());
        fits(out.len())?;
        rest = &from[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// A piece of an expression.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Open,
    Close,
    OpenField,
    CloseField,
    Comma,
    Dot,
    Name(String),
    Value(Value),
}

impl Token {
    fn say(&self) -> String {
        match self {
            Self::Open => "(".into(),
            Self::Close => ")".into(),
            Self::OpenField => "[".into(),
            Self::CloseField => "]".into(),
            Self::Comma => ",".into(),
            Self::Dot => ".".into(),
            Self::Name(name) => name.clone(),
            Self::Value(value) => format!("'{}'", value.text().unwrap_or_default()),
        }
    }
}

fn tokens(text: &str) -> Result<Vec<Token>, Stop> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Token> = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        let token = match c {
            c if c.is_whitespace() => continue,
            '(' => Token::Open,
            ')' => Token::Close,
            '[' => Token::OpenField,
            ']' => Token::CloseField,
            ',' => Token::Comma,
            '\'' => {
                let mut held = String::new();
                loop {
                    match chars.get(at) {
                        None => return wrong("falta fechar um texto com '"),
                        Some('\'') if chars.get(at + 1) == Some(&'\'') => {
                            held.push('\'');
                            at += 2;
                        }
                        Some('\'') => {
                            at += 1;
                            break;
                        }
                        Some(c) => {
                            held.push(*c);
                            at += 1;
                        }
                    }
                }
                Token::Value(Value::Text(held))
            }
            // A dot is of a number only where no field can be: `.5`, but not `a.5`.
            '.' if !(chars.get(at).is_some_and(char::is_ascii_digit)
                && !matches!(out.last(), Some(Token::Name(_) | Token::CloseField | Token::Close))) =>
            {
                Token::Dot
            }
            c if c.is_ascii_digit() || matches!(c, '-' | '+' | '.') => {
                let start = at - 1;
                while chars.get(at).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '.') {
                    at += 1;
                }
                let held: String = chars[start..at].iter().collect();
                Token::Value(match held.parse::<f64>() {
                    Ok(number) if number.is_finite() => Value::Number(number),
                    // A version, as `1.2.3`, compares as its text.
                    _ if held
                        .split('.')
                        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())) =>
                    {
                        Value::Text(held)
                    }
                    _ => return wrong(format!("{held} não é um número")),
                })
            }
            c if c.is_alphabetic() || c == '_' => {
                let start = at - 1;
                while chars.get(at).is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-')) {
                    at += 1;
                }
                let held: String = chars[start..at].iter().collect();
                match folded(&held).as_str() {
                    "true" => Token::Value(Value::Bool(true)),
                    "false" => Token::Value(Value::Bool(false)),
                    "null" => Token::Value(Value::Null),
                    _ => Token::Name(held),
                }
            }
            '*' => return wrong("a lista filtrada com .* não é lida"),
            '"' => return wrong("um texto numa expressão usa aspas simples, não duplas"),
            c => return wrong(format!("o sinal {c} não é de uma expressão")),
        };
        out.push(token);
    }
    Ok(out)
}

struct Reader {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
}

impl Reader {
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn take(&mut self, token: &Token) -> bool {
        let there = self.tokens.get(self.at) == Some(token);
        if there {
            self.at += 1;
        }
        there
    }

    /// Goes one level down; a field of a field is one too, for it is read and worked out inside it.
    fn deeper(&mut self) -> Result<(), Stop> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return wrong(format!("a expressão passa de {MAX_DEPTH} níveis"));
        }
        Ok(())
    }

    fn expression(&mut self) -> Result<Expression, Stop> {
        let outside = self.depth;
        self.deeper()?;
        let mut read = match self.next() {
            None => return wrong("falta uma expressão"),
            Some(Token::Value(value)) => Expression::Value(value),
            Some(Token::Name(name)) if self.take(&Token::Open) => {
                let mut arguments = Vec::new();
                if !self.take(&Token::Close) {
                    loop {
                        arguments.push(self.expression()?);
                        if self.take(&Token::Close) {
                            break;
                        }
                        if !self.take(&Token::Comma) {
                            return wrong(format!("falta fechar {name}("));
                        }
                    }
                }
                Expression::Call(folded(&name), arguments)
            }
            Some(Token::Name(name)) => Expression::Name(name),
            Some(token) => return wrong(format!("{} não começa uma expressão", token.say())),
        };
        loop {
            let field = if self.take(&Token::Dot) {
                self.deeper()?;
                match self.next() {
                    Some(Token::Name(name)) => Expression::Value(Value::Text(name)),
                    _ => return wrong("falta o nome depois do ponto"),
                }
            } else if self.take(&Token::OpenField) {
                self.deeper()?;
                let field = self.expression()?;
                if !self.take(&Token::CloseField) {
                    return wrong("falta fechar um [");
                }
                field
            } else {
                break;
            };
            read = Expression::Field(Box::new(read), Box::new(field));
        }
        self.depth = outside;
        Ok(read)
    }
}

/// The map of `values`, as the value of `parameters` is.
pub fn map_of(values: impl IntoIterator<Item = (String, Node)>) -> Value {
    let at = crate::yaml::At::default();
    let entries = values.into_iter().map(|(key, value)| Entry { key, at: value.at.clone(), value }).collect();
    Value::Node(Node { at, kind: Kind::Map(entries) })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;

    impl Scope for Fixed {
        fn variable(&self, name: &str) -> Result<Value, Stop> {
            match name.to_lowercase().as_str() {
                "build.sourcebranch" => Ok(Value::Text("refs/heads/main".into())),
                "rodando" => Err(Stop::Unknown("só rodando".into())),
                _ => Ok(Value::Null),
            }
        }

        fn parameter(&self, name: &str) -> Result<Value, Stop> {
            match name {
                "lista" => Ok(Value::of(&crate::yaml::parse("- a\n- b\n").expect("a list"))),
                "tabela" => Ok(Value::of(&crate::yaml::parse("x: 1\ny: true\n").expect("a map"))),
                _ => wrong(format!("sem {name}")),
            }
        }

        fn parameters(&self) -> Result<Value, Stop> {
            Ok(map_of([]))
        }

        fn local(&self, _: &str) -> Option<Value> {
            None
        }

        fn status(&self, name: &str, _: &[String]) -> Option<Result<Value, Stop>> {
            Some(Ok(Value::Bool(name != "failed")))
        }
    }

    fn of(text: &str) -> Result<Value, Stop> {
        Expression::read(text)?.value(&Fixed)
    }

    #[test]
    fn it_compares_as_azure_does() {
        for yes in [
            "eq(variables['Build.SourceBranch'], 'refs/heads/MAIN')",
            "and(succeeded(), ne(variables.nada, 'x'))",
            "eq(variables.nada, '')",
            "eq('true', true)",
            "eq(1, '1')",
            "in('b', 'a', 'B')",
            "notIn('c', 'a', 'b')",
            "startsWith(variables['build.sourceBranch'], 'refs/heads/')",
            "eq(parameters.lista[1], 'b')",
            "eq(parameters.tabela.x, 1)",
            "parameters.tabela['Y']",
            "eq(length(parameters.lista), 2)",
            "containsValue(parameters.lista, 'A')",
            "eq(join('-', parameters.lista), 'a-b')",
            "eq(format('{0} {{de}} {1}', 'um', 2), 'um {de} 2')",
            "eq(coalesce(variables.nada, '', 'fim'), 'fim')",
            "eq('it''s', 'IT''S')",
            "eq(replace('a.b', '.', '-'), 'a-b')",
            "eq(iif(false, 'a', 'b'), 'b')",
            "gt(2, '1')",
            "le(.5, 0.5)",
            "eq(split('a,b', ',')[0], 'a')",
        ] {
            assert_eq!(of(yes).map(|value| value.truth()), Ok(true), "{yes}");
        }
        for no in
            ["failed()", "eq(variables.nada, 'x')", "not(true)", "lt('b', 'a')", "eq('x', parameters.lista)"]
        {
            assert_eq!(of(no).map(|value| value.truth()), Ok(false), "{no}");
        }
    }

    #[test]
    fn what_is_only_known_running_is_not_guessed() {
        assert_eq!(of("eq(variables.rodando, 'x')"), Err(Stop::Unknown("só rodando".into())));
        assert_eq!(of("and(eq(variables.rodando, 'x'), false)"), Ok(Value::Bool(false)));
        assert_eq!(of("or(eq(variables.rodando, 'x'), true)"), Ok(Value::Bool(true)));
        assert_eq!(of("and(eq(variables.rodando, 'x'), true)"), Err(Stop::Unknown("só rodando".into())));
        assert!(matches!(of("dependencies.a.outputs['b.c']"), Err(Stop::Unknown(_))));
        assert!(matches!(of("counter('a', 1)"), Err(Stop::Unknown(_))));
    }

    #[test]
    fn what_is_written_wrong_is_said() {
        for wrong in [
            "",
            "eq(1",
            "eq(1)",
            "eq(1, 2) 3",
            "'a",
            "\"a\"",
            "nada('x')",
            "outro.x",
            "1.2.x",
            "a.",
            "a[1",
            "x.*.y",
            "and(true)",
            "$x",
        ] {
            assert!(matches!(of(wrong), Err(Stop::Wrong(_))), "{wrong}: {:?}", of(wrong));
        }
        assert!(matches!(of(&"not(".repeat(200)), Err(Stop::Wrong(_))));
        assert!(matches!(of("format('{0} {1}', 'a')"), Err(Stop::Wrong(_))));
    }

    #[test]
    fn an_expression_that_grows_too_much_is_refused() {
        let grown = |text: String| match of(&text) {
            Err(Stop::Wrong(why)) => why,
            other => panic!("{other:?}"),
        };
        grown(format!("a{}", ".b".repeat(200)));
        // Each one doubles the text of the one inside it.
        let doubled = (0..30).fold("'x'".to_owned(), |inside, _| format!("replace({inside}, 'x', 'xx')"));
        assert!(grown(doubled).contains("1 MiB"));
        let long = "x".repeat(600_000);
        assert!(grown(format!("format('{{0}}{{0}}', '{long}')")).contains("1 MiB"));
        assert!(grown(format!("split('{}', ',')", ",".repeat(MAX_PARTS + 1))).contains("split"));
    }
}
