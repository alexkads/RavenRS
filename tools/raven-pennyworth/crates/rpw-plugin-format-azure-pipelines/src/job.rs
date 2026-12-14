//! The steps of a job: what every one of them has, the scripts, and the variables each text names.
//!
//! What a task does is in [`tasks`](crate::tasks).

use std::collections::{BTreeMap, BTreeSet};

use rpw_plugin_api::{FILL_DEPTH, LogCommand, ReadFile, variable_name};
use rpw_plugin_format_toml::convert::{Action, Credential, Note, NoteKind, Outcome, Step, is_name};
use serde_json::Value as Json;

use crate::names::{Known, Names, decide, missing, undefined};
use crate::steps::WOULD_PUBLISH;
use crate::variables::{AZURE, OF_THE_BUILD, Settings, is_in_environment, macros, reads};
use crate::yaml::{At, Node};

/// What the conversion has to say, line by line.
#[derive(Debug, Default)]
pub struct Notes(pub Vec<Note>);

impl Notes {
    /// Says `why` of the `what` at `at`.
    pub fn add(&mut self, kind: NoteKind, at: &At, what: &str, why: impl Into<String>) {
        let mut why = why.into();
        if let Some(inside) = &at.inside {
            why = format!("{why} (em {}, linha {}:{})", inside.file, inside.line, inside.column);
        }
        let note = Note { kind, line: at.line, column: at.column, what: what.to_owned(), why };
        // The jobs of a matrix say the same thing of the same line.
        if !self.0.contains(&note) {
            self.0.push(note);
        }
    }
}

/// What every job of the pipeline sees, and adds to.
pub struct Shared<'a> {
    /// What the settings of the job say.
    pub settings: &'a Settings,
    /// Reads a file of the repository.
    pub files: Option<&'a ReadFile<'a>>,
    /// What is being built, when the conditions are decided now for a file that stays.
    pub decided_for: Option<String>,
    /// What the conversion has to say.
    pub notes: Notes,
    /// Whether a step keeps an artifact.
    pub artifacts: bool,
    /// The reports of the tests.
    pub junit: Vec<String>,
    /// How many stages, jobs and legs the pipeline has so far.
    pub planned: usize,
}

impl std::fmt::Debug for Shared<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared").field("notes", &self.notes).finish_non_exhaustive()
    }
}

/// A job whose steps are being converted.
#[derive(Debug)]
pub struct Job<'w, 'a> {
    /// What the pipeline has.
    pub shared: &'w mut Shared<'a>,
    /// What it sees of the variables.
    pub names: Names,
    /// The variables an environment cannot hold, for a hyphen in the name: their values go into the
    /// texts.
    pub written: BTreeMap<String, String>,
    /// The variables of Azure with a value for this job alone.
    pub own: BTreeSet<String>,
    /// Its name.
    pub name: String,
    /// Whether it runs on Windows.
    pub windows: bool,
    /// Whether it runs in a container.
    pub container: bool,
    /// Whether something in it uses the folders of Azure.
    pub folders: bool,
    /// The ones of `own` something in it uses.
    pub mentioned: BTreeSet<String>,
    /// What each `passo.variavel` is called here.
    outputs: BTreeMap<String, String>,
    warned: BTreeSet<String>,
}

/// An input of a task.
#[derive(Clone, Debug)]
pub struct Input {
    name: String,
    value: String,
    at: At,
}

/// A task being converted.
#[derive(Debug)]
pub struct Task {
    /// Where it is.
    pub at: At,
    /// What the notes call it: `script`, `Docker@2`.
    pub what: String,
    /// The name the person sees.
    pub display: Option<String>,
    inputs: Vec<Input>,
}

impl Task {
    /// Takes the input with one of the names, whatever the case; an empty one is as none.
    pub fn take(&mut self, names: &[&str]) -> Option<String> {
        let mut taken = None;
        self.inputs.retain(|input| {
            let this = names.iter().any(|name| name.eq_ignore_ascii_case(&input.name));
            if this && !input.value.trim().is_empty() {
                taken = Some(input.value.clone());
            }
            !this
        });
        taken
    }

    /// Takes what changes nothing here.
    pub fn ignore(&mut self, names: &[&str]) {
        let _: Option<String> = self.take(names);
    }

    /// Takes every input: nothing of the task matters any more.
    pub fn forget(&mut self) {
        self.inputs.clear();
    }
}

/// The keys a step of any kind has.
const COMMON: &[&str] = &[
    "name",
    "displayName",
    "condition",
    "continueOnError",
    "enabled",
    "env",
    "timeoutInMinutes",
    "retryCountOnTaskFailure",
];

/// The keys that say what a step is.
const KINDS: &[&str] = &["script", "bash", "pwsh", "powershell", "checkout", "task", "publish", "download"];

/// Programs a script may call as `$(nome)`, which Azure leaves alone when there is no variable.
const PROGRAMS: &[&str] = &[
    "pwd", "date", "whoami", "hostname", "nproc", "uname", "id", "tty", "arch", "mktemp", "ls", "cat",
    "logname",
];

/// Programs that send something out, and the words that make them do it (none: any use).
const PUBLISHERS: &[(&str, &[&str])] = &[
    ("az", &[]),
    ("cargo", &["publish"]),
    ("docker", &["push", "--push"]),
    ("dotnet", &["push"]),
    ("gh", &["create", "upload", "merge"]),
    ("git", &["push"]),
    ("gradle", &["publish"]),
    ("helm", &["upgrade", "install", "uninstall", "push"]),
    ("kubectl", &["apply", "create", "delete", "patch", "replace", "rollout", "scale", "set"]),
    ("mvn", &["deploy"]),
    ("npm", &["publish"]),
    ("nuget", &["push"]),
    ("pnpm", &["publish"]),
    ("rsync", &[]),
    ("scp", &[]),
    ("ssh", &[]),
    ("terraform", &["apply", "destroy"]),
    ("twine", &["upload"]),
    ("yarn", &["publish"]),
];

/// What a step has besides what it does.
struct Common {
    reference: Option<String>,
    result: Outcome,
    env: Vec<(String, String)>,
    timeout: Option<String>,
    retry: Option<u64>,
    go_on: bool,
}

/// What the texts of a step name.
#[derive(Default)]
struct Named {
    secrets: BTreeMap<String, String>,
    /// Secrets inside another variable, under a name no environment holds.
    hidden: Vec<String>,
    unknown: Vec<String>,
}

impl<'w, 'a> Job<'w, 'a> {
    /// A job `name` that sees `names`.
    pub fn new(shared: &'w mut Shared<'a>, name: &str, names: Names) -> Self {
        Self {
            shared,
            names,
            written: BTreeMap::new(),
            own: BTreeSet::new(),
            name: name.to_owned(),
            windows: false,
            container: false,
            folders: false,
            mentioned: BTreeSet::new(),
            outputs: BTreeMap::new(),
            warned: BTreeSet::new(),
        }
    }

    /// Says that something is different here.
    pub fn warn(&mut self, at: &At, what: &str, why: impl Into<String>) {
        self.shared.notes.add(NoteKind::Warning, at, what, why);
    }

    /// Says that something has no effect here.
    pub fn ignored(&mut self, at: &At, what: &str, why: impl Into<String>) {
        self.shared.notes.add(NoteKind::Ignored, at, what, why);
    }

    /// Says that something has no counterpart here.
    pub fn refuse(&mut self, at: &At, what: &str, why: impl Into<String>) {
        self.shared.notes.add(NoteKind::NotConverted, at, what, why);
    }

    /// What `true` or `false` in `text` is.
    pub fn truth(&self, text: &str) -> Result<bool, String> {
        match self.names.decided(text)?.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" | "y" | "on" => Ok(true),
            "false" | "0" | "no" | "n" | "off" | "" => Ok(false),
            other => Err(format!("{other} não é true nem false")),
        }
    }

    /// The flag with one of the names in `task`.
    pub fn flag(&self, task: &mut Task, names: &[&str], otherwise: bool) -> Result<bool, String> {
        task.take(names).map_or(Ok(otherwise), |text| {
            self.truth(&text).map_err(|why| format!("{}: {why}", names.first().copied().unwrap_or_default()))
        })
    }

    /// Converts the steps of `list`.
    pub fn steps(&mut self, list: &Node) -> Vec<Step> {
        let Some(nodes) = list.list() else {
            self.refuse(&list.at, "steps", "é uma lista de passos");
            return Vec::new();
        };
        nodes.iter().flat_map(|node| self.step(node)).collect()
    }

    fn step(&mut self, node: &Node) -> Vec<Step> {
        let Some(entries) = node.map() else {
            self.refuse(&node.at, "steps", "um passo é um mapa, como script: ou task:");
            return Vec::new();
        };
        let Some(kind) = entries.iter().find(|entry| KINDS.contains(&entry.key.as_str())) else {
            let what = entries.first().map_or("steps", |entry| entry.key.as_str());
            self.refuse(&node.at, what, format!("não é um passo que se converta; há {}", KINDS.join(", ")));
            return Vec::new();
        };
        let Some(text) = kind.value.text().map(str::to_owned) else {
            self.refuse(&kind.at, &kind.key, "o valor é um texto");
            return Vec::new();
        };
        let what = if kind.key == "task" { text.clone() } else { kind.key.clone() };
        // The short forms are what Azure says they are: a task with inputs.
        let (id, first) = match kind.key.as_str() {
            "script" => ("CmdLine@2", vec![("script", text.as_str())]),
            "bash" => ("Bash@3", vec![("targetType", "inline"), ("script", text.as_str())]),
            "pwsh" => {
                ("PowerShell@2", vec![("targetType", "inline"), ("script", text.as_str()), ("pwsh", "true")])
            }
            "powershell" => ("PowerShell@2", vec![("targetType", "inline"), ("script", text.as_str())]),
            "publish" => ("PublishPipelineArtifact@1", vec![("targetPath", text.as_str())]),
            "checkout" => ("checkout", vec![("checkout", text.as_str())]),
            "download" => ("download", vec![("download", text.as_str())]),
            _ => (text.as_str(), Vec::new()),
        };
        let mut inputs: Vec<Input> = first
            .into_iter()
            .map(|(name, value)| Input {
                name: name.to_owned(),
                value: value.to_owned(),
                at: kind.at.clone(),
            })
            .collect();
        let others =
            entries.iter().filter(|entry| entry.key != kind.key && !COMMON.contains(&entry.key.as_str()));
        for entry in others {
            let given = if kind.key == "task" && entry.key == "inputs" {
                if entry.value.is_empty() {
                    continue;
                }
                entry.value.map()
            } else if kind.key == "task" {
                None
            } else {
                Some(std::slice::from_ref(entry))
            };
            let Some(given) = given else {
                self.refuse(&entry.at, &entry.key, format!("{what} não tem esta chave aqui"));
                continue;
            };
            for input in given {
                match input.value.text() {
                    Some(value) => {
                        inputs.push(Input {
                            name: input.key.clone(),
                            value: value.to_owned(),
                            at: input.at.clone(),
                        });
                    }
                    None if input.value.is_empty() => {}
                    None => self.refuse(&input.at, &input.key, format!("em {what}, o valor é um texto")),
                }
            }
        }
        let display = node.get("displayName").and_then(Node::text).map(|name| self.names.fill(name));
        let display = display.filter(|name| !name.trim().is_empty());
        let Some(common) = self.common(node, &what) else { return Vec::new() };
        let mut task = Task { at: kind.at.clone(), what, display, inputs };
        match self.task(id, &mut task) {
            Ok(steps) => {
                for input in std::mem::take(&mut task.inputs) {
                    if !input.value.trim().is_empty() {
                        self.refuse(
                            &input.at,
                            &input.name,
                            format!("{} não tem esta entrada aqui", task.what),
                        );
                    }
                }
                let many = steps.len() > 1;
                steps
                    .into_iter()
                    .enumerate()
                    .filter_map(|(at, step)| self.finish(step, at, many, &task, &common))
                    .collect()
            }
            Err(why) => {
                self.refuse(&task.at, &task.what, why);
                Vec::new()
            }
        }
    }

    /// What the step `node` has besides what it does; `None` when it does not run.
    fn common(&mut self, node: &Node, what: &str) -> Option<Common> {
        let text = |key: &str| node.get(key).and_then(Node::text).map(str::to_owned);
        let at = |key: &str| node.get(key).map_or_else(|| node.at.clone(), |value| value.at.clone());
        let mut flags = [true, false];
        for (key, flag) in ["enabled", "continueOnError"].into_iter().zip(&mut flags) {
            match text(key).map(|text| self.truth(&text)) {
                Some(Ok(value)) => *flag = value,
                Some(Err(why)) => self.refuse(&at(key), key, why),
                None => {}
            }
        }
        let [enabled, go_on] = flags;
        if !enabled {
            self.ignored(&node.at, what, "está com enabled: false");
            return None;
        }
        let mut result = Outcome::Success;
        if let Some(condition) = text("condition") {
            result = self.condition(&at("condition"), &condition, what, true)?;
        }
        let mut env = Vec::new();
        for entry in node.get("env").and_then(Node::map).unwrap_or_default() {
            match entry.value.text() {
                Some(value) if is_name(&entry.key) => env.push((entry.key.clone(), value.to_owned())),
                None if entry.value.is_empty() && is_name(&entry.key) => {
                    env.push((entry.key.clone(), String::new()))
                }
                _ => self.refuse(&entry.at, &entry.key, "uma variável tem letras, números e _, e um texto"),
            }
        }
        Some(Common {
            reference: text("name"),
            result,
            env,
            timeout: self.minutes(text("timeoutInMinutes"), &at("timeoutInMinutes")),
            retry: text("retryCountOnTaskFailure")
                .and_then(|text| self.number(&text, &at("retryCountOnTaskFailure"))),
            go_on,
        })
    }

    /// The outcome the condition waits for; `None` when it never holds, or is not converted.
    pub fn condition(&mut self, at: &At, condition: &str, what: &str, whole: bool) -> Option<Outcome> {
        match decide(condition, &self.names, whole) {
            Err(why) => {
                self.refuse(at, "condition", why);
                None
            }
            Ok(read) => {
                if let Some(branch) = self.shared.decided_for.clone().filter(|_| read.branch) {
                    self.warn(
                        at,
                        "condition",
                        format!("foi decidida para {branch}; em outra, converta de novo"),
                    );
                }
                if read.outcome().is_none() {
                    self.ignored(at, what, format!("a condição não vale aqui: {}", crate::short(condition)));
                }
                read.outcome()
            }
        }
    }

    fn number(&mut self, text: &str, at: &At) -> Option<u64> {
        match self.names.decided(text).map(|text| text.trim().parse::<u64>()) {
            Ok(Ok(0)) => None,
            Ok(Ok(number)) => Some(number),
            Ok(Err(_)) => {
                self.refuse(at, crate::short(text).as_str(), "não é um número");
                None
            }
            Err(why) => {
                self.refuse(at, crate::short(text).as_str(), why);
                None
            }
        }
    }

    /// `timeoutInMinutes` as a duration; zero is no limit.
    pub fn minutes(&mut self, text: Option<String>, at: &At) -> Option<String> {
        self.number(&text?, at).map(|minutes| format!("{minutes}m"))
    }

    /// Gives `step` what the whole step of the pipeline has, and looks at the variables it names.
    fn finish(
        &mut self,
        mut step: Step,
        at: usize,
        many: bool,
        task: &Task,
        common: &Common,
    ) -> Option<Step> {
        step.name = match (&task.display, step.name.take()) {
            (Some(display), Some(part)) if many && at > 0 => Some(format!("{display}: {part}")),
            (Some(display), _) => Some(display.clone()),
            (None, name) => name,
        };
        step.result = common.result;
        step.env.extend(common.env.iter().cloned());
        step.timeout.clone_from(&common.timeout);
        step.retry = common.retry;
        let would_publish = matches!(&step.action, Action::Uses { uses, .. } if uses == WOULD_PUBLISH);
        let script = matches!(step.action, Action::Sh(_));
        if common.go_on && script {
            step.unstable = true;
        } else if common.go_on && !would_publish {
            self.refuse(&task.at, "continueOnError", "aqui só um script pode falhar sem falhar o build");
            return None;
        }
        let text = if let Action::Sh(text) = &step.action { text.clone() } else { String::new() };
        // What the program reads from the environment: an output of a step has another name there.
        let read = reads(&text);
        for name in &read {
            if let Some(output) =
                self.outputs.get(name).filter(|_| !step.env.iter().any(|(known, _)| known == name))
            {
                step.env.push((name.clone(), format!("$({output})")));
            }
        }
        each_text(&mut step, &mut |text| *text = self.rewritten(text));
        let mut named = Named::default();
        let mut texts = Vec::new();
        each_text(&mut step, &mut |text| texts.push(text.clone()));
        for text in &texts {
            self.look(text, 0, &mut named, &mut BTreeSet::new());
        }
        for name in read.iter().filter(|name| !step.env.iter().any(|(known, _)| known == *name)) {
            match self.names.get(name) {
                // Azure gives no secret to a program by itself.
                Some(Known::Text(_)) => self.look(&format!("$({name})"), 0, &mut named, &mut BTreeSet::new()),
                None if is_in_environment(name) => named.unknown.push(name.clone()),
                _ => {}
            }
        }
        if !self.usable(&step, &named, task, script) {
            return None;
        }
        step.credentials =
            named.secrets.into_iter().map(|(name, held)| (name, Credential::Value(held))).collect();
        if script && let Err(why) = self.commands(&text, task, common.reference.as_deref()) {
            self.refuse(&task.at, &task.what, why);
            return None;
        }
        Some(step)
    }

    /// Whether every variable `named` has a value here.
    fn usable(&mut self, step: &Step, named: &Named, task: &Task, script: bool) -> bool {
        let mut fine = true;
        for name in &named.hidden {
            let why = format!(
                "a credencial {name} está dentro de outra variável, e o nome tem hífen; use-a no passo"
            );
            self.refuse(&task.at, &task.what, why);
            fine = false;
        }
        if let Some(name) = named.secrets.keys().next() {
            let why = match (script, self.container) {
                (true, false) => None,
                (true, true) => Some("um passo num contêiner não recebe credencial do cofre"),
                (false, _) => Some("só um script recebe credencial do cofre"),
            };
            if let Some(why) = why {
                self.refuse(&task.at, &task.what, format!("{why}, e este usa {name}"));
                fine = false;
            }
        }
        for name in &named.unknown {
            match missing(name).or_else(|| is_in_environment(name).then(|| missing_in_environment(name))) {
                Some(why) => {
                    self.refuse(&task.at, &task.what, why);
                    fine = false;
                }
                None if !script => {
                    self.refuse(&task.at, &task.what, undefined(name));
                    fine = false;
                }
                // `$(date)` in a shell, and `$(Get-Date)` in PowerShell.
                None if PROGRAMS.contains(&name.as_str()) => {}
                None if matches!(step.shell.as_deref(), Some("pwsh" | "powershell"))
                    && name.contains('-') => {}
                None => {
                    if self.warned.insert(variable_name(name)) {
                        self.warn(&task.at, &task.what, undefined(name));
                    }
                }
            }
        }
        fine
    }

    /// `text` with what only Azure has a name for changed into what there is here.
    fn rewritten(&self, text: &str) -> String {
        let text = self.names.fill_with(text, &|name| {
            let name = variable_name(name);
            if let Some(output) = self.outputs.get(&name) {
                return Some(format!("$({output})"));
            }
            if let Some(value) = self.written.get(&name) {
                return Some(value.clone());
            }
            let secret = name.contains('-') && matches!(self.names.get(&name), Some(Known::Secret(_)));
            secret.then(|| format!("$({})", name.replace('-', "_")))
        });
        sources(&text)
    }

    /// Adds to `named` what `text` names, and what the values of it name.
    fn look(&mut self, text: &str, depth: usize, named: &mut Named, open: &mut BTreeSet<String>) {
        if depth >= FILL_DEPTH {
            return;
        }
        for name in macros(text) {
            let key = variable_name(name);
            if !open.insert(key.clone()) {
                continue;
            }
            match self.names.get(name).cloned() {
                Some(Known::Text(value)) => {
                    self.folders |= value.contains(AZURE);
                    if self.own.contains(&key) {
                        self.mentioned.insert(key);
                    }
                    self.look(&value, depth + 1, named, open);
                }
                Some(Known::Secret(_)) if key.contains('-') && depth > 0 => {
                    named.hidden.push(name.to_owned())
                }
                Some(Known::Secret(held)) => {
                    named.secrets.insert(key, held);
                }
                Some(Known::Running(_)) => {}
                None if OF_THE_BUILD.contains(&key.as_str()) => {}
                None => {
                    // A secret with a hyphen goes by another name.
                    match self.names.secret_as(&key) {
                        Some(held) => {
                            named.secrets.insert(key, held);
                        }
                        None => named.unknown.push(name.to_owned()),
                    }
                }
            }
        }
    }

    /// Looks at what a script asks of the agent (`##vso[…]`), and at what it sends out.
    fn commands(&mut self, script: &str, task: &Task, reference: Option<&str>) -> Result<(), String> {
        let found = script.lines().flat_map(|line| line.match_indices("##vso[").map(|(at, _)| &line[at..]));
        for command in found.filter_map(LogCommand::parse) {
            match command.name.as_str() {
                "task.setvariable" => self.sets(&command, task, reference)?,
                "task.setsecret" | "task.logissue" => {}
                "task.setprogress"
                | "task.logdetail"
                | "build.addbuildtag"
                | "build.updatebuildnumber"
                | "task.uploadsummary"
                | "task.addattachment" => {
                    self.warn(&task.at, &task.what, format!("{} não faz nada aqui", command.name));
                }
                other => return Err(format!("o comando {other} do agente não tem correspondente")),
            }
        }
        if !self.shared.settings.publish
            && let Some(program) = publishes(script)
        {
            let why = format!(
                "o script roda {program} também na simulação: ponha-o atrás de uma condição, se ele publica"
            );
            self.warn(&task.at, &task.what, why);
        }
        Ok(())
    }

    /// A step gives a variable its value.
    fn sets(&mut self, command: &LogCommand, task: &Task, reference: Option<&str>) -> Result<(), String> {
        let name = command.property("variable").unwrap_or_default();
        if name.is_empty() || name.contains(['$', '%', '{', '`']) {
            self.warn(
                &task.at,
                &task.what,
                "o script escolhe o nome da variável que muda; confira quem a usa",
            );
            return Ok(());
        }
        let key = variable_name(name);
        if self.written.contains_key(&key) {
            return Err(format!(
                "um passo muda {name}, e uma variável com hífen só muda de valor quando é do arquivo todo"
            ));
        }
        let output = command.is("isoutput");
        if output && let Some(reference) = reference {
            let held = self.outputs.insert(variable_name(&format!("{reference}.{name}")), name.to_owned());
            let another = self.outputs.iter().filter(|(_, known)| variable_name(known) == key).count();
            if held.is_none() && another > 1 {
                return Err(format!(
                    "dois passos do job dão a saída {name}, e aqui a última valeria para os dois"
                ));
            }
        }
        self.names.give(name, Known::Running("um passo dá o valor".to_owned()));
        Ok(())
    }
}

/// Why a variable the environment of an agent of Azure has is not here.
fn missing_in_environment(name: &str) -> String {
    format!(
        "a variável {name} só o Azure dá; se o valor puder ser fixo, diga em azure.variaveis, nos ajustes do job"
    )
}

/// Gives each text of `step` the variables fill to `change`.
fn each_text(step: &mut Step, change: &mut dyn FnMut(&mut String)) {
    fn within(value: &mut Json, change: &mut dyn FnMut(&mut String)) {
        match value {
            Json::String(text) => change(text),
            Json::Array(items) => items.iter_mut().for_each(|item| within(item, change)),
            Json::Object(fields) => fields.values_mut().for_each(|field| within(field, change)),
            _ => {}
        }
    }
    match &mut step.action {
        Action::Sh(script) => change(script),
        Action::Uses { with, .. } => with.values_mut().for_each(|value| within(value, change)),
    }
    step.env.iter_mut().for_each(|(_, value)| change(value));
    if let Some(dir) = &mut step.dir {
        change(dir);
    }
}

/// `$(Pipeline.Workspace)/s` is where Azure puts the repository: here, the folder of the build.
fn sources(text: &str) -> String {
    let mut out = text.to_owned();
    for folder in ["$(pipeline.workspace)/s", "$(agent.builddirectory)/s"] {
        let mut from = 0;
        while let Some(at) = out[from..].to_ascii_lowercase().find(folder) {
            let (start, end) = (from + at, from + at + folder.len());
            if out[end..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')) {
                from = end;
            } else {
                out.replace_range(start..end, "$(WORKSPACE)");
                from = start;
            }
        }
    }
    out
}

/// The first program `script` runs that sends something out.
fn publishes(script: &str) -> Option<&'static str> {
    let commands = script.split(['\n', ';', '|', '&', '(', '`']);
    commands.into_iter().find_map(|command| {
        let mut words = command.split_whitespace().map(|word| word.trim_matches(['"', '\'']));
        let program = words
            .find(|word| !matches!(*word, "sudo" | "then" | "do" | "else" | "if" | "!" | "exec" | "time"))?;
        let (program, verbs) = PUBLISHERS.iter().find(|(known, _)| *known == program)?;
        (verbs.is_empty() || words.any(|word| verbs.contains(&word))).then_some(*program)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_the_repository_is_the_one_of_the_build() {
        assert_eq!(sources("$(Pipeline.Workspace)/s/app"), "$(WORKSPACE)/app");
        assert_eq!(sources("cd $(Agent.BuildDirectory)/s"), "cd $(WORKSPACE)");
        assert_eq!(sources("$(Pipeline.Workspace)/site"), "$(Pipeline.Workspace)/site");
        assert_eq!(
            sources("$(pipeline.workspace)/site $(pipeline.workspace)/s"),
            "$(pipeline.workspace)/site $(WORKSPACE)"
        );
    }

    #[test]
    fn a_script_that_sends_something_out_is_seen() {
        assert_eq!(publishes("cargo test\nsudo docker push casa/site:1"), Some("docker"));
        assert_eq!(publishes("if az webapp up; then echo; fi"), Some("az"));
        assert_eq!(publishes("kubectl -n casa set image x"), Some("kubectl"));
        assert_eq!(publishes("git status && echo push && docker build ."), None);
    }
}
