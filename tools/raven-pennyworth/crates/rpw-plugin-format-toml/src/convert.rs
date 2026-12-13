//! Writing a `.rpw.toml` from the pipeline of another CI: what every converter shares.
//!
//! # Its role
//!
//! Raven Pennyworth reads the files of other servers (a declarative `Jenkinsfile`, an
//! `azure-pipelines.yml`) by turning them into a `.rpw.toml` and running that, so no format ever runs
//! a pipeline in a way of its own. What changes from one to the other is reading the file; the rest
//! is here, once (#1250): the pipeline to write ([`Draft`]), the notes of what did not become it as
//! it was ([`Note`]), the result ([`Conversion`]) as a file, as the answer of a route and as the
//! pipeline of a build, and the words of the command.
//!
//! # How it works
//!
//! A converter fills a [`Draft`] and its notes, and [`Draft::write`] gives the [`Conversion`]: the
//! text, with each note as a comment at its start, and the notes. Nothing is guessed: a part with no
//! counterpart is a note [`NoteKind::NotConverted`], and a conversion with one is never run, only
//! shown.
//!
//! # How to use it
//!
//! ```
//! use rpw_plugin_format_toml::convert::{Draft, Note, NoteKind, Stage, Step};
//!
//! let draft = Draft {
//!     stages: vec![Stage { name: "Build".into(), steps: vec![Step::sh("make")], ..Stage::default() }],
//!     ..Draft::default()
//! };
//! let note = Note {
//!     kind: NoteKind::NotConverted,
//!     line: 7,
//!     column: 3,
//!     what: "input".into(),
//!     why: "um build não para esperando alguém".into(),
//! };
//! let conversion = draft.write("Convertido de um exemplo.", vec![note]);
//! assert!(conversion.toml.starts_with("# Convertido de um exemplo.\n"));
//! assert!(!conversion.complete());
//! assert!(conversion.pipeline("site").is_err(), "with a part missing it does not run");
//! ```

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;
use std::path::PathBuf;

use rpw_plugin_api::{CiError, FormatError, HttpRequest, HttpResponse, Pipeline, PipelineFormat as _};
use serde_json::{Map, Value, json};

use crate::TomlFormat;

/// How a part of the file ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// Converted, with a difference worth saying.
    Warning,
    /// Left out because Raven Pennyworth does it alone or it belongs elsewhere.
    Ignored,
    /// Not converted: the pipeline would not do the same without it.
    NotConverted,
}

impl NoteKind {
    /// The word the notes say it with: `aviso`, `ignorado`, `não convertido`.
    pub fn word(self) -> &'static str {
        match self {
            Self::Warning => "aviso",
            Self::Ignored => "ignorado",
            Self::NotConverted => "não convertido",
        }
    }
}

/// A part of the file that did not become the TOML as it was, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// How it ended.
    pub kind: NoteKind,
    /// The line in the file, from 1.
    pub line: usize,
    /// The column, from 1.
    pub column: usize,
    /// What it is, as written: `script { }`, `task: KubernetesManifest@1`.
    pub what: String,
    /// Why, in words.
    pub why: String,
}

impl std::fmt::Display for Note {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "linha {}:{}, {}: {} ({})", self.line, self.column, self.kind.word(), self.what, self.why)
    }
}

/// The TOML of a file, and what did not become it as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    /// The `.rpw.toml`, the notes written as comments at its start.
    pub toml: String,
    /// Every note, in the order of the file.
    pub notes: Vec<Note>,
}

impl Conversion {
    /// Whether everything was converted (warnings and ignored parts do not count).
    pub fn complete(&self) -> bool {
        self.pending().next().is_none()
    }

    /// The parts not converted.
    pub fn pending(&self) -> impl Iterator<Item = &Note> {
        self.notes.iter().filter(|note| note.kind == NoteKind::NotConverted)
    }

    /// The pipeline of the job `job`, or an error on the line of each part not converted: a
    /// pipeline never runs with a part missing.
    pub fn pipeline(&self, job: &str) -> Result<Pipeline, Vec<FormatError>> {
        let pending: Vec<FormatError> = self
            .pending()
            .map(|note| FormatError::at(note.line, format!("não convertido: {} ({})", note.what, note.why)))
            .collect();
        if !pending.is_empty() {
            return Err(pending);
        }
        TomlFormat.read(job, &self.toml).map_err(|errors| {
            errors
                .into_iter()
                .map(|error| FormatError::whole(format!("no .rpw.toml convertido, {error}")))
                .collect()
        })
    }

    /// The answer of a route that converts:
    /// `{"toml", "complete", "notes": [{"kind", "line", "column", "what", "why"}]}` (#919).
    pub fn answer(&self) -> HttpResponse {
        let notes: Vec<Value> = self
            .notes
            .iter()
            .map(|note| {
                json!({
                    "kind": note.kind.word(),
                    "line": note.line,
                    "column": note.column,
                    "what": note.what,
                    "why": note.why,
                })
            })
            .collect();
        HttpResponse::json(200, &json!({ "toml": self.toml, "complete": self.complete(), "notes": notes }))
    }

    /// Gives the conversion to who asked for it in a terminal: the TOML on the screen, or in the
    /// file of `--saida` with the notes on the screen. The exit code is 0 when everything was
    /// converted and 1 when a part was not, or when the file is there and `--substituir` was not
    /// said.
    pub fn deliver(&self, asked: &Asked, out: &mut dyn Write) -> Result<i32, CiError> {
        match &asked.output {
            None => out.write_all(self.toml.as_bytes()).map_err(write_error)?,
            Some(path) => {
                if path.exists() && !asked.replace {
                    writeln!(out, "{} já existe; use --substituir para escrever por cima", path.display())
                        .map_err(write_error)?;
                    return Ok(1);
                }
                std::fs::write(path, &self.toml)
                    .map_err(|e| CiError::failed(format!("não consegui escrever {}: {e}", path.display())))?;
                let pending = self.pending().count();
                let others = self.notes.len() - pending;
                writeln!(
                    out,
                    "escrevi {}: {pending} não convertido(s), {others} aviso(s) ou ignorado(s)",
                    path.display()
                )
                .map_err(write_error)?;
                for note in &self.notes {
                    writeln!(out, "  {note}").map_err(write_error)?;
                }
            }
        }
        Ok(if self.complete() { 0 } else { 1 })
    }
}

fn write_error(error: std::io::Error) -> CiError {
    CiError::failed(format!("não consegui escrever: {error}"))
}

/// What a command that converts was asked: `ARQUIVO [--saida ARQ] [--substituir]`, and the options
/// with a value the command has of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// The file to convert.
    pub input: Option<PathBuf>,
    /// The file to write, instead of the screen.
    pub output: Option<PathBuf>,
    /// Whether to write over a file that is there.
    pub replace: bool,
    /// The options of the command, by name with the `--`.
    pub options: BTreeMap<String, String>,
}

impl Asked {
    /// Reads the words after the name of the command. `options` are the ones it has besides
    /// `--saida` and `--substituir`, each with what it needs (`("--branch", "da branch")`). What
    /// is wrong comes in words, for [`usage`].
    pub fn read(args: &[String], options: &[(&str, &str)]) -> Result<Self, String> {
        let mut asked = Self::default();
        let mut words = args.iter();
        while let Some(word) = words.next() {
            match word.as_str() {
                "--saida" => match words.next() {
                    Some(path) => asked.output = Some(PathBuf::from(path)),
                    None => return Err("--saida precisa do arquivo".to_owned()),
                },
                "--substituir" => asked.replace = true,
                flag if flag.starts_with("--") => {
                    let Some((name, needs)) = options.iter().find(|(name, _)| *name == flag) else {
                        return Err(format!("não conheço {flag}"));
                    };
                    let Some(value) = words.next() else { return Err(format!("{name} precisa {needs}")) };
                    asked.options.insert((*name).to_owned(), value.clone());
                }
                path if asked.input.is_none() => asked.input = Some(PathBuf::from(path)),
                extra => return Err(format!("sobrou {extra}")),
            }
        }
        Ok(asked)
    }
}

/// Says why a command was asked wrong and how to ask it: exit code 2.
pub fn usage(out: &mut dyn Write, usage: &str, why: &str) -> Result<i32, CiError> {
    writeln!(out, "{why}\n{usage}").map_err(write_error)?;
    Ok(2)
}

/// The text of the file to convert.
pub fn read_input(input: &std::path::Path) -> Result<String, CiError> {
    std::fs::read_to_string(input)
        .map_err(|e| CiError::failed(format!("não consegui ler {}: {e}", input.display())))
}

/// Answers a route that converts `{"text": "<the file>"}`, with `convert` given the text and the
/// whole body. Without a text it is a 400 that says `missing`.
pub fn answer(
    request: &HttpRequest,
    missing: &str,
    convert: impl FnOnce(&str, &Value) -> Conversion,
) -> HttpResponse {
    let asked: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    match asked["text"].as_str() {
        Some(text) => convert(text, &asked).answer(),
        None => HttpResponse::json(400, &json!({ "message": missing })),
    }
}

/// When a stage or a step runs, by how what came before it ended: the `result` of a `when`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    /// Only when nothing failed, as without a `result`.
    #[default]
    Success,
    /// Only when something failed.
    Failure,
    /// Whatever happened.
    Always,
}

impl Outcome {
    /// The word of the file; `None` for the one that is not written.
    fn word(self) -> Option<&'static str> {
        match self {
            Self::Success => None,
            Self::Failure => Some("failure"),
            Self::Always => Some("always"),
        }
    }
}

/// A value of the vault, as a stage or a step asks for it in `credentials`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credential {
    /// The value in the variable: `nome`, or `nome:campo`.
    Value(String),
    /// A file with the value, with its path in the variable.
    File(String),
}

impl Credential {
    /// The name of the credential in the vault, without the field.
    pub fn name(&self) -> &str {
        match self {
            Self::Value(name) => name.split(':').next().unwrap_or_default(),
            Self::File(name) => name,
        }
    }

    fn toml(&self) -> String {
        match self {
            Self::Value(name) => toml_string(name),
            Self::File(name) => format!("{{ file = {} }}", toml_string(name)),
        }
    }
}

/// What a step does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A command: `sh = "…"`.
    Sh(String),
    /// The step of a plugin: `uses = "plugin/passo"`, with its parameters.
    Uses {
        /// `plugin/passo`.
        uses: String,
        /// The parameters, by name.
        with: Map<String, Value>,
    },
}

/// A step to write.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// What it does.
    pub action: Action,
    /// The name the panel and the log show.
    pub name: Option<String>,
    /// When it runs, by how the steps before it ended.
    pub result: Outcome,
    /// Variables of the step alone.
    pub env: Vec<(String, String)>,
    /// The folder it runs in.
    pub dir: Option<String>,
    /// Who reads the command.
    pub shell: Option<String>,
    /// Whether `$(NOME)` is changed into the variable.
    pub expand: bool,
    /// Its limit: `10m`.
    pub timeout: Option<String>,
    /// How many times more it is tried.
    pub retry: Option<u64>,
    /// What it asks of the vault, by variable.
    pub credentials: Vec<(String, Credential)>,
    /// Whether its failure leaves the build unstable instead of failing it.
    pub unstable: bool,
}

impl Step {
    /// A step that does `action`, with nothing else.
    pub fn new(action: Action) -> Self {
        Self {
            action,
            name: None,
            result: Outcome::Success,
            env: Vec::new(),
            dir: None,
            shell: None,
            expand: false,
            timeout: None,
            retry: None,
            credentials: Vec::new(),
            unstable: false,
        }
    }

    /// The command `script`, with nothing else.
    pub fn sh(script: impl Into<String>) -> Self {
        Self::new(Action::Sh(script.into()))
    }

    /// The step `uses` of a plugin, with `with`.
    pub fn uses(uses: impl Into<String>, with: Map<String, Value>) -> Self {
        Self::new(Action::Uses { uses: uses.into(), with })
    }

    fn toml(&self) -> String {
        let mut fields = match &self.action {
            Action::Sh(script) => vec![format!("sh = {}", toml_string(script))],
            Action::Uses { uses, with } => {
                let mut fields = vec![format!("uses = {}", toml_string(uses))];
                if !with.is_empty() {
                    fields.push(format!("with = {}", toml_table(with)));
                }
                fields
            }
        };
        if let Some(name) = &self.name {
            fields.push(format!("name = {}", toml_string(name)));
        }
        if let Some(result) = self.result.word() {
            fields.push(format!("when = {{ result = \"{result}\" }}"));
        }
        if !self.env.is_empty() {
            fields.push(format!("env = {}", env_toml(&self.env)));
        }
        if let Some(dir) = &self.dir {
            fields.push(format!("dir = {}", toml_string(dir)));
        }
        if let Some(shell) = &self.shell {
            fields.push(format!("shell = {}", toml_string(shell)));
        }
        if self.expand {
            fields.push("expand = true".to_owned());
        }
        if let Some(timeout) = &self.timeout {
            fields.push(format!("timeout = {}", toml_string(timeout)));
        }
        if let Some(retry) = self.retry {
            fields.push(format!("retry = {retry}"));
        }
        if !self.credentials.is_empty() {
            fields.push(format!("credentials = {}", credentials_toml(&self.credentials)));
        }
        if self.unstable {
            fields.push("unstable = true".to_owned());
        }
        match (&self.action, fields.as_slice()) {
            (Action::Sh(script), [_]) => toml_string(script),
            _ => format!("{{ {} }}", fields.join(", ")),
        }
    }
}

/// The container the commands of a stage run in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Container {
    /// The image.
    pub image: String,
    /// More words of `docker run`.
    pub args: Option<String>,
    /// The variables of the container.
    pub env: Vec<(String, String)>,
}

impl Container {
    fn toml(&self) -> String {
        let mut fields = vec![format!("image = {}", toml_string(&self.image))];
        if let Some(args) = &self.args {
            fields.push(format!("args = {}", toml_string(args)));
        }
        if !self.env.is_empty() {
            fields.push(format!("env = {}", env_toml(&self.env)));
        }
        format!("{{ {} }}", fields.join(", "))
    }
}

/// A stage to write: `steps`, or `parallel` when it has branches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    /// The name, one per stage.
    pub name: String,
    /// The stages that have to end before it; `None` is the one above, and an empty list starts at
    /// once.
    pub needs: Option<Vec<String>>,
    /// `when.branch`.
    pub branches: Vec<String>,
    /// `when.pull_request`.
    pub pull_request: Option<bool>,
    /// `when.parameter`.
    pub parameter: Option<String>,
    /// `when.result`.
    pub result: Outcome,
    /// `when.only_needs`: `result` looks at the stages of `needs` alone.
    pub only_needs: bool,
    /// The variables of every step of the stage.
    pub env: Vec<(String, String)>,
    /// The limit of each step.
    pub timeout: Option<String>,
    /// How many times more each step is tried.
    pub retry: Option<u64>,
    /// The lock it holds while it runs.
    pub lock: Option<String>,
    /// The container its commands run in.
    pub container: Option<Container>,
    /// What its commands ask of the vault, by variable.
    pub credentials: Vec<(String, Credential)>,
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// The branches, by name, instead of the steps.
    pub parallel: Vec<(String, Vec<Step>)>,
    /// `fail_fast = false`: when a branch fails, the others go on to their end.
    pub others_end: bool,
}

impl Stage {
    fn write(&self, out: &mut String) {
        out.push_str("\n[[stages]]\n");
        let _ = writeln!(out, "name = {}", toml_string(&self.name));
        if let Some(needs) = &self.needs {
            let _ = writeln!(out, "needs = {}", toml_list(needs));
        }
        let mut when = Vec::new();
        match self.branches.as_slice() {
            [] => {}
            [one] => when.push(format!("branch = {}", toml_string(one))),
            many => when.push(format!("branch = {}", toml_list(many))),
        }
        if let Some(pr) = self.pull_request {
            when.push(format!("pull_request = {pr}"));
        }
        if let Some(parameter) = &self.parameter {
            when.push(format!("parameter = {}", toml_string(parameter)));
        }
        if let Some(result) = self.result.word() {
            when.push(format!("result = \"{result}\""));
        }
        if self.only_needs {
            when.push("only_needs = true".to_owned());
        }
        if !when.is_empty() {
            let _ = writeln!(out, "when = {{ {} }}", when.join(", "));
        }
        if !self.env.is_empty() {
            let _ = writeln!(out, "env = {}", env_toml(&self.env));
        }
        if let Some(timeout) = &self.timeout {
            let _ = writeln!(out, "timeout = {}", toml_string(timeout));
        }
        if let Some(retry) = self.retry {
            let _ = writeln!(out, "retry = {retry}");
        }
        if let Some(lock) = &self.lock {
            let _ = writeln!(out, "lock = {}", toml_string(lock));
        }
        if let Some(container) = &self.container {
            let _ = writeln!(out, "container = {}", container.toml());
        }
        if !self.credentials.is_empty() {
            let _ = writeln!(out, "credentials = {}", credentials_toml(&self.credentials));
        }
        if self.parallel.is_empty() {
            let _ = writeln!(out, "steps = {}", steps_toml(&self.steps, ""));
        } else {
            if self.others_end {
                out.push_str("fail_fast = false\n");
            }
            out.push_str("parallel = [\n");
            for (name, steps) in &self.parallel {
                let _ = writeln!(
                    out,
                    "  {{ name = {}, steps = {} }},",
                    toml_string(name),
                    steps_toml(steps, "  ")
                );
            }
            out.push_str("]\n");
        }
    }
}

/// A parameter to write.
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    /// The name.
    pub name: String,
    /// `bool`, `text`, `choice` or `choices`.
    pub kind: &'static str,
    /// The value when none is given: a text, a boolean or, for `choices`, a list.
    pub default: Option<Value>,
    /// What the panel shows.
    pub description: Option<String>,
    /// The values of a `choice` or `choices`.
    pub choices: Vec<String>,
}

impl Parameter {
    fn write(&self, out: &mut String) {
        out.push_str("\n[[parameters]]\n");
        let _ = writeln!(out, "name = {}", toml_string(&self.name));
        let _ = writeln!(out, "type = \"{}\"", self.kind);
        let default = match &self.default {
            // A boolean written as a text is the boolean.
            Some(Value::String(text)) if self.kind == "bool" => Some(Value::Bool(text == "true")),
            other => other.clone(),
        };
        if let Some(default) = default.as_ref().and_then(toml_value) {
            let _ = writeln!(out, "default = {default}");
        }
        if !self.choices.is_empty() {
            let _ = writeln!(out, "choices = {}", toml_list(&self.choices));
        }
        if let Some(description) = &self.description {
            let _ = writeln!(out, "description = {}", toml_string(description));
        }
    }
}

/// A `.rpw.toml` to write.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    /// What the job is for, in words.
    pub description: Option<String>,
    /// The limit of the whole build: `30m`.
    pub timeout: Option<String>,
    /// How many builds the job keeps.
    pub keep: Option<u64>,
    /// The label of the agent the build runs in.
    pub label: Option<String>,
    /// The variables of every step.
    pub environment: Vec<(String, String)>,
    /// The parameters, in order.
    pub parameters: Vec<Parameter>,
    /// The stages, in order.
    pub stages: Vec<Stage>,
    /// The steps at the end, by `always`, `success` or `failure`.
    pub post: Vec<(&'static str, Vec<Step>)>,
    /// What the build keeps.
    pub artifacts: Vec<String>,
    /// The JUnit reports.
    pub junit: Vec<String>,
}

impl Draft {
    /// The file with `header` and each of `notes` as comments at its start, the notes in the order
    /// of the file they came from.
    pub fn write(&self, header: &str, mut notes: Vec<Note>) -> Conversion {
        notes.sort_by_key(|note| (note.line, note.column));
        let mut toml = String::new();
        for line in header.lines() {
            let _ = writeln!(toml, "# {line}");
        }
        if !notes.is_empty() {
            toml.push_str("#\n");
            for note in &notes {
                // One line per note, whatever it quotes: a line of its own would be TOML.
                let _ = writeln!(toml, "# {}", note.to_string().replace(['\n', '\r'], " "));
            }
        }
        // Keys at the top come before any table, or TOML would put them inside it.
        let top: Vec<String> = [("artifacts", &self.artifacts), ("junit", &self.junit)]
            .into_iter()
            .filter(|(_, paths)| !paths.is_empty())
            .map(|(key, paths)| format!("{key} = {}", toml_list(paths)))
            .collect();
        if !top.is_empty() {
            toml.push('\n');
            for line in top {
                toml.push_str(&line);
                toml.push('\n');
            }
        }
        if self.description.is_some() || self.timeout.is_some() || self.keep.is_some() || self.label.is_some()
        {
            toml.push_str("\n[pipeline]\n");
            if let Some(description) = &self.description {
                let _ = writeln!(toml, "description = {}", toml_string(description));
            }
            if let Some(timeout) = &self.timeout {
                let _ = writeln!(toml, "timeout = {}", toml_string(timeout));
            }
            if let Some(keep) = self.keep {
                let _ = writeln!(toml, "keep = {keep}");
            }
            if let Some(label) = &self.label {
                let _ = writeln!(toml, "agent = {{ label = {} }}", toml_string(label));
            }
        }
        if !self.environment.is_empty() {
            toml.push_str("\n[environment]\n");
            for (name, value) in &self.environment {
                let _ = writeln!(toml, "{} = {}", toml_key(name), toml_string(value));
            }
        }
        for parameter in &self.parameters {
            parameter.write(&mut toml);
        }
        for stage in &self.stages {
            stage.write(&mut toml);
        }
        if !self.post.is_empty() {
            toml.push_str("\n[post]\n");
            for (when, steps) in &self.post {
                let _ = writeln!(toml, "{when} = {}", steps_toml(steps, ""));
            }
        }
        Conversion { toml, notes }
    }
}

fn steps_toml(steps: &[Step], indent: &str) -> String {
    let mut out = String::from("[\n");
    for step in steps {
        let _ = writeln!(out, "{indent}  {},", step.toml());
    }
    out.push_str(indent);
    out.push(']');
    out
}

fn env_toml(env: &[(String, String)]) -> String {
    let fields: Vec<String> =
        env.iter().map(|(name, value)| format!("{} = {}", toml_key(name), toml_string(value))).collect();
    format!("{{ {} }}", fields.join(", "))
}

fn credentials_toml(credentials: &[(String, Credential)]) -> String {
    let fields: Vec<String> = credentials
        .iter()
        .map(|(variable, credential)| format!("{} = {}", toml_key(variable), credential.toml()))
        .collect();
    format!("{{ {} }}", fields.join(", "))
}

/// A value as TOML, on one line but for the texts with lines; `None` for a null, which TOML has
/// not.
fn toml_value(value: &Value) -> Option<String> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::String(text) => toml_string(text),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().filter_map(toml_value).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(fields) => toml_table(fields),
    })
}

fn toml_table(fields: &Map<String, Value>) -> String {
    let fields: Vec<String> = fields
        .iter()
        .filter_map(|(name, value)| Some(format!("{} = {}", toml_key(name), toml_value(value)?)))
        .collect();
    if fields.is_empty() { "{}".to_owned() } else { format!("{{ {} }}", fields.join(", ")) }
}

/// A TOML string: literal and many lines when the text has lines, basic and escaped otherwise.
pub fn toml_string(text: &str) -> String {
    let plain = !text.contains("'''")
        && !text.ends_with('\'')
        && text.chars().all(|c| c == '\n' || c == '\t' || !c.is_control());
    if text.contains('\n') && plain {
        return format!("'''\n{text}'''");
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A TOML list of texts.
pub fn toml_list(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|i| toml_string(i)).collect();
    format!("[{}]", items.join(", "))
}

/// A key of TOML: bare when it can be, quoted otherwise.
pub fn toml_key(key: &str) -> String {
    if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        key.to_owned()
    } else {
        toml_string(key).replace('\n', "\\n")
    }
}

/// `text` for the shell: as it is when it is safe, between single quotes otherwise.
pub fn quoted(text: &str) -> String {
    let safe =
        !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c));
    if safe { text.to_owned() } else { format!("'{}'", text.replace('\'', "'\\''")) }
}

/// Whether `text` is the name of a variable: letters, numbers and `_`, not starting with a number.
pub fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The start of `text`, for a note that quotes it: its first line, up to 40 characters.
pub fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() > 40 || text.contains('\n') {
        format!("{}…", line.chars().take(40).collect::<String>())
    } else {
        line.to_owned()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "tests fail loudly")]

    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn text_for_the_shell_is_quoted_only_when_it_needs() {
        assert_eq!(quoted("build/out"), "build/out");
        assert_eq!(quoted("a b"), "'a b'");
        assert_eq!(quoted("it's"), "'it'\\''s'");
    }

    #[test]
    fn toml_strings_are_literal_with_lines_and_escaped_otherwise() {
        assert_eq!(toml_string("a \"b\""), "\"a \\\"b\\\"\"");
        assert_eq!(toml_string("l1\nl2\n"), "'''\nl1\nl2\n'''");
        assert_eq!(toml_string("x'''\ny"), "\"x'''\\ny\"");
        assert_eq!(
            toml_string("echo\n'x'"),
            "\"echo\\n'x'\"",
            "a quote at the end would join the closing ones"
        );
    }

    /// Everything a draft can say is read back by the reader of the house, as it was said.
    #[test]
    fn what_a_draft_writes_the_reader_reads() {
        let with = json!({ "tag": ["a:1", "a:2"], "pull": true, "build_args": { "VERSAO": "1 \"x\"" }, "nada": null });
        let build = Step {
            name: Some("A imagem".into()),
            expand: true,
            timeout: Some("10m".into()),
            ..Step::uses("docker/docker-build", with.as_object().cloned().unwrap_or_default())
        };
        let test = Step {
            result: Outcome::Always,
            env: vec![("NIVEL".into(), "2".into())],
            dir: Some("web".into()),
            shell: Some("bash".into()),
            retry: Some(2),
            credentials: vec![
                ("TOKEN".into(), Credential::Value("x:password".into())),
                ("CHAVE".into(), Credential::File("y".into())),
            ],
            unstable: true,
            ..Step::sh("make teste\necho \"fim\"\n")
        };
        let draft = Draft {
            description: Some("Um exemplo".into()),
            timeout: Some("1h".into()),
            keep: Some(5),
            label: Some("linux".into()),
            environment: vec![("A.B".into(), "1".into())],
            parameters: vec![Parameter {
                name: "ALVO".into(),
                kind: "choice",
                default: Some(json!("web")),
                description: None,
                choices: words(&["web", "mesa"]),
            }],
            stages: vec![
                Stage {
                    name: "Build".into(),
                    needs: Some(Vec::new()),
                    steps: vec![build],
                    ..Stage::default()
                },
                Stage {
                    name: "Teste".into(),
                    needs: Some(words(&["Build"])),
                    result: Outcome::Always,
                    env: vec![("MODO".into(), "x".into())],
                    steps: vec![Step::sh("true"), test],
                    ..Stage::default()
                },
            ],
            post: vec![("always", vec![Step::sh("echo fim")])],
            artifacts: words(&["out/**"]),
            junit: words(&["r.xml"]),
        };
        let conversion = draft.write("De um teste.", Vec::new());
        let pipeline =
            conversion.pipeline("site").unwrap_or_else(|errors| panic!("{errors:?}\n{}", conversion.toml));
        assert_eq!(pipeline.environment.get("A.B").map(String::as_str), Some("1"));
        let built = pipeline
            .flow
            .nodes
            .iter()
            .find(|node| node.kind == "docker-build")
            .expect("the step of the plugin");
        assert_eq!(built.parameters["tag"], json!(["a:1", "a:2"]));
        assert_eq!(built.parameters["build_args"], json!({ "VERSAO": "1 \"x\"" }));
        assert!(built.parameters.get("nada").is_none(), "a null is left out");
        assert_eq!(pipeline.publishers.len(), 2);
        assert_eq!(pipeline.keep_builds, Some(5));
    }

    #[test]
    fn a_note_that_quotes_lines_stays_one_comment() {
        let note = Note {
            kind: NoteKind::Warning,
            line: 2,
            column: 1,
            what: "a\nstages = 1".into(),
            why: "porque".into(),
        };
        let conversion = Draft::default().write("Cabeçalho.", vec![note]);
        assert!(conversion.toml.lines().all(|line| line.starts_with('#')), "{}", conversion.toml);
    }

    #[test]
    fn the_words_of_the_command() {
        let asked = Asked::read(
            &words(&["a.yml", "--saida", "b.toml", "--branch", "main"]),
            &[("--branch", "do nome da branch")],
        )
        .expect("read");
        assert_eq!(asked.input, Some(PathBuf::from("a.yml")));
        assert_eq!(asked.output, Some(PathBuf::from("b.toml")));
        assert_eq!(asked.options["--branch"], "main");
        assert!(!asked.replace);
        for (given, why) in [
            (&["a", "--saida"][..], "--saida precisa do arquivo"),
            (&["a", "--nada"][..], "não conheço --nada"),
            (&["a", "b"][..], "sobrou b"),
            (&["a", "--branch"][..], "--branch precisa do nome da branch"),
        ] {
            let error = Asked::read(&words(given), &[("--branch", "do nome da branch")]).expect_err("wrong");
            assert_eq!(error, why);
        }
    }
}
