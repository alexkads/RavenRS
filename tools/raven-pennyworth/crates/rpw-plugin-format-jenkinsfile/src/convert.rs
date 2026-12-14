//! From the tree of a declarative `Jenkinsfile` to the text of a `.rpw.toml`.
//!
//! Every part of the file has one of three ends, and none is guessed:
//! - **converted** into the TOML;
//! - **ignored**, with why: Raven Pennyworth already does it alone (`checkout scm`, `cleanWs()`), or it
//!   belongs elsewhere (`triggers` are set on the job);
//! - **not converted**, with its line and why: Groovy code, credentials bound by hand, steps with
//!   no counterpart. The TOML is still written for the rest.
//!
//! Some parts are converted with a difference worth saying (a `timeout` of a stage becomes the
//! limit of each of its steps); they are converted and noted as a **warning**.

use std::fmt::Write as _;

use rpw_plugin_format_toml::convert::{
    Container, Conversion, Credential, Draft, Note, NoteKind, Parameter, Stage, Step, is_name, quoted, short,
};
use serde_json::Value as Json;

use crate::groovy::{self, Arg, At, Part, Stmt, Value};

/// What a block around steps gives them: `dir`, `timeout`, `retry`.
#[derive(Clone, Default)]
struct Around {
    dir: Vec<String>,
    timeout: Option<String>,
    retry: Option<u64>,
    /// What a `withCredentials` around the steps binds (#922).
    credentials: Vec<(String, Credential)>,
}

struct Converter {
    out: Draft,
    /// The image of the `agent` of the pipeline: the one of each stage without its own.
    container: Option<Container>,
    notes: Vec<Note>,
}

impl Converter {
    fn note(&mut self, kind: NoteKind, at: At, what: impl Into<String>, why: impl Into<String>) {
        self.notes.push(Note { kind, line: at.line, column: at.column, what: what.into(), why: why.into() });
    }

    fn pending(&mut self, at: At, what: impl Into<String>, why: impl Into<String>) {
        self.note(NoteKind::NotConverted, at, what, why);
    }

    fn unknown(&mut self, stmt: &Stmt, place: &str) {
        self.pending(stmt.at, shown(stmt), format!("{place} não tem {} no Raven Pennyworth", stmt.name));
    }

    fn pipeline(&mut self, pipeline: &Stmt) {
        for stmt in pipeline.body() {
            match stmt.name.as_str() {
                "agent" => self.agent(stmt),
                "environment" => self.environment(stmt),
                "parameters" => self.parameters(stmt),
                "options" => self.options(stmt, None),
                "triggers" => {
                    for trigger in stmt.body() {
                        let value =
                            trigger.positional().next().and_then(|a| a.value.text()).unwrap_or_default();
                        let how = match trigger.name.as_str() {
                            "cron" => format!("ponha cron = {value:?} no job (plugin cron)"),
                            "pollSCM" => format!("ponha poll = {value:?} no job (plugin cron)"),
                            _ => "os gatilhos ficam no job, não no pipeline".to_owned(),
                        };
                        self.note(NoteKind::Ignored, trigger.at, shown(trigger), how);
                    }
                }
                "stages" => {
                    for stage in stmt.body() {
                        if stage.name == "stage" {
                            if let Some(stage) = self.stage(stage) {
                                self.out.stages.push(stage);
                            }
                        } else {
                            self.unknown(stage, "stages");
                        }
                    }
                }
                "post" => self.post(stmt),
                "tools" => self.pending(
                    stmt.at,
                    "tools { }",
                    "o Raven Pennyworth não instala ferramentas; use um container",
                ),
                "libraries" => {
                    self.pending(stmt.at, "libraries { }", "bibliotecas compartilhadas são código Groovy")
                }
                _ => self.unknown(stmt, "o pipeline"),
            }
        }
    }

    fn agent(&mut self, stmt: &Stmt) {
        if let Some(arg) = stmt.positional().next() {
            match &arg.value {
                Value::Path(word) if word == "any" || word == "none" => {}
                _ => self.pending(stmt.at, shown(stmt), "agent diz any, none ou um bloco"),
            }
            return;
        }
        for kind in stmt.body() {
            match kind.name.as_str() {
                "label" => match kind.positional().next().and_then(|a| a.value.text()) {
                    Some(label) => self.out.label = Some(label),
                    None => self.pending(kind.at, shown(kind), "o rótulo tem que ser um texto"),
                },
                "node" => {
                    for inner in kind.body() {
                        match (inner.name.as_str(), inner.positional().next().and_then(|a| a.value.text())) {
                            ("label", Some(label)) => self.out.label = Some(label),
                            _ => self.unknown(inner, "agent { node }"),
                        }
                    }
                }
                "docker" => {
                    if let Some(container) = self.docker(kind) {
                        self.container = Some(container);
                    }
                }
                _ => self.pending(
                    kind.at,
                    shown(kind),
                    "o agente do Raven Pennyworth é any, um rótulo ou uma imagem docker",
                ),
            }
        }
    }

    /// `docker 'img'` or `docker { image 'img'; args '…' }`.
    fn docker(&mut self, stmt: &Stmt) -> Option<Container> {
        if let Some(image) = stmt.positional().next().and_then(|a| a.value.text()) {
            return Some(Container { image, ..Container::default() });
        }
        let mut container = Container::default();
        for field in stmt.body() {
            let text = field.positional().next().and_then(|a| a.value.text());
            match (field.name.as_str(), text) {
                ("image", Some(image)) => container.image = image,
                ("args", Some(args)) => container.args = Some(args),
                ("reuseNode", _) => self.note(
                    NoteKind::Ignored,
                    field.at,
                    shown(field),
                    "o container já roda na pasta do build",
                ),
                _ => self.unknown(field, "docker"),
            }
        }
        if container.image.is_empty() {
            self.pending(stmt.at, "docker", "falta a imagem (image)");
            return None;
        }
        Some(container)
    }

    fn environment(&mut self, stmt: &Stmt) {
        for entry in stmt.body() {
            match &entry.assigned {
                Some(Value::Str(text)) => match text.plain() {
                    Some(value) => self.out.environment.push((entry.name.clone(), value)),
                    None => self.pending(
                        entry.at,
                        format!("{} = \"…${{…}}\"", entry.name),
                        "o valor usa interpolação do Groovy; escreva o valor pronto",
                    ),
                },
                Some(Value::Number(number)) => {
                    self.out.environment.push((entry.name.clone(), number.clone()))
                }
                Some(Value::Call(call)) if call.name == "credentials" => self.pending(
                    entry.at,
                    format!("{} = credentials(…)", entry.name),
                    "credenciais no ambiente: cadastre no cofre (rpw credencial) e leia no passo",
                ),
                _ => self.pending(entry.at, shown(entry), "environment só aceita NOME = 'texto'"),
            }
        }
    }

    fn parameters(&mut self, stmt: &Stmt) {
        for parameter in stmt.body() {
            let kind = match parameter.name.as_str() {
                "booleanParam" => "bool",
                "string" | "text" => "text",
                "choice" => "choice",
                _ => {
                    self.unknown(parameter, "parameters");
                    continue;
                }
            };
            let Some(name) = parameter.named("name").and_then(|a| a.value.text()) else {
                self.pending(parameter.at, shown(parameter), "o parâmetro precisa de name");
                continue;
            };
            let default = parameter.named("defaultValue").and_then(|arg| match &arg.value {
                Value::Bool(b) => Some(Json::Bool(*b)),
                value => value.text().map(Json::String),
            });
            let choices = match parameter.named("choices").map(|a| &a.value) {
                Some(Value::List(items)) => items.iter().filter_map(Value::text).collect(),
                Some(value) => {
                    value.text().map(|t| t.lines().map(str::to_owned).collect()).unwrap_or_default()
                }
                None => Vec::new(),
            };
            for arg in &parameter.args {
                if let Some(other) = arg.name.as_deref()
                    && !["name", "defaultValue", "description", "choices", "trim"].contains(&other)
                {
                    self.pending(
                        arg.at,
                        format!("{}: {other}", parameter.name),
                        "o parâmetro não tem essa opção",
                    );
                }
            }
            self.out.parameters.push(Parameter {
                name,
                kind,
                default,
                description: parameter.named("description").and_then(|a| a.value.text()),
                choices,
            });
        }
    }

    /// The `options` of the pipeline (`stage` none) or of a stage.
    fn options(&mut self, stmt: &Stmt, mut stage: Option<&mut Stage>) {
        for option in stmt.body() {
            match option.name.as_str() {
                "timeout" => match self.duration(option) {
                    Some(limit) => match stage.as_deref_mut() {
                        Some(stage) => {
                            self.note(
                                NoteKind::Warning,
                                option.at,
                                shown(option),
                                "o limite vale para cada passo do estágio, não para o estágio inteiro",
                            );
                            stage.timeout = Some(limit);
                        }
                        None => self.out.timeout = Some(limit),
                    },
                    None => self.pending(option.at, shown(option), "não entendi a duração"),
                },
                "buildDiscarder" => self.discarder(option),
                "retry" if stage.is_some() => {
                    match option.positional().next().and_then(|a| a.value.text()).and_then(|t| t.parse::<u64>().ok()) {
                        Some(times) => {
                            self.note(
                                NoteKind::Warning,
                                option.at,
                                shown(option),
                                "cada passo é tentado de novo, não o estágio inteiro",
                            );
                            if let Some(stage) = stage.as_deref_mut() {
                                stage.retry = times.checked_sub(1).filter(|n| *n > 0);
                            }
                        }
                        None => self.pending(option.at, shown(option), "retry precisa de um número"),
                    }
                }
                "lock" if stage.is_some() => match lock_name(option) {
                    Some(name) => {
                        if let Some(stage) = stage.as_deref_mut() {
                            stage.lock = Some(name);
                        }
                    }
                    None => self.pending(option.at, shown(option), "lock precisa do nome da trava"),
                },
                "timestamps" => {
                    self.note(NoteKind::Ignored, option.at, shown(option), "o log já guarda a hora de cada linha");
                }
                "ansiColor" => {
                    self.note(NoteKind::Ignored, option.at, shown(option), "o visualizador de log já mostra as cores");
                }
                "disableConcurrentBuilds" => self.pending(
                    option.at,
                    shown(option),
                    "o Raven Pennyworth não limita os builds de um job; use lock nos estágios que não podem correr juntos",
                ),
                "skipDefaultCheckout" => {
                    self.pending(option.at, shown(option), "o núcleo sempre busca o código antes dos passos");
                }
                _ => self.unknown(option, "options"),
            }
        }
    }

    fn discarder(&mut self, option: &Stmt) {
        let rotator = option.positional().next().and_then(|arg| match &arg.value {
            Value::Call(call) if call.name == "logRotator" => Some(call.as_ref().clone()),
            _ => None,
        });
        let Some(rotator) = rotator else {
            self.pending(option.at, shown(option), "buildDiscarder só é convertido com logRotator");
            return;
        };
        for arg in &rotator.args {
            match arg.name.as_deref() {
                Some("numToKeepStr" | "numToKeep") => {
                    match arg.value.text().and_then(|t| t.parse::<u64>().ok()) {
                        Some(keep) => self.out.keep = Some(keep),
                        None => self.pending(arg.at, "numToKeepStr", "tem que ser um número"),
                    }
                }
                // The job keeps builds for days too: it goes there, as the triggers do.
                Some(days @ ("daysToKeepStr" | "daysToKeep")) => {
                    if let Some(text) = arg.value.text().filter(|t| !t.is_empty() && t != "-1") {
                        match text.parse::<u64>() {
                            Ok(days_n) => self.note(
                                NoteKind::Ignored,
                                arg.at,
                                format!("logRotator: {days}"),
                                format!("ponha keep_days = {days_n} no job: o pipeline só guarda o keep"),
                            ),
                            Err(_) => self.pending(arg.at, days, "tem que ser um número"),
                        }
                    }
                }
                Some(other) => {
                    let empty = arg.value.text().is_some_and(|t| t.is_empty() || t == "-1");
                    if !empty {
                        self.pending(
                            arg.at,
                            format!("logRotator: {other}"),
                            "o .rpw.toml só guarda quantos builds ficam (keep)",
                        );
                    }
                }
                None => self.pending(arg.at, "logRotator", "diga os argumentos pelo nome"),
            }
        }
    }

    /// `timeout(time: 30, unit: 'MINUTES')` or `timeout(30)` as `30m`.
    fn duration(&self, stmt: &Stmt) -> Option<String> {
        let time = stmt
            .named("time")
            .or_else(|| stmt.positional().next())
            .and_then(|a| a.value.text())
            .and_then(|t| t.parse::<u64>().ok())?;
        let unit = stmt.named("unit").map_or(Some("MINUTES".to_owned()), |a| match &a.value {
            Value::Path(path) => path.rsplit('.').next().map(str::to_owned),
            value => value.text(),
        })?;
        Some(match unit.as_str() {
            "MILLISECONDS" => format!("{time}ms"),
            "SECONDS" => format!("{time}s"),
            "MINUTES" => format!("{time}m"),
            "HOURS" => format!("{time}h"),
            "DAYS" => format!("{}h", time * 24),
            _ => return None,
        })
    }

    fn stage(&mut self, stmt: &Stmt) -> Option<Stage> {
        let Some(name) = stmt.positional().next().and_then(|a| a.value.text()) else {
            self.pending(stmt.at, "stage", "o estágio precisa de um nome em texto");
            return None;
        };
        // In a Jenkinsfile the other branches end unless it says `failFast true`.
        let mut stage = Stage { name: name.clone(), others_end: true, ..Stage::default() };
        for part in stmt.body() {
            match part.name.as_str() {
                "steps" => stage.steps = self.steps(part.body(), &Around::default(), &name),
                "parallel" => {
                    for branch in part.body() {
                        if branch.name != "stage" {
                            self.unknown(branch, "parallel");
                            continue;
                        }
                        let Some(label) = branch.positional().next().and_then(|a| a.value.text()) else {
                            self.pending(branch.at, "stage", "o ramo precisa de um nome em texto");
                            continue;
                        };
                        let mut steps = Vec::new();
                        for inner in branch.body() {
                            match inner.name.as_str() {
                                "steps" => steps = self.steps(inner.body(), &Around::default(), &label),
                                _ => self.pending(
                                    inner.at,
                                    shown(inner),
                                    "um ramo de parallel só converte steps",
                                ),
                            }
                        }
                        stage.parallel.push((label, steps));
                    }
                }
                "when" => self.when(part, &mut stage),
                "options" => self.options(part, Some(&mut stage)),
                "agent" => {
                    for kind in part.body() {
                        match kind.name.as_str() {
                            "docker" => stage.container = self.docker(kind),
                            _ => self.pending(
                                kind.at,
                                shown(kind),
                                "por estágio, o Raven Pennyworth só troca a imagem (docker); o agente é do build todo",
                            ),
                        }
                    }
                    if let Some(arg) = part.positional().next()
                        && matches!(&arg.value, Value::Path(word) if word == "any")
                    {
                        self.note(
                            NoteKind::Ignored,
                            part.at,
                            "agent any",
                            "o estágio roda no agente do build",
                        );
                    }
                }
                "failFast" => {
                    stage.others_end =
                        part.positional().next().and_then(|a| a.value.text()).as_deref() != Some("true");
                }
                "environment" => self.pending(
                    part.at,
                    "environment { }",
                    "o ambiente por estágio não existe; ponha no do pipeline",
                ),
                "input" => {
                    self.pending(part.at, "input { }", "o Raven Pennyworth não para o build esperando alguém")
                }
                "post" => {
                    self.pending(part.at, "post { }", "o post por estágio não existe; use o do pipeline")
                }
                "stages" => self.pending(part.at, "stages { }", "estágios dentro de estágio não existem"),
                "tools" => self.pending(
                    part.at,
                    "tools { }",
                    "o Raven Pennyworth não instala ferramentas; use um container",
                ),
                _ => self.unknown(part, "o estágio"),
            }
        }
        if stage.steps.is_empty() && stage.parallel.is_empty() {
            self.pending(stmt.at, format!("stage('{name}')"), "o estágio ficou sem nenhum passo convertido");
            return None;
        }
        Some(stage)
    }

    fn when(&mut self, when: &Stmt, stage: &mut Stage) {
        for condition in when.body() {
            match condition.name.as_str() {
                "branch" => match condition.positional().next().and_then(|a| a.value.text()) {
                    Some(pattern) if condition.args.len() == 1 => stage.branches.push(pattern),
                    _ => self.pending(
                        condition.at,
                        shown(condition),
                        "branch só é convertido com o padrão em texto",
                    ),
                },
                "changeRequest" if condition.args.is_empty() => stage.pull_request = Some(true),
                "expression" => {
                    let source = condition.block.as_ref().and_then(|b| b.source.clone()).unwrap_or_default();
                    let text = source.strip_prefix("return").unwrap_or(&source).trim();
                    match text.strip_prefix("params.").filter(|name| is_name(name)) {
                        Some(name) => stage.parameter = Some(name.to_owned()),
                        None => self.pending(
                            condition.at,
                            format!("expression {{ {text} }}"),
                            "só é convertido expression { params.NOME }; o resto é código Groovy",
                        ),
                    }
                }
                "beforeAgent" | "beforeInput" | "beforeOptions" => {
                    self.note(
                        NoteKind::Ignored,
                        condition.at,
                        shown(condition),
                        "o when é decidido antes de tudo",
                    );
                }
                _ => self.pending(
                    condition.at,
                    shown(condition),
                    "o when converte branch, changeRequest() e expression { params.NOME }",
                ),
            }
        }
    }

    fn post(&mut self, stmt: &Stmt) {
        for condition in stmt.body() {
            let when = match condition.name.as_str() {
                "always" => "always",
                "success" => "success",
                "failure" => "failure",
                // Jenkins runs `cleanup` after the other conditions, whatever the result: the
                // `always` of Raven Pennyworth, where its steps go after those of `always`.
                "cleanup" => "always",
                _ => {
                    self.pending(
                        condition.at,
                        format!("post {{ {} }}", condition.name),
                        "o post converte always, success, failure e cleanup",
                    );
                    continue;
                }
            };
            let publishers = (self.out.artifacts.len(), self.out.junit.len());
            let steps = self.steps(condition.body(), &Around::default(), &format!("post {}", condition.name));
            if condition.name == "cleanup" && !steps.is_empty() {
                self.note(
                    NoteKind::Warning,
                    condition.at,
                    "post { cleanup }",
                    "virou always: roda em todo build, depois dos passos do always",
                );
            }
            if when != "always" && publishers != (self.out.artifacts.len(), self.out.junit.len()) {
                self.note(
                    NoteKind::Warning,
                    condition.at,
                    format!("post {{ {when} {{ junit / archiveArtifacts }} }}"),
                    "os publicadores rodam em todo build, com qualquer resultado",
                );
            }
            if !steps.is_empty() {
                // One key per condition: a second `always =` would be a TOML that does not read.
                match self.out.post.iter_mut().find(|(have, _)| *have == when) {
                    Some((_, have)) => have.extend(steps),
                    None => self.out.post.push((when, steps)),
                }
            }
        }
    }

    /// The steps of `body`, inside `around`.
    fn steps(&mut self, body: &[Stmt], around: &Around, place: &str) -> Vec<Step> {
        let mut steps = Vec::new();
        for stmt in body {
            match stmt.name.as_str() {
                "sh" => {
                    if let Some(step) = self.sh(stmt, around) {
                        steps.push(step);
                    }
                }
                "echo" => match stmt.positional().next().map(|a| self.shell_text(a)) {
                    Some(Some(text)) => steps.push(command(around, &format!("echo {}", quoted(&text)))),
                    Some(None) => {}
                    None => self.pending(stmt.at, "echo", "echo precisa de um texto"),
                },
                "dir" => match stmt.positional().next().and_then(|a| a.value.text()) {
                    Some(dir) => {
                        let mut inner = around.clone();
                        inner.dir.push(dir);
                        steps.extend(self.steps(stmt.body(), &inner, place));
                    }
                    None => self.pending(stmt.at, shown(stmt), "dir precisa da pasta em texto"),
                },
                "timeout" => match self.duration(stmt) {
                    Some(limit) => {
                        let mut inner = around.clone();
                        inner.timeout = Some(limit);
                        steps.extend(self.steps(stmt.body(), &inner, place));
                    }
                    None => self.pending(stmt.at, shown(stmt), "não entendi a duração"),
                },
                "retry" => {
                    match stmt
                        .positional()
                        .next()
                        .and_then(|a| a.value.text())
                        .and_then(|t| t.parse::<u64>().ok())
                    {
                        Some(times) => {
                            let inner_steps = stmt.body().len();
                            let mut inner = around.clone();
                            inner.retry = times.checked_sub(1).filter(|n| *n > 0);
                            if inner_steps > 1 {
                                self.note(
                                    NoteKind::Warning,
                                    stmt.at,
                                    shown(stmt),
                                    "cada passo é tentado de novo, não o bloco inteiro",
                                );
                            }
                            steps.extend(self.steps(stmt.body(), &inner, place));
                        }
                        None => self.pending(stmt.at, shown(stmt), "retry precisa de um número"),
                    }
                }
                "archiveArtifacts" => {
                    if let Some(paths) = self.paths(stmt, "artifacts", &["fingerprint"]) {
                        self.out.artifacts.extend(paths);
                    }
                }
                "junit" => {
                    if let Some(paths) = self.paths(stmt, "testResults", &["skipPublishingChecks"]) {
                        self.out.junit.extend(paths);
                    }
                }
                "checkout" => {
                    if matches!(stmt.positional().next().map(|a| &a.value), Some(Value::Path(p)) if p == "scm")
                    {
                        self.note(
                            NoteKind::Ignored,
                            stmt.at,
                            "checkout scm",
                            "o núcleo busca o código antes dos passos",
                        );
                    } else {
                        self.pending(
                            stmt.at,
                            shown(stmt),
                            "só checkout scm é convertido; outro repositório vai num sh com git",
                        );
                    }
                }
                "cleanWs" | "deleteDir" => self.note(
                    NoteKind::Ignored,
                    stmt.at,
                    shown(stmt),
                    "o plugin workspace-cleanup apaga a pasta do build no fim",
                ),
                "script" => self.pending(stmt.at, "script { }", "é código Groovy; reescreva como sh"),
                "withCredentials" => {
                    if let Some(bindings) = self.bindings(stmt) {
                        let names: Vec<String> = bindings
                            .iter()
                            .map(|(_, credential)| credential.name().to_owned())
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect();
                        self.note(
                            NoteKind::Warning,
                            stmt.at,
                            "withCredentials",
                            format!(
                                "convertido em credentials nos passos; tem que existir no cofre: {} (rpw credencial criar)",
                                names.join(", ")
                            ),
                        );
                        let mut inner = around.clone();
                        inner.credentials.extend(bindings);
                        steps.extend(self.steps(stmt.body(), &inner, place));
                    }
                }
                "bat" | "powershell" | "pwsh" => self.pending(
                    stmt.at,
                    stmt.name.clone(),
                    "escreva o comando como sh: no Windows, o passo sh roda no cmd",
                ),
                _ => self.pending(
                    stmt.at,
                    shown(stmt),
                    format!("o passo {} não tem equivalente no Raven Pennyworth ({place})", stmt.name),
                ),
            }
        }
        steps
    }

    /// What `withCredentials([string(...), usernamePassword(...), file(...)])` binds, by variable,
    /// each as the credential it is; `None`, with the part noted, when one cannot be.
    fn bindings(&mut self, stmt: &Stmt) -> Option<Vec<(String, Credential)>> {
        let list = match stmt.positional().next().map(|arg| &arg.value) {
            Some(Value::List(items)) => items.clone(),
            Some(Value::Call(one)) => vec![Value::Call(one.clone())],
            _ => {
                self.pending(stmt.at, "withCredentials", "withCredentials precisa da lista de credenciais");
                return None;
            }
        };
        let mut out = Vec::new();
        for item in &list {
            let Value::Call(call) = item else {
                self.pending(stmt.at, "withCredentials", "cada credencial é uma chamada, como string(...)");
                return None;
            };
            let text = |name: &str| call.named(name).and_then(|arg| arg.value.text());
            let Some(id) = text("credentialsId") else {
                self.pending(call.at, shown(call), "falta credentialsId, em texto");
                return None;
            };
            let missing = |converter: &mut Self, field: &str| {
                converter.pending(call.at, shown(call), format!("falta {field}, em texto"));
            };
            match call.name.as_str() {
                "string" | "usernameColonPassword" => match text("variable") {
                    Some(variable) => out.push((variable, Credential::Value(id))),
                    None => {
                        missing(self, "variable");
                        return None;
                    }
                },
                "file" => match text("variable") {
                    Some(variable) => out.push((variable, Credential::File(id))),
                    None => {
                        missing(self, "variable");
                        return None;
                    }
                },
                "usernamePassword" => match (text("usernameVariable"), text("passwordVariable")) {
                    (Some(user), Some(password)) => {
                        out.push((user, Credential::Value(format!("{id}:user"))));
                        out.push((password, Credential::Value(format!("{id}:password"))));
                    }
                    _ => {
                        missing(self, "usernameVariable e passwordVariable");
                        return None;
                    }
                },
                "sshUserPrivateKey" => match text("keyFileVariable") {
                    Some(key) => {
                        out.push((key, Credential::File(id.clone())));
                        if let Some(passphrase) = text("passphraseVariable") {
                            out.push((passphrase, Credential::Value(format!("{id}:passphrase"))));
                        }
                        if call.named("usernameVariable").is_some() {
                            self.note(
                                NoteKind::Warning,
                                call.at,
                                shown(call),
                                "a chave SSH do cofre não tem usuário: ponha-o no comando",
                            );
                        }
                    }
                    None => {
                        missing(self, "keyFileVariable");
                        return None;
                    }
                },
                other => {
                    self.pending(
                        call.at,
                        shown(call),
                        format!("{other} não tem equivalente: use string, usernamePassword, file ou sshUserPrivateKey"),
                    );
                    return None;
                }
            }
        }
        Some(out)
    }

    fn sh(&mut self, stmt: &Stmt, around: &Around) -> Option<Step> {
        let script = stmt.named("script").or_else(|| stmt.positional().next());
        let Some(script) = script else {
            self.pending(stmt.at, "sh", "sh precisa do comando");
            return None;
        };
        for arg in &stmt.args {
            if let Some(other) = arg.name.as_deref()
                && !["script", "label"].contains(&other)
            {
                self.pending(
                    arg.at,
                    format!("sh {other}:"),
                    "o Raven Pennyworth não devolve a saída do sh para o pipeline",
                );
                return None;
            }
        }
        let text = self.shell_text(script)?;
        Some(Step { name: stmt.named("label").and_then(|a| a.value.text()), ..command(around, &text) })
    }

    /// The text of a string for the shell: `${env.X}` and `${params.X}` become `${X}`, which the
    /// shell reads from the environment of the build, where each parameter is too. Any other
    /// interpolation is Groovy code, and is not converted.
    fn shell_text(&mut self, arg: &Arg) -> Option<String> {
        let Value::Str(text) = &arg.value else {
            self.pending(arg.at, "um valor que não é texto", "o comando tem que ser um texto");
            return None;
        };
        let mut out = String::new();
        for part in &text.parts {
            match part {
                Part::Text(piece) => out.push_str(piece),
                Part::Interpolation(expression) => {
                    let name = expression
                        .strip_prefix("env.")
                        .or_else(|| expression.strip_prefix("params."))
                        .unwrap_or(expression);
                    if is_name(name) {
                        let _ = write!(out, "${{{name}}}");
                    } else {
                        self.pending(
                            arg.at,
                            format!("${{{expression}}}"),
                            "a interpolação é código Groovy; use uma variável de ambiente",
                        );
                        return None;
                    }
                }
            }
        }
        Some(out)
    }

    /// The paths of `archiveArtifacts` or `junit`: positional or under `key`, split at commas.
    fn paths(&mut self, stmt: &Stmt, key: &str, ignored: &[&str]) -> Option<Vec<String>> {
        let mut paths = None;
        for arg in &stmt.args {
            match arg.name.as_deref() {
                None => paths = arg.value.text(),
                Some(name) if name == key => paths = arg.value.text(),
                Some(name) if ignored.contains(&name) => {
                    self.note(
                        NoteKind::Ignored,
                        arg.at,
                        format!("{}: {name}", stmt.name),
                        "o Raven Pennyworth não tem essa opção",
                    );
                }
                Some(name) => {
                    self.pending(
                        arg.at,
                        format!("{} {name}:", stmt.name),
                        "o Raven Pennyworth não tem essa opção",
                    );
                    return None;
                }
            }
        }
        match paths {
            Some(paths) => {
                Some(paths.split(',').map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect())
            }
            None => {
                self.pending(stmt.at, stmt.name.clone(), "os caminhos têm que ser um texto");
                None
            }
        }
    }
}

fn lock_name(option: &Stmt) -> Option<String> {
    option.named("resource").or_else(|| option.positional().next()).and_then(|a| a.value.text())
}

/// The step that runs `script`, with what is around it.
fn command(around: &Around, script: &str) -> Step {
    Step {
        timeout: around.timeout.clone(),
        retry: around.retry,
        credentials: around.credentials.clone(),
        ..Step::sh(with_dir(around, script))
    }
}

/// `cd 'a/b' && script`, for the folders of `dir` around a step.
fn with_dir(around: &Around, script: &str) -> String {
    if around.dir.is_empty() {
        return script.to_owned();
    }
    let path = around.dir.join("/");
    format!("cd {} && {script}", quoted(&path))
}

/// A statement as the person wrote it, short: `withCredentials(…)`, `cron('H 2 * * *')`.
fn shown(stmt: &Stmt) -> String {
    let first = stmt.args.first().map(|arg| {
        let value = match &arg.value {
            Value::Str(text) => {
                text.plain().map_or_else(|| "\"…\"".to_owned(), |t| format!("'{}'", short(&t)))
            }
            Value::Number(n) => n.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Path(p) => p.clone(),
            Value::Null => "null".to_owned(),
            _ => "…".to_owned(),
        };
        match &arg.name {
            Some(name) => format!("{name}: {value}"),
            None => value,
        }
    });
    let more = if stmt.args.len() > 1 { ", …" } else { "" };
    let block = if stmt.block.is_some() { " { }" } else { "" };
    match first {
        Some(first) => format!("{}({first}{more}){block}", stmt.name),
        None if stmt.block.is_some() => format!("{}{block}", stmt.name),
        None => format!("{}()", stmt.name),
    }
}

/// Converts the declarative `Jenkinsfile` in `text`.
pub fn convert(text: &str) -> Conversion {
    let (stmts, problems) = groovy::parse(text);
    let mut converter = Converter { out: Draft::default(), container: None, notes: Vec::new() };
    for problem in problems {
        converter.pending(problem.at, "um trecho", problem.message);
    }
    let mut seen = false;
    for stmt in &stmts {
        match stmt.name.as_str() {
            "pipeline" if !seen => {
                seen = true;
                converter.pipeline(stmt);
            }
            "node" => converter.pending(
                stmt.at,
                "node { }",
                "é um pipeline com script, não declarativo; o conversor só lê pipeline { }",
            ),
            _ => converter.unknown(stmt, "o arquivo"),
        }
    }
    if !seen && converter.notes.iter().all(|n| n.what != "node { }") {
        converter.pending(At { line: 1, column: 1 }, "o arquivo", "não achei o bloco pipeline { }");
    }
    let Converter { mut out, container, notes } = converter;
    for stage in out.stages.iter_mut().filter(|stage| stage.container.is_none()) {
        stage.container.clone_from(&container);
    }
    out.write("Convertido de um Jenkinsfile por rpw converter.", notes)
}
