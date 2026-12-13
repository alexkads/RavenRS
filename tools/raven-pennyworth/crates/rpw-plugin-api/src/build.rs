//! What a step finds of the build it runs in: its folder, its log and its environment.
//!
//! # The role
//!
//! A step is a [`NodeKind`](ravenrs_flows::NodeKind) of `ravenrs-flows`, which knows nothing of
//! builds: it gets its parameters and the items that reached it. A step of a CI needs more: the
//! folder the code is in, a log people read while it runs, and the variables of the build. The
//! core keeps those in a [`BuildScope`] for each build that runs, and a step finds the scope of
//! its build with [`BuildScope::of`].
//!
//! # How it works
//!
//! Before the steps of a build run, the core makes its scope and [`enter`]s it under the id of the
//! build's run; the queue gives that id to every node ([`NodeContext::run_id`]). When the build
//! ends, the guard [`enter`] returned is dropped and the scope goes. A step that runs outside a
//! build (in a test of its own, say) finds no scope and fails saying so.
//!
//! # Variables a step sets
//!
//! A script sets a variable for the steps after it in the same stage with a line of its output
//! (#1250), as a script of Azure Pipelines does:
//!
//! ```text
//! echo "##vso[task.setvariable variable=versao]1.2.3"
//! echo "##vso[task.setvariable variable=chave;issecret=true]$CHAVE"
//! ```
//!
//! The step gives each line its program writes to [`BuildScope::program_line`], which keeps the
//! variable instead of writing the line. [`BuildScope::step`] gives a step everything it sees:
//! the variables of the build, of its stage, the ones set before it and its own. A variable stays
//! in the stage that set it, is kept in a file only its owner reads (so a build that resumes has
//! it) and goes with the build. A secret one is hidden in the log from then on.
//!
//! # How to use it
//!
//! ```
//! use rpw_plugin_api::BuildScope;
//! use ravenrs_flows::{NodeContext, NodeError, NodeKind, NodeSpec, Ports};
//!
//! struct Where;
//!
//! impl NodeKind for Where {
//!     fn spec(&self) -> NodeSpec {
//!         NodeSpec::new("where", 1).input("main").output("main")
//!     }
//!     fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
//!         let build = BuildScope::of(cx)?;
//!         build.log(&cx.node().id, &format!("na pasta {}", build.context().workspace.display()));
//!         Ok(BuildScope::pass_on(cx))
//!     }
//! }
//! ```

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use ravenrs_flows::{NodeContext, NodeError, Ports};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::command::LogCommand;
use crate::{Activity, DIR_KEY, ENV_KEY, EXPAND_KEY, STAGE_ENV_KEY, STAGE_KEY};

/// Which build a scope is of, and where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildContext {
    /// The job, by its path: `apps/site`.
    pub job: String,
    /// The build's number in the job.
    pub number: u64,
    /// The folder of the build: where the code is fetched and the steps run.
    pub workspace: PathBuf,
    /// The id of the build's run in the queue.
    pub run: String,
}

impl BuildContext {
    /// The last part of the job's path: the branch or pull request of a job of many branches
    /// (`main`, `PR-12`), or the job's own name.
    pub fn head(&self) -> &str {
        self.job.rsplit('/').next().unwrap_or(&self.job)
    }

    /// Where the secret files of the build's steps go while each step runs: beside its folder,
    /// `<pasta>.segredos`, never in it, so an `artifacts` glob, a `git clean` or a workspace kept
    /// by `workspace.keep` never has them. The core removes it when the build ends, however it
    /// ended, and the step that wrote a file removes it when the step ends.
    pub fn secrets_dir(&self) -> PathBuf {
        let mut name = self.workspace.as_os_str().to_owned();
        name.push(".segredos");
        PathBuf::from(name)
    }

    /// Where each running step notes its process group (#1172): beside its folder,
    /// `<pasta>.grupos`, one file per step, removed when the step ends. A server or agent that died
    /// in the middle leaves the note, and whoever resumes the build reads it and stops what the
    /// step left running before running it again.
    pub fn groups_dir(&self) -> PathBuf {
        let mut name = self.workspace.as_os_str().to_owned();
        name.push(".grupos");
        PathBuf::from(name)
    }
}

/// The variable every program of a build has, worth a text only that build has on that machine
/// (#964): how the core knows, once the build ended, whose a process still running is. A plugin
/// gives it to what it starts with the rest of [`StepScope::environment`].
pub const COOKIE: &str = "RPW_BUILD_COOKIE";

/// Where the lines of a build's log go. The core's log hides every secret before it keeps a
/// line.
pub trait BuildLog: Send + Sync {
    /// Keeps `text`, a line `step` wrote.
    fn line(&self, step: &str, text: &str);

    /// Hides `value` in every line from now on: a value a step made secret (a token it got).
    fn hide(&self, value: &str);

    /// Keeps a sample of what the running step `step` used (its CPU and memory), so the build's
    /// history has the series of each step (#1208). Nothing by default.
    fn usage(&self, step: &str, activity: &Activity) {
        let _ = (step, activity);
    }
}

/// What is undone when a build ends: a lock let go, a container removed.
type AtEnd = Box<dyn FnOnce() + Send>;

/// A variable a step set for the ones after it in its stage.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StepVariable {
    stage: String,
    name: String,
    value: String,
    secret: bool,
}

/// What a step finds of the build it runs in. See the [module](self).
pub struct BuildScope {
    context: BuildContext,
    log: Arc<dyn BuildLog>,
    environment: BTreeMap<String, String>,
    /// The variables of the environment with the cores of the build, which branches share.
    shared: Vec<String>,
    variables: Mutex<Vec<StepVariable>>,
    at_end: Mutex<Vec<(String, AtEnd)>>,
    activity: Mutex<BTreeMap<String, Activity>>,
    cgroup: Option<PathBuf>,
}

impl std::fmt::Debug for BuildScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The environment may hold values a log hides; only its names show.
        f.debug_struct("BuildScope")
            .field("context", &self.context)
            .field("environment", &self.environment.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

fn scopes() -> &'static Mutex<HashMap<String, Arc<BuildScope>>> {
    static SCOPES: OnceLock<Mutex<HashMap<String, Arc<BuildScope>>>> = OnceLock::new();
    SCOPES.get_or_init(Mutex::default)
}

impl BuildScope {
    /// The scope of the build `context`, writing to `log`, whose steps get `environment`. A
    /// build that resumes finds the variables its steps had set, and their secrets are hidden
    /// again.
    pub fn new(context: BuildContext, log: Arc<dyn BuildLog>, environment: BTreeMap<String, String>) -> Self {
        let scope = Self {
            context,
            log,
            environment,
            shared: Vec::new(),
            variables: Mutex::default(),
            at_end: Mutex::default(),
            activity: Mutex::default(),
            cgroup: None,
        };
        drop(scope.variables());
        scope
    }

    /// With `names` of the environment having how many cores the build may use: a step in a branch
    /// that runs beside others ([`SHARE_KEY`](crate::SHARE_KEY)) gets its part of them.
    pub fn sharing(mut self, names: impl IntoIterator<Item = String>) -> Self {
        self.shared = names.into_iter().collect();
        self
    }

    /// With the programs of its steps starting in the cgroup of `folder`, when there is one (#964).
    pub fn in_cgroup(mut self, folder: Option<PathBuf>) -> Self {
        self.cgroup = folder;
        self
    }

    /// The cgroup the programs of its steps start in, on Linux, when the system lets the build have
    /// one: what a step that starts a program itself gives to `ravenrs_process::Spec::cgroup`.
    pub fn cgroup(&self) -> Option<&Path> {
        self.cgroup.as_deref()
    }

    /// Keeps `value` as the variable `name` for the steps of `stage` from now on, over one of the
    /// same name; with `secret`, the log hides it from here on. The name goes to the environment
    /// as [`variable_name`] writes it.
    pub fn set_variable(&self, stage: &str, name: &str, value: &str, secret: bool) -> std::io::Result<()> {
        let name = variable_name(name);
        if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{name:?} não serve de nome de variável"),
            ));
        }
        if secret {
            hide_lines(self.log.as_ref(), value);
        }
        let mut held = self.variables();
        held.retain(|variable| variable.stage != stage || variable.name != name);
        held.push(StepVariable { stage: stage.to_owned(), name, value: value.to_owned(), secret });
        let bytes = serde_json::to_vec(&*held).map_err(std::io::Error::other)?;
        let path = variables_file(&self.context);
        if let Some(folder) = path.parent() {
            private_folder(folder)?;
        }
        write_private(&path, &bytes)
    }

    /// Writes to the log `line`, which the program of the step of `cx` wrote, or does what it
    /// asks for: `##vso[task.setvariable …]` keeps a variable for the next steps of the stage
    /// ([`set_variable`](Self::set_variable)), `##vso[task.setsecret]` hides its value from then
    /// on and `##vso[task.logissue type=…]` is written as the warning or error it says.
    /// `::metrica nome=valor [unidade]` keeps a metric of the build (#1157). Any other line is
    /// written as it came.
    pub fn program_line(&self, cx: &NodeContext<'_>, line: &str) {
        let step = cx.node().id.as_str();
        // A metric is kept, and the log says it in the place of the line (#1157).
        if let Some(said) = crate::take_metric(&self.context.workspace, step, line) {
            return self.log(step, &said);
        }
        let Some(command) = LogCommand::parse(line) else { return self.log(step, line) };
        match command.name.as_str() {
            "task.setvariable" => {
                let name = command.property("variable").unwrap_or_default();
                let secret = command.is("issecret");
                match self.set_variable(stage_of(cx), name, &command.message, secret) {
                    Ok(()) if secret => {
                        self.log(
                            step,
                            &format!("variável secreta {name} guardada para os próximos passos do estágio"),
                        );
                    }
                    Ok(()) => self.log(
                        step,
                        &format!(
                            "variável {name} = {} guardada para os próximos passos do estágio",
                            command.message
                        ),
                    ),
                    Err(why) => self.log(step, &format!("a variável {name:?} não foi guardada: {why}")),
                }
            }
            "task.setsecret" => hide_lines(self.log.as_ref(), &command.message),
            "task.logissue" => {
                let kind = if command.property("type") == Some("error") { "erro" } else { "aviso" };
                self.log(step, &format!("{kind}: {}", command.message));
            }
            _ => self.log(step, line),
        }
    }

    /// What the step of `cx` sees: the variables of the build, then the ones of its stage, then
    /// the ones the steps before it set, then `given` (the credentials it asked for) and at last
    /// its own. See [`StepScope`].
    pub fn step(&self, cx: &NodeContext<'_>, given: &[(String, String)]) -> StepScope {
        let stage = stage_of(cx);
        let expand = cx.parameter(EXPAND_KEY).and_then(Value::as_bool) == Some(true);
        let mut environment: BTreeMap<String, Given> =
            self.environment.iter().map(|(name, value)| (name.clone(), Given::written(value))).collect();
        let branches = cx.parameter(crate::SHARE_KEY).and_then(Value::as_u64).unwrap_or(1);
        for name in self.shared.iter().filter(|_| branches > 1) {
            if let Some(cores) = self.environment.get(name).and_then(|value| value.parse::<u64>().ok()) {
                environment.insert(name.clone(), Given::taken(&(cores / branches).max(1).to_string()));
            }
        }
        for (name, value) in object_of_texts(cx.parameter(STAGE_ENV_KEY)) {
            environment.insert(name, Given::written(&value));
        }
        for variable in self.variables().iter().filter(|variable| variable.stage == stage) {
            // The same variable under the name the pipeline gave it has the new value too.
            for (name, held) in &mut environment {
                if variable_name(name) == variable.name {
                    *held = Given::taken(&variable.value);
                }
            }
            environment.insert(variable.name.clone(), Given::taken(&variable.value));
        }
        for (name, value) in given {
            environment.insert(name.clone(), Given::taken(value));
        }
        let seen = Seen(environment.iter().map(|(name, held)| (variable_name(name), held.clone())).collect());
        let mut environment: BTreeMap<String, String> = environment
            .into_iter()
            .map(|(name, held)| {
                let value = if expand && held.refers { seen.fill(&held.value) } else { held.value };
                (name, value)
            })
            .collect();
        // Where the step may write what it measured (#1157).
        environment.entry(crate::METRICS_VARIABLE.to_owned()).or_insert_with(|| {
            crate::metrics_file(&self.context.workspace, &cx.node().id).display().to_string()
        });
        for (name, value) in object_of_texts(cx.parameter(ENV_KEY)) {
            let value = if expand { seen.fill(&value) } else { value };
            environment.insert(name, value);
        }
        StepScope { environment, seen, expand }
    }

    /// The variables the steps set so far, as the file beside the build has them: a step that runs
    /// in the process of another plugin writes there too.
    fn variables(&self) -> MutexGuard<'_, Vec<StepVariable>> {
        let mut held = self.variables.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(read) = read_variables(&self.context)
            && read != *held
        {
            for variable in read.iter().filter(|variable| variable.secret && !held.contains(variable)) {
                hide_lines(self.log.as_ref(), &variable.value);
            }
            *held = read;
        }
        held
    }

    /// Runs `undo` when the build ends, however it ends (passed, failed, cancelled, out of
    /// time), after its post steps and publishers: what a step that leaves something behind
    /// (a lock it holds, a container, a pod) uses so nothing outlives the build. What was asked
    /// last runs first; `what` goes to the log before it runs.
    pub fn at_end(&self, what: impl Into<String>, undo: impl FnOnce() + Send + 'static) {
        self.at_end.lock().unwrap_or_else(PoisonError::into_inner).push((what.into(), Box::new(undo)));
    }

    /// Runs what [`at_end`](Self::at_end) was asked, last first, saying each in the log.
    fn end(&self) {
        let undos = std::mem::take(&mut *self.at_end.lock().unwrap_or_else(PoisonError::into_inner));
        for (what, undo) in undos.into_iter().rev() {
            self.log.line("", &format!("no fim do build: {what}"));
            undo();
        }
    }

    /// Keeps `activity` as the last sample of the running step `step` (the id of its node), or,
    /// with `None`, forgets it, as when the step ends. The last is kept in memory, for what shows
    /// the build now; each sample also goes to the log's [`usage`](BuildLog::usage), never to its
    /// lines, so the history keeps the series of CPU and memory of each step (#1208).
    pub fn set_activity(&self, step: &str, activity: Option<Activity>) {
        if let Some(activity) = &activity {
            self.log.usage(step, activity);
        }
        let mut held = self.activity.lock().unwrap_or_else(PoisonError::into_inner);
        match activity {
            Some(activity) => {
                held.insert(step.to_owned(), activity);
            }
            None => {
                held.remove(step);
            }
        }
    }

    /// The last sample of each step running now, by the id of its node.
    pub fn activities(&self) -> BTreeMap<String, Activity> {
        self.activity.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Which build it is.
    pub fn context(&self) -> &BuildContext {
        &self.context
    }

    /// The variables of the build: the pipeline's `environment`, the parameters of the build, and
    /// `JOB_NAME`, `BUILD_NUMBER`, `BRANCH_NAME` and `WORKSPACE`, as a Jenkins build has them. A
    /// step gives the programs it runs these and more: see [`step`](Self::step).
    pub fn environment(&self) -> &BTreeMap<String, String> {
        &self.environment
    }

    /// Writes `text` to the build's log, as a line of `step`.
    pub fn log(&self, step: &str, text: &str) {
        self.log.line(step, text);
    }

    /// Hides `value` in the build's log from now on.
    pub fn hide(&self, value: &str) {
        self.log.hide(value);
    }

    /// The scope of the build the node of `cx` runs in.
    pub fn of(cx: &NodeContext<'_>) -> Result<Arc<Self>, NodeError> {
        let run = cx.run_id().ok_or_else(|| NodeError::new("o passo rodou fora de um build"))?;
        Self::find(run)
            .ok_or_else(|| NodeError::new(format!("o run {run} não é de um build que está rodando")))
    }

    /// The scope of the build whose run is `run`, while it runs.
    pub fn find(run: &str) -> Option<Arc<Self>> {
        scopes().lock().unwrap_or_else(PoisonError::into_inner).get(run).cloned()
    }

    /// The scope of the build `number` of `job`, while it runs.
    ///
    /// **Its role.** A step finds its scope by the run of its node ([`of`](Self::of)); the points
    /// the core calls during the build with no node and no id of the run (a
    /// [`Publisher`](crate::Publisher), a [`BuildHook`](crate::BuildHook), a
    /// [`Notifier`](crate::Notifier), which get the job and the number) find it by those, to write to
    /// the log of the build (a pattern that found nothing, a report that could not be read).
    ///
    /// **How it works.** It looks among the scopes entered and not yet dropped. Outside the build
    /// (before it starts, after its guard is dropped, in a test with no build) it is `None`, and
    /// the plugin writes to the server's log with [`Host::log`](crate::Host::log) instead.
    pub fn of_build(job: &str, number: u64) -> Option<Arc<Self>> {
        scopes()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .find(|scope| scope.context.job == job && scope.context.number == number)
            .cloned()
    }

    /// The items that reached the node of `cx`, on its output `main`: what a step that changes
    /// nothing in them gives, so the next step gets them.
    pub fn pass_on(cx: &NodeContext<'_>) -> Ports {
        Ports::from([("main".to_owned(), cx.input("main").to_vec())])
    }
}

/// What one step sees, and how its texts are filled: what [`BuildScope::step`] gives (#1250).
///
/// ```ignore
/// let scope = build.step(cx, &credentials);
/// let spec = Spec::new("make").dir(scope.folder(cx, &build.context().workspace)?);
/// let spec = scope.environment().iter().fold(spec, |spec, (name, value)| spec.env(name, value));
/// ```
pub struct StepScope {
    environment: BTreeMap<String, String>,
    seen: Seen,
    expand: bool,
}

impl std::fmt::Debug for StepScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StepScope")
            .field("environment", &self.environment.keys().collect::<Vec<_>>())
            .field("expand", &self.expand)
            .finish_non_exhaustive()
    }
}

impl StepScope {
    /// The variables the step gives the programs it runs.
    pub fn environment(&self) -> &BTreeMap<String, String> {
        &self.environment
    }

    /// Whether the step asked for its texts to be filled ([`EXPAND_KEY`]).
    pub fn expands(&self) -> bool {
        self.expand
    }

    /// `text` with each `$(NAME)` changed into the value of the variable `NAME`, when the step
    /// asked for it; a name that is no variable stays as it is. The case does not count, and a
    /// `.` reads as `_`: `$(Build.BuildId)` is `BUILD_BUILDID`.
    pub fn text(&self, text: &str) -> String {
        if self.expand { self.seen.fill(text) } else { text.to_owned() }
    }

    /// `text` with each `$(NAME)` filled, asked for or not: what a step whose parameters always take
    /// variables uses.
    pub fn fill(&self, text: &str) -> String {
        self.seen.fill(text)
    }

    /// `value` with every text in it filled as [`text`](Self::text) does.
    pub fn value(&self, value: &Value) -> Value {
        if !self.expand {
            return value.clone();
        }
        match value {
            Value::String(text) => Value::String(self.text(text)),
            Value::Array(items) => Value::Array(items.iter().map(|item| self.value(item)).collect()),
            Value::Object(fields) => {
                Value::Object(fields.iter().map(|(name, value)| (name.clone(), self.value(value))).collect())
            }
            other => other.clone(),
        }
    }

    /// The folder the step of `cx` runs in: `workspace`, or the one its [`DIR_KEY`] names inside
    /// it. Fails when it is outside, or is not there.
    pub fn folder(&self, cx: &NodeContext<'_>, workspace: &Path) -> Result<PathBuf, NodeError> {
        let Some(asked) = cx.parameter(DIR_KEY).and_then(Value::as_str) else {
            return Ok(workspace.to_path_buf());
        };
        let asked = self.text(asked);
        let folder = inside(workspace, &asked).ok_or_else(|| {
            NodeError::new(format!("dir: {asked} fica fora da pasta do build {}", workspace.display()))
        })?;
        if !folder.is_dir() {
            return Err(NodeError::new(format!(
                "dir: a pasta {asked} não existe em {}",
                workspace.display()
            )));
        }
        Ok(folder)
    }
}

/// `path` from `workspace`, or the path itself when it is already inside it; `None` when it leaves
/// it. Only the words count: a link inside the folder is not followed.
fn inside(workspace: &Path, path: &str) -> Option<PathBuf> {
    let joined = workspace.join(path);
    let mut clean = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other),
        }
    }
    clean.starts_with(workspace).then_some(clean)
}

/// The value of a variable a step sees.
#[derive(Clone)]
struct Given {
    value: String,
    /// Whether the value may name other variables: what the pipeline wrote may, what a step or the
    /// vault gave is taken as it is.
    refers: bool,
}

impl Given {
    fn written(value: &str) -> Self {
        Self { value: value.to_owned(), refers: true }
    }

    fn taken(value: &str) -> Self {
        Self { value: value.to_owned(), refers: false }
    }
}

/// The variables a step sees, by [`variable_name`].
struct Seen(BTreeMap<String, Given>);

impl Seen {
    /// `text` with each `$(NAME)` of a variable changed into its value, and the ones in that value
    /// too.
    fn fill(&self, text: &str) -> String {
        let value =
            |name: &str| self.0.get(&variable_name(name)).map(|held| (held.value.clone(), held.refers));
        fill_variables(text, &value, &Cell::new(MAX_FILLED))
    }
}

/// How many variables deep a value may name another when a text is filled.
pub const FILL_DEPTH: usize = 32;

/// How many bytes the values put in one text of a step may add up to.
const MAX_FILLED: usize = 16 * 1024 * 1024;

/// `text` with each `$(NAME)` that `value` knows changed into its value.
///
/// `value` also says whether what it gives may name other variables, which are filled too. `left` is
/// how many bytes may still be put in: past it, past [`FILL_DEPTH`], or when a name comes back to
/// itself, `$(NAME)` stays as it is.
pub fn fill_variables(
    text: &str,
    value: &dyn Fn(&str) -> Option<(String, bool)>,
    left: &Cell<usize>,
) -> String {
    fill_within(text, value, left, &mut Vec::new())
}

/// [`fill_variables`] with `open` as the names being filled.
fn fill_within(
    text: &str,
    value: &dyn Fn(&str) -> Option<(String, bool)>,
    left: &Cell<usize>,
    open: &mut Vec<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("$(") {
        out.push_str(&rest[..at]);
        let inner = &rest[at + 2..];
        let end = inner.find(|c: char| !is_name_char(c)).unwrap_or(inner.len());
        let name = variable_name(&inner[..end]);
        let may = inner[end..].starts_with(')')
            && open.len() < FILL_DEPTH
            && left.get() > 0
            && !open.contains(&name);
        match may.then(|| value(&inner[..end])).flatten() {
            Some((held, refers)) => {
                // Each one costs something, or empty values could go on for ever.
                left.set(left.get().saturating_sub(held.len() + 16));
                if refers {
                    open.push(name);
                    out.push_str(&fill_within(&held, value, left, open));
                    open.pop();
                } else {
                    out.push_str(&held);
                }
                rest = &inner[end + 1..];
            }
            None => {
                out.push_str("$(");
                rest = inner;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether `c` may be in the name of a variable written as `$(name)`.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '-')
}

/// How the name of a variable goes to the environment of a program, as Azure Pipelines writes it:
/// in capitals, with `_` in the place of `.` and of spaces. `Build.BuildId` is `BUILD_BUILDID`.
pub fn variable_name(name: &str) -> String {
    name.trim().chars().map(|c| if matches!(c, '.' | ' ') { '_' } else { c.to_ascii_uppercase() }).collect()
}

/// The stage of the node of `cx`, which its variables belong to.
fn stage_of<'a>(cx: &'a NodeContext<'_>) -> &'a str {
    cx.node().parameters.get(STAGE_KEY).and_then(Value::as_str).unwrap_or_default()
}

/// The texts of an object, by name; a number or a boolean as it is written.
fn object_of_texts(value: Option<&Value>) -> Vec<(String, String)> {
    let Some(Value::Object(table)) = value else { return Vec::new() };
    table
        .iter()
        .map(|(name, value)| (name.clone(), value.as_str().map_or_else(|| value.to_string(), str::to_owned)))
        .collect()
}

/// Hides `value` in the log, and each line of it: the log compares line by line.
fn hide_lines(log: &dyn BuildLog, value: &str) {
    for part in std::iter::once(value).chain(value.lines()) {
        if !part.trim().is_empty() {
            log.hide(part);
        }
    }
}

/// Where the variables the steps of a build set are kept: beside the folder of the build, with the
/// build's run in the name, so a build never reads those of another that ran in the same folder.
fn variables_file(context: &BuildContext) -> PathBuf {
    let run: String =
        context.run.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    context.secrets_dir().join(format!("variaveis-{run}.json"))
}

/// The variables in the file of `context`; `None` when there is none.
fn read_variables(context: &BuildContext) -> Option<Vec<StepVariable>> {
    serde_json::from_slice(&std::fs::read(variables_file(context)).ok()?).ok()
}

/// Makes `folder`, which only its owner reads.
fn private_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes `content` to `path`, which only its owner reads, all of it or nothing.
fn write_private(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let beside = path.with_extension("parte");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&beside)?.write_all(content)?;
    std::fs::rename(beside, path)
}

/// Keeps a build's scope while it is held: dropped, what the steps asked to undo at the end runs
/// and the scope goes.
#[derive(Debug)]
#[must_use = "the scope goes when the guard is dropped"]
pub struct ScopeGuard {
    run: String,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        let scope = scopes().lock().unwrap_or_else(PoisonError::into_inner).remove(&self.run);
        if let Some(scope) = scope {
            scope.end();
        }
    }
}

/// Makes `scope` the one the steps of its build find, until the guard is dropped. The core calls
/// it before the steps of a build run.
pub fn enter(scope: BuildScope) -> ScopeGuard {
    let run = scope.context.run.clone();
    scopes().lock().unwrap_or_else(PoisonError::into_inner).insert(run.clone(), Arc::new(scope));
    ScopeGuard { run }
}

/// A log that keeps its lines in memory, hiding what it was told to: for tests and for a step
/// run on its own.
#[derive(Debug, Default)]
pub struct MemoryLog {
    lines: Mutex<Vec<(String, String)>>,
    hidden: Mutex<Vec<String>>,
    usage: Mutex<Vec<(String, Activity)>>,
}

impl MemoryLog {
    /// A log with nothing in it.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every line kept, as `(step, text)`.
    pub fn lines(&self) -> Vec<(String, String)> {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The text of every line, in order.
    pub fn texts(&self) -> Vec<String> {
        self.lines().into_iter().map(|(_, text)| text).collect()
    }

    /// Every sample of usage kept, as `(step, activity)`.
    pub fn usage(&self) -> Vec<(String, Activity)> {
        self.usage.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl BuildLog for MemoryLog {
    fn line(&self, step: &str, text: &str) {
        let hidden = self.hidden.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let text = hidden.iter().fold(text.to_owned(), |text, value| text.replace(value.as_str(), "****"));
        self.lines.lock().unwrap_or_else(PoisonError::into_inner).push((step.to_owned(), text));
    }

    fn hide(&self, value: &str) {
        if !value.is_empty() {
            self.hidden.lock().unwrap_or_else(PoisonError::into_inner).push(value.to_owned());
        }
    }

    fn usage(&self, step: &str, activity: &Activity) {
        self.usage.lock().unwrap_or_else(PoisonError::into_inner).push((step.to_owned(), activity.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_that_name_one_another_are_filled_up_to_a_limit() {
        let next = |name: &str| name.trim_start_matches('v').parse::<usize>().expect("a number") + 1;
        let chain = |name: &str| Some((format!("$(v{})", next(name)), true));
        let left = Cell::new(MAX_FILLED);
        assert_eq!(fill_variables("$(v0)", &chain, &left), format!("$(v{FILL_DEPTH})"));

        // Each one is twice the next: filled whole, it would be 2^32 texts.
        let twice = |name: &str| Some((format!("$(v{0})$(v{0})", next(name)), true));
        let left = Cell::new(10_000);
        let filled = fill_variables("$(v0)", &twice, &left);
        assert_eq!(left.get(), 0);
        assert!(filled.len() < 10_000, "{}", filled.len());

        let itself = |_: &str| Some(("[$(v0)]".to_owned(), true));
        assert_eq!(fill_variables("$(v0)", &itself, &Cell::new(MAX_FILLED)), "[$(v0)]");
    }

    #[test]
    fn a_scope_is_found_by_its_run_while_its_guard_is_held() {
        let log = Arc::new(MemoryLog::new());
        let context = BuildContext {
            job: "repo/PR-3".into(),
            number: 4,
            workspace: PathBuf::from("/tmp/x"),
            run: "run-scope-test".into(),
        };
        assert_eq!(context.head(), "PR-3");
        let guard = enter(BuildScope::new(context, log.clone(), BTreeMap::new()));
        let scope = BuildScope::find("run-scope-test").expect("entered");
        scope.hide("segredo");
        scope.log("a", "o segredo é segredo");
        assert_eq!(log.texts(), ["o **** é ****"]);
        let undone = Arc::new(Mutex::new(Vec::new()));
        for name in ["trava", "contêiner"] {
            let undone = undone.clone();
            scope.at_end(format!("soltar {name}"), move || undone.lock().expect("lock").push(name));
        }
        drop(scope);
        drop(guard);
        assert!(BuildScope::find("run-scope-test").is_none());
        assert_eq!(*undone.lock().expect("lock"), ["contêiner", "trava"], "the last asked runs first");
        assert!(log.texts().contains(&"no fim do build: soltar trava".to_owned()));
    }

    /// A build `run` whose folder is under the temporary one, and what removes it.
    fn scope(run: &str, environment: &[(&str, &str)]) -> (BuildScope, Arc<MemoryLog>, PathBuf) {
        let folder = std::env::temp_dir().join(format!("rpw-{run}-{}", std::process::id()));
        let workspace = folder.join("1");
        std::fs::create_dir_all(&workspace).expect("a folder");
        let log = Arc::new(MemoryLog::new());
        let context = BuildContext { job: "site".into(), number: 1, workspace, run: run.into() };
        let environment = environment.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect();
        (BuildScope::new(context, log.clone(), environment), log, folder)
    }

    fn node(stage: &str) -> ravenrs_flows::NodeDef {
        ravenrs_flows::NodeDef::new("e1-1", "sh").parameter(STAGE_KEY, serde_json::json!(stage))
    }

    /// What `use_it` gives of the step `node`.
    fn in_step<T>(node: &ravenrs_flows::NodeDef, use_it: impl FnOnce(&NodeContext<'_>) -> T) -> T {
        let inputs = BTreeMap::new();
        use_it(&NodeContext::new(node, &inputs, 0, ravenrs_flows::Mode::Active))
    }

    #[test]
    fn a_variable_a_step_sets_reaches_its_stage_and_comes_back_after_a_restart() {
        let (build, log, folder) = scope("run-vars", &[("VERSAO", "antiga")]);
        in_step(&node("A"), |cx| {
            build.program_line(cx, "##vso[task.setvariable variable=versao]1.2");
            build.program_line(cx, "##vso[task.setvariable variable=Senha;issecret=true]abre-te");
            build.program_line(cx, "##vso[task.setvariable variable=]nada");
            build.program_line(cx, "a senha é abre-te");
            build.program_line(cx, "##vso[task.logissue type=error]quebrou");
            build.program_line(cx, "##vso[outra.coisa]fica");
        });
        let said = log.texts();
        assert!(said.contains(&"a senha é ****".to_owned()), "{said:#?}");
        assert!(said.contains(&"erro: quebrou".to_owned()), "{said:#?}");
        assert!(said.contains(&"##vso[outra.coisa]fica".to_owned()), "{said:#?}");
        assert!(said.iter().any(|line| line.contains("não foi guardada")), "{said:#?}");
        assert!(!said.iter().any(|line| line.contains("abre-te")), "{said:#?}");

        let context = build.context().clone();
        let again = BuildScope::new(
            context,
            Arc::new(MemoryLog::new()),
            BTreeMap::from([("VERSAO".to_owned(), "antiga".to_owned())]),
        );
        for build in [&build, &again] {
            let of = |stage: &str, name: &str| {
                in_step(&node(stage), |cx| build.step(cx, &[]).environment().get(name).cloned())
            };
            assert_eq!(of("A", "VERSAO").as_deref(), Some("1.2"));
            assert_eq!(of("A", "SENHA").as_deref(), Some("abre-te"));
            assert_eq!(of("B", "VERSAO").as_deref(), Some("antiga"), "another stage does not see it");
            assert_eq!(of("B", "SENHA"), None);
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_text_is_filled_with_the_variables_and_keeps_what_is_none() {
        let (build, _, folder) = scope(
            "run-fill",
            &[
                ("NOME", "site"),
                ("IMAGEM", "casa/$(nome):$(Build.Id)"),
                ("BUILD_ID", "7"),
                ("VOLTA", "a$(VOLTA)"),
            ],
        );
        let step = node("A").parameter(EXPAND_KEY, serde_json::json!(true));
        in_step(&step, |cx| {
            let scope = build.step(cx, &[("TOKEN".to_owned(), "$(NOME)".to_owned())]);
            assert_eq!(
                scope.text("$(imagem) em $(date +%s) e $(echo $(NOME))"),
                "casa/site:7 em $(date +%s) e $(echo site)"
            );
            assert_eq!(scope.text("$(TOKEN)"), "$(NOME)", "a credential is taken as it is");
            assert!(scope.text("$(VOLTA)").starts_with('a'), "a variable that says itself ends");
            assert_eq!(scope.text("$(sem fim"), "$(sem fim");
        });
        in_step(&node("A"), |cx| assert_eq!(build.step(cx, &[]).text("$(NOME)"), "$(NOME)", "not asked for"));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_folder_of_a_step_is_one_of_the_build_s() {
        let (build, _, folder) = scope("run-folder", &[("SITIO", "site")]);
        let workspace = build.context().workspace.clone();
        std::fs::create_dir_all(workspace.join("site")).expect("a folder");
        let of = |dir: &str| {
            let step = node("A")
                .parameter(DIR_KEY, serde_json::json!(dir))
                .parameter(EXPAND_KEY, serde_json::json!(true));
            in_step(&step, |cx| build.step(cx, &[]).folder(cx, &workspace))
        };
        assert!(of("$(sitio)").expect("inside").ends_with("site"));
        assert!(of(&workspace.join("site").display().to_string()).is_ok(), "said whole");
        assert!(of("../..").is_err() && of("outra").is_err());
        assert_eq!(
            in_step(&node("A"), |cx| build.step(cx, &[]).folder(cx, &workspace)).expect("the workspace"),
            workspace
        );
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_scope_is_found_by_its_job_and_number_while_its_guard_is_held() {
        let log = Arc::new(MemoryLog::new());
        let context = BuildContext {
            job: "apps/publica".into(),
            number: 7,
            workspace: PathBuf::from("/tmp/x"),
            run: "run-of-build-test".into(),
        };
        assert!(BuildScope::of_build("apps/publica", 7).is_none(), "before the build");
        let guard = enter(BuildScope::new(context, log.clone(), BTreeMap::new()));
        let scope = BuildScope::of_build("apps/publica", 7).expect("entered");
        scope.log("artifacts", "dist/*.zip: nada achado");
        assert_eq!(log.texts(), ["dist/*.zip: nada achado"]);
        assert!(BuildScope::of_build("apps/publica", 8).is_none(), "another number");
        assert!(BuildScope::of_build("apps/outra", 7).is_none(), "another job");
        drop(scope);
        drop(guard);
        assert!(BuildScope::of_build("apps/publica", 7).is_none(), "after the build");
    }
}
