//! Reading `.rpw.toml` into a [`Pipeline`], every error with its line.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use ravenrs_app::{EnumOption, FieldInfo, FieldKind};
use ravenrs_flows::{FlowDefinition, NodeDef, Retry};
use rpw_plugin_api::{
    ALONE, Condition, DIR_KEY, ENV_KEY, EXPAND_KEY, FormatError, PLUGIN_KEY, Pipeline, PostSteps, PostWhen,
    SHARE_KEY, SHARED, STAGE_ENV_KEY, STAGE_KEY, Use, YIELD_KEY, Yield,
};
use serde_json::{Map, Value, json};
use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::build::{Builder, Start};
use crate::gate::After;
use crate::placing;
use crate::resources;

pub(crate) type Node<'i> = Spanned<DeValue<'i>>;

/// The keys at the top of the file.
pub(crate) const TOP: &[&str] = &[
    "pipeline",
    "placement",
    "environment",
    "parameters",
    "stages",
    "post",
    "artifacts",
    "junit",
    "metrics",
];
pub(crate) const PIPELINE: &[&str] =
    &["description", "timeout", "keep", "agent", "weight", "resources", "keep_daemons", "yield"];
pub(crate) const RESOURCES: &[&str] = &["cpu", "memory", "when"];
pub(crate) const STAGE: &[&str] = &[
    "name",
    "steps",
    "parallel",
    "fail_fast",
    "needs",
    "when",
    "env",
    "timeout",
    "retry",
    "lock",
    "nice",
    "yield",
    "container",
    "credentials",
    "unstable",
];
pub(crate) const WHEN: &[&str] = &["branch", "pull_request", "parameter", "result", "only_needs"];
/// The `when` of a step: what a stage takes, but for `parameter` and `only_needs`.
pub(crate) const STEP_WHEN: &[&str] = &["branch", "pull_request", "result"];
pub(crate) const STEP: &[&str] = &[
    "sh",
    "cargo",
    "uses",
    "with",
    "name",
    "when",
    "env",
    "dir",
    "shell",
    "expand",
    "timeout",
    "retry",
    "nice",
    "credentials",
    "keep_daemons",
    "yield",
    "activity_dir",
    "waits_device",
    "unstable",
];
/// What `shell` takes: the names the step `sh` knows (the tests compare the two).
pub const SHELLS: &[&str] = &["sh", "bash", "pwsh", "powershell", "cmd"];
pub(crate) const CREDENTIAL_FILE: &[&str] = &["file", "name"];
pub(crate) const LOCK: &[&str] = &["name", "path"];
pub(crate) const PARAMETER: &[&str] = &["name", "type", "default", "description", "choices"];
pub(crate) const BRANCH: &[&str] = &["name", "steps"];
pub(crate) const CONTAINER: &[&str] = &["image", "args", "env"];
/// The type of a parameter that is the folder of a checkout.
pub(crate) const CHECKOUT: &str = "checkout";
pub(crate) const POST: &[&str] = &["always", "success", "failure"];

/// What a stage gives each of its steps.
#[derive(Clone, Default)]
struct StageOptions {
    name: String,
    timeout_ms: Option<u64>,
    retry: Option<u32>,
    nice: Option<i64>,
    /// Whether the steps of the stage give the CPU to a build of higher priority (#1438).
    yields: Option<Yield>,
    container: Option<Value>,
    /// The credentials of every `sh` of the stage, by variable (#922).
    credentials: Map<String, Value>,
    /// What leaves the build unstable, for every `sh` of the stage: its exit codes (#947), or
    /// `true` for any.
    unstable: Option<Value>,
    /// The variables of every step of the stage.
    env: Map<String, Value>,
    disabled: bool,
    /// The stage runs or not by its machine (#1216).
    by_machine: bool,
    /// How many branches share the cores of the build with this one (#1162).
    share: usize,
}

/// What a `when` says, the parts decided by the head already decided.
#[derive(Default)]
struct When {
    /// The head says it does not run.
    off: bool,
    /// The parameter that has to be true.
    parameter: Option<String>,
    /// How what came before has to have ended, and where the file says it.
    result: Option<(After, Range<usize>)>,
    /// Only what the stages it needs did themselves counts, and where the file says it.
    only_needs: Option<Range<usize>>,
    /// A text: what the machine and the parameters of the build have to be (#1216).
    condition: Option<Condition>,
}

impl When {
    fn after(&self) -> After {
        self.result.as_ref().map(|(after, _)| *after).unwrap_or_default()
    }

    /// Whether the machine the build is on decides.
    fn by_machine(&self) -> bool {
        self.condition.as_ref().is_some_and(Condition::by_machine)
    }
}

/// Whether `name` is the name of a variable: letters, numbers and `_`, not starting with a number.
fn is_variable(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) struct Reader<'t> {
    text: &'t str,
    errors: Vec<FormatError>,
}

impl Reader<'_> {
    fn line(&self, span: &Range<usize>) -> usize {
        let end = span.start.min(self.text.len());
        self.text[..end].bytes().filter(|b| *b == b'\n').count() + 1
    }

    pub(crate) fn error(&mut self, span: &Range<usize>, message: impl Into<String>) {
        let line = self.line(span);
        self.errors.push(FormatError::at(line, message));
    }

    /// The fields of `table` by name, saying each one not in `allowed`, in `place`.
    pub(crate) fn fields<'a, 'i>(
        &mut self,
        table: &'a DeTable<'i>,
        allowed: &[&str],
        place: &str,
    ) -> BTreeMap<String, &'a Node<'i>> {
        let mut fields = BTreeMap::new();
        for (key, value) in table.iter() {
            let name: &str = key.get_ref().as_ref();
            if !allowed.contains(&name) {
                let known = allowed.join(", ");
                self.error(&key.span(), format!("{place} não tem o campo {name}; os campos são: {known}"));
                continue;
            }
            fields.insert(name.to_owned(), value);
        }
        fields
    }

    pub(crate) fn text(&mut self, node: &Node<'_>, what: &str) -> Option<String> {
        match node.get_ref() {
            DeValue::String(text) => Some(text.to_string()),
            _ => {
                self.error(&node.span(), format!("{what} tem que ser um texto, entre aspas"));
                None
            }
        }
    }

    pub(crate) fn integer(&mut self, node: &Node<'_>, what: &str) -> Option<i64> {
        let parsed = node
            .get_ref()
            .as_integer()
            .and_then(|n| i64::from_str_radix(&n.as_str().replace('_', ""), n.radix()).ok());
        if parsed.is_none() {
            self.error(&node.span(), format!("{what} tem que ser um número inteiro"));
        }
        parsed
    }

    /// `yield`: one of [`Yield::NAMES`] (#1438).
    pub(crate) fn yields(&mut self, node: &Node<'_>) -> Option<Yield> {
        let known = Yield::NAMES.map(|name| format!("\"{name}\"")).join(", ");
        match node.get_ref() {
            DeValue::String(text) => {
                let said = Yield::parse(text.as_ref());
                if said.is_none() {
                    self.error(&node.span(), format!("yield = \"{text}\" não existe; use {known}"));
                }
                said
            }
            _ => {
                self.error(&node.span(), format!("yield tem que ser um texto: {known}"));
                None
            }
        }
    }

    pub(crate) fn boolean(&mut self, node: &Node<'_>, what: &str) -> Option<bool> {
        let value = node.get_ref().as_bool();
        if value.is_none() {
            self.error(&node.span(), format!("{what} tem que ser true ou false"));
        }
        value
    }

    pub(crate) fn table<'a, 'i>(&mut self, node: &'a Node<'i>, what: &str) -> Option<&'a DeTable<'i>> {
        match node.get_ref() {
            DeValue::Table(table) => Some(table),
            _ => {
                self.error(&node.span(), format!("{what} tem que ser uma tabela, entre chaves"));
                None
            }
        }
    }

    fn array<'a, 'i>(&mut self, node: &'a Node<'i>, what: &str) -> Option<&'a [Node<'i>]> {
        match node.get_ref() {
            DeValue::Array(items) => Some(items.as_ref()),
            _ => {
                self.error(&node.span(), format!("{what} tem que ser uma lista, entre colchetes"));
                None
            }
        }
    }

    /// `unstable = [3]`: the exit codes, from 1 to 255, that leave the build unstable (#947);
    /// `unstable = true` is every code but 0. `None` when it says `false`.
    fn unstable(&mut self, node: &Node<'_>) -> Option<Value> {
        if let Some(any) = node.get_ref().as_bool() {
            return any.then_some(Value::Bool(true));
        }
        let mut codes = Vec::new();
        for item in self.array(node, "unstable").unwrap_or_default() {
            match self.integer(item, "unstable") {
                Some(code) if (1..=255).contains(&code) => codes.push(code),
                Some(code) => {
                    self.error(&item.span(), format!("unstable: {code} não é um código de saída (1 a 255)"));
                }
                None => {}
            }
        }
        Some(json!(codes))
    }

    /// `env = { NOME = "valor" }`: the variables of a stage or of a step.
    fn env(&mut self, node: &Node<'_>) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(table) = self.table(node, "env") else { return out };
        for (key, value) in table.iter() {
            let name: &str = key.get_ref().as_ref();
            if !is_variable(name) {
                self.error(
                    &key.span(),
                    format!("env: {name:?} não é nome de variável (letras, números e _)"),
                );
                continue;
            }
            if let Some(value) = self.text(value, &format!("env.{name}")) {
                out.insert(name.to_owned(), json!(value));
            }
        }
        out
    }

    /// `when = { … }` of `place`, with the fields of `allowed`, for a build of `head`.
    fn when(&mut self, node: &Node<'_>, allowed: &[&str], place: &str, head: &str) -> When {
        let mut when = When::default();
        if matches!(node.get_ref(), DeValue::String(_)) {
            when.condition = placing::condition(self, node);
            return when;
        }
        let Some(table) = self.table(node, "when") else { return when };
        let given = self.fields(table, allowed, place);
        if let Some(branch) = given.get("branch") {
            let patterns = self.texts(branch, "when.branch");
            when.off |= !matches_branch(head, &patterns);
        }
        if let Some(pr) = given.get("pull_request").and_then(|p| self.boolean(p, "when.pull_request")) {
            when.off |= pr != head.starts_with("PR-");
        }
        when.parameter = given.get("parameter").and_then(|p| self.text(p, "when.parameter"));
        if let Some(only) = given.get("only_needs")
            && self.boolean(only, "when.only_needs") == Some(true)
        {
            when.only_needs = Some(only.span());
        }
        if let Some(result) = given.get("result")
            && let Some(said) = self.text(result, "when.result")
        {
            match After::named(&said) {
                Some(after) => when.result = Some((after, result.span())),
                None => self.error(
                    &result.span(),
                    format!("when.result = {said:?} não existe; use success, failure ou always"),
                ),
            }
        }
        when
    }

    /// `credentials = { TOKEN = "nome", USUARIO = "nome:user", ARQUIVO = { file = "nome", name =
    /// ".npmrc" } }`: the variables of a step and the credentials of the vault they get.
    fn credentials(&mut self, node: &Node<'_>) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(table) = self.table(node, "credentials") else { return out };
        for (key, value) in table.iter() {
            let name: &str = key.get_ref().as_ref();
            if !is_variable(name) {
                self.error(
                    &key.span(),
                    format!("credentials: {name:?} não é nome de variável (letras, números e _)"),
                );
                continue;
            }
            match value.get_ref() {
                DeValue::String(credential) if !credential.trim().is_empty() => {
                    out.insert(name.to_owned(), json!(credential.to_string()));
                }
                DeValue::Table(file) => {
                    let fields = self.fields(file, CREDENTIAL_FILE, "um arquivo de credencial");
                    match fields.get("file").and_then(|f| self.text(f, "file")) {
                        Some(credential) => {
                            let mut entry = Map::new();
                            entry.insert("file".to_owned(), json!(credential));
                            if let Some(file_name) = fields.get("name").and_then(|n| self.text(n, "name")) {
                                entry.insert("name".to_owned(), json!(file_name));
                            }
                            out.insert(name.to_owned(), Value::Object(entry));
                        }
                        None => self.error(&value.span(), format!("credentials.{name}: diga file = \"nome\"")),
                    }
                }
                _ => self.error(
                    &value.span(),
                    format!("credentials.{name}: o nome da credencial (\"nome\" ou \"nome:campo\") ou {{ file = \"nome\" }}"),
                ),
            }
        }
        out
    }

    pub(crate) fn duration(&mut self, node: &Node<'_>, what: &str) -> Option<u64> {
        let text = self.text(node, what)?;
        let parsed = parse_duration(&text);
        if parsed.is_none() {
            self.error(
                &node.span(),
                format!("{what}: não entendi a duração {text:?}; use 30s, 10m, 1h30m ou 500ms"),
            );
        }
        parsed
    }

    /// A list of texts, or one text.
    pub(crate) fn texts(&mut self, node: &Node<'_>, what: &str) -> Vec<String> {
        match node.get_ref() {
            DeValue::String(text) => vec![text.to_string()],
            DeValue::Array(items) => items.iter().filter_map(|item| self.text(item, what)).collect(),
            _ => {
                self.error(&node.span(), format!("{what} tem que ser um texto ou uma lista de textos"));
                Vec::new()
            }
        }
    }
}

/// `30s`, `10m`, `1h30m`, `500ms` in milliseconds, read by `ravenrs-schedule` as every period of
/// the house is.
fn parse_duration(text: &str) -> Option<u64> {
    let period = ravenrs_schedule::parse_period(text).ok()?;
    u64::try_from(period.as_millis()).ok()
}

/// A TOML value as JSON, for the parameters of a step.
pub(crate) fn json_of(node: &Node<'_>) -> Value {
    match node.get_ref() {
        DeValue::String(text) => json!(text.to_string()),
        DeValue::Integer(n) => {
            i64::from_str_radix(&n.as_str().replace('_', ""), n.radix()).map_or(Value::Null, |n| json!(n))
        }
        DeValue::Float(f) => f.as_str().parse::<f64>().map_or(Value::Null, |f| json!(f)),
        DeValue::Boolean(b) => json!(b),
        DeValue::Datetime(d) => json!(d.to_string()),
        DeValue::Array(items) => Value::Array(items.iter().map(json_of).collect()),
        DeValue::Table(table) => {
            Value::Object(table.iter().map(|(k, v)| (k.get_ref().to_string(), json_of(v))).collect())
        }
    }
}

/// Whether `head` is one of `patterns`, where a pattern ending in `*` takes what starts with it.
fn matches_branch(head: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pattern| match pattern.strip_suffix('*') {
        Some(prefix) => head.starts_with(prefix),
        None => head == pattern,
    })
}

struct Read<'t> {
    reader: Reader<'t>,
    head: String,
    stage_names: BTreeSet<String>,
    /// The pipeline does not share the machine (`yield = "exclusive"`), from its first step to its
    /// last: no stage has to wait to have it alone.
    whole_alone: bool,
    /// The names of the stages as the file lists them, for `needs`.
    listed: Vec<Option<String>>,
}

/// Whether a step of the stage of `fields`, in a branch or not, says `yield = "exclusive"`.
fn says_exclusive(fields: &BTreeMap<String, &Node<'_>>) -> bool {
    let steps = |node: &Node<'_>| {
        node.get_ref().as_array().is_some_and(|steps| {
            steps.iter().any(|step| {
                let said = step.get_ref().as_table().and_then(|step| field(step, "yield"));
                said.and_then(|said| said.get_ref().as_str()) == Some(Yield::Exclusive.name())
            })
        })
    };
    let branches = fields.get("parallel").and_then(|branches| branches.get_ref().as_array());
    fields.get("steps").is_some_and(|list| steps(list))
        || branches.is_some_and(|branches| {
            branches.iter().any(|branch| {
                branch.get_ref().as_table().and_then(|branch| field(branch, "steps")).is_some_and(&steps)
            })
        })
}

impl Read<'_> {
    /// The node of the step `node`, `id`, in a stage with `options`, and when it runs.
    fn step(&mut self, node: &Node<'_>, id: &str, options: &StageOptions) -> Option<(NodeDef, When)> {
        let mut when = When::default();
        let mut def = match node.get_ref() {
            DeValue::String(script) => self.sh(id, script.as_ref(), options),
            DeValue::Table(table) => {
                let fields = self.reader.fields(table, STEP, "um passo");
                let kinds: Vec<&str> =
                    ["sh", "cargo", "uses"].into_iter().filter(|k| fields.contains_key(*k)).collect();
                if kinds.len() != 1 {
                    self.reader.error(&node.span(), "um passo diz um, e só um, de sh, cargo ou uses");
                    return None;
                }
                let mut def = match kinds[0] {
                    "sh" => {
                        let script = self.reader.text(fields["sh"], "sh")?;
                        self.sh(id, &script, options)
                    }
                    "cargo" => {
                        let command = self.reader.text(fields["cargo"], "cargo")?;
                        NodeDef::new(id, "cargo")
                            .title(format!("cargo {command}"))
                            .parameter("command", json!(command))
                            .parameter(PLUGIN_KEY, json!("cargo"))
                    }
                    _ => {
                        let uses = self.reader.text(fields["uses"], "uses")?;
                        let Some((plugin, kind)) =
                            uses.split_once('/').filter(|(p, k)| !p.is_empty() && !k.is_empty())
                        else {
                            self.reader.error(
                                &fields["uses"].span(),
                                format!("uses = {uses:?}: escreva plugin/passo, como kubernetes/kubectl"),
                            );
                            return None;
                        };
                        let mut def =
                            NodeDef::new(id, kind).title(uses.clone()).parameter(PLUGIN_KEY, json!(plugin));
                        if let Some(with) = fields.get("with")
                            && let Some(table) = self.reader.table(with, "with")
                        {
                            for (key, value) in table.iter() {
                                def = def.parameter(key.get_ref().to_string(), json_of(value));
                            }
                        }
                        def
                    }
                };
                if fields.contains_key("with") && kinds[0] != "uses" {
                    self.reader.error(&fields["with"].span(), "with só vale junto de uses");
                }
                if let Some(name) = fields.get("name").and_then(|n| self.reader.text(n, "name")) {
                    def.title = Some(name);
                }
                if let Some(ms) = fields.get("timeout").and_then(|t| self.reader.duration(t, "timeout")) {
                    def.timeout_ms = Some(ms);
                }
                if let Some(n) = fields.get("retry").and_then(|r| self.reader.integer(r, "retry")) {
                    def.retry = retry(n);
                }
                if let Some(level) = fields.get("nice").and_then(|n| self.reader.integer(n, "nice")) {
                    def = def.parameter("nice", json!(level));
                }
                if let Some(said) = fields.get("yield").and_then(|y| self.reader.yields(y)) {
                    def = def.parameter(YIELD_KEY, json!(said.name()));
                }
                if let Some(keep) =
                    fields.get("keep_daemons").and_then(|k| self.reader.boolean(k, "keep_daemons"))
                {
                    if def.kind == "sh" {
                        def = def.parameter("keep_daemons", json!(keep));
                    } else {
                        self.reader
                            .error(&fields["keep_daemons"].span(), "keep_daemons só vale num passo sh");
                    }
                }
                if let Some(dir) =
                    fields.get("activity_dir").and_then(|d| self.reader.text(d, "activity_dir"))
                {
                    if def.kind == "sh" {
                        def = def.parameter("activity_dir", json!(dir));
                    } else {
                        self.reader
                            .error(&fields["activity_dir"].span(), "activity_dir só vale num passo sh");
                    }
                }
                if let Some(waits) =
                    fields.get("waits_device").and_then(|w| self.reader.boolean(w, "waits_device"))
                {
                    if def.kind == "sh" {
                        def = def.parameter("waits_device", json!(waits));
                    } else {
                        self.reader
                            .error(&fields["waits_device"].span(), "waits_device só vale num passo sh");
                    }
                }
                if let Some(unstable) = fields.get("unstable") {
                    let said = self.reader.unstable(unstable);
                    if kinds[0] == "sh" {
                        match said {
                            Some(said) => def = def.parameter("unstable", said),
                            None => {
                                def.parameters.remove("unstable");
                            }
                        }
                    } else {
                        self.reader.error(&unstable.span(), "unstable só vale num passo sh");
                    }
                }
                if let Some(given) = fields.get("when") {
                    when = self.reader.when(given, STEP_WHEN, "o when de um passo", &self.head);
                }
                if let Some(env) = fields.get("env") {
                    let env = self.reader.env(env);
                    def = def.parameter(ENV_KEY, Value::Object(env));
                }
                // What fills the texts of a step and chooses its folder is done by the step.
                let placed = kinds[0] == "sh" || matches!(def.kind.as_str(), "docker-build" | "docker-push");
                if let Some(dir) = fields.get("dir")
                    && let Some(said) = self.reader.text(dir, "dir")
                {
                    if placed {
                        def = def.parameter(DIR_KEY, json!(said));
                    } else {
                        self.reader.error(&dir.span(), format!("dir {ONLY_PLACED}"));
                    }
                }
                if let Some(expand) = fields.get("expand")
                    && let Some(said) = self.reader.boolean(expand, "expand")
                {
                    if placed {
                        def = def.parameter(EXPAND_KEY, json!(said));
                    } else {
                        self.reader.error(&expand.span(), format!("expand {ONLY_PLACED}"));
                    }
                }
                if let Some(shell) = fields.get("shell")
                    && let Some(said) = self.reader.text(shell, "shell")
                {
                    let span = shell.span();
                    if kinds[0] != "sh" {
                        self.reader.error(&span, "shell só vale num passo sh");
                    } else if !SHELLS.contains(&said.as_str()) {
                        let known = SHELLS.join(", ");
                        self.reader.error(&span, format!("o shell {said} não existe; use {known}"));
                    } else if options.container.is_some() && !matches!(said.as_str(), "sh" | "bash") {
                        self.reader.error(
                            &span,
                            format!("num estágio com container, shell é sh ou bash, não {said}"),
                        );
                    } else {
                        def = def.parameter("shell", json!(said));
                    }
                }
                if let Some(credentials) = fields.get("credentials") {
                    let own = self.reader.credentials(credentials);
                    if def.kind == "sh" {
                        let mut all = match def.parameters.get("credentials") {
                            Some(Value::Object(stage)) => stage.clone(),
                            _ => Map::new(),
                        };
                        all.extend(own);
                        def = def.parameter("credentials", Value::Object(all));
                    } else {
                        self.reader
                            .error(&credentials.span(), "credentials só vale num passo sh, por enquanto");
                    }
                }
                def
            }
            _ => {
                self.reader.error(
                    &node.span(),
                    "um passo é um texto (o comando) ou uma tabela, como { sh = \"...\" }",
                );
                return None;
            }
        };
        def = def.parameter(STAGE_KEY, json!(options.name));
        if let Some(said) = options.yields.filter(|_| !def.parameters.contains_key(YIELD_KEY)) {
            def = def.parameter(YIELD_KEY, json!(said.name()));
        }
        if !options.env.is_empty() {
            def = def.parameter(STAGE_ENV_KEY, Value::Object(options.env.clone()));
        }
        if def.timeout_ms.is_none() {
            def.timeout_ms = options.timeout_ms;
        }
        if def.retry.is_none() {
            def.retry = options.retry.and_then(|n| retry(i64::from(n)));
        }
        def.disabled = options.disabled || when.off;
        let def = if options.share > 1 { def.parameter(SHARE_KEY, json!(options.share)) } else { def };
        Some((placing::marked(def, options.by_machine || when.by_machine()), when))
    }

    /// A `sh` (or, in a stage with a container, a step of the plugin docker) running `script`.
    fn sh(&self, id: &str, script: &str, options: &StageOptions) -> NodeDef {
        let title: String = script.lines().next().unwrap_or_default().chars().take(60).collect();
        let mut def = match &options.container {
            Some(container) => NodeDef::new(id, "container")
                .parameter(PLUGIN_KEY, json!("docker"))
                .parameter("container", container.clone()),
            None => NodeDef::new(id, "sh").parameter(PLUGIN_KEY, json!("shell")),
        }
        .title(title)
        .parameter("script", json!(script));
        if let Some(level) = options.nice {
            def = def.parameter("nice", json!(level));
        }
        if !options.credentials.is_empty() && options.container.is_none() {
            def = def.parameter("credentials", Value::Object(options.credentials.clone()));
        }
        if let Some(unstable) = &options.unstable {
            def = def.parameter("unstable", unstable.clone());
        }
        def
    }

    /// `lock = "nome"`, or `lock = { name = "nome", path = "~/oficina/.trava-compilacao" }`: a lock
    /// in a file of its own, shared with scripts outside Raven Pennyworth that `flock` it (#930).
    fn lock(&mut self, node: &Node<'_>) -> Option<(String, Option<String>)> {
        match node.get_ref() {
            DeValue::String(_) => self.reader.text(node, "lock").map(|name| (name, None)),
            DeValue::Table(table) => {
                let fields = self.reader.fields(table, LOCK, "lock");
                let Some(name) = fields.get("name").and_then(|n| self.reader.text(n, "lock.name")) else {
                    self.reader.error(&node.span(), "lock: diga name, o nome da trava");
                    return None;
                };
                let path = fields.get("path").and_then(|p| self.reader.text(p, "lock.path"));
                Some((name, path))
            }
            _ => {
                self.reader.error(&node.span(), "lock é um nome, ou { name = \"…\", path = \"…\" }");
                None
            }
        }
    }

    /// The steps of `list`, chained in `builder`, ids starting with `prefix`.
    fn steps(&mut self, builder: &mut Builder, list: &[Node<'_>], prefix: &str, options: &StageOptions) {
        for (n, step) in list.iter().enumerate() {
            let id = format!("{prefix}-{}", n + 1);
            let Some((def, when)) = self.step(step, &id, options) else { continue };
            let after = when.after();
            if let Some((_, span)) = &when.result {
                if !builder.follows_failures() {
                    self.reader.error(
                        span,
                        "when.result não vale num passo de post: use post.success ou post.failure",
                    );
                } else if after == After::Failure && !builder.may_have_failed() {
                    self.reader.error(
                        span,
                        "when.result = \"failure\" no primeiro passo nunca roda: nada falhou antes dele no estágio; para o estágio inteiro, use o when do estágio",
                    );
                }
            }
            let Some(condition) = &when.condition else {
                builder.push(def, after);
                continue;
            };
            let gate = format!("quando-{id}");
            builder.push(placing::gate(&gate, condition, &options.name), after);
            builder.leave_by("true");
            builder.push(def, after);
            builder.pass((gate, "false".to_owned()));
        }
    }

    /// The stages the `index`th needs, by their place in the file: what its `needs` says, or the
    /// one before it.
    fn needs(&mut self, node: &Node<'_>, index: usize) -> Vec<usize> {
        let Some(needs) = node.get_ref().as_table().and_then(|table| field(table, "needs")) else {
            return index.checked_sub(1).into_iter().collect();
        };
        let mut out = Vec::new();
        for name in self.reader.texts(needs, "needs") {
            match self.listed.iter().position(|listed| listed.as_deref() == Some(name.as_str())) {
                Some(at) if at == index => {
                    self.reader.error(&needs.span(), format!("needs: o estágio {name} precisa de si mesmo"));
                }
                Some(at) if !out.contains(&at) => out.push(at),
                Some(_) => {}
                None => {
                    let known: Vec<&str> = self.listed.iter().flatten().map(String::as_str).collect();
                    self.reader.error(
                        &needs.span(),
                        format!("needs: não há o estágio {name}; os estágios são: {}", known.join(", ")),
                    );
                }
            }
        }
        out
    }

    /// The stages of `list` added to `builder`: in order, each after the one before it, or, when
    /// one says `needs` or `when.result`, each after the ones it needs.
    fn stages(&mut self, builder: &mut Builder, list: &[Node<'_>]) {
        self.listed = list
            .iter()
            .map(|stage| {
                let name = field(stage.get_ref().as_table()?, "name")?.get_ref().as_str()?;
                Some(name.to_owned())
            })
            .collect();
        if !list.iter().any(says_order) {
            for (index, stage) in list.iter().enumerate() {
                self.stage(builder, stage, index, &[]);
            }
            return;
        }
        builder.follow_failures();
        let needs: Vec<Vec<usize>> =
            list.iter().enumerate().map(|(index, stage)| self.needs(stage, index)).collect();
        let mut waiting: Vec<usize> = (0..list.len()).collect();
        while let Some(next) =
            waiting.iter().position(|index| needs[*index].iter().all(|need| !waiting.contains(need)))
        {
            let index = waiting.remove(next);
            self.stage(builder, &list[index], index, &needs[index]);
        }
        if let Some(first) = waiting.first() {
            // Going from a stage to one it waits for ends up in the circle.
            let mut walked = Vec::new();
            let mut at = *first;
            while !walked.contains(&at) {
                walked.push(at);
                at = needs[at].iter().copied().find(|need| waiting.contains(need)).unwrap_or(at);
            }
            let circle: Vec<String> = walked
                .iter()
                .skip_while(|stage| **stage != at)
                .chain([&at])
                .map(|stage| self.listed[*stage].clone().unwrap_or_else(|| format!("Estágio {}", stage + 1)))
                .collect();
            let span = list[at]
                .get_ref()
                .as_table()
                .and_then(|table| field(table, "needs"))
                .map_or_else(|| list[at].span(), Spanned::span);
            self.reader.error(&span, format!("needs dá uma volta: {}", circle.join(" → ")));
        }
    }

    /// The stage `node`, the `index`th, added to `builder` after the stages it `needs` (which only a
    /// file that says an order has).
    fn stage(&mut self, builder: &mut Builder, node: &Node<'_>, index: usize, needs: &[usize]) {
        let Some(table) = self.reader.table(node, "um estágio") else { return };
        let fields = self.reader.fields(table, STAGE, "um estágio");
        let name = match fields.get("name") {
            Some(name) => self.reader.text(name, "name").unwrap_or_default(),
            None => {
                self.reader.error(&node.span(), format!("o estágio {} não tem name", index + 1));
                format!("Estágio {}", index + 1)
            }
        };
        if !self.stage_names.insert(name.clone()) {
            self.reader.error(&node.span(), format!("já há um estágio chamado {name}"));
        }
        let mut options = StageOptions { name: name.clone(), ..StageOptions::default() };
        options.timeout_ms = fields.get("timeout").and_then(|t| self.reader.duration(t, "timeout"));
        options.retry = fields
            .get("retry")
            .and_then(|r| self.reader.integer(r, "retry"))
            .map(|n| u32::try_from(n.max(0)).unwrap_or(0));
        options.nice = fields.get("nice").and_then(|n| self.reader.integer(n, "nice"));
        options.yields = fields.get("yield").and_then(|y| self.reader.yields(y));
        if let Some(unstable) = fields.get("unstable") {
            options.unstable = self.reader.unstable(unstable);
        }
        if let Some(env) = fields.get("env") {
            options.env = self.reader.env(env);
        }
        if let Some(credentials) = fields.get("credentials") {
            options.credentials = self.reader.credentials(credentials);
            if fields.contains_key("container") {
                self.reader
                    .error(&credentials.span(), "credentials ainda não vale num estágio com container");
            }
        }
        if let Some(container) = fields.get("container")
            && let Some(table) = self.reader.table(container, "container")
        {
            let given = self.reader.fields(table, CONTAINER, "container");
            if !given.contains_key("image") {
                self.reader.error(&container.span(), "container precisa de image");
            }
            options.container = Some(json_of(container));
        }

        // When: decided now by the head, or as the build runs by how what came before ended and by
        // a parameter.
        let when = match fields.get("when") {
            Some(when) => self.reader.when(when, WHEN, "o when de um estágio", &self.head),
            None => When::default(),
        };
        options.disabled = when.off;
        options.by_machine = when.by_machine();
        if needs.is_empty() {
            let said = [
                ("result", when.result.as_ref().map(|(_, span)| span)),
                ("only_needs", when.only_needs.as_ref()),
            ];
            for (field, span) in said {
                if let Some(span) = span {
                    self.reader.error(
                        span,
                        format!("when.{field} só vale num estágio que vem depois de outro, e este não precisa de nenhum"),
                    );
                }
            }
        }
        let start = Start { after: when.after(), only_needs: when.only_needs.is_some(), off: when.off };
        builder.begin(index, needs, &name, start);

        if let Some(fail_fast) = fields.get("fail_fast").filter(|_| !fields.contains_key("parallel")) {
            self.reader.error(&fail_fast.span(), "fail_fast só vale num estágio com parallel");
        }
        let mut skip = None;
        if let Some(parameter) = &when.parameter {
            let id = format!("quando-{}", index + 1);
            builder.push(
                NodeDef::new(&id, "if")
                    .title(format!("Quando {parameter}"))
                    .parameter("condition", json!(format!("[params.{parameter}]")))
                    .parameter(STAGE_KEY, json!(name)),
                After::Success,
            );
            builder.leave_by("true");
            skip = Some((id, "false".to_owned()));
        } else if let Some(condition) = &when.condition {
            let id = format!("quando-{}", index + 1);
            builder.push(placing::gate(&id, condition, &name), After::Success);
            builder.leave_by("true");
            skip = Some((id, "false".to_owned()));
        }

        // Before the lock: who waits for the machine alone holds nothing another build waits for.
        let alone =
            !self.whole_alone && (options.yields == Some(Yield::Exclusive) || says_exclusive(&fields));
        if alone {
            let mut def = NodeDef::new(format!("sozinho-{}", index + 1), ALONE)
                .title("Espera a máquina só para o estágio")
                .parameter(STAGE_KEY, json!(name));
            def.disabled = options.disabled;
            builder.push(placing::marked(def, options.by_machine), After::Success);
        }

        let lock = fields.get("lock").and_then(|l| self.lock(l));
        if let Some((lock, path)) = &lock {
            let id = format!("trava-{}", index + 1);
            let mut def = NodeDef::new(&id, "lock")
                .title(format!("Trava {lock}"))
                .parameter("name", json!(lock))
                .parameter(STAGE_KEY, json!(name))
                .parameter(PLUGIN_KEY, json!("lock"));
            if let Some(path) = path {
                def = def.parameter("path", json!(path));
            }
            def.disabled = options.disabled;
            builder.push(placing::marked(def, options.by_machine), After::Success);
        }

        let prefix = format!("e{}", index + 1);
        match (fields.get("steps"), fields.get("parallel")) {
            (Some(_), Some(parallel)) => {
                self.reader
                    .error(&parallel.span(), format!("o estágio {name} diz steps e parallel; diga um só"));
            }
            (None, None) => {
                self.reader.error(&node.span(), format!("o estágio {name} não tem steps nem parallel"));
            }
            (Some(steps), None) => {
                if let Some(list) = self.reader.array(steps, "steps") {
                    if list.is_empty() {
                        self.reader
                            .error(&steps.span(), format!("o estágio {name} tem a lista de steps vazia"));
                    }
                    self.steps(builder, list, &prefix, &options);
                }
            }
            (None, Some(parallel)) => {
                if let Some(branches) = self.reader.array(parallel, "parallel") {
                    let from = builder.ends();
                    let fail_fast = fields
                        .get("fail_fast")
                        .and_then(|f| self.reader.boolean(f, "fail_fast"))
                        .unwrap_or(true);
                    let mut ends = Vec::new();
                    let mut together = Vec::new();
                    for (b, branch) in branches.iter().enumerate() {
                        let Some(table) = self.reader.table(branch, "um ramo de parallel") else { continue };
                        let given = self.reader.fields(table, BRANCH, "um ramo de parallel");
                        let label = given
                            .get("name")
                            .and_then(|n| self.reader.text(n, "name"))
                            .unwrap_or_else(|| format!("{}", b + 1));
                        builder.go_to(from.clone());
                        let before = builder.made();
                        match given.get("steps").and_then(|s| self.reader.array(s, "steps")) {
                            Some(list) => {
                                let branch_options = StageOptions {
                                    name: format!("{name} / {label}"),
                                    share: branches.len(),
                                    ..options.clone()
                                };
                                self.steps(builder, list, &format!("{prefix}-{}", b + 1), &branch_options);
                            }
                            None => {
                                self.reader.error(&branch.span(), format!("o ramo {label} não tem steps"))
                            }
                        }
                        ends.push(builder.ends());
                        together.push(builder.made_since(before));
                    }
                    builder.side_by_side(together, fail_fast);
                    builder.meet(ends);
                }
            }
        }

        if let Some((lock, _)) = &lock {
            let id = format!("solta-{}", index + 1);
            let mut def = NodeDef::new(&id, "unlock")
                .title("Solta a trava")
                .parameter("name", json!(lock))
                .parameter(STAGE_KEY, json!(name))
                .parameter(PLUGIN_KEY, json!("lock"));
            def.disabled = options.disabled;
            builder.push(placing::marked(def, options.by_machine), After::Always);
        }
        if alone {
            let mut def = NodeDef::new(format!("divide-{}", index + 1), SHARED)
                .title("Volta a dividir a máquina")
                .parameter(STAGE_KEY, json!(name));
            def.disabled = options.disabled;
            builder.push(placing::marked(def, options.by_machine), After::Always);
        }
        builder.end(index, skip);
    }

    fn parameter(&mut self, node: &Node<'_>) -> Option<FieldInfo> {
        let table = self.reader.table(node, "um parâmetro")?;
        let fields = self.reader.fields(table, PARAMETER, "um parâmetro");
        let Some(name) = fields.get("name").and_then(|n| self.reader.text(n, "name")) else {
            self.reader.error(&node.span(), "um parâmetro precisa de name");
            return None;
        };
        let kind_name =
            fields.get("type").and_then(|t| self.reader.text(t, "type")).unwrap_or_else(|| "text".to_owned());
        let kind = match kind_name.as_str() {
            "bool" => FieldKind::Boolean,
            // A folder of a checkout, which another machine can bring from its repository (#1216).
            "text" | CHECKOUT => FieldKind::Text,
            "choice" => {
                let choices =
                    fields.get("choices").map(|c| self.reader.texts(c, "choices")).unwrap_or_default();
                if choices.is_empty() {
                    self.reader
                        .error(&node.span(), format!("o parâmetro {name} é choice e precisa de choices"));
                }
                FieldKind::Enum(choices.iter().map(|c| EnumOption::new(c.clone(), c.clone())).collect())
            }
            // Several of the list, kept as a list (#932): the suites of a run.
            "choices" => {
                let choices =
                    fields.get("choices").map(|c| self.reader.texts(c, "choices")).unwrap_or_default();
                if choices.is_empty() {
                    self.reader
                        .error(&node.span(), format!("o parâmetro {name} é choices e precisa de choices"));
                }
                FieldKind::Tags(choices.iter().map(|c| EnumOption::new(c.clone(), c.clone())).collect())
            }
            other => {
                let at = fields.get("type").map_or_else(|| node.span(), |t| t.span());
                self.reader.error(
                    &at,
                    format!("o tipo {other} não existe; use bool, text, choice, choices ou checkout"),
                );
                FieldKind::Text
            }
        };
        let mut field = FieldInfo::new(&name, kind);
        if kind_name == CHECKOUT {
            field.editor = Some(CHECKOUT.to_owned());
        }
        if let Some(default) = fields.get("default") {
            field.default_value = match (&field.kind, json_of(default)) {
                // A value of the app is not a list: the default of several choices is kept as
                // their text joined by commas, the way `--param` gives them (#932).
                (FieldKind::Tags(_), Value::Array(items)) => ravenrs_app::Value::Text(
                    items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","),
                ),
                (_, other) => ravenrs_app::Value::from_json(&other),
            };
        }
        if let Some(description) = fields.get("description").and_then(|d| self.reader.text(d, "description"))
        {
            field.caption = description;
        }
        Some(field)
    }

    /// The paths of `artifacts` or `junit`: a list of texts, or a table with `paths`.
    fn publisher(&mut self, node: &Node<'_>, id: &str) -> Use {
        let settings = match node.get_ref() {
            DeValue::Table(_) => json_of(node),
            _ => json!({ "paths": self.reader.texts(node, id) }),
        };
        Use::new(id, id, settings)
    }
}

/// `dir` and `expand` are done by these steps alone.
const ONLY_PLACED: &str = "só vale num passo sh, docker/docker-build ou docker/docker-push";

/// The value of `name` in `table`.
fn field<'a, 'i>(table: &'a DeTable<'i>, name: &str) -> Option<&'a Node<'i>> {
    table.iter().find(|(key, _)| key.get_ref().as_ref() == name).map(|(_, value)| value)
}

/// Whether the stage `node` says an order other than one stage after the other while all goes
/// well: `needs`, or a `when.result` or `when.only_needs` of its own or of a step.
fn says_order(node: &Node<'_>) -> bool {
    fn by_result(table: &DeTable<'_>) -> bool {
        field(table, "when")
            .and_then(|when| when.get_ref().as_table())
            .is_some_and(|when| field(when, "result").or_else(|| field(when, "only_needs")).is_some())
    }
    fn in_steps(table: &DeTable<'_>) -> bool {
        field(table, "steps")
            .and_then(|steps| steps.get_ref().as_array())
            .is_some_and(|steps| steps.iter().any(|step| step.get_ref().as_table().is_some_and(by_result)))
    }
    let Some(stage) = node.get_ref().as_table() else { return false };
    field(stage, "needs").is_some()
        || by_result(stage)
        || in_steps(stage)
        || field(stage, "parallel").and_then(|parallel| parallel.get_ref().as_array()).is_some_and(
            |branches| branches.iter().any(|branch| branch.get_ref().as_table().is_some_and(in_steps)),
        )
}

fn retry(again: i64) -> Option<Retry> {
    let again = u32::try_from(again).ok().filter(|n| *n > 0)?;
    Some(Retry { tries: again + 1, wait_ms: 0, backoff: 1.0, on_timeout: false })
}

/// Reads `text`, the pipeline of `job`.
pub(crate) fn read(job: &str, text: &str) -> Result<Pipeline, Vec<FormatError>> {
    let (root, errors) = DeTable::parse_recoverable(text);
    let mut read = Read {
        reader: Reader { text, errors: Vec::new() },
        head: job.rsplit('/').next().unwrap_or(job).to_owned(),
        stage_names: BTreeSet::new(),
        whole_alone: false,
        listed: Vec::new(),
    };
    for error in &errors {
        let span = error.span().unwrap_or(0..0);
        read.reader.error(&span, format!("o TOML não fecha: {}", error.message()));
    }
    if !errors.is_empty() {
        return Err(read.reader.errors);
    }
    let root = root.get_ref();
    let top = read.reader.fields(root, TOP, "o arquivo");
    let mut builder = Builder::new(job);
    let mut pipeline = Pipeline::new(FlowDefinition::new(job, job), "start");

    let mut agent = None;
    if let Some(options) = top.get("pipeline").and_then(|p| read.reader.table(p, "pipeline")) {
        let fields = read.reader.fields(options, PIPELINE, "pipeline");
        pipeline.description = fields
            .get("description")
            .and_then(|d| read.reader.text(d, "pipeline.description"))
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty());
        pipeline.timeout_ms = fields.get("timeout").and_then(|t| read.reader.duration(t, "timeout"));
        pipeline.keep_builds = fields
            .get("keep")
            .and_then(|k| read.reader.integer(k, "keep"))
            .and_then(|k| u32::try_from(k).ok());
        pipeline.keep_daemons = fields
            .get("keep_daemons")
            .and_then(|k| read.reader.boolean(k, "pipeline.keep_daemons"))
            .unwrap_or(false);
        pipeline.yield_cpu = fields.get("yield").and_then(|y| read.reader.yields(y)).unwrap_or_default();
        read.whole_alone = pipeline.yield_cpu == Yield::Exclusive;
        agent = fields.get("agent").copied();
        pipeline.resources =
            resources::of(&mut read.reader, fields.get("weight").copied(), fields.get("resources").copied());
    }
    pipeline.agent = placing::agent_of(&mut read.reader, agent, top.get("placement").copied());
    if let Some(environment) = top.get("environment").and_then(|e| read.reader.table(e, "environment")) {
        for (key, value) in environment.iter() {
            let name = key.get_ref().to_string();
            if let Some(value) = read.reader.text(value, &format!("environment.{name}")) {
                pipeline.environment.insert(name, value);
            }
        }
    }
    if let Some(parameters) = top.get("parameters").and_then(|p| read.reader.array(p, "parameters")) {
        let mut names = BTreeSet::new();
        for parameter in parameters {
            if let Some(field) = read.parameter(parameter) {
                if !names.insert(field.name.clone()) {
                    read.reader
                        .error(&parameter.span(), format!("já há um parâmetro chamado {}", field.name));
                }
                pipeline.parameters.push(field);
            }
        }
    }
    match top.get("stages") {
        Some(stages) => {
            if let Some(list) = read.reader.array(stages, "stages") {
                read.stages(&mut builder, list);
            }
        }
        None => read.reader.errors.push(FormatError::whole("o arquivo não tem nenhum [[stages]]")),
    }
    if let Some(post) = top.get("post").and_then(|p| read.reader.table(p, "post")) {
        let fields = read.reader.fields(post, POST, "post");
        for (when, name) in
            [(PostWhen::Always, "always"), (PostWhen::Success, "success"), (PostWhen::Failure, "failure")]
        {
            let Some(list) = fields.get(name).and_then(|l| read.reader.array(l, &format!("post.{name}")))
            else {
                continue;
            };
            let mut post_builder = Builder::new(job);
            let options = StageOptions { name: format!("post {name}"), ..StageOptions::default() };
            read.steps(&mut post_builder, list, &format!("post-{name}"), &options);
            pipeline.post.push(PostSteps { when, flow: post_builder.finish(), start: "start".to_owned() });
        }
    }
    for id in ["artifacts", "junit"] {
        if let Some(node) = top.get(id) {
            pipeline.publishers.push(read.publisher(node, id));
        }
    }
    if let Some(node) = top.get("metrics")
        && read.reader.boolean(node, "metrics") == Some(true)
    {
        pipeline.publishers.push(Use::new("metricas", "metrics", json!({})));
    }
    pipeline.flow = builder.finish();
    // A step cargo keeps its diagnostics; its plugin's publisher turns them into an attachment.
    let has_cargo = |flow: &FlowDefinition| flow.nodes.iter().any(|node| node.kind == "cargo");
    if (has_cargo(&pipeline.flow) || pipeline.post.iter().any(|post| has_cargo(&post.flow)))
        && !pipeline.publishers.iter().any(|publisher| publisher.id == "cargo")
    {
        pipeline.publishers.push(Use::new("cargo", "cargo", json!({})));
    }
    if read.reader.errors.is_empty() {
        Ok(pipeline)
    } else {
        read.reader.errors.sort_by_key(|e| e.line.unwrap_or(0));
        Err(read.reader.errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_read_in_hours_minutes_seconds_and_milliseconds() {
        assert_eq!(parse_duration("30s"), Some(30_000));
        assert_eq!(parse_duration("1h30m"), Some(5_400_000));
        assert_eq!(parse_duration("500ms"), Some(500));
        assert_eq!(parse_duration("10"), None);
        assert_eq!(parse_duration("dez minutos"), None);
    }

    #[test]
    fn a_pattern_ending_in_a_star_takes_what_starts_with_it() {
        let patterns = vec!["main".to_owned(), "release/*".to_owned()];
        assert!(matches_branch("main", &patterns));
        assert!(matches_branch("release/1.0", &patterns));
        assert!(!matches_branch("PR-3", &patterns));
    }
}
