//! The core of Raven Pennyworth: the queue, the model of jobs and builds, and the register of plugins.
//!
//! The core knows no git, no GitHub, no shell and no file format: with no plugin it starts and
//! answers, and has nothing to run. [`Ci`] puts the pieces together:
//!
//! - **The register** ([`Registry`]) holds every plugin, compiled in ([`Ci::add_plugin`]) or
//!   external ([`Ci::discover_plugins`], JSON-RPC by stdio, see [`external`]), plans them with
//!   `ravenrs_app::plan_modules`, and keeps the ones switched on started, in order. Switching
//!   one on or off needs no restart.
//! - **The model** (`model`): jobs in folders, builds numbered per job with their stages and
//!   steps, and what builds leave ([`Ci::attach`]), kept by job with [`JobSpec::keep_builds`]
//!   and [`JobSpec::keep_days`].
//! - **The queue**: a build is a run of `ravenrs-flows-runtime` in the same SQLite file, with a
//!   priority, a key that joins equal requests, cancelling and running again. The same queue
//!   serves the Raven Test Studio.
//!
//! ```
//! use std::sync::Arc;
//!
//! use rpw_core::{Ci, JobSpec};
//! use rpw_plugin_api::testing::Fake;
//! use rpw_plugin_api::{BuildRequest, BuildStatus, Point};
//!
//! let ci = Ci::in_memory()?;
//! ci.add_plugin(Arc::new(Fake::new(Point::Step)));
//! ci.add_plugin(Arc::new(Fake::new(Point::PipelineFormat)));
//! ci.apply_plugins()?;
//! ci.save_job(JobSpec::new("apps/site", "fake-lines", "Build: compila\nTeste: testa"))?;
//! let number = ci.request_build(BuildRequest::new("apps/site", "pedido à mão"))?.number;
//! ci.work_until_idle("executor-1")?;
//! assert_eq!(ci.build("apps/site", number)?.status, BuildStatus::Succeeded);
//! assert_eq!(ci.stages("apps/site", number)?[1].name, "Teste");
//! # Ok::<(), rpw_plugin_api::CiError>(())
//! ```

pub mod agents;
pub mod api;
pub mod backup;
pub mod capabilities;
pub mod capacity;
mod cards;
pub mod checkout;
pub mod config;
pub mod credentials;
pub mod external;
pub mod first_access;
pub mod fleet;
mod host;
pub mod keys;
pub mod leftovers;
mod lifecycle;
pub mod machines;
mod model;
pub mod multibranch;
pub mod panel;
mod parameters;
pub mod people;
pub mod placement;
mod registry;
mod snapshot;
mod store;
pub mod summary;
pub mod update;
pub mod yielding;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::sync::{OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use ravenrs_app::EntityInfo;
use ravenrs_flows::{BinaryRef, Clock, FlowDefinition, SystemClock};
use ravenrs_flows_runtime::{Request, Retention, Revision, Runtime, StoreError};
use rpw_plugin_api::{
    Attachment, BuildRequest, BuildStatus, Builds, CiError, CiPlugin, FormatContext, PipelineFormat,
    ReadFile, check_settings,
};
use rpw_plugin_api::{AttachmentInfo, Permission, Trigger};
use serde::Serialize;
use serde_json::Value;

pub use host::{MemorySecrets, NoSecrets, Secrets, ServerLog};
pub use lifecycle::WORKSPACES_DIR;
pub use lifecycle::{BuildOrder, BuildSite};
pub use model::{AttachmentRef, Build, Folder, JobSpec, LogLine, Stage, StepUsage, StepView, UsagePoint};
pub use registry::{Memory, Origin, PluginState, PluginView, Registry, Requirement};
pub use store::{AuditEntry, PluginRow, Store};

/// The name of the core's file in its folder of data.
pub const DATABASE_FILE: &str = "rpw.sqlite";

/// What a build or a job with no objective shows in its place (#1214).
pub const NO_OBJECTIVE: &str = "sem objetivo escrito";

/// The mark of a server draining, in its folder of data (#1153): see [`Ci::draining`].
pub const DRAIN_FILE: &str = "drenando";

/// Where a drain is: [`Ci::drain_report`].
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct DrainReport {
    /// Whether no build starts now.
    pub draining: bool,
    /// The builds still running.
    pub running: Vec<DrainRunning>,
    /// How many builds wait in the queue.
    pub queued: usize,
    /// Why, when the server itself drains: "atualizando o servidor" (#1168).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The core's clock when it was read, so whoever shows it says how long each one runs.
    pub now_ms: i64,
}

/// A build that runs while the server drains.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct DrainRunning {
    /// Its job.
    pub job: String,
    /// Its number.
    pub number: u64,
    /// Who runs it: `executor-1` or `agente/<nome>`.
    pub worker: Option<String>,
    /// When it began.
    pub since_ms: i64,
}

/// The folder, in the folder of data, where each plugin gets a folder of its own (its files and
/// its database). External plugins are found apart, in `plugins/` and the folders given.
pub const PLUGIN_DATA_DIR: &str = "dados-dos-plugins";

/// The folder, in the folder of data, where external plugins are found: one folder per plugin,
/// each with its `plugin.toml`.
pub const PLUGINS_DIR: &str = "plugins";

/// A day, in milliseconds.
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// What a request for a build got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Ticket {
    /// The build's number.
    pub number: u64,
    /// It joined a build of the same job and parameters still in the queue.
    pub joined: bool,
}

/// How a [`Ci`] is made: where it keeps its files, its clock and its secrets.
pub struct CiOptions {
    /// The folder of its data; in memory when `None`.
    pub data_dir: Option<PathBuf>,
    /// The clock builds are timed and kept by.
    pub clock: Arc<dyn Clock>,
    /// Where the secrets plugins ask for come from.
    pub secrets: Arc<dyn Secrets>,
}

impl Default for CiOptions {
    fn default() -> Self {
        Self { data_dir: None, clock: Arc::new(SystemClock), secrets: Arc::new(NoSecrets) }
    }
}

impl std::fmt::Debug for CiOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CiOptions").field("data_dir", &self.data_dir).finish_non_exhaustive()
    }
}

/// The core of Raven Pennyworth.
pub struct Ci {
    store: Arc<Store>,
    registry: Registry,
    runtime: RwLock<Arc<Runtime>>,
    log: Arc<ServerLog>,
    /// One request for a build at a time, so two equal requests never make two numbers.
    requests: Mutex<()>,
    /// The folder of a core in memory, where its plugins get theirs: removed with it.
    temporary: Option<PathBuf>,
    /// Where each build gets the folder it runs in.
    workspaces: PathBuf,
    /// The vault of credentials, for a core with a folder.
    credentials: Option<Arc<credentials::Credentials>>,
    /// The core itself, once it is shared ([`Ci::share`]): what watches the triggers of a job
    /// saved while the server runs.
    shared: OnceLock<Weak<Ci>>,
    /// The build agents it knows.
    agents: agents::Agents,
    /// What the other servers of the configuration last said (#1215).
    remotes: Arc<fleet::Remotes>,
    /// The mark of a server draining (#1153), `<dados>/drenando`: while it is there no build
    /// starts, neither on the executors nor on agents, and the queue keeps taking requests. A file,
    /// so `rpw drenar` on the machine (the `%pre` of an upgrade, as root) sets it without a token.
    /// A core in memory keeps it in [`Ci::drain_memory`].
    drain_file: Option<PathBuf>,
    drain_memory: AtomicBool,
    /// Why it drains, when the server itself does it (#1168).
    drain_reason: Mutex<Option<String>>,
    /// The update of this server (#1168).
    updates: Arc<update::Updates>,
    /// The builds that run on this machine, and which gives the CPU to which (#1438).
    yielding: Arc<yielding::Table>,
}

impl Drop for Ci {
    fn drop(&mut self) {
        if let Some(dir) = &self.temporary {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// A folder of its own for a core in memory: the process and a count, so two cores of one
/// process never share it.
fn memory_dir() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!("rpw-memoria-{}-{n}", std::process::id()))
}

impl std::fmt::Debug for Ci {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ci").field("registry", &self.registry).finish_non_exhaustive()
    }
}

fn runtime_error(e: StoreError) -> CiError {
    CiError::failed(format!("a fila: {e}"))
}

impl Ci {
    /// The core whose data is in `dir`: `rpw.sqlite`, and a folder of its own per plugin
    /// under [`PLUGIN_DATA_DIR`].
    pub fn open(dir: &Path) -> Result<Self, CiError> {
        Self::new(CiOptions { data_dir: Some(dir.to_path_buf()), ..CiOptions::default() })
    }

    /// A core that lives only while it is held: for tests and the self-test.
    pub fn in_memory() -> Result<Self, CiError> {
        Self::new(CiOptions::default())
    }

    /// The core `options` say.
    pub fn new(options: CiOptions) -> Result<Self, CiError> {
        let log = Arc::new(ServerLog::default());
        let (store, runtime, plugins_dir) = match &options.data_dir {
            Some(dir) => {
                std::fs::create_dir_all(dir)
                    .map_err(|e| CiError::failed(format!("{}: {e}", dir.display())))?;
                rpw_plugin_api::legado::move_database(dir, DATABASE_FILE)
                    .map_err(|e| CiError::failed(format!("{}: {e}", dir.display())))?;
                let file = dir.join(DATABASE_FILE);
                let store = Store::open(&file, options.clock.clone())?;
                let runtime =
                    Runtime::open(&file, ravenrs_flows::Catalog::builtin()).map_err(runtime_error)?;
                (store, runtime, dir.join(PLUGIN_DATA_DIR))
            }
            None => {
                let store = Store::in_memory(options.clock.clone())?;
                let runtime = Runtime::in_memory(ravenrs_flows::Catalog::builtin()).map_err(runtime_error)?;
                (store, runtime, memory_dir().join(PLUGIN_DATA_DIR))
            }
        };
        let temporary =
            options.data_dir.is_none().then(|| plugins_dir.parent().map(Path::to_path_buf)).flatten();
        let workspaces = plugins_dir.parent().map_or_else(
            || PathBuf::from(lifecycle::WORKSPACES_DIR),
            |base| base.join(lifecycle::WORKSPACES_DIR),
        );
        let store = Arc::new(store);
        let runtime = runtime.clock(ClockOf(options.clock.clone()));
        // A core with a folder keeps credentials in a vault of its own; one in memory has only the
        // secrets it was given.
        let credentials = match &options.data_dir {
            Some(dir) => Some(Arc::new(credentials::Credentials::open(dir, store.clone(), log.clone())?)),
            None => None,
        };
        let secrets = Arc::new(credentials::Either { vault: credentials.clone(), given: options.secrets });
        agents::prepare(&store.db())?;
        let agents = agents::Agents::new(
            options.data_dir.as_deref().map(api::users_file),
            secrets.clone(),
            store.now_ms(),
            &store.db(),
        )?;
        let registry = Registry::new(store.clone(), plugins_dir, secrets, log.clone());
        Ok(Self {
            store,
            registry,
            runtime: RwLock::new(Arc::new(runtime)),
            log,
            requests: Mutex::default(),
            temporary,
            workspaces,
            drain_file: options.data_dir.as_deref().map(|dir| dir.join(DRAIN_FILE)),
            drain_memory: AtomicBool::new(false),
            drain_reason: Mutex::default(),
            updates: Arc::default(),
            credentials,
            shared: OnceLock::new(),
            agents,
            remotes: Arc::default(),
            yielding: Arc::default(),
        })
    }

    /// The builds of this machine that give the CPU now, each with to whom: `(job, number, to)`
    /// (#1438).
    pub fn yielding_now(&self) -> Vec<(String, u64, String)> {
        self.yielding.giving()
    }

    /// How each build of this machine shares it now, by run, for the ones with something to say
    /// (#1438).
    pub fn sharing(&self) -> std::collections::BTreeMap<String, yielding::Sharing> {
        self.yielding.sharing()
    }

    /// The longest a build of this machine gives the CPU in a row from now on, in the place of
    /// [`yielding::MAX_GIVING`]: past it the build has its whole share back, for as long again.
    pub fn set_max_yielding(&self, most: Duration) {
        self.yielding.set_most(most);
    }

    /// The register of plugins.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// The core's file.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The server's log.
    pub fn log(&self) -> &ServerLog {
        &self.log
    }

    /// Adds a plugin compiled in; it starts at the next [`apply_plugins`](Self::apply_plugins).
    pub fn add_plugin(&self, plugin: Arc<dyn CiPlugin>) {
        self.registry.add(plugin);
    }

    /// Adds the external plugins of the folders in `folder`.
    pub fn discover_plugins(&self, folder: &Path) {
        self.registry.discover(folder);
    }

    /// Puts the plugins in the state set and the queue on the steps of those on; what changed.
    pub fn apply_plugins(&self) -> Result<Vec<String>, CiError> {
        let changes = self.registry.apply()?;
        self.refresh_catalog();
        Ok(changes)
    }

    /// Switches the plugin `name` on; what changed.
    pub fn enable_plugin(&self, name: &str) -> Result<Vec<String>, CiError> {
        let changes = self.registry.enable(name)?;
        self.refresh_catalog();
        Ok(changes)
    }

    /// Switches the plugin `name` off, with those that require it; what changed.
    pub fn disable_plugin(&self, name: &str) -> Result<Vec<String>, CiError> {
        let changes = self.registry.disable(name)?;
        self.refresh_catalog();
        Ok(changes)
    }

    /// Sets the configuration of the plugin `name`; what changed.
    pub fn configure_plugin(&self, name: &str, settings: Value) -> Result<Vec<String>, CiError> {
        let changes = self.registry.configure(name, settings)?;
        self.refresh_catalog();
        Ok(changes)
    }

    /// The kinds of step this server knows: those of the plugins on, and its own update (#1168).
    fn catalog(&self) -> ravenrs_flows::Catalog {
        self.registry
            .catalog()
            .with(update::UpdateStep(self.updates.clone()))
            .with(yielding::AloneStep(self.yielding.clone()))
            .with(yielding::SharedStep(self.yielding.clone()))
    }

    fn refresh_catalog(&self) {
        let catalog = self.catalog();
        let mut runtime = self.runtime.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        *runtime = Arc::new(runtime.with_catalog(catalog));
    }

    fn runtime(&self) -> Arc<Runtime> {
        self.runtime.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    fn db(&self) -> MutexGuard<'_, rusqlite::Connection> {
        self.store.db()
    }

    /// Keeps `job`, made or changed.
    pub fn save_job(&self, job: JobSpec) -> Result<(), CiError> {
        job.check()?;
        model::save_job(&self.db(), &job, self.store.now_ms())
    }

    /// The job `name`.
    pub fn job(&self, name: &str) -> Result<JobSpec, CiError> {
        model::job(&self.db(), name)
    }

    /// Every job, by name.
    pub fn jobs(&self) -> Result<Vec<JobSpec>, CiError> {
        let names = model::job_names(&self.db())?;
        names.iter().map(|name| self.job(name)).collect()
    }

    /// Forgets the job `name`; its builds stay until the retention takes them.
    pub fn delete_job(&self, name: &str) -> Result<(), CiError> {
        model::delete_job(&self.db(), name)
    }

    /// The folders, each with its jobs, by path.
    pub fn folders(&self) -> Result<Vec<Folder>, CiError> {
        model::folders(&self.db())
    }

    /// Names the folder `path`.
    pub fn set_folder_title(&self, path: &str, title: &str) -> Result<(), CiError> {
        model::set_folder_title(&self.db(), path, title)
    }

    /// The format a job names, among the plugins on.
    fn format(&self, id: &str) -> Result<Arc<dyn PipelineFormat>, CiError> {
        if id == update::FORMAT {
            return Ok(Arc::new(update::UpdateFormat));
        }
        self.registry
            .on()
            .iter()
            .flat_map(|plugin| plugin.pipeline_formats())
            .find(|format| format.id() == id)
            .ok_or_else(|| CiError::unavailable(format!("nenhum plugin ligado lê pipelines do formato {id}")))
    }

    /// Asks for a build; its number, and whether it joined an equal build in the queue. The
    /// pipeline is read now, with the plugins on, and every step it uses has to be there.
    pub fn request_build(&self, request: BuildRequest) -> Result<Ticket, CiError> {
        self.not_the_update(&request.job)?;
        self.ask_build(request)
    }

    /// The update of the server is asked for by its own way, which only administrators have (#1168).
    fn not_the_update(&self, job: &str) -> Result<(), CiError> {
        match self.job(job) {
            Ok(job) if job.format == update::FORMAT => Err(CiError::settings(
                "job",
                format!("{} só se pede por rpw atualizar, como administrador", job.name),
            )),
            _ => Ok(()),
        }
    }

    fn ask_build(&self, mut request: BuildRequest) -> Result<Ticket, CiError> {
        // An objective past its size is refused before anything is asked (#1214).
        let asked = rpw_plugin_api::objective_of(request.objective.as_deref().unwrap_or_default())?;
        let job = self.job(&request.job)?;
        let from_scm = self.pipeline_from_scm(&job)?;
        let (format_id, text) = match &from_scm {
            Some((format, text, ..)) => (format.as_str(), text.as_str()),
            None => (job.format.as_str(), job.pipeline.as_str()),
        };
        let format = self.format(format_id)?;
        // The other files the format may ask for come from the same commit; a job that keeps its
        // pipeline looks its repository up only when one is asked.
        let kept = std::cell::OnceCell::new();
        let files = |path: &str| -> Result<Option<String>, String> {
            match &from_scm {
                Some((.., repository)) => repository.read(path),
                None => match kept.get_or_init(|| self.repository_of(&job)) {
                    Ok(repository) => repository.read(path),
                    Err(why) => return Err(why.to_string()),
                },
            }
            .map_err(|e| e.to_string())
        };
        let file = match &from_scm {
            Some((_, _, from, _)) => from.file.clone(),
            None => format.file_names().into_iter().next().unwrap_or_default(),
        };
        let cx = FormatContext {
            job: &job.name,
            settings: &job.settings,
            parameters: &request.parameters,
            file: &file,
            files: job.settings.get("scm").map(|_| &files as &ReadFile<'_>),
        };
        let mut pipeline = format.read_in(&cx, text).map_err(|errors| {
            let said: Vec<String> = errors.iter().map(ToString::to_string).collect();
            let whence = from_scm.as_ref().map(|(_, _, from, _)| format!(" ({} do repositório)", from.file));
            CiError::failed(format!(
                "o pipeline de {}{}: {}",
                job.name,
                whence.unwrap_or_default(),
                said.join("; ")
            ))
        })?;
        pipeline.flow.id = job.name.clone();
        let on: Vec<String> = self.registry.on().iter().map(|plugin| plugin.name().to_owned()).collect();
        for (plugin, what) in pipeline.needs() {
            if !on.contains(&plugin) {
                return Err(CiError::unavailable(format!(
                    "falta o plugin {plugin}: {what} precisa dele, e ele não está ligado"
                )));
            }
        }
        let catalog = self.catalog();
        for node in &pipeline.flow.nodes {
            if catalog.get(&node.kind, node.version).is_none() {
                return Err(CiError::unavailable(format!(
                    "o passo {} usa {}, que nenhum plugin ligado oferece",
                    node.id, node.kind
                )));
            }
        }
        request.parameters = parameters::complete(&pipeline.parameters, &request.parameters);
        if !pipeline.parameters.is_empty() {
            let mut entity = EntityInfo::new("Parameters");
            entity.fields = pipeline.parameters.clone();
            check_settings(&entity, &Value::Object(request.parameters.clone())).map_err(|problems| {
                problems.into_iter().next().unwrap_or_else(|| CiError::failed("parâmetros"))
            })?;
        }
        let objective = asked
            .or_else(|| job.description.clone())
            .or_else(|| pipeline.description.clone())
            .map(|text| rpw_plugin_api::objective_cut(&text));
        let input = lifecycle::start_item(&job.name, &request.parameters);
        let mut extras = lifecycle::Extras::of(&pipeline);
        extras.pipeline_from = from_scm.map(|(_, _, from, _)| from);
        extras.asked = self.asked_of(&request, &pipeline, &extras)?;
        extras.weight = lifecycle::weight_of(&pipeline, &request.parameters);
        let extras = extras.to_value();
        let mut run = Request::new(pipeline.flow.clone())
            .starting(&pipeline.start, vec![input])
            .priority(request.priority);
        if let Some(actor) = &request.actor {
            run = run.by(actor);
        }
        if job.coalesce {
            run = run.key(format!("{}\u{1f}{}", job.name, Value::Object(request.parameters.clone())));
        }
        let _one = self.requests.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let run_id = self.runtime().enqueue(run).map_err(runtime_error)?;
        let db = self.db();
        if let Some(existing) = model::build_by_run(&db, &run_id)? {
            return Ok(Ticket { number: existing.number, joined: true });
        }
        let number = model::next_number(&db, &job.name)?;
        model::insert_build(
            &db,
            &model::BuildRow {
                job: job.name.clone(),
                number,
                run_id,
                flow: pipeline.flow.to_json(),
                cause: request.cause,
                actor: request.actor,
                parameters: request.parameters,
                origin: None,
                created_ms: self.store.now_ms(),
                extras,
                objective,
            },
        )?;
        Ok(Ticket { number, joined: false })
    }

    fn view(&self, row: model::BuildRow) -> Result<Build, CiError> {
        let runtime = self.runtime();
        let record = runtime.get(&row.run_id).map_err(runtime_error)?;
        let parts = runtime.parts(&row.run_id).map_err(runtime_error)?;
        let (status, reason) = model::status_of(&record, &parts);
        let commit = model::commit_of(&self.db(), &row.job, row.number)?;
        let machine = self.machine_of(&row.run_id, status == BuildStatus::Running)?;
        Ok(Build {
            job: row.job,
            number: row.number,
            status,
            cause: row.cause,
            objective: row.objective,
            actor: row.actor,
            parameters: row.parameters,
            origin: row.origin,
            created_ms: row.created_ms,
            ended_ms: record.ended_ms,
            priority: record.priority,
            joined: record.joined,
            reason,
            commit,
            worker: record.worker,
            machine,
            run_id: row.run_id,
        })
    }

    /// The build `number` of `job`.
    pub fn build(&self, job: &str, number: u64) -> Result<Build, CiError> {
        let row = model::build(&self.db(), job, number)?;
        self.view(row)
    }

    /// The builds of `job`, the newest first.
    pub fn builds(&self, job: &str) -> Result<Vec<Build>, CiError> {
        let rows = model::builds_of(&self.db(), job)?;
        rows.into_iter().map(|row| self.view(row)).collect()
    }

    /// The builds that wait, in the order they leave the queue.
    pub fn queue(&self) -> Result<Vec<Build>, CiError> {
        let records = self.runtime().queue().map_err(runtime_error)?;
        let mut builds = Vec::new();
        for record in records {
            let row = model::build_by_run(&self.db(), &record.id)?;
            if let Some(row) = row {
                builds.push(self.view(row)?);
            }
        }
        Ok(builds)
    }

    /// The stages of the build `number` of `job`, with its steps.
    pub fn stages(&self, job: &str, number: u64) -> Result<Vec<Stage>, CiError> {
        let row = model::build(&self.db(), job, number)?;
        let flow = FlowDefinition::from_json(&row.flow).map_err(|e| CiError::failed(e.to_string()))?;
        let runtime = self.runtime();
        // How the run is comes first: a step that settles meanwhile is read as settled.
        let run = runtime.get(&row.run_id).map_err(runtime_error)?.status;
        let times = runtime.step_times(&row.run_id).map_err(runtime_error)?;
        let starts = times.into_iter().map(|(node, start, _)| (node, start)).collect();
        let parts = runtime.parts(&row.run_id).map_err(runtime_error)?;
        // What the running steps do now, as who runs them says (#1208, #1209).
        Ok(model::stages_of(&flow, run, &parts, &starts, &self.activities_of(&row.run_id)))
    }

    /// The series of CPU and memory of each step of the build `number` of `job` that ran
    /// programs, with the peak and the average, kept while it ran and after (#1208).
    pub fn usage(&self, job: &str, number: u64) -> Result<Vec<StepUsage>, CiError> {
        model::build(&self.db(), job, number)?;
        model::usage_of(&self.db(), job, number)
    }

    /// When each stage of the build began and ended, in ms: `(stage, first, last)`. The steps keep
    /// when they started and ended, so a stage that wrote one line, or none, still says how long it
    /// took; a step still running counts up to now. A build kept before steps had times falls back
    /// to the lines its steps wrote, and a stage whose lines all came at one instant says no time
    /// rather than 0 (#919, #1230).
    pub fn stage_times(&self, job: &str, number: u64) -> Result<Vec<(String, i64, i64)>, CiError> {
        let row = model::build(&self.db(), job, number)?;
        let stages = self.stages(job, number)?;
        let kept = self.runtime().step_times(&row.run_id).map_err(runtime_error)?;
        let now = self.store().now_ms();
        let lines = self.build_log(job, number, 0)?;
        let mut out = Vec::new();
        for stage in &stages {
            let ran: Vec<(i64, i64)> = kept
                .iter()
                .filter(|(node, ..)| stage.steps.iter().any(|step| &step.node == node))
                .map(|(_, start, end)| (*start, end.unwrap_or(now)))
                .collect();
            if let (Some(first), Some(last)) = (ran.iter().map(|r| r.0).min(), ran.iter().map(|r| r.1).max())
            {
                out.push((stage.name.clone(), first, last));
                continue;
            }
            let mine: Vec<i64> = lines
                .iter()
                .filter(|line| stage.steps.iter().any(|step| step.node == line.step))
                .map(|line| line.at_ms)
                .collect();
            if let (Some(first), Some(last)) = (mine.iter().min(), mine.iter().max())
                && last > first
            {
                out.push((stage.name.clone(), *first, *last));
            }
        }
        Ok(out)
    }

    /// The plugins the build uses: those that bring its kinds of step, and those its job's
    /// pipeline names (its code, its agent, its publishers), by name (#919).
    pub fn plugins_of(&self, job: &str, number: u64) -> Result<Vec<String>, CiError> {
        let owners = self.registry.step_owners();
        let mut used: std::collections::BTreeSet<String> = self
            .stages(job, number)?
            .iter()
            .flat_map(|stage| stage.steps.iter())
            .filter_map(|step| owners.get(&step.kind).cloned())
            .collect();
        if let Ok(spec) = self.job(job)
            && let Ok(format) = self.format(&spec.format)
            && let Ok(pipeline) = format.read(&spec.name, &spec.pipeline)
        {
            used.extend(pipeline.needs().into_iter().map(|(plugin, _)| plugin));
            used.insert(format_owner(self, &spec.format));
        }
        used.retain(|name| !name.is_empty());
        Ok(used.into_iter().collect())
    }

    /// Whether the server drains (#1153): no build starts until it stops draining.
    pub fn draining(&self) -> bool {
        match &self.drain_file {
            Some(file) => file.exists(),
            None => self.drain_memory.load(Ordering::SeqCst),
        }
    }

    /// Starts (`true`) or stops draining: see [`Ci::draining`].
    pub fn set_draining(&self, on: bool) -> Result<(), CiError> {
        *self.drain_reason.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.mark_draining(on)
    }

    /// Starts draining, saying `reason` to who asks why no build starts.
    pub fn drain_for(&self, reason: &str) -> Result<(), CiError> {
        *self.drain_reason.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(reason.to_owned());
        self.mark_draining(true)
    }

    /// Why no build starts, in words, while it drains: "drenando: atualizando o servidor".
    pub fn drain_words(&self) -> Option<String> {
        if !self.draining() {
            return None;
        }
        let reason = self.drain_reason.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        Some(format!("drenando: {}", reason.as_deref().unwrap_or("não começa build novo")))
    }

    fn mark_draining(&self, on: bool) -> Result<(), CiError> {
        match &self.drain_file {
            Some(file) if on => std::fs::write(file, b"drenando\n")
                .map_err(|e| CiError::failed(format!("{}: {e}", file.display()))),
            Some(file) => match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(CiError::failed(format!("{}: {e}", file.display())))
                }
                _ => Ok(()),
            },
            None => {
                self.drain_memory.store(on, Ordering::SeqCst);
                Ok(())
            }
        }
    }

    /// Where the drain is: whether it drains, the builds running (job, number, who runs them, since
    /// when) and how many wait in the queue. What `GET /api/ci/drain` and `rpw drenar` show.
    pub fn drain_report(&self) -> Result<DrainReport, CiError> {
        let mut running = Vec::new();
        // The queue holds what waits; what runs is read from the builds of each job.
        let queued = self.queue()?.len();
        // The names first: the database's lock goes before each job's builds are read.
        let names = model::job_names(&self.db())?;
        for name in names {
            for build in self.builds(&name)? {
                if build.status != BuildStatus::Running || build.worker.is_none() {
                    continue;
                }
                let since = self.build_log(&build.job, build.number, 0)?.first().map(|line| line.at_ms);
                running.push(DrainRunning {
                    job: build.job,
                    number: build.number,
                    worker: build.worker,
                    since_ms: since.unwrap_or(build.created_ms),
                });
            }
        }
        let draining = self.draining();
        let reason = self.drain_reason.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        Ok(DrainReport {
            draining,
            running,
            queued,
            reason: reason.filter(|_| draining),
            now_ms: self.store.now_ms(),
        })
    }

    /// Interrupts the builds the executors `workers` of this server run, saying `reason`: their
    /// steps are stopped with what they started, as a cancel does, and the build ends as
    /// interrupted. What the server does when it is told to stop and its drain ran out of time
    /// (#1172, #1153). How many.
    pub fn interrupt_local(&self, workers: &[String], reason: &str) -> Result<usize, CiError> {
        let runtime = self.runtime();
        let mut stopped = 0;
        for worker in workers {
            for run in runtime.held_by(worker).map_err(runtime_error)? {
                runtime.cancel(&run, &format!("{} {reason}", model::INTERRUPTED)).map_err(runtime_error)?;
                stopped += 1;
            }
        }
        Ok(stopped)
    }

    /// Cancels the build `number` of `job`, saying `reason`; where it is after.
    pub fn cancel(&self, job: &str, number: u64, reason: &str) -> Result<BuildStatus, CiError> {
        let row = model::build(&self.db(), job, number)?;
        let status = self.runtime().cancel(&row.run_id, reason).map_err(runtime_error)?;
        // An agent that holds it and does not run it would never stop it (#1374).
        if status == ravenrs_flows_runtime::RunStatus::Running {
            self.cancel_not_run(&row.run_id, reason)?;
        }
        Ok(self.build(job, number)?.status)
    }

    /// Asks for the build `number` of `job` again, with the same parameters and the same flow;
    /// the number of the new build.
    pub fn rebuild(&self, job: &str, number: u64, actor: Option<&str>) -> Result<u64, CiError> {
        self.not_the_update(job)?;
        let row = model::build(&self.db(), job, number)?;
        let objective = format!("repete o #{number}: {}", row.objective.as_deref().unwrap_or(NO_OBJECTIVE));
        let objective = rpw_plugin_api::objective_cut(&objective);
        self.ask_again(job, number, actor, format!("repetição do #{number}"), Some(objective))
    }

    /// Asks for the build `number` of `job` again, saying `cause` and what it is for; its new number.
    pub(crate) fn ask_again(
        &self,
        job: &str,
        number: u64,
        actor: Option<&str>,
        cause: String,
        objective: Option<String>,
    ) -> Result<u64, CiError> {
        let row = model::build(&self.db(), job, number)?;
        let _one = self.requests.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let run_id = self.runtime().rerun(&row.run_id, Revision::Original).map_err(runtime_error)?;
        let db = self.db();
        let next = model::next_number(&db, job)?;
        model::insert_build(
            &db,
            &model::BuildRow {
                job: job.to_owned(),
                number: next,
                run_id,
                flow: row.flow,
                cause,
                objective,
                actor: actor.map(str::to_owned),
                parameters: row.parameters,
                origin: Some(number),
                created_ms: self.store.now_ms(),
                extras: row.extras,
            },
        )?;
        Ok(next)
    }

    /// Moves the build `number` of `job` in the queue.
    pub fn set_priority(&self, job: &str, number: u64, priority: i32) -> Result<(), CiError> {
        let row = model::build(&self.db(), job, number)?;
        self.runtime().set_priority(&row.run_id, priority).map_err(runtime_error)
    }

    /// Keeps `attachment` with the build `number` of `job`; its id. The bytes go with the
    /// build when the retention takes it.
    pub fn attach(&self, job: &str, number: u64, attachment: &Attachment) -> Result<i64, CiError> {
        let row = model::build(&self.db(), job, number)?;
        let blob = self
            .runtime()
            .put_blob(&row.run_id, &attachment.mime, &attachment.bytes)
            .map_err(runtime_error)?;
        let id = model::insert_attachment(&self.db(), job, number, attachment, &blob.location)?;
        // What the build left running is also counted, for the metrics (#964).
        if attachment.kind == leftovers::KIND
            && let Ok(left) = serde_json::from_slice(&attachment.bytes)
        {
            model::count_leftovers(&self.db(), job, &left)?;
        }
        Ok(id)
    }

    /// What the build `number` of `job` left.
    pub fn attachments(&self, job: &str, number: u64) -> Result<Vec<AttachmentRef>, CiError> {
        model::attachments(&self.db(), job, number)
    }

    /// The bytes of the attachment `id`.
    pub fn attachment_bytes(&self, id: i64) -> Result<Vec<u8>, CiError> {
        let (mime, size, location) = model::attachment_blob(&self.db(), id)?;
        self.runtime()
            .blob(&BinaryRef { mime, size, location })
            .map_err(runtime_error)?
            .ok_or_else(|| CiError::unavailable(format!("os bytes do anexo {id} já foram apagados")))
    }

    /// What the builds of `job` left of `kind` (`artifact`, `junit`): of the build `number`, or
    /// of every build of the job kept when `None` (the trend of its tests), the newest build
    /// first. What [`Host::attachments`](rpw_plugin_api::Host::attachments) gives a plugin.
    pub fn attachments_of(
        &self,
        job: &str,
        number: Option<u64>,
        kind: &str,
    ) -> Result<Vec<AttachmentInfo>, CiError> {
        model::attachment_infos(&self.db(), job, number, kind)
    }

    /// The attachment `id` with its bytes, read once from the blob of the queue
    /// ([`attachment_bytes`](Self::attachment_bytes)). What
    /// [`Host::attachment`](rpw_plugin_api::Host::attachment) gives a plugin.
    pub fn attachment(&self, id: i64) -> Result<(AttachmentInfo, Vec<u8>), CiError> {
        let info = model::attachment_info(&self.db(), id)?;
        Ok((info, self.attachment_bytes(id)?))
    }

    /// Shares this core, held in an `Arc`, with what needs it while the server runs: the hosts of
    /// the plugins read what builds left through it
    /// ([`Host::attachments`](rpw_plugin_api::Host::attachments)), and a job saved or applied
    /// has its triggers watched again ([`watch_job`](Self::watch_job)). The server does it when
    /// it starts; a core never shared answers the hosts [`CiError::Unavailable`] and watches no
    /// trigger of a job saved later. Calling it again changes nothing. Weak: the core holds the
    /// hosts. Whoever holds the core in an `Arc` calls it: the server, and tests.
    pub fn share(self: &Arc<Self>) {
        let _ = self.shared.set(Arc::downgrade(self));
        let lent: Weak<dyn host::Attachments> = Arc::downgrade(self) as Weak<dyn host::Attachments>;
        self.registry.lend_attachments(lent);
    }

    /// Takes the build due first and runs it, as `worker`, with everything around its steps (its
    /// folder, its code, the post steps, publishers, status and notices: see `lifecycle`); the
    /// job and number, or `None` when nothing was due. Once it ends, the job's retention runs.
    pub fn work_once(&self, worker: &str) -> Result<Option<(String, u64)>, CiError> {
        self.work(worker, false)
    }

    /// Runs the update of the server, when it was asked for (#1168): what a server with no executors of
    /// its own calls, as no agent takes that build.
    pub fn work_update(&self, worker: &str) -> Result<Option<(String, u64)>, CiError> {
        self.work(worker, true)
    }

    fn work(&self, worker: &str, only_update: bool) -> Result<Option<(String, u64)>, CiError> {
        let runtime = self.runtime();
        let Some(run_id) = self.claim_local(&runtime, worker, only_update)? else { return Ok(None) };
        let row = model::build_by_run(&self.db(), &run_id)?;
        let Some(row) = row else {
            // A run of the same queue that is not a build: the Test Studio's, say.
            runtime.execute(&run_id, worker).map_err(runtime_error)?;
            return Ok(None);
        };
        self.run_build(&runtime, &row, worker)?;
        self.prune_job(&row.job)?;
        Ok(Some((row.job, row.number)))
    }

    /// Runs whatever is due, one after another, until nothing is; how many it ran.
    pub fn work_until_idle(&self, worker: &str) -> Result<usize, CiError> {
        let mut ran = 0;
        while self.work_once(worker)?.is_some() {
            ran += 1;
        }
        Ok(ran)
    }

    /// How many builds the retention of `job` keeps, when it keeps a number (#969).
    pub fn kept_builds(&self, job: &str) -> Option<u32> {
        self.keep_builds_of(&self.job(job).ok()?)
    }

    /// What the job `spec` is for (#1214): its own description, from the configuration of the
    /// server, or else its pipeline's `[pipeline].description`; `None` when neither says.
    pub fn job_objective(&self, spec: &JobSpec) -> Option<String> {
        spec.description.clone().or_else(|| {
            let format = self.format(&spec.format).ok()?;
            format.read(&spec.name, &spec.pipeline).ok()?.description
        })
    }

    /// The job's own number, from the configuration of the server, or else the pipeline's `keep`
    /// (`.rpw.toml`, a `logRotator` converted): in 0.1.3 the pipeline's was read and never
    /// used, and a job kept every build (#803, test of the real world).
    fn keep_builds_of(&self, spec: &JobSpec) -> Option<u32> {
        spec.keep_builds.or_else(|| {
            let format = self.format(&spec.format).ok()?;
            format.read(&spec.name, &spec.pipeline).ok()?.keep_builds
        })
    }

    /// Forgets the ended builds of `job` its retention no longer keeps, with what they left;
    /// how many.
    pub fn prune_job(&self, job: &str) -> Result<usize, CiError> {
        let Ok(spec) = self.job(job) else { return Ok(0) };
        let keep_builds = self.keep_builds_of(&spec);
        if keep_builds.is_none() && spec.keep_days.is_none() {
            return Ok(0);
        }
        let retention = Retention {
            flow_id: Some(job.to_owned()),
            keep_last: keep_builds.map(|n| n as usize),
            older_than_ms: spec.keep_days.map(|days| u64::from(days) * DAY_MS),
            ..Retention::default()
        };
        // Without a number of days, every ended build past the number kept goes, however new.
        let retention = if retention.older_than_ms.is_none() {
            Retention { older_than_ms: Some(0), ..retention }
        } else {
            retention
        };
        let runtime = self.runtime();
        runtime.prune(&retention).map_err(runtime_error)?;
        let rows = model::builds_of(&self.db(), job)?;
        let mut forgotten = 0;
        for row in rows {
            if runtime.get(&row.run_id).is_err() {
                model::delete_build(&self.db(), job, row.number)?;
                forgotten += 1;
            }
        }
        Ok(forgotten)
    }

    /// Runs the retention of every job; how many builds it forgot.
    pub fn prune(&self) -> Result<usize, CiError> {
        let mut forgotten = 0;
        // The names first: a guard in the head of the loop would hold the file through it.
        let jobs = model::job_names(&self.db())?;
        for job in jobs {
            forgotten += self.prune_job(&job)?;
        }
        Ok(forgotten)
    }
}

impl Ci {
    /// Starts every trigger the jobs' settings name, as `{"triggers": [{"id": "cron", ...}]}`,
    /// each with its entry as its settings and this core to ask for builds with; what could not be
    /// watched, in words, also written to the server's log. Call it again after jobs or plugins
    /// change: each trigger is told to stop watching the job first.
    pub fn watch_triggers(self: &Arc<Self>) -> Vec<String> {
        let mut problems = Vec::new();
        let jobs = match self.jobs() {
            Ok(jobs) => jobs,
            Err(e) => return vec![format!("os jobs: {e}")],
        };
        let triggers: Vec<_> = self.registry.on().iter().flat_map(|plugin| plugin.triggers()).collect();
        for job in &jobs {
            problems.extend(self.watch_one(job, &triggers));
        }
        problems
    }

    /// Watches again the triggers of the job `name` only, as [`watch_triggers`](Self::watch_triggers)
    /// does for all: what a job saved or applied while the server runs needs. A job that is no
    /// more is let go by every trigger. Through the core [`share`](Self::share)d, since a trigger
    /// keeps the core to ask for builds with; a core never shared says so and watches nothing.
    pub fn watch_job(&self, name: &str) -> Vec<String> {
        let Some(me) = self.shared.get().and_then(Weak::upgrade) else {
            return vec![format!("o gatilho de {name}: o núcleo não foi compartilhado (Ci::share)")];
        };
        let triggers: Vec<_> = self.registry.on().iter().flat_map(|plugin| plugin.triggers()).collect();
        match self.job(name) {
            Ok(job) => me.watch_one(&job, &triggers),
            Err(_) => {
                for trigger in &triggers {
                    trigger.unwatch(name);
                }
                Vec::new()
            }
        }
    }

    /// Lets every trigger go of `job`, then watches the ones its settings name.
    fn watch_one(self: &Arc<Self>, job: &JobSpec, triggers: &[Arc<dyn Trigger>]) -> Vec<String> {
        let mut problems = Vec::new();
        for trigger in triggers {
            trigger.unwatch(&job.name);
        }
        for entry in lifecycle::uses(&job.settings, "triggers") {
            let id = entry.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
            let said = match triggers.iter().find(|trigger| trigger.id() == id) {
                Some(trigger) => match trigger.watch(&job.name, &entry, self.clone()) {
                    Ok(()) => None,
                    Err(e) => Some(format!("o gatilho {id} de {}: {e}", job.name)),
                },
                None => Some(format!("o gatilho {id} de {}: falta o plugin que o traz", job.name)),
            };
            if let Some(said) = said {
                self.log.write(&said);
                problems.push(said);
            }
        }
        problems
    }

    /// Stops every trigger watching every job: what the server does before it stops.
    pub fn unwatch_triggers(&self) {
        let names = self.jobs().map(|jobs| jobs.into_iter().map(|job| job.name).collect::<Vec<_>>());
        for trigger in self.registry.on().iter().flat_map(|plugin| plugin.triggers()) {
            for name in names.iter().flatten() {
                trigger.unwatch(name);
            }
        }
    }
}

impl Ci {
    fn vault(&self) -> Result<&credentials::Credentials, CiError> {
        self.credentials
            .as_deref()
            .ok_or_else(|| CiError::unavailable("um núcleo em memória não tem cofre de credenciais"))
    }

    /// Seals `fields` as the credential `name` of the kind `kind` (a kind a plugin on brings),
    /// checked against the kind's form; saved again, its value is rotated (and its description
    /// kept unless a new one is given). `by` is who made it, and the audit says it.
    pub fn save_credential(
        &self,
        name: &str,
        kind: &str,
        fields: &Value,
        description: Option<&str>,
        by: Option<&str>,
    ) -> Result<(), CiError> {
        let existed = self.credentials()?.iter().any(|credential| credential.name == name);
        let done = self.seal_credential(name, kind, fields, description, by);
        let what = if existed { "girar" } else { "criar" };
        self.store.audit(
            &who_did(by),
            Permission::Secrets,
            &format!("{what} a credencial {name} ({kind})"),
            done.is_ok(),
        );
        done
    }

    fn seal_credential(
        &self,
        name: &str,
        kind: &str,
        fields: &Value,
        description: Option<&str>,
        by: Option<&str>,
    ) -> Result<(), CiError> {
        let found = self
            .registry
            .on()
            .iter()
            .flat_map(|plugin| plugin.credential_kinds())
            .find(|candidate| candidate.id() == kind)
            .ok_or_else(|| {
                CiError::settings("kind", format!("nenhum plugin ligado traz credenciais do tipo {kind}"))
            })?;
        check_settings(&found.fields(), fields).map_err(|problems| {
            problems.into_iter().next().unwrap_or_else(|| CiError::failed("os campos da credencial"))
        })?;
        let secret = found.secret(fields);
        if secret.is_empty() {
            return Err(CiError::settings(kind, "a credencial não tem o valor que o tipo dá aos plugins"));
        }
        let mut hidden = found.hidden(fields);
        hidden.retain(|value| !value.is_empty());
        let description = description.map(str::trim).filter(|d| !d.is_empty());
        self.vault()?.save(name, kind, fields, (secret, hidden), description, by)
    }

    /// Every credential, with no value, each with the jobs and plugins that name it.
    pub fn credentials(&self) -> Result<Vec<credentials::CredentialInfo>, CiError> {
        let mut list = match &self.credentials {
            Some(vault) => vault.list()?,
            None => return Ok(Vec::new()),
        };
        let jobs = self.jobs()?;
        let plugins: Vec<(String, Value)> =
            self.registry.list()?.into_iter().map(|view| (view.name, view.settings)).collect();
        for credential in &mut list {
            for job in &jobs {
                if names_credential(&job.settings, &credential.name)
                    || pipeline_names_credential(&job.pipeline, &credential.name)
                {
                    credential.used_by.push(format!("job {}", job.name));
                }
            }
            for (plugin, settings) in &plugins {
                if names_credential(settings, &credential.name) {
                    credential.used_by.push(format!("plugin {plugin}"));
                }
            }
        }
        Ok(list)
    }

    /// Revokes the credential `name` and forgets it; `by` is who did it, and the audit says it.
    pub fn delete_credential(&self, name: &str, by: Option<&str>) -> Result<(), CiError> {
        let done = self.vault().and_then(|vault| vault.delete(name));
        self.store.audit(
            &who_did(by),
            Permission::Secrets,
            &format!("apagar a credencial {name}"),
            done.is_ok(),
        );
        done
    }
}

/// Who did something to the vault, as the audit names them: `pessoa:ana`, or the server itself.
fn who_did(by: Option<&str>) -> String {
    by.map_or_else(|| "rpw".to_owned(), |by| format!("pessoa:{by}"))
}

/// Whether some text of `settings` names the credential `name`: `"github"`, or a field of it,
/// `"github:user"`.
fn names_credential(settings: &Value, name: &str) -> bool {
    match settings {
        Value::String(text) => text == name || credentials::field_of(text).0 == name && text.contains(':'),
        Value::Array(items) => items.iter().any(|item| names_credential(item, name)),
        Value::Object(fields) => fields.values().any(|value| names_credential(value, name)),
        _ => false,
    }
}

/// Whether a pipeline names the credential `name` in quotes, as a `credentials` table or a
/// `withCredentials` of a Jenkinsfile do.
fn pipeline_names_credential(pipeline: &str, name: &str) -> bool {
    ['"', '\''].iter().any(|quote| {
        pipeline.contains(&format!("{quote}{name}{quote}")) || pipeline.contains(&format!("{quote}{name}:"))
    })
}

impl Builds for Ci {
    fn request(&self, request: BuildRequest) -> Result<u64, CiError> {
        self.request_build(request).map(|ticket| ticket.number)
    }

    fn scan(&self, job: &str) -> Result<Vec<String>, CiError> {
        Ci::scan(self, job)
    }
}

/// The core's clock, handed to the queue.
struct ClockOf(Arc<dyn Clock>);

impl Clock for ClockOf {
    fn now_ms(&self) -> i64 {
        self.0.now_ms()
    }

    fn sleep_ms(&self, ms: u64) {
        self.0.sleep_ms(ms);
    }
}

/// Threads that take builds from the queue and run them, each as a worker of its own.
pub struct Executors {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    names: Vec<String>,
}

impl std::fmt::Debug for Executors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Executors").field("threads", &self.threads.len()).finish()
    }
}

impl Executors {
    /// `count` executors on `ci`, looking at the queue every `poll` when it is empty. With none,
    /// the server runs no build itself and leaves every one to its agents.
    pub fn start(ci: Arc<Ci>, count: usize, poll: Duration) -> Self {
        ci.set_own_executors(count);
        for said in yielding::prepare().into_iter().chain(leftovers::sweep_abandoned()) {
            ci.log().write(&said);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let names: Vec<String> = (1..=count).map(|n| format!("executor-{n}")).collect();
        let threads = (1..=count)
            .filter_map(|n| {
                let (ci, stop) = (ci.clone(), stop.clone());
                let name = format!("executor-{n}");
                std::thread::Builder::new()
                    .name(name.clone())
                    .spawn(move || {
                        while !stop.load(Ordering::SeqCst) {
                            match ci.work_once(&name) {
                                Ok(Some(_)) => {}
                                Ok(None) => std::thread::sleep(poll),
                                Err(e) => {
                                    ci.log().write(&format!("{name}: {e}"));
                                    std::thread::sleep(poll);
                                }
                            }
                        }
                    })
                    .ok()
            })
            .collect();
        Self { stop, threads, names }
    }

    /// Stops taking builds and waits up to `grace` for the ones running to end; past it, they are
    /// interrupted on `ci` (their steps stopped with what they started, #1172) and it waits for
    /// them to end so. How many it interrupted.
    pub fn stop_within(self, ci: &Ci, grace: Duration) -> usize {
        self.stop.store(true, Ordering::SeqCst);
        let until = std::time::Instant::now() + grace;
        while std::time::Instant::now() < until && self.threads.iter().any(|t| !t.is_finished()) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut interrupted = 0;
        if self.threads.iter().any(|t| !t.is_finished()) {
            interrupted = ci
                .interrupt_local(&self.names, "o servidor parou antes de o build terminar")
                .unwrap_or_else(|e| {
                    ci.log().write(&format!("interromper os builds ao parar: {e}"));
                    0
                });
        }
        for thread in self.threads {
            let _ = thread.join();
        }
        interrupted
    }

    /// Stops taking builds and waits for the ones running to end.
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        for thread in self.threads {
            let _ = thread.join();
        }
    }
}

impl host::Attachments for Ci {
    fn of_job(&self, job: &str, number: Option<u64>, kind: &str) -> Result<Vec<AttachmentInfo>, CiError> {
        self.attachments_of(job, number, kind)
    }

    fn one(&self, id: i64) -> Result<(AttachmentInfo, Vec<u8>), CiError> {
        self.attachment(id)
    }

    fn snapshot(&self) -> Result<rpw_plugin_api::CiSnapshot, CiError> {
        Ci::snapshot(self)
    }

    fn summary(&self, job: &str, number: u64) -> Result<serde_json::Value, CiError> {
        serde_json::to_value(Ci::summary(self, job, number)?).map_err(|e| CiError::failed(e.to_string()))
    }

    fn attach(&self, job: &str, number: u64, attachment: &Attachment) -> Result<i64, CiError> {
        Ci::attach(self, job, number, attachment)
    }

    fn hold(&self, machine: &str, until_ms: i64, reason: &str, by: &str) -> Result<bool, CiError> {
        self.hold_free_machine(machine, until_ms, reason, by)
    }
}

/// The plugin on that reads pipelines of the format `id`; empty when none does.
fn format_owner(ci: &Ci, id: &str) -> String {
    ci.registry
        .on()
        .iter()
        .find(|plugin| plugin.pipeline_formats().iter().any(|format| format.id() == id))
        .map(|plugin| plugin.name().to_owned())
        .unwrap_or_default()
}
