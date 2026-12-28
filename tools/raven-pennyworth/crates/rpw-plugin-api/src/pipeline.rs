//! Reading a pipeline file: the [`PipelineFormat`] point.

use std::collections::BTreeMap;
use std::fmt;

use ravenrs_app::FieldInfo;
use ravenrs_flows::FlowDefinition;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The parameter of a node that names its stage: the core groups the steps of a build by it, in
/// the order the stages first come.
pub const STAGE_KEY: &str = "$stage";

/// The parameter of a node that names the plugin its kind comes from, by the plugin's name: with
/// that plugin switched off, the core refuses the build saying "falta o plugin `shell`" rather
/// than only the missing kind.
pub const PLUGIN_KEY: &str = "$plugin";

/// The parameter of a node with the variables of its stage, as an object of texts: what
/// [`BuildScope::step`](crate::BuildScope::step) puts over the build's (#1250).
pub const STAGE_ENV_KEY: &str = "$stage_env";

/// The parameter of a node with the variables of that step alone, as an object of texts (#1250).
pub const ENV_KEY: &str = "$env";

/// The parameter of a node that names the folder it runs in, inside the folder of the build
/// (#1250).
pub const DIR_KEY: &str = "$dir";

/// The parameter of a node whose texts have `$(NAME)` changed into the value of the variable
/// `NAME`, when it is `true` (#1250). A name that is no variable is left as it is, so the
/// `$(command)` of a shell keeps working.
pub const EXPAND_KEY: &str = "$expand";

/// The parameter of a node that says whether it gives the CPU to a build of higher priority, as a
/// name of [`Yield`], when its stage or the step itself says (#1438).
pub const YIELD_KEY: &str = "$yield";

/// The kind of the node, of the core, that waits for the machine to be of its build alone and keeps
/// it so: what a format puts before the steps of a stage that is [`Yield::Exclusive`] (#1438).
pub const ALONE: &str = "exclusive";
/// The kind of the node that shares the machine again, after them.
pub const SHARED: &str = "share";

/// Whether a build gives part of the CPU to one of higher priority that comes to the same machine
/// while it runs (#1438).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Yield {
    /// It does: its share of the CPU goes down while the other runs, and comes back after.
    #[default]
    Yes,
    /// Never: one of higher priority runs beside it only if it fits, and takes nothing from it.
    No,
    /// It does not share the machine: nothing else starts while it runs, and it starts only with
    /// the machine empty. For what measures time.
    Exclusive,
}

impl Yield {
    /// The values a pipeline writes.
    pub const NAMES: [&'static str; 3] = ["yes", "no", "exclusive"];

    /// The one written as `name`.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "yes" => Some(Self::Yes),
            "no" => Some(Self::No),
            "exclusive" => Some(Self::Exclusive),
            _ => None,
        }
    }

    /// As a pipeline writes it.
    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::Yes
    }
}

/// When the steps of a [`PostSteps`] run, by how the steps of the build ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostWhen {
    /// Whatever happened: first of all.
    Always,
    /// When every step passed.
    Success,
    /// When a step failed or ran out of time.
    Failure,
}

impl PostWhen {
    /// Whether steps of this kind run after steps that ended `passed` (or not).
    pub fn runs_after(self, passed: bool) -> bool {
        match self {
            Self::Always => true,
            Self::Success => passed,
            Self::Failure => !passed,
        }
    }
}

/// Steps a build runs after its own steps, in the same folder and log: cleaning up, telling
/// someone. Their failure is written to the log and does not change how the build ended.
#[derive(Clone, Debug, PartialEq)]
pub struct PostSteps {
    /// When they run.
    pub when: PostWhen,
    /// The steps, as a flow like the pipeline's.
    pub flow: FlowDefinition,
    /// The node they start at.
    pub start: String,
}

/// A point a pipeline names, with its settings: a publisher, a trigger, an agent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Use {
    /// The id of the point: `junit`.
    pub id: String,
    /// The plugin it comes from, by name, for the refusal when it is switched off.
    pub plugin: Option<String>,
    /// Its settings.
    pub settings: Value,
}

impl Use {
    /// The point `id` from the plugin `plugin`, with `settings`.
    pub fn new(id: impl Into<String>, plugin: impl Into<String>, settings: Value) -> Self {
        Self { id: id.into(), plugin: Some(plugin.into()), settings }
    }
}

/// A pipeline as a format read it: the flow its builds run and what a build asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Pipeline {
    /// The steps as a flow of `ravenrs-flows`: each step a node whose kind a plugin brings, with
    /// its stage in [`STAGE_KEY`].
    pub flow: FlowDefinition,
    /// The node a build starts at, with one item holding the values of its parameters.
    pub start: String,
    /// The parameters a build takes, as a form asks for them.
    pub parameters: Vec<FieldInfo>,
    /// The variables every step gets, on top of the build's own (see
    /// [`BuildScope::environment`](crate::BuildScope::environment)).
    pub environment: BTreeMap<String, String>,
    /// The steps that run after the build's, by when.
    pub post: Vec<PostSteps>,
    /// What is taken from the build when its steps end: artifacts, test results.
    pub publishers: Vec<Use>,
    /// The most the steps of a build may take, in milliseconds; when it passes, the build is
    /// cancelled and ends as out of time.
    pub timeout_ms: Option<u64>,
    /// How many builds of the job to keep, when the pipeline says.
    pub keep_builds: Option<u32>,
    /// Where the build runs, when the pipeline says: a label, a container, a pod.
    pub agent: Option<Use>,
    /// What the job is for, in words, when the pipeline says (#1214).
    pub description: Option<String>,
    /// How much of a machine a build takes, when the pipeline says (#1162): the first that holds for
    /// its parameters.
    pub resources: Vec<crate::Resources>,
    /// Whether what a build leaves running stays once it ended, and is only listed (#964).
    pub keep_daemons: bool,
    /// Whether the build gives the CPU to one of higher priority, for the steps that do not say
    /// (#1438): see [`yields`](Self::yields).
    pub yield_cpu: Yield,
}

impl Pipeline {
    /// The pipeline whose steps are `flow`, starting at `start`, with nothing else.
    pub fn new(flow: FlowDefinition, start: impl Into<String>) -> Self {
        Self {
            flow,
            start: start.into(),
            parameters: Vec::new(),
            environment: BTreeMap::new(),
            post: Vec::new(),
            publishers: Vec::new(),
            timeout_ms: None,
            keep_builds: None,
            agent: None,
            description: None,
            resources: Vec::new(),
            keep_daemons: false,
            yield_cpu: Yield::Yes,
        }
    }

    /// What a build of it does when one of higher priority comes: the strictest of what its steps
    /// say ([`YIELD_KEY`]), each with what the pipeline says when it says nothing. A step that says
    /// [`Yield::Exclusive`] itself does not count here: its stage has the machine alone while it
    /// runs ([`ALONE`]), and the rest of the build shares it. The pipeline that says it is for the
    /// whole build.
    pub fn yields(&self) -> Yield {
        let of_step = |node: &ravenrs_flows::NodeDef| {
            let said = node.parameters.get(YIELD_KEY).and_then(Value::as_str).and_then(Yield::parse);
            if said == Some(Yield::Exclusive) { None } else { Some(said.unwrap_or(self.yield_cpu)) }
        };
        self.flow
            .nodes
            .iter()
            .filter(|node| node.parameters.contains_key(STAGE_KEY))
            .filter_map(of_step)
            .max()
            .unwrap_or(self.yield_cpu)
    }

    /// Whether some stage of it has the machine alone while it runs ([`ALONE`]).
    pub fn has_stage_alone(&self) -> bool {
        self.flow.nodes.iter().any(|node| node.kind == ALONE && !node.disabled)
    }

    /// Every plugin the pipeline needs, by name, with what needs it: the plugins of its steps
    /// (from [`PLUGIN_KEY`]), of its post steps, its publishers and its agent.
    pub fn needs(&self) -> Vec<(String, String)> {
        let mut needs = Vec::new();
        let flows = std::iter::once(&self.flow).chain(self.post.iter().map(|post| &post.flow));
        for flow in flows {
            for node in &flow.nodes {
                if let Some(plugin) = node.parameters.get(PLUGIN_KEY).and_then(Value::as_str) {
                    needs.push((plugin.to_owned(), format!("o passo {}", node.id)));
                }
            }
        }
        for publisher in &self.publishers {
            if let Some(plugin) = &publisher.plugin {
                needs.push((plugin.clone(), format!("o publicador {}", publisher.id)));
            }
        }
        if let Some(agent) = &self.agent
            && let Some(plugin) = &agent.plugin
        {
            needs.push((plugin.clone(), format!("o agente {}", agent.id)));
        }
        needs
    }
}

/// What is wrong with a pipeline file, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatError {
    /// The line, counting from 1, when there is one.
    pub line: Option<usize>,
    /// What is wrong, in words.
    pub message: String,
}

impl FormatError {
    /// `message`, at `line`.
    pub fn at(line: usize, message: impl Into<String>) -> Self {
        Self { line: Some(line), message: message.into() }
    }

    /// `message`, about the whole file.
    pub fn whole(message: impl Into<String>) -> Self {
        Self { line: None, message: message.into() }
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "linha {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// Reads another file of where the pipeline file came from, by its path from the root of the
/// repository, with `/`: its text, `None` when there is none, or why it could not be read.
pub type ReadFile<'a> = dyn Fn(&str) -> Result<Option<String>, String> + 'a;

/// What a format may use besides the text of the file: see [`PipelineFormat::read_in`] (#1250).
///
/// **Its role.** Most formats say everything in one file. Some ask for more: a file that includes
/// others of the same repository, a file whose shape changes with the parameters of the build, or
/// a job that allows what the file alone may not (sending an image to its registry).
///
/// **How it works.** The core fills it when it makes a build, and before it keeps a job of a
/// configuration (#1267): then as a build with no parameters, whose [`files`](Self::files) only
/// answers that the repository is not read yet. Where there is no job (the check of a text in the
/// panel, a command), what is missing is empty and [`files`](Self::files) is `None`.
#[derive(Clone, Copy)]
pub struct FormatContext<'a> {
    /// The job, by its path: its last part is the branch, in a job of many branches.
    pub job: &'a str,
    /// The settings of the job, by the name of the plugin: only administrators change them, so
    /// what the repository must not decide alone goes here.
    pub settings: &'a Value,
    /// The parameters the build was asked with, before the defaults.
    pub parameters: &'a Map<String, Value>,
    /// The path of the file in its repository, when it came from one.
    pub file: &'a str,
    /// The other files of the same place, at the same commit.
    pub files: Option<&'a ReadFile<'a>>,
}

impl fmt::Debug for FormatContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FormatContext")
            .field("job", &self.job)
            .field("file", &self.file)
            .finish_non_exhaustive()
    }
}

/// A way of reading a pipeline file: `.rpw.toml`, a declarative `Jenkinsfile`.
///
/// **Its role.** The core runs flows of `ravenrs-flows`; it reads no file. A format turns the
/// text of a job into a [`Pipeline`].
///
/// **How it works.** When a build is asked for, the core reads the job's text with the format
/// the job names (or the one whose [`file_names`](Self::file_names) has the file's name). Every
/// node kind the flow uses has to be in the catalog of the plugins switched on; one that is not
/// refuses the build saying which step is missing. A configuration (`rpw aplicar`) has its pipelines
/// read before any job is kept, and what a format refuses there refuses the whole file.
///
/// **How to write one.** Make one node per step, with its stage in [`STAGE_KEY`], connected in
/// the order they run, and start at a node of the built-in kind `manual`. Say every error at
/// once, each with its line, rather than stopping at the first.
pub trait PipelineFormat: Send + Sync {
    /// What a job names it by: `toml`.
    fn id(&self) -> &str;

    /// The names of the files it reads: `.rpw.toml`.
    fn file_names(&self) -> Vec<String>;

    /// The pipeline of the job `job` in `text`, or every error found.
    fn read(&self, job: &str, text: &str) -> Result<Pipeline, Vec<FormatError>>;

    /// The pipeline in `text` with what the core knows of the job and the build in `cx`: what
    /// the core calls when it makes a build. A format that needs nothing but the text keeps the
    /// default, which is [`read`](Self::read).
    fn read_in(&self, cx: &FormatContext<'_>, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        self.read(cx.job, text)
    }
}
