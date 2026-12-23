//! The configuration of a server as code (#898): its jobs, folders and plugins in one file kept in
//! a repository, applied with the server running.
//!
//! # Its role
//!
//! A CI made by hand, job by job, cannot be made again. The file says what the server has; applying
//! it makes the server match, and the history in the repository says who changed what.
//!
//! # How it works
//!
//! - **The file** is TOML:
//!
//!   ```toml
//!   url = "https://ci.empresa.dev"
//!
//!   [plugins.cron]
//!   enabled = true
//!   settings = { tick_ms = 1000 }
//!
//!   [folders]
//!   apps = "Aplicativos"
//!
//!   [[remote_servers]]                 # another server this one reads, never acts on (#1215)
//!   name = "fedora"
//!   url = "http://fedora:8090"
//!   key = "rpw-fedora"                 # the credential with the key of a reader of that server
//!
//!   [[agent_templates]]                # how agents are brought up when a build needs one (#1215)
//!   name = "frota"
//!   labels = ["linux"]
//!   launcher = "agent-remote"
//!   max_agents = 3
//!   settings = { hosts = ["fedora", "oficina"], defaults = { user = "ci" } }
//!
//!   [[jobs]]
//!   name = "apps/site"
//!   description = "Publica o site"     # what it is for; wins over the pipeline's (#1214)
//!   file = "pipelines/site.rpw.toml"   # or pipeline = """…"""; format = "toml" unless said
//!   keep_builds = 30
//!   settings = { triggers = [{ id = "cron", every = "1h" }, { id = "api" }] }
//!   ```
//!
//!   A field it does not know is refused, naming it; `file` is read from beside the file.
//! - **Every pipeline is read before anything is saved** (#1267), as a build reads it: one with an
//!   error refuses the whole file ([`ApplyError::Pipelines`]), so a job that could only fail never
//!   gets to the server. What only a build can read is left to it: a pipeline that comes from the
//!   repository or brings other files of it, and one whose format is of a plugin that is off, or
//!   that this same file configures.
//! - **[`Ci::apply_config`]** makes the server match it: plugins switched on or off and
//!   configured, folders titled, each job made or changed (one that did not change is left as it
//!   is). A job no more in the file stays unless asked to remove it, and so does a template of
//!   agents, which is removed only by a file that says at least one: a server whose templates were
//!   all made by command keeps them. Credentials (in the vault) and builds are never touched.
//! - **The `url`** is kept by the core ([`Ci::url`]), for the links of builds.
//! - **The triggers** of each job made, changed or removed are watched again at once
//!   ([`Ci::watch_job`]) when the core is shared, so a server running takes the change without
//!   a restart; when a plugin was switched or configured (it starts again), every job's are.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use rpw_plugin_api::{CiError, FormatContext, FormatError, Pipeline, ReadFile};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::agents::AgentTemplate;
use crate::fleet::RemoteServer;
use crate::{Ci, JobSpec, PluginState};

/// The name of the file of a server, by custom.
pub const CONFIG_FILE: &str = "rpw.toml";

/// What a server has, as its file says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// The address people reach the server at, for the links of builds.
    #[serde(default)]
    pub url: Option<String>,
    /// Each plugin switched on or off and its configuration, by name.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginConfig>,
    /// The title of each folder, by its path.
    #[serde(default)]
    pub folders: BTreeMap<String, String>,
    /// The other servers this one reads and never acts on (#1215); as they are when not said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_servers: Vec<RemoteServer>,
    /// How much of this machine its own executors give to builds, and over what they take none (#1162);
    /// as it is when not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<CapacityConfig>,
    /// The templates of agents (#1215); as they are when not said.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "templates")]
    pub agent_templates: Vec<AgentTemplate>,
    /// The jobs.
    #[serde(default)]
    pub jobs: Vec<JobConfig>,
}

/// How much of the server's machine goes to builds, as the file says it: each as in the command, and
/// one that is not said as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapacityConfig {
    /// How much: `cpu=8,memory=12G`, `auto`, or `off` to count only the executors.
    #[serde(default)]
    pub size: Option<String>,
    /// Over what nothing new starts: `85%`, `memory=85%,load=1.5,stall=20%`, or `off`.
    #[serde(default)]
    pub max_pressure: Option<String>,
    /// How long a build that does not fit lets smaller ones go first: `10m`.
    #[serde(default)]
    pub max_wait: Option<String>,
}

/// A plugin, as the file says it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginConfig {
    /// Switched on or off; as it is when not said.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Its configuration; as it is when not said.
    #[serde(default)]
    pub settings: Option<Value>,
}

/// A job, as the file says it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobConfig {
    /// Its path: `apps/site`.
    pub name: String,
    /// What people see.
    #[serde(default)]
    pub title: Option<String>,
    /// What it is for, in words (#1214): wins over the pipeline's `[pipeline].description`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The format of its pipeline; `toml` when not said.
    #[serde(default)]
    pub format: Option<String>,
    /// The pipeline, in the file.
    #[serde(default)]
    pub pipeline: Option<String>,
    /// The pipeline, in a file beside this one; read into `pipeline` by [`ServerConfig::read`].
    #[serde(default)]
    pub file: Option<String>,
    /// Where [`ServerConfig::read`] read `file`, to say where an error is. No server is sent it.
    #[serde(skip)]
    pub read_from: Option<PathBuf>,
    /// How many builds it keeps.
    #[serde(default)]
    pub keep_builds: Option<u32>,
    /// For how many days it keeps a build.
    #[serde(default)]
    pub keep_days: Option<u32>,
    /// The settings of the plugins it names: `scm`, `triggers`, `status`.
    #[serde(default)]
    pub settings: Option<Value>,
    /// A build for every request, even one equal to a build in the queue.
    #[serde(default)]
    pub every_request: bool,
}

impl JobConfig {
    /// Whether its pipeline comes from its repository and none is needed here: a job of many
    /// branches, or one with `pipeline_from = "scm"` or `scm.file`.
    fn reads_the_repository(&self) -> bool {
        let Some(settings) = &self.settings else { return false };
        settings.get("branches").is_some()
            || settings.get("pipeline_from").and_then(Value::as_str) == Some("scm")
            || settings.pointer("/scm/file").is_some()
    }

    /// The pipeline to read before the job is kept: `None` for a job that says none, and for one whose
    /// repository has it and that left it blank here.
    pub fn pipeline_here(&self) -> Option<&str> {
        self.pipeline.as_deref().filter(|text| !text.trim().is_empty() || !self.reads_the_repository())
    }

    /// The job it says, once its pipeline is in it.
    pub fn spec(&self) -> Result<JobSpec, CiError> {
        let pipeline = match (&self.pipeline, &self.file) {
            (Some(pipeline), None) => pipeline.clone(),
            (None, Some(file)) => {
                return Err(CiError::settings(
                    format!("jobs.{}.file", self.name),
                    format!("{file} não foi lido: aplique o arquivo pelo caminho, ou mande o pipeline"),
                ));
            }
            (Some(_), Some(_)) => {
                return Err(CiError::settings(format!("jobs.{}", self.name), "diga pipeline ou file, um só"));
            }
            // The pipeline comes from the repository: of each branch, or of the one branch.
            (None, None) if self.reads_the_repository() => String::new(),
            (None, None) => {
                return Err(CiError::settings(
                    format!("jobs.{}", self.name),
                    "falta o pipeline (pipeline, file, ou settings.pipeline_from = \"scm\")",
                ));
            }
        };
        let mut spec = JobSpec::new(
            self.name.clone(),
            self.format.clone().unwrap_or_else(|| "toml".to_owned()),
            pipeline,
        );
        spec.title = self.title.clone();
        spec.description =
            self.description.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(str::to_owned);
        spec.keep_builds = self.keep_builds;
        spec.keep_days = self.keep_days;
        spec.settings = match &self.settings {
            None => Value::Object(Map::new()),
            Some(settings @ Value::Object(_)) => settings.clone(),
            Some(_) => return Err(CiError::settings(format!("jobs.{}.settings", self.name), "é uma tabela")),
        };
        spec.coalesce = !self.every_request;
        spec.check()?;
        Ok(spec)
    }
}

/// The templates of the file. The API takes a template with a field of a newer version; the file
/// refuses it, as everything else in it.
fn templates<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<AgentTemplate>, D::Error> {
    let given: Vec<Map<String, Value>> = Vec::deserialize(from)?;
    let read = |fields: Map<String, Value>| {
        if let Some(other) = fields.keys().find(|field| !AgentTemplate::FIELDS.contains(&field.as_str())) {
            let known = AgentTemplate::FIELDS.join(", ");
            return Err(serde::de::Error::custom(format!(
                "um modelo de agente não tem o campo {other}: ele tem {known}"
            )));
        }
        serde_json::from_value(Value::Object(fields)).map_err(serde::de::Error::custom)
    };
    given.into_iter().map(read).collect()
}

impl ServerConfig {
    /// The configuration in `text`, TOML. A field it does not know is refused, with its line.
    pub fn parse(text: &str) -> Result<Self, CiError> {
        let config: Self = toml::from_str(text).map_err(|e| CiError::settings(CONFIG_FILE, e.to_string()))?;
        config.check()?;
        Ok(config)
    }

    /// The configuration in the file at `path`, with the `file` of each job read from beside it.
    pub fn read(path: &Path) -> Result<Self, CiError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| CiError::settings(CONFIG_FILE, format!("{}: {e}", path.display())))?;
        let mut config = Self::parse(&text)?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        for job in &mut config.jobs {
            if let (None, Some(file)) = (&job.pipeline, job.file.take()) {
                let at = base.join(&file);
                job.pipeline = Some(std::fs::read_to_string(&at).map_err(|e| {
                    CiError::settings(format!("jobs.{}.file", job.name), format!("{}: {e}", at.display()))
                })?);
                job.read_from = Some(at);
            }
        }
        Ok(config)
    }

    /// Two jobs or two templates of agents with one name, or one with no name, are refused.
    pub fn check(&self) -> Result<(), CiError> {
        RemoteServer::check(&self.remote_servers)?;
        let mut templates = std::collections::BTreeSet::new();
        for template in &self.agent_templates {
            if !templates.insert(template.name.as_str()) {
                let field = format!("agent_templates.{}", template.name);
                return Err(CiError::settings(field, "aparece duas vezes"));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for job in &self.jobs {
            if job.name.trim().is_empty() {
                return Err(CiError::settings("jobs", "um job sem nome"));
            }
            if !seen.insert(job.name.as_str()) {
                return Err(CiError::settings(format!("jobs.{}", job.name), "aparece duas vezes"));
            }
        }
        Ok(())
    }
}

/// What is wrong in the pipeline of a job of a configuration, as its format says it (#1267).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineError {
    /// The job.
    pub job: String,
    /// The file its pipeline was read from. A server does not know it: who sent the configuration
    /// puts it back.
    #[serde(skip)]
    pub file: Option<PathBuf>,
    /// The line of the pipeline, counting from 1, when there is one.
    pub line: Option<usize>,
    /// What is wrong, in words.
    pub message: String,
}

impl fmt::Display for PipelineError {
    /// As `rpw validar` says it: by the file, or by the job when the pipeline is in the configuration.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { job, file, line, message } = self;
        match (file, line) {
            (Some(file), Some(line)) => write!(f, "{}: linha {line}: {message}", file.display()),
            (Some(file), None) => write!(f, "{}: {message}", file.display()),
            (None, Some(line)) => write!(f, "job {job}: linha {line} do pipeline: {message}"),
            (None, None) => write!(f, "job {job}: {message}"),
        }
    }
}

/// Why a configuration was not applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyError {
    /// Pipelines with errors, found before anything is saved: nothing changed.
    Pipelines(Vec<PipelineError>),
    /// Anything else the core refused.
    Core(CiError),
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pipelines(errors) => {
                errors.iter().try_for_each(|error| writeln!(f, "{error}"))?;
                f.write_str("nada foi aplicado: os jobs ficam como estavam")
            }
            Self::Core(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ApplyError {}

impl From<CiError> for ApplyError {
    fn from(e: CiError) -> Self {
        Self::Core(e)
    }
}

impl ApplyError {
    /// Refuses when there is anything in `errors`.
    fn when_any(errors: Vec<PipelineError>) -> Result<(), Self> {
        if errors.is_empty() { Ok(()) } else { Err(Self::Pipelines(errors)) }
    }
}

impl Ci {
    /// The job `job` says, to be kept, with its pipeline read (#1267).
    pub(crate) fn job_of(&self, job: &JobConfig) -> Result<JobSpec, ApplyError> {
        let spec = job.spec()?;
        ApplyError::when_any(self.pipeline_errors(job, &spec))?;
        Ok(spec)
    }

    /// The jobs of `config`, to be kept, with their pipelines read: every error of every one, or none.
    fn jobs_of(&self, config: &ServerConfig) -> Result<Vec<JobSpec>, ApplyError> {
        let specs: Vec<JobSpec> = config.jobs.iter().map(JobConfig::spec).collect::<Result<_, _>>()?;
        let mut errors = Vec::new();
        for (job, spec) in config.jobs.iter().zip(&specs) {
            // What a plugin reads may depend on its settings (the images of `azure-pipelines`): one this
            // file is about to configure would refuse now what it takes right after.
            let reader = crate::format_owner(self, &spec.format);
            let given = config.plugins.get(&reader).and_then(|plugin| plugin.settings.as_ref());
            let configured_here = match given {
                Some(settings) => self.store.plugin(&reader)?.settings != *settings,
                None => false,
            };
            if !configured_here {
                errors.extend(self.pipeline_errors(job, spec));
            }
        }
        ApplyError::when_any(errors)?;
        Ok(specs)
    }

    /// What is wrong in the pipeline of `job`, which is to be kept as `spec`: what its format says, read
    /// as a build with no parameters reads it, and each step that no plugin of this server has, on or
    /// off. Nothing when only a build can tell: no plugin on reads the format, or the pipeline asks for
    /// another file of the repository.
    fn pipeline_errors(&self, job: &JobConfig, spec: &JobSpec) -> Vec<PipelineError> {
        let (Some(text), Ok(format)) = (job.pipeline_here(), self.format(&spec.format)) else {
            return Vec::new();
        };
        // The pipeline of a job of many branches is read by the job of each one, which always has a
        // repository: here as the one of `main`, the branch `rpw validar` reads it for.
        let of_branches = spec.settings.get("branches").is_some();
        let name = if of_branches { format!("{}/main", spec.name) } else { spec.name.clone() };
        let asked_for_a_file = Cell::new(false);
        let files = |_: &str| -> Result<Option<String>, String> {
            asked_for_a_file.set(true);
            Err("só o build lê o repositório".to_owned())
        };
        let file = format.file_names().into_iter().next().unwrap_or_default();
        let cx = FormatContext {
            job: &name,
            settings: &spec.settings,
            parameters: &Map::new(),
            file: &file,
            files: (of_branches || spec.settings.get("scm").is_some()).then_some(&files as &ReadFile<'_>),
        };
        let errors = match format.read_in(&cx, text) {
            Ok(pipeline) => self.unknown_steps(&pipeline),
            Err(_) if asked_for_a_file.get() => Vec::new(),
            Err(errors) => errors,
        };
        let said = |error: FormatError| PipelineError {
            job: spec.name.clone(),
            file: job.read_from.clone(),
            line: error.line,
            message: error.message,
        };
        errors.into_iter().map(said).collect()
    }

    /// The steps of `pipeline` that no plugin of this server has. One of a plugin that is off is fine:
    /// it may be switched on before the job runs.
    fn unknown_steps(&self, pipeline: &Pipeline) -> Vec<FormatError> {
        let mut steps = self.catalog();
        for plugin in self.registry.not_on() {
            plugin.steps(&mut steps);
        }
        let unknown = pipeline.flow.nodes.iter().filter(|node| steps.get(&node.kind, node.version).is_none());
        unknown
            .map(|node| {
                let (id, kind) = (&node.id, &node.kind);
                FormatError::whole(format!(
                    "o passo {id} usa {kind}, que nenhum plugin deste servidor oferece"
                ))
            })
            .collect()
    }

    /// Makes the templates of agents match `wanted`, and says what changed.
    fn apply_templates(&self, wanted: &[AgentTemplate], remove: bool) -> Result<Vec<String>, CiError> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let kept = self.agent_templates()?;
        let mut changes = Vec::new();
        for template in wanted {
            let before = kept.iter().find(|kept| kept.name == template.name);
            if before == Some(template) {
                continue;
            }
            self.save_agent_template(template)?;
            let done = if before.is_some() { "mudado" } else { "criado" };
            changes.push(format!("modelo de agente {}: {done}", template.name));
        }
        for template in kept.iter().filter(|kept| !wanted.iter().any(|wanted| wanted.name == kept.name)) {
            if remove {
                self.delete_agent_template(&template.name)?;
                changes.push(format!("modelo de agente {}: removido", template.name));
            } else {
                changes.push(format!(
                    "modelo de agente {}: fora do arquivo; fica (aplique com remover para tirá-lo)",
                    template.name
                ));
            }
        }
        Ok(changes)
    }

    /// The address people reach this server at, as its configuration says.
    pub fn url(&self) -> Result<Option<String>, CiError> {
        self.store.setting("url")
    }

    /// Makes this server match `config`, and says each thing that changed: plugins switched and
    /// configured, folders titled, jobs made, changed and, when `remove`, removed. A job no more
    /// in the file stays (and is said) unless `remove`. Credentials and builds are not touched.
    /// The triggers of each job that changed are watched again when the core is
    /// [`share`](Self::share)d. Every job is checked, and its pipeline read, before anything is saved.
    pub fn apply_config(&self, config: &ServerConfig, remove: bool) -> Result<Vec<String>, ApplyError> {
        config.check()?;
        let specs = self.jobs_of(config)?;
        let mut changes = Vec::new();
        if let Some(url) = &config.url
            && self.url()?.as_deref() != Some(url.as_str())
        {
            self.store.set_setting("url", url)?;
            changes.push(format!("url: {url}"));
        }
        // Like a job, one no more in the file stays unless `remove`.
        if (remove || !config.remote_servers.is_empty()) && self.remote_servers()? != config.remote_servers {
            self.set_remote_servers(&config.remote_servers)?;
            let names: Vec<&str> = config.remote_servers.iter().map(|server| server.name.as_str()).collect();
            let names = if names.is_empty() { "nenhum".to_owned() } else { names.join(", ") };
            changes.push(format!("servidores que este lê: {names}"));
        }
        if let Some(said) = &config.capacity {
            let rules = self.rules_with(
                said.size.as_deref(),
                said.max_pressure.as_deref(),
                said.max_wait.as_deref(),
            )?;
            if rules != self.rules() {
                self.keep_rules(rules)?;
                changes.push(format!("capacidade: {}", rules.words()));
            }
        }
        let mut plugins_changed = false;
        for (name, plugin) in &config.plugins {
            if let Some(enabled) = plugin.enabled {
                let on = self.registry.info(name)?.state == PluginState::On;
                if enabled != on {
                    let said = if enabled { self.enable_plugin(name)? } else { self.disable_plugin(name)? };
                    changes.extend(said.into_iter().map(|c| format!("plugin {c}")));
                    plugins_changed = true;
                }
            }
            if let Some(settings) = &plugin.settings
                && self.store.plugin(name)?.settings != *settings
            {
                self.configure_plugin(name, settings.clone())?;
                // A setting can leave the plugin refused (a folder it cannot make, say): said here,
                // or the build that needs it is the first to tell, and only in the server's log.
                match self.registry.info(name)?.state {
                    PluginState::Refused(why) => {
                        changes.push(format!(
                            "plugin {name}: configuração aplicada, mas o plugin ficou recusado: {why}"
                        ));
                    }
                    _ => changes.push(format!("plugin {name}: configuração aplicada")),
                }
                plugins_changed = true;
            }
        }
        // After the plugins: a template is checked by its launcher.
        changes.extend(self.apply_templates(&config.agent_templates, remove)?);
        for (path, title) in &config.folders {
            self.set_folder_title(path, title)?;
        }
        let shared = self.shared.get().is_some();
        let mut changed = Vec::new();
        for spec in specs {
            let before = self.job(&spec.name).ok();
            if before.as_ref() == Some(&spec) {
                continue;
            }
            let name = spec.name.clone();
            self.save_job(spec)?;
            changes.push(format!("{name}: {}", if before.is_some() { "mudado" } else { "criado" }));
            changed.push(name);
        }
        let wanted: Vec<&str> = config.jobs.iter().map(|job| job.name.as_str()).collect();
        for job in self.jobs()? {
            // The job of a branch belongs to its job of many branches (`<model>/<head>`), whose
            // scan makes and removes it: while its model is in the file it is never "out of the
            // file" nor removed here. When the model goes, it goes with it.
            let of_a_model_kept = job.settings.get(crate::multibranch::HEAD_KEY).is_some()
                && wanted
                    .iter()
                    .any(|model| job.name.strip_prefix(model).is_some_and(|rest| rest.starts_with('/')));
            if wanted.contains(&job.name.as_str()) || of_a_model_kept {
                continue;
            }
            if remove {
                self.delete_job(&job.name)?;
                changes.push(format!("{}: removido", job.name));
                changed.push(job.name);
            } else {
                changes
                    .push(format!("{}: fora do arquivo; fica (aplique com remover para tirá-lo)", job.name));
            }
        }
        // A plugin switched or configured starts again and forgets what it watched: every job then.
        if plugins_changed {
            changed = self.jobs()?.into_iter().map(|job| job.name).chain(changed).collect();
            changed.sort();
            changed.dedup();
        }
        if shared {
            for name in &changed {
                changes.extend(self.watch_job(name).into_iter().map(|p| format!("aviso: {p}")));
            }
        }
        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_file_says_its_jobs_and_refuses_what_it_does_not_know() {
        let config = ServerConfig::parse(
            "url = \"http://ci\"\n[plugins.cron]\nenabled = true\nsettings = { tick_ms = 50 }\n[folders]\napps = \"Aplicativos\"\n[[jobs]]\nname = \"apps/site\"\npipeline = \"x\"\ndescription = \"Publica o site\"\nkeep_builds = 3\nsettings = { triggers = [{ id = \"api\" }] }\n",
        )
        .expect("reads");
        assert_eq!(config.url.as_deref(), Some("http://ci"));
        assert_eq!(config.plugins["cron"].settings, Some(serde_json::json!({ "tick_ms": 50 })));
        let spec = config.jobs[0].spec().expect("a job");
        assert_eq!((spec.format.as_str(), spec.keep_builds), ("toml", Some(3)));
        assert_eq!(spec.description.as_deref(), Some("Publica o site"));
        assert_eq!(spec.settings["triggers"][0]["id"], "api");
        let unknown = ServerConfig::parse("[[jobs]]\nname = \"a\"\npipeline = \"x\"\nagenda = 1\n")
            .expect_err("refused");
        assert!(unknown.to_string().contains("agenda"), "{unknown}");
        let twice = ServerConfig::parse(
            "[[jobs]]\nname = \"a\"\npipeline = \"x\"\n[[jobs]]\nname = \"a\"\npipeline = \"y\"\n",
        );
        assert!(twice.expect_err("refused").to_string().contains("duas vezes"));
        let none = JobConfig { name: "b".into(), ..JobConfig::default() }.spec().expect_err("no pipeline");
        assert!(none.to_string().contains("falta o pipeline"), "{none}");
        // A job that reads its pipeline from the repository needs none here (#928).
        for settings in [
            json!({ "pipeline_from": "scm", "scm": { "id": "git", "url": "u" } }),
            json!({ "scm": { "id": "git", "url": "u", "file": "Jenkinsfile" } }),
            json!({ "branches": { "id": "git" }, "scm": { "id": "git", "url": "u" } }),
        ] {
            let job = JobConfig { name: "c".into(), settings: Some(settings), ..JobConfig::default() };
            assert_eq!(job.spec().expect("no pipeline needed").pipeline, "");
        }
    }

    /// The jobs a scan made for the branches of a job of many branches are not the file's to keep or
    /// remove (#803, test of the real world: `aplicar --remover` would have removed each branch).
    #[test]
    fn the_jobs_of_branches_are_neither_out_of_the_file_nor_removed() {
        let ci = Ci::in_memory().expect("a core");
        let mut branch = JobSpec::new("repo/main", "toml", "x");
        branch.settings = serde_json::json!({ (crate::multibranch::HEAD_KEY): { "commit": "abc" } });
        ci.save_job(branch).expect("saved");
        ci.save_job(JobSpec::new("velho", "toml", "x")).expect("saved");
        let config = ServerConfig::parse("[[jobs]]\nname = \"repo\"\npipeline = \"x\"\n").expect("reads");
        let said = ci.apply_config(&config, true).expect("applied");
        assert!(said.iter().any(|line| line == "velho: removido"), "{said:?}");
        assert!(!said.iter().any(|line| line.starts_with("repo/main")), "{said:?}");
        assert!(ci.job("repo/main").is_ok(), "the branch stays");
        // Without its model in the file, the branch goes with it.
        let config = ServerConfig::parse("[[jobs]]\nname = \"outro\"\npipeline = \"x\"\n").expect("reads");
        let said = ci.apply_config(&config, true).expect("applied");
        assert!(said.iter().any(|line| line == "repo/main: removido"), "{said:?}");
        assert!(ci.job("repo/main").is_err(), "the branch went with its model");
    }
}
