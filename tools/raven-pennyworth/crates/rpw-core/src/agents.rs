//! Build agents: the server's side of `rpw-agent`, the program that runs builds elsewhere
//! (another machine, another user) and connects out to the server.
//!
//! # Its role
//!
//! The server keeps the queue, the log, the attachments and the status of every build; an agent
//! takes a build by a lease of the queue and runs its life (see [`lifecycle`](crate::Ci::run_order))
//! in a folder of its own, with only the plugins the build needs. Nothing is opened where the
//! agent runs: it speaks HTTP to the server and hears it over Server-Sent Events.
//!
//! # How a job picks its agent
//!
//! - `agent = { label = "linux" }` in a pipeline is [`Pipeline::agent`](rpw_plugin_api::Pipeline::agent),
//!   kept with the build. Such a build leaves the queue only for an agent with the label; the
//!   server's own executors never take it.
//! - `agent = "any"`, or none: any agent, or an executor of the server.
//! - With no agent connected that has the label, the core looks for an [`AgentTemplate`] with the
//!   label and asks the [`AgentLauncher`] it names to bring one up, with a token used once. An
//!   agent brought up that stays idle past the template's idle time is taken down.
//! - Among the agents that may take a build, the idlest machine is offered it first (#1215): see
//!   [`machines`](crate::machines). One whose machine is busy says so at its hello, with no
//!   executor free, and takes nothing new.
//! - `agent = { docker = {…} }` names a launcher itself: it brings up an agent for that build only,
//!   with the label `build:<job>#<number>`, taken down when the build ends.
//!
//! # How an agent gets in
//!
//! A token used once ([`Ci::agent_token`], or a launcher's [`LaunchRequest::token`]) is kept only
//! as its SHA-256 and lasts [`TOKEN_MS`]. `POST /api/ci/agentes/entrar` spends it and makes the
//! agent a key of `ravenrs-app-server` (`rvk_…`) for the user `agente:<name>` with the role
//! [`ROLE_AGENT`], which opens the routes of agents and nothing else. The agent keeps the key and
//! comes back with it after it falls. [`Ci::remove_agent`] revokes it.
//!
//! # When an agent falls
//!
//! Its builds stay held by `agente/<name>` in the queue. While it says hello (every few seconds),
//! the server renews their leases. When it goes quiet, the server goes on renewing them for the
//! grace time ([`Ci::set_agent_grace`]), so no one else takes them:
//!
//! - an agent that lost the network sends again what it kept, and the server drops what it already
//!   has (by the agent's session and the place of each line);
//! - an agent that came back as a new process gets its builds again from `pegar`, with the
//!   checkpoint of the queue, and resumes them (`Lease::run`, with the `reconcile` of the step that
//!   was running);
//! - past the grace time, the build ends as interrupted, with its commit's status and notices, and
//!   the agent that comes back later is told to forget it.
//!
//! # The routes
//!
//! Under `/api/ci/agentes/`, JSON unless said: `entrar` (open), `oi`, `pegar`, `passos`, `log`,
//! `codigo`, `anexo` (raw bytes, in parts), `desfecho`, `fim` and `segredo`, each for the agent the
//! key is of. `GET /api/ci/agents` lists the agents for anyone signed in. The doorbell is the topic
//! `agente-<name>` of the live channel: `trabalho` (there is a build for it) and `cancelar`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ravenrs_app::UserDirectory;
use ravenrs_app_server::{ApiRequest, ApiResponse, Caller, LiveChannels};
use ravenrs_flows::{Catalog, FlowDefinition, RunOutcome};
use ravenrs_flows_runtime::{Held, Lease, RunStatus, Runtime, StepRecord, StoreError};
use ravenrs_metrics::MachineSampler;
use rpw_plugin_api::{
    Activity, AgentArgs, AgentLauncher, Attachment, BuildStatus, CiError, HostCheck, HostView, LaunchRequest,
    LaunchedAgent, PLUGIN_KEY, Permission, Place, Use,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::capabilities::Capabilities;
use crate::capacity::{Capacity, Held as NoRoom, MemoryGroup, Reading, Room, Rules};
use crate::host::Secrets;
use crate::lifecycle::{BuildLogger, BuildOrder, Extras};
use crate::machines::{Candidate, History, IdleRule, Machine, Offers, SAMPLE_MS, decimal};
use crate::model::{self, BuildRow};
use crate::placement::{Mode, Wants};
use crate::update::SERVER;
use crate::{Ci, runtime_error};

pub use joining::{Install, InstallState, NewMachine, NewMachines};
pub use pauses::{
    Again, MOST_MS as MOST_PAUSE_MS, MachineHeld, MachineState, Pause, PauseOrder, clock, start_of_day,
    time_of, utc_offset_ms,
};
pub use placing::{Went, has_path, home_path};
pub use rpw_plugin_api::ROLE_AGENT;

mod admission;
mod joining;
mod pauses;
mod placing;

/// The agent of a job that says only what it needs of a machine: any machine that has it, this
/// server's included.
pub const MACHINE: &str = "machine";

/// How long a token used once lasts.
pub const TOKEN_MS: i64 = 10 * 60 * 1000;

/// How long the builds of an agent that went quiet wait for it, unless the server says otherwise.
pub const DEFAULT_GRACE_MS: u64 = 5 * 60 * 1000;

/// How often an agent says hello.
pub const HELLO_MS: u64 = 5_000;

/// How long since its last hello an agent still counts as connected.
const CONNECTED_MS: i64 = 3 * HELLO_MS as i64;

/// How long an agent has to say, in its hellos, that it runs a build it was given (#1374): past
/// that, and after [`CONFIRM_HELLOS`] hellos that do not name it, the build goes back to the
/// queue. The answer with the build was lost on the way (the server did not answer in time), and
/// the agent asks again for work while the server thinks it runs it.
pub const CONFIRM_MS: i64 = 30_000;

/// How many hellos past [`CONFIRM_MS`] must leave out a build given to the agent before it goes
/// back to the queue: one hello may have been written before the build arrived and come late.
pub const CONFIRM_HELLOS: u32 = 2;

/// The largest part of an attachment an agent sends at once: under the 4 MB a body may have.
pub const PART_BYTES: usize = 2 * 1024 * 1024;

/// The prefix of the name of an agent's user, and of the worker that holds its builds.
const USER_PREFIX: &str = "agente:";
const WORKER_PREFIX: &str = "agente/";

/// The label of the agent a launcher brings up for one build.
pub fn build_label(job: &str, number: u64) -> String {
    format!("build:{job}#{number}")
}

/// The worker that holds the builds of the agent `name` in the queue.
pub fn worker_of(name: &str) -> String {
    format!("{WORKER_PREFIX}{name}")
}

/// The topic of the live channel where the server tells how its agents are: events `agent`, with
/// `{name, state, labels, busy}`, `state` being `conectado`, `sumido` or `removido`. What the
/// screen of agents listens to.
pub const AGENTS_TOPIC: &str = "agentes";

/// The topic of the live channel that rings the agent `name`.
pub fn topic_of(name: &str) -> String {
    format!("agente-{name}")
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ci_agents (
    name TEXT PRIMARY KEY,
    labels TEXT NOT NULL DEFAULT '[]',
    executors INTEGER NOT NULL DEFAULT 1,
    key_id TEXT,
    created_ms INTEGER NOT NULL,
    launched_by TEXT
);
CREATE TABLE IF NOT EXISTS ci_agent_tokens (
    hash TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    labels TEXT NOT NULL DEFAULT '[]',
    executors INTEGER NOT NULL DEFAULT 1,
    expires_ms INTEGER NOT NULL,
    launched_by TEXT
);
CREATE TABLE IF NOT EXISTS ci_agent_log_marks (
    run TEXT NOT NULL,
    session TEXT NOT NULL,
    taken INTEGER NOT NULL,
    PRIMARY KEY (run, session)
);
CREATE TABLE IF NOT EXISTS ci_agent_templates (
    name TEXT PRIMARY KEY,
    body TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS ci_agent_leftovers (
    template TEXT NOT NULL,
    name TEXT NOT NULL,
    since_ms INTEGER NOT NULL,
    PRIMARY KEY (template, name)
);
CREATE TABLE IF NOT EXISTS ci_build_machines (
    run_id TEXT PRIMARY KEY,
    worker TEXT NOT NULL,
    host TEXT NOT NULL,
    cpus INTEGER,
    load_start REAL,
    load_peak REAL
);
CREATE TABLE IF NOT EXISTS ci_machine_states (
    machine TEXT PRIMARY KEY,
    body TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS ci_placement (
    run_id TEXT PRIMARY KEY,
    body TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS ci_past_runs (
    run_id TEXT PRIMARY KEY,
    job TEXT NOT NULL,
    machine TEXT NOT NULL,
    passed INTEGER NOT NULL,
    wait_ms INTEGER NOT NULL,
    prep_ms INTEGER NOT NULL,
    steps_ms INTEGER NOT NULL,
    warm INTEGER NOT NULL,
    rss_peak INTEGER,
    cpu_pct REAL,
    disk_bytes INTEGER,
    forecast_ms INTEGER,
    at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ci_past_runs_job ON ci_past_runs (job, at_ms);
";

/// How long the name of an agent taken down waits for an agent of its template to remove its
/// folder before the server forgets it, saying so (#962).
pub const LEFTOVER_MS: i64 = 30 * 24 * 60 * 60 * 1000;

pub(crate) fn prepare(conn: &Connection) -> Result<(), CiError> {
    conn.execute_batch(SCHEMA).map_err(db)
}

fn db(e: rusqlite::Error) -> CiError {
    CiError::failed(format!("os agentes: {e}"))
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn random() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// Whether `name` may name an agent: letters, digits, `-`, `_` and `.`, up to 64.
fn check_name(name: &str) -> Result<(), CiError> {
    let fits = !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if fits {
        Ok(())
    } else {
        Err(CiError::settings(
            "nome",
            format!("{name} não serve de nome de agente: use letras, números, - _ e ."),
        ))
    }
}

// ----- What goes over the wire -----

/// What an agent says of itself, at every hello.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    /// Its labels.
    #[serde(default)]
    pub labels: Vec<String>,
    /// How many builds it runs at once.
    #[serde(default)]
    pub executors: u32,
    /// How many of them are free now.
    #[serde(default)]
    pub free: u32,
    /// The runs of the builds it runs now.
    #[serde(default)]
    pub running: Vec<String>,
    /// The runs of builds whose folders it still has from a life before, and does not run: the
    /// server says which of them to forget (they ended without it) and gives back the rest.
    #[serde(default)]
    pub left: Vec<String>,
    /// The agents taken down whose folders it was told of and that are no longer there: it
    /// removed them, or found none. The server forgets them; the others it tells again (#962).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    /// The memory it holds with what it runs, in bytes, when it can tell.
    #[serde(default)]
    pub memory_bytes: Option<u64>,
    /// How busy its machine is (#1215). An older agent says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
    /// What its machine is called, when it is not the agent's own name: agents a fleet brought up
    /// on one machine share it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// What its machine can do (#1216): said when it comes in and once a minute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
    /// Which of the paths the server asked about its machine has.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub paths: BTreeMap<String, bool>,
    /// Why it takes no build now, with `free` at 0: its machine is over the load or under the
    /// memory of its rule (`load 56 on 12 CPUs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy_reason: Option<String>,
    /// The load is all that keeps the machine busy: its memory is as its rule asks. A build the ones
    /// that run give the CPU to still comes (#1438).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub busy_cpu: bool,
    /// It lowers the share of a build that gives the CPU to one of higher priority (#1438). An
    /// agent from before that says nothing, and gets no build over what it has left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yields: bool,
    /// How each build it runs shares the machine now, by run, for the ones with something to say:
    /// to whom it gives the CPU, and whether a stage of it has the machine alone (#1438).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sharing: BTreeMap<String, crate::yielding::Sharing>,
    /// What the steps of each build it runs are doing (#1209), by run and by step, as a step of the
    /// server's own executors says it (#1208). A step that ended is no longer here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub activity: BTreeMap<String, BTreeMap<String, Activity>>,
    /// Its limits and how much of them it uses (cores, memory, disk), as it says them.
    #[serde(default)]
    pub limits: Value,
    /// How much of its machine it gives to builds (#1162); `None` counts only its executors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<Capacity>,
    /// The control group that leaves it the least memory, when one has a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<MemoryGroup>,
    /// Its version.
    #[serde(default)]
    pub version: String,
    /// The life of its process: a new one each time it starts, so the server knows which builds it
    /// lost and has to be given again.
    pub session: String,
}

/// What an agent sends to get in: its name, the token used once, and its hello.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Join {
    /// Its name.
    pub name: String,
    /// The token used once.
    pub token: String,
    /// What it says of itself.
    pub hello: Hello,
}

/// What an agent got in with: its key, to keep.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Joined {
    /// The key it presents from now on.
    pub key: String,
}

/// A build an agent is told to stop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cancel {
    /// The run.
    pub run: String,
    /// Why.
    pub reason: String,
}

/// What the server answers a hello.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HelloAnswer {
    /// Builds someone asked to cancel.
    pub cancel: Vec<Cancel>,
    /// Builds that are no longer the agent's (they ended without it): it stops them and removes
    /// their folders.
    pub forget: Vec<String>,
    /// Agents of its template the server took down (#938): their folders, beside its own, are
    /// left there when no one else could remove them (another `usuario`, another machine). The
    /// agent, the same user on the same machine, removes each one that is not in use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leftovers: Vec<String>,
    /// Paths that builds in the queue name: its next hello says which of them its machine has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// The server does not know what its machine can do (it started after the agent said it): the
    /// next hello says it again.
    #[serde(default)]
    pub tell: bool,
}

/// A plugin a build needs, with what the server set for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginUse {
    /// Its name.
    pub name: String,
    /// Its configuration on the server.
    pub settings: Value,
    /// The permissions the administrator took away from it.
    #[serde(default)]
    pub revoked: Vec<Permission>,
}

/// A build handed to an agent: what to run, with what, and from where.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    /// The build.
    pub order: BuildOrder,
    /// The plugins it needs, and only those.
    pub plugins: Vec<PluginUse>,
    /// Its run, from where the queue has it.
    pub lease: Lease,
}

/// A batch of lines of a build's log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogBatch {
    /// The run.
    pub run: String,
    /// The agent's session.
    pub session: String,
    /// The place of the first line among all the agent sent for this build in this session.
    pub from: u64,
    /// The lines.
    pub lines: Vec<AgentLine>,
}

/// A line of a build's log, as an agent sends it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentLine {
    /// The step that wrote it; empty for the core.
    pub step: String,
    /// The text, with what the agent knows to hide already hidden.
    pub text: String,
}

/// How a build an agent ran ended, once its post steps, publishers and hooks are done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct End {
    /// The run.
    pub run: String,
    /// How it ended.
    pub status: BuildStatus,
    /// The commit it built, when there was one.
    pub commit: Option<String>,
}

/// An agent as the list shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentView {
    /// Its name.
    pub name: String,
    /// Its labels.
    pub labels: Vec<String>,
    /// How many builds it runs at once.
    pub executors: u32,
    /// Whether it said hello lately.
    pub connected: bool,
    /// How long ago it said hello last, since this server started.
    pub seen_ms_ago: Option<u64>,
    /// What its last hello said.
    pub hello: Option<Hello>,
    /// The template that brought it up, when one did.
    pub launched_by: Option<String>,
}

impl AgentView {
    /// What its machine is called: the agent's own name, unless it says another.
    pub fn machine_name(&self) -> &str {
        self.hello.as_ref().map_or(self.name.as_str(), |hello| machine_name(&self.name, hello))
    }
}

fn machine_name<'a>(agent: &'a str, hello: &'a Hello) -> &'a str {
    hello.host.as_deref().filter(|host| !host.is_empty()).unwrap_or(agent)
}

/// Where a build runs, or ran, and how busy that machine was (#1215). The loads are for each CPU:
/// 1 is every CPU taken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildMachine {
    /// Who runs it there: the agent, or the server's executor.
    pub name: String,
    /// The machine.
    pub host: String,
    /// How many CPUs it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// Its load when the build got there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_start: Option<f64>,
    /// The highest load while the build ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_peak: Option<f64>,
    /// Its load now, while the build runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_now: Option<f64>,
}

impl BuildMachine {
    /// The machine in one line, as the panel, the command line and the Markdown of a build say it:
    /// `fedora (12 CPUs), carga 0,20/CPU no início, 0,90 agora, 1,3 no pico`.
    pub fn words(&self) -> String {
        let mut out = self.place();
        let loads = [(self.load_start, "no início"), (self.load_now, "agora"), (self.load_peak, "no pico")];
        for (at, (load, when)) in loads.into_iter().filter_map(|(load, when)| Some((load?, when))).enumerate()
        {
            let load = decimal(load);
            let each = if at == 0 { format!("carga {load}/CPU") } else { load };
            out.push_str(&format!(", {each} {when}"));
        }
        out
    }

    /// Only which machine it is: `fedora, agente frota-fedora-ab12 (12 CPUs)`.
    pub fn place(&self) -> String {
        let mut out = self.host.clone();
        if self.name != self.host {
            out.push_str(&format!(", agente {}", self.name));
        }
        if let Some(cpus) = self.cpus {
            out.push_str(&format!(" ({cpus} CPUs)"));
        }
        out
    }
}

/// The machine of this server, as it last measured itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct OwnMachine {
    pub(crate) name: String,
    pub(crate) machine: Machine,
    /// The control group that leaves it the least memory, and how much of the time programs wait for
    /// memory (#1162).
    pub(crate) group: Option<MemoryGroup>,
    pub(crate) stall_pct: Option<f64>,
}

/// Why a build waits in the queue: [`Ci::waiting_for`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Waiting {
    /// What it waits for, in words.
    pub why: String,
    /// The plugin switched off that would let it go, when that is the reason.
    pub plugin: Option<String>,
}

impl Waiting {
    fn new(why: impl Into<String>) -> Self {
        Self { why: why.into(), plugin: None }
    }

    fn off(plugin: &str, why: String) -> Self {
        Self { why, plugin: Some(plugin.to_owned()) }
    }
}

/// How agents of some labels are brought up when none is connected: like a cloud of Jenkins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentTemplate {
    /// Its name; the agents it brings up are named after it.
    pub name: String,
    /// The labels its agents have.
    pub labels: Vec<String>,
    /// The id of the launcher that brings them up: `agent-local`, `agent-remote`.
    pub launcher: String,
    /// The launcher's settings: user, folder, machine, limits.
    #[serde(default)]
    pub settings: Value,
    /// How many builds each agent runs at once.
    #[serde(default = "one")]
    pub executors: u32,
    /// How many of its agents may be up at once.
    #[serde(default = "one")]
    pub max_agents: u32,
    /// How long one of its agents may stay idle before it is taken down, in milliseconds.
    #[serde(default = "idle")]
    pub idle_ms: u64,
}

impl AgentTemplate {
    /// The name of each of its fields, for who refuses the others.
    pub(crate) const FIELDS: [&'static str; 7] =
        ["name", "labels", "launcher", "settings", "executors", "max_agents", "idle_ms"];
}

fn one() -> u32 {
    1
}

fn idle() -> u64 {
    10 * 60 * 1000
}

// ----- The state the server keeps of its agents -----

#[derive(Debug)]
struct Seen {
    at_ms: i64,
    hello: Hello,
    /// The runs given to it in its session.
    assigned: BTreeSet<String>,
    /// The runs given to it that no hello of it named yet, with when and how many hellos past
    /// [`CONFIRM_MS`] left them out (#1374).
    given: BTreeMap<String, Given>,
    /// What the topic of agents was last told of it: its state and how many builds it ran.
    told: (String, usize),
}

/// A build given to an agent that has not said yet that it runs it.
#[derive(Debug, Clone, Copy)]
struct Given {
    at_ms: i64,
    missed: u32,
}

impl Seen {
    /// How many more builds it may take: the executors it said free, less the builds given since
    /// that its hello does not count yet.
    fn spare(&self) -> usize {
        let given = self.assigned.iter().filter(|run| !self.hello.running.contains(run)).count();
        // Busy only by its load, it says no executor free; the ones it has still count for a build
        // the room lets in over the load (#1438).
        let free = if self.hello.busy_cpu && self.hello.yields {
            (self.hello.executors as usize).saturating_sub(self.hello.running.len())
        } else {
            self.hello.free as usize
        };
        free.saturating_sub(given)
    }

    /// At a hello at `now`: the builds it was given that it now says it runs are confirmed, and
    /// those it left out of [`CONFIRM_HELLOS`] hellos past [`CONFIRM_MS`] are taken from it, with
    /// how long ago they were given (#1374).
    fn unconfirmed(&mut self, now: i64) -> Vec<(String, i64)> {
        let running = &self.hello.running;
        let left = &self.hello.left;
        let mut lost = Vec::new();
        self.given.retain(|run, given| {
            if running.contains(run) || left.contains(run) {
                return false;
            }
            if now - given.at_ms < CONFIRM_MS {
                return true;
            }
            given.missed += 1;
            if given.missed < CONFIRM_HELLOS {
                return true;
            }
            lost.push((run.clone(), now - given.at_ms));
            false
        });
        for (run, _) in &lost {
            self.assigned.remove(run);
        }
        lost
    }
}

struct Launched {
    name: String,
    /// The machine it was brought up on, when its launcher picks one of several.
    host: Option<String>,
    template: Option<String>,
    /// The run of the one build it was brought up for.
    build: Option<String>,
    /// For an agent of one build: how many agents in a row may die before coming in, before the
    /// build is given up (`tentativas` of the launcher's settings, 3 unless said).
    tries: u32,
    agent: Box<dyn LaunchedAgent>,
    since_ms: i64,
    idle_since_ms: Option<i64>,
}

#[derive(Default)]
struct State {
    seen: HashMap<String, Seen>,
    /// How many lines of each build's log the server took, by run and session.
    lines: HashMap<(String, String), u64>,
    /// The parts of attachments on their way, by run and name.
    parts: HashMap<(String, String), Vec<u8>>,
    launched: Vec<Launched>,
    /// How many takes of each agent are under way: from before it claims a build to when the build
    /// is in [`Seen::assigned`], the agent is not idle.
    taking: HashMap<String, u32>,
    /// The agents being taken down, until they leave the list: they take nothing more.
    leaving: BTreeSet<String>,
    /// Whether the agents a life before brought up by a template were put among the leftovers
    /// (#962): once, at the first tidy of this server.
    recovered: bool,
    /// Until when a template (or a build's launcher) is not tried again, after a launch that
    /// failed or an agent that died before it came in.
    backoff: HashMap<String, i64>,
    /// How many agents brought up for a build died before coming in, by its run (#934).
    failed_tries: HashMap<String, u32>,
    /// Who each waiting build is offered to.
    offers: Offers,
    /// The last hour of each machine, by its name.
    histories: HashMap<String, History>,
    /// The builds the server's own executors run.
    local: BTreeSet<String>,
    /// The highest load of the machine of each build that runs, as kept in `ci_build_machines`.
    peaks: HashMap<String, f64>,
    /// Why the next agent of a template of several machines does not come up, by the template.
    places: HashMap<String, (i64, String)>,
    /// What the log was last told of each machine of a template that does not answer.
    quiet_hosts: HashMap<(String, String), String>,
    /// What was worked out for each build that waits, by run.
    placed: HashMap<String, placing::Placed>,
    /// The builds that run, by run.
    began: HashMap<String, placing::Began>,
    /// The paths the agents are asked about, and since when.
    paths: BTreeMap<String, i64>,
    /// When the queue was last looked at, and what that look depended on.
    looked: (i64, u64),
    /// The machines somebody stopped.
    pauses: BTreeMap<String, pauses::Pause>,
}

/// How long a template that failed waits before the next try.
const BACKOFF_MS: i64 = 30_000;

/// How many agents brought up for one build may die before coming in, unless the launcher's
/// settings say `tentativas`: then the build ends as failed, with why (#934).
pub const LAUNCH_TRIES: u32 = 3;

/// What the core keeps of its agents. See the [module](self).
pub(crate) struct Agents {
    state: Mutex<State>,
    live: Mutex<Option<LiveChannels>>,
    server: Mutex<String>,
    users: Option<PathBuf>,
    secrets: Arc<dyn Secrets>,
    grace_ms: AtomicU64,
    /// The agents being put to stay on machines (#1217).
    installs: joining::Installs,
    /// When the server came up: an agent not seen since then gets the grace from here.
    base_ms: i64,
    own: Mutex<Own>,
    /// What a look at the queue keeps for the next; held for the whole look, before `State`.
    place: Mutex<placing::Cache>,
    mode: Mutex<Mode>,
    /// How many builds the server's own executors run at once.
    executors: AtomicU32,
    able: Mutex<placing::Able>,
    /// What the server's own executors let in, besides their number.
    rules: Mutex<Rules>,
    /// Held from the look at the room to the claim, so two executors do not let in what only fits
    /// alone.
    admission: Mutex<()>,
}

/// What measures the machine of this server.
struct Own {
    sampler: MachineSampler,
    at_ms: i64,
    seen: OwnMachine,
    /// What says how the machine is in the place of the system, for tests.
    probe: Option<Probe>,
}

/// See [`Ci::set_machine_probe`].
type Probe = Box<dyn Fn() -> Reading + Send>;

/// A take of an agent under way ([`State::taking`]), until it is dropped.
struct Taking<'a> {
    agents: &'a Agents,
    name: &'a str,
}

impl Drop for Taking<'_> {
    fn drop(&mut self) {
        let mut state = self.agents.state();
        if let Some(count) = state.taking.get_mut(self.name) {
            *count -= 1;
            if *count == 0 {
                state.taking.remove(self.name);
            }
        }
    }
}

impl Agents {
    /// The agent `name` is about to take a build; `None` when it is being taken down.
    fn begin_take<'a>(&'a self, name: &'a str) -> Option<Taking<'a>> {
        let mut state = self.state();
        if state.leaving.contains(name) {
            return None;
        }
        *state.taking.entry(name.to_owned()).or_insert(0) += 1;
        Some(Taking { agents: self, name })
    }

    pub(crate) fn new(
        users: Option<PathBuf>,
        secrets: Arc<dyn Secrets>,
        now_ms: i64,
        conn: &Connection,
    ) -> Result<Self, CiError> {
        Ok(Self {
            state: Mutex::new(State { pauses: pauses::load(conn)?, ..State::default() }),
            live: Mutex::default(),
            server: Mutex::new("http://127.0.0.1:8080".to_owned()),
            users,
            secrets,
            grace_ms: AtomicU64::new(DEFAULT_GRACE_MS),
            installs: joining::Installs::default(),
            base_ms: now_ms,
            own: Mutex::new(Own {
                sampler: MachineSampler::new(),
                at_ms: i64::MIN,
                seen: OwnMachine {
                    name: MachineSampler::host_name().unwrap_or_else(|| "servidor".to_owned()),
                    machine: Machine::default(),
                    group: None,
                    stall_pct: None,
                },
                probe: None,
            }),
            place: Mutex::default(),
            mode: Mutex::default(),
            executors: AtomicU32::new(0),
            able: Mutex::default(),
            rules: Mutex::default(),
            admission: Mutex::default(),
        })
    }

    /// The machine of this server, measured again when the last time was [`SAMPLE_MS`] ago.
    fn own(&self, now: i64) -> OwnMachine {
        let mut own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        if now.saturating_sub(own.at_ms) >= SAMPLE_MS {
            own.at_ms = now;
            let reading = match &own.probe {
                Some(probe) => probe(),
                None => Reading::around(own.sampler.sample().into()),
            };
            own.seen = OwnMachine {
                name: std::mem::take(&mut own.seen.name),
                machine: reading.machine,
                group: reading.group,
                stall_pct: reading.stall_pct,
            };
        }
        own.seen.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells whoever listens to the topic [`AGENTS_TOPIC`] how the agent `name` is now.
    fn tell(&self, name: &str, state: &str, labels: &[String], busy: usize) {
        if let Some(live) = self.live.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            live.open(AGENTS_TOPIC);
            live.publish(
                AGENTS_TOPIC,
                "agent",
                json!({ "name": name, "state": state, "labels": labels, "busy": busy }),
            );
        }
    }

    fn ring(&self, name: &str, kind: &str, data: Value) {
        if let Some(live) = self.live.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            let topic = topic_of(name);
            live.open(topic.clone());
            live.publish(&topic, kind, data);
        }
    }
}

/// The agent a key is of, from who sent the request.
fn agent_of(caller: &Caller) -> Option<String> {
    let name = caller.name.strip_prefix(USER_PREFIX)?;
    // A key's caller is named "user (key)".
    let name = name.split(' ').next().unwrap_or(name);
    caller.roles.iter().any(|role| role == ROLE_AGENT).then(|| name.to_owned())
}

impl Ci {
    /// Rings agents through `live`, the server's live channel, and opens the topic of every agent
    /// it knows.
    pub fn set_agent_live(&self, live: LiveChannels) {
        if let Ok(names) = self.agent_names() {
            for name in names {
                live.open(topic_of(&name));
            }
        }
        live.open(AGENTS_TOPIC);
        *self.agents.live.lock().unwrap_or_else(PoisonError::into_inner) = Some(live);
    }

    /// Where agents brought up by a launcher connect to: the server's address, as they reach it.
    pub fn set_agent_server(&self, url: &str) {
        *self.agents.server.lock().unwrap_or_else(PoisonError::into_inner) =
            url.trim_end_matches('/').to_owned();
    }

    /// Leases of the queue of `lease` (60 s unless said): how long a worker that went quiet holds a
    /// build before another may take it. The server's executors renew them while a step runs.
    pub fn set_lease(&self, lease: Duration) {
        let ms = u64::try_from(lease.as_millis()).unwrap_or(u64::MAX);
        let mut runtime = self.runtime.write().unwrap_or_else(PoisonError::into_inner);
        *runtime = Arc::new(runtime.with_catalog(self.catalog()).lease_ms(ms));
    }

    /// How long the builds of an agent that went quiet wait for it before they end as
    /// interrupted ([`DEFAULT_GRACE_MS`] unless said).
    pub fn set_agent_grace(&self, grace: Duration) {
        self.agents.grace_ms.store(u64::try_from(grace.as_millis()).unwrap_or(u64::MAX), Ordering::SeqCst);
    }

    fn agent_names(&self) -> Result<Vec<String>, CiError> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT name FROM ci_agents ORDER BY name").map_err(db_error)?;
        let rows = stmt.query_map([], |row| row.get(0)).map_err(db_error)?;
        rows.collect::<Result<_, _>>().map_err(db_error)
    }

    /// A token used once for the agent `name`, with `labels` and `executors`, lasting [`TOKEN_MS`]:
    /// what `rpw agentes token` prints for an agent installed by hand.
    pub fn agent_token(&self, name: &str, labels: &[String], executors: u32) -> Result<String, CiError> {
        self.token_for(name, labels, executors, None)
    }

    fn token_for(
        &self,
        name: &str,
        labels: &[String],
        executors: u32,
        launched_by: Option<&str>,
    ) -> Result<String, CiError> {
        check_name(name)?;
        let token = random();
        let expires = self.store.now_ms().saturating_add(TOKEN_MS);
        self.db()
            .execute(
                "INSERT INTO ci_agent_tokens (hash, name, labels, executors, expires_ms, launched_by)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    sha256(&token),
                    name,
                    json!(labels).to_string(),
                    executors.max(1),
                    expires,
                    launched_by
                ],
            )
            .map_err(db_error)?;
        Ok(format!("rva_{token}"))
    }

    /// Lets the agent of `join` in, spending its token; the key it keeps. A token used, run out
    /// or of another name is refused as [`CiError::Denied`].
    pub fn agent_join(&self, join: &Join) -> Result<Joined, CiError> {
        check_name(&join.name)?;
        let refuse = || denied("entrar sem um token válido");
        let token = join.token.strip_prefix("rva_").ok_or_else(refuse)?;
        let now = self.store.now_ms();
        let found: Option<(String, i64, Option<String>)> = {
            let db = self.db();
            let found = db
                .query_row(
                    "SELECT name, expires_ms, launched_by FROM ci_agent_tokens WHERE hash = ?1",
                    params![sha256(token)],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(db_error)?;
            // Used once: it goes whatever comes of it.
            db.execute(
                "DELETE FROM ci_agent_tokens WHERE hash = ?1 OR expires_ms < ?2",
                params![sha256(token), now],
            )
            .map_err(db_error)?;
            found
        };
        let (name, expires, launched_by) = found.ok_or_else(refuse)?;
        if name != join.name || expires < now {
            return Err(refuse());
        }
        let key = self.issue_agent_key(&name)?;
        let old: Option<String> = self
            .db()
            .query_row("SELECT key_id FROM ci_agents WHERE name = ?1", params![name], |row| row.get(0))
            .optional()
            .map_err(db_error)?
            .flatten();
        if let (Some(old), Some(file)) = (old, &self.agents.users) {
            let maker = crate::people::users(file)?;
            let _ = ravenrs_app_server::revoke_key(&maker, &old);
        }
        self.db()
            .execute(
                "INSERT INTO ci_agents (name, labels, executors, key_id, created_ms, launched_by)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (name) DO UPDATE SET labels = excluded.labels, executors = excluded.executors,
                     key_id = excluded.key_id, launched_by = excluded.launched_by",
                params![
                    name,
                    json!(join.hello.labels).to_string(),
                    join.hello.executors.max(1),
                    key.id,
                    now,
                    launched_by
                ],
            )
            .map_err(db_error)?;
        self.log.write(&format!("agente {name} entrou, com os rótulos {}", join.hello.labels.join(", ")));
        self.agent_hello(&name, &join.hello)?;
        Ok(Joined { key: key.key })
    }

    fn issue_agent_key(&self, name: &str) -> Result<ravenrs_app_server::IssuedKey, CiError> {
        let file = self
            .agents
            .users
            .as_ref()
            .ok_or_else(|| CiError::unavailable("um núcleo em memória não recebe agentes"))?;
        let maker = crate::people::users(file)?;
        let directory = UserDirectory::new(maker.clone(), crate::people::roles())
            .map_err(|e| CiError::failed(e.to_string()))?;
        if directory.is_empty().map_err(|e| CiError::failed(e.to_string()))? {
            return Err(CiError::unavailable(
                "crie antes o primeiro usuário (rpw usuario criar): ele é o administrador, e um agente não pode ser",
            ));
        }
        let user = format!("{USER_PREFIX}{name}");
        if directory.identity_of(&user).map_err(|e| CiError::failed(e.to_string()))?.is_none() {
            crate::people::create_keyed_user(file, &user, ROLE_AGENT)?;
        }
        ravenrs_app_server::issue_key(
            &maker,
            crate::people::roles(),
            &user,
            &format!("agente {name}"),
            &[],
            None,
        )
        .map_err(|e| CiError::failed(format!("a chave do agente {name}: {e}")))
    }

    /// Forgets the agent `name`: its key stops working, and so does its user.
    pub fn remove_agent(&self, name: &str) -> Result<(), CiError> {
        let key: Option<Option<String>> = self
            .db()
            .query_row("SELECT key_id FROM ci_agents WHERE name = ?1", params![name], |row| row.get(0))
            .optional()
            .map_err(db_error)?;
        let Some(key) = key else { return Err(CiError::unavailable(format!("não há o agente {name}"))) };
        if let (Some(key), Some(file)) = (key, &self.agents.users) {
            let maker = crate::people::users(file)?;
            ravenrs_app_server::revoke_key(&maker, &key).map_err(|e| CiError::failed(e.to_string()))?;
        }
        self.db().execute("DELETE FROM ci_agents WHERE name = ?1", params![name]).map_err(db_error)?;
        self.agents.state().seen.remove(name);
        self.agents.tell(name, "removido", &[], 0);
        self.log.write(&format!("agente {name} removido"));
        Ok(())
    }

    /// Every agent the server knows, by name.
    pub fn agents(&self) -> Result<Vec<AgentView>, CiError> {
        let rows: Vec<(String, String, u32, Option<String>)> = {
            let db = self.db();
            let mut stmt = db
                .prepare("SELECT name, labels, executors, launched_by FROM ci_agents ORDER BY name")
                .map_err(db_error)?;
            let rows = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
                .map_err(db_error)?;
            rows.collect::<Result<_, _>>().map_err(db_error)?
        };
        let now = self.store.now_ms();
        let state = self.agents.state();
        Ok(rows
            .into_iter()
            .map(|(name, labels, executors, launched_by)| {
                let seen = state.seen.get(&name);
                AgentView {
                    labels: serde_json::from_str(&labels).unwrap_or_default(),
                    executors,
                    connected: seen.is_some_and(|seen| now - seen.at_ms <= CONNECTED_MS),
                    seen_ms_ago: seen.map(|seen| u64::try_from(now - seen.at_ms).unwrap_or(0)),
                    hello: seen.map(|seen| seen.hello.clone()),
                    launched_by,
                    name,
                }
            })
            .collect())
    }

    fn known(&self, name: &str) -> Result<(), CiError> {
        let found: Option<i64> = self
            .db()
            .query_row("SELECT 1 FROM ci_agents WHERE name = ?1", params![name], |row| row.get(0))
            .optional()
            .map_err(db_error)?;
        found.map(|_| ()).ok_or_else(|| denied(format!("o agente {name} foi removido")))
    }

    /// The agent `name` says `hello`: the server renews the leases of what it runs, and answers
    /// what to cancel and what to forget.
    pub fn agent_hello(&self, name: &str, hello: &Hello) -> Result<HelloAnswer, CiError> {
        self.known(name)?;
        let now = self.store.now_ms();
        let (fresh, unconfirmed);
        {
            let mut state = self.agents.state();
            let seen = state.seen.entry(name.to_owned()).or_insert_with(|| Seen {
                at_ms: now,
                hello: hello.clone(),
                assigned: BTreeSet::new(),
                given: BTreeMap::new(),
                told: (String::new(), 0),
            });
            let same = seen.hello.session == hello.session;
            if !same {
                seen.assigned.clear();
                seen.given.clear();
            }
            fresh = !same;
            seen.assigned.extend(hello.running.iter().cloned());
            seen.at_ms = now;
            let before = std::mem::replace(&mut seen.hello, hello.clone());
            if same {
                // Said when it comes in and once a minute: in between it is still what it was.
                if seen.hello.capabilities.is_none() {
                    seen.hello.capabilities = before.capabilities;
                }
                for (path, has) in before.paths {
                    seen.hello.paths.entry(path).or_insert(has);
                }
            }
            unconfirmed = seen.unconfirmed(now);
            if let Some(machine) = &hello.machine {
                let builds = u32::try_from(hello.running.len()).unwrap_or(u32::MAX);
                let history = state.histories.entry(machine_name(name, hello).to_owned()).or_default();
                history.push(now, *machine, builds);
            }
            let Some(seen) = state.seen.get_mut(name) else { return Ok(HelloAnswer::default()) };
            let now_told = ("conectado".to_owned(), hello.running.len());
            if seen.told != now_told {
                seen.told = now_told;
                self.agents.tell(name, "conectado", &hello.labels, hello.running.len());
            }
        }
        if let Some(live) = self.agents.live.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            live.open(topic_of(name));
        }
        if let Some(load) = hello.machine.as_ref().and_then(Machine::load_per_cpu) {
            self.note_load(hello.running.iter(), load)?;
        }
        let runtime = self.runtime();
        let worker = worker_of(name);
        if fresh {
            self.expect_again(&runtime, name, hello, now)?;
        }
        for (run, ago) in unconfirmed {
            self.give_back(&runtime, &run, name, ago)?;
        }
        let mut answer = HelloAnswer::default();
        for run in &hello.running {
            match runtime.renew(run, &worker) {
                Ok(Held { held: true, cancel }) => {
                    if let Some(steps) = hello.activity.get(run).filter(|steps| !steps.is_empty()) {
                        let (_, logger) = self.logger_of(run)?;
                        for (step, activity) in steps {
                            rpw_plugin_api::BuildLog::usage(&logger, step, activity);
                        }
                    }
                    if let Some(reason) = cancel {
                        answer.cancel.push(Cancel { run: run.clone(), reason });
                    }
                }
                // An ended build's post steps may still be running there: only one not ended, or
                // ended without it, is forgotten.
                Ok(_) | Err(_) => {
                    let record = runtime.get(run).ok();
                    let ours = record.as_ref().is_some_and(|r| r.worker.as_deref() == Some(worker.as_str()));
                    let interrupted = record.as_ref().is_some_and(|r| {
                        matches!(&r.outcome, Some(RunOutcome::Cancelled { reason }) if reason.starts_with(INTERRUPTED))
                    });
                    if !ours || interrupted || record.is_none() {
                        answer.forget.push(run.clone());
                    }
                }
            }
        }
        answer.leftovers = self.leftovers_for(name, &hello.removed)?;
        {
            let state = self.agents.state();
            answer.paths = state.paths.keys().cloned().collect();
            answer.tell = state.seen.get(name).is_some_and(|seen| seen.hello.capabilities.is_none());
        }
        for run in &hello.left {
            let record = runtime.get(run).ok();
            let ours = record.as_ref().is_some_and(|r| {
                r.status == RunStatus::Running && r.worker.as_deref() == Some(worker.as_str())
            });
            if !ours {
                answer.forget.push(run.clone());
            }
        }
        Ok(answer)
    }

    /// The next build for the agent `name`: first one of its own it lost (it came back as a new
    /// process), else the build due first that it may take by its labels; `None` when there is
    /// none.
    pub fn agent_take(&self, name: &str) -> Result<Option<Task>, CiError> {
        // Before anything else, so that the watch either sees the take or had already decided to
        // take the agent down; a build claimed by an agent that is gone would never end. Only then
        // is the agent looked for: one whose removal is over is not in the list.
        let Some(_taking) = self.agents.begin_take(name) else { return Ok(None) };
        self.known(name)?;
        let worker = worker_of(name);
        // One at a time, until what is given is written down: between the claim and that, a second
        // executor of the same agent found the build held and not given, as one the agent lost, and
        // ran it too (#964).
        let _admission = self.agents.admission.lock().unwrap_or_else(PoisonError::into_inner);
        let (labels, assigned) = {
            let state = self.agents.state();
            let seen = state
                .seen
                .get(name)
                .ok_or_else(|| CiError::failed(format!("o agente {name} pega build antes de dizer oi")))?;
            (seen.hello.labels.clone(), seen.assigned.clone())
        };
        let runtime = self.runtime();
        // Its own first: builds it held before it fell, in this session not given back yet.
        let own: Vec<String> = runtime
            .held_by(&worker)
            .map_err(runtime_error)?
            .into_iter()
            .filter(|run| !assigned.contains(run))
            .collect();
        for run in own {
            let Ok(record) = runtime.get(&run) else { continue };
            if record.status == RunStatus::Running && record.worker.as_deref() == Some(worker.as_str()) {
                runtime.renew(&run, &worker).map_err(runtime_error)?;
                return self.task_of(&runtime, name, &run, None).map(Some);
            }
        }
        // Draining (#1153): an agent finishes what it held, and takes nothing new. The same for one
        // whose machine is busy (#1215), which it said at its last hello.
        let now = self.store.now_ms();
        if self.draining() || self.agents.state().agent_held(name, now).is_some() {
            return Ok(None);
        }
        let room = self.agent_rooms()?.remove(name).unwrap_or_default();
        // Busy by its load alone, it still takes a build the ones it runs give the CPU to (#1438).
        if room.pressed.as_ref().is_some_and(|pressed| !(pressed.cpu_only && room.lowers)) {
            return Ok(None);
        }
        self.place(&self.waiting_rows(&runtime)?, now)?;
        for run in runtime.due().map_err(runtime_error)? {
            let Some(row) = model::build_by_run(&self.db(), &run)? else { continue };
            let record = runtime.get(&run).map_err(runtime_error)?;
            // A build an agent holds, waiting for it to come back, is the watch's to decide.
            if record.status == RunStatus::Running
                && record.worker.as_deref().is_some_and(|w| w.starts_with(WORKER_PREFIX))
            {
                continue;
            }
            if !may_take(&row, &labels) || !self.agent_allowed(&row.run_id, name) {
                continue;
            }
            match room.why_not(&admission::asking(&row, record.priority)) {
                // It has waited its time for room: nothing smaller goes in before it (#1162).
                Some(NoRoom::Full(_)) if self.out_of_patience(&row, now) => break,
                Some(_) => continue,
                None => {}
            }
            // An idler machine is offered it first: it hears of it now, and this one gets its turn
            // when it does not take it.
            let offered = self.offer(&row, Some(name), now);
            if !offered.iter().any(|other| other == name) {
                for other in offered {
                    self.agents.ring(&other, "trabalho", json!({}));
                }
                continue;
            }
            let placed = self.placed(&run);
            if runtime.claim_id(&run, &worker).map_err(runtime_error)? {
                return self.task_of(&runtime, name, &run, placed).map(Some);
            }
        }
        Ok(None)
    }

    /// Why the agent `name` takes no build now, in words, when its machine is busy or stopped: what `pegar`
    /// answers in the place of a build.
    pub fn agent_busy(&self, name: &str) -> Option<String> {
        let state = self.agents.state();
        let hello = &state.seen.get(name)?.hello;
        if let Some(pause) = state.agent_held(name, self.store.now_ms()) {
            let words = pause.words(self.store.now_ms());
            return Some(format!("a máquina {} está {words}", machine_name(name, hello)));
        }
        let reason = hello.busy_reason.as_deref()?;
        let machine = hello.machine.unwrap_or_default();
        Some(format!("{} {}", machine_name(name, hello), machine.busy_words(reason)))
    }

    /// Who `row` is offered to at `now`: the idlest of the connected agents that may take it and
    /// have an executor free, and the next ones as it is not taken. `asking` asks for a build at
    /// this moment, so it has room even when its last hello did not say so yet.
    fn offer(&self, row: &BuildRow, who: Option<&str>, now: i64) -> Vec<String> {
        // One with no room for it is not offered it; the builds they run are read before the state
        // is held (#1162).
        let rooms = self.agent_rooms().unwrap_or_default();
        let asking = self.asking_of(row);
        let mut state = self.agents.state();
        let mut able = Vec::new();
        for (name, seen) in &state.seen {
            let asks = who == Some(name.as_str());
            let there = asks || now - seen.at_ms <= CONNECTED_MS;
            if !there
                || state.leaving.contains(name)
                || state.agent_held(name, now).is_some()
                || !may_take(row, &seen.hello.labels)
                || !placing::allows(&state, &row.run_id, name, &seen.hello)
                || rooms.get(name).is_some_and(|room| room.why_not(&asking).is_some())
            {
                continue;
            }
            if asks || seen.spare() > state.offers.held(name, &row.run_id) {
                able.push(Candidate::new(name, seen.hello.machine.as_ref()));
            }
        }
        state.offers.offer(&row.run_id, able, now)
    }

    /// Keeps that the build of `run` runs on `host`, taken by `worker`, with how busy it is now. A
    /// build that goes on where it was keeps what it had.
    fn note_machine(
        &self,
        run: &str,
        worker: &str,
        host: &str,
        machine: Option<&Machine>,
    ) -> Result<(), CiError> {
        let load = machine.and_then(Machine::load_per_cpu);
        self.db()
            .execute(
                "INSERT INTO ci_build_machines (run_id, worker, host, cpus, load_start, load_peak)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5)
                 ON CONFLICT (run_id) DO UPDATE SET
                     worker = excluded.worker, host = excluded.host, cpus = excluded.cpus,
                     load_start = excluded.load_start, load_peak = excluded.load_peak
                 WHERE ci_build_machines.host <> excluded.host",
                params![run, worker, host, machine.and_then(|m| m.cpus), load],
            )
            .map_err(db_error)?;
        Ok(())
    }

    /// The machine of `runs` has now `load` for each CPU: kept when it is the highest of the build.
    fn note_load<'r>(&self, runs: impl Iterator<Item = &'r String>, load: f64) -> Result<(), CiError> {
        let higher: Vec<&String> = {
            let mut state = self.agents.state();
            runs.filter(|run| {
                let peak = state.peaks.entry((*run).clone()).or_insert(f64::NEG_INFINITY);
                let higher = load > *peak;
                *peak = peak.max(load);
                higher
            })
            .collect()
        };
        for run in higher {
            self.db()
                .execute(
                    "UPDATE ci_build_machines SET load_peak = MAX(COALESCE(load_peak, ?2), ?2) WHERE run_id = ?1",
                    params![run, load],
                )
                .map_err(db_error)?;
        }
        Ok(())
    }

    /// Where the build of `run` runs, or ran, and how busy that machine was; `running` adds how
    /// busy it is now.
    pub(crate) fn machine_of(&self, run: &str, running: bool) -> Result<Option<BuildMachine>, CiError> {
        let found = self
            .db()
            .query_row(
                "SELECT worker, host, cpus, load_start, load_peak FROM ci_build_machines WHERE run_id = ?1",
                params![run],
                |row| {
                    Ok(BuildMachine {
                        name: row.get(0)?,
                        host: row.get(1)?,
                        cpus: row.get(2)?,
                        load_start: row.get(3)?,
                        load_peak: row.get(4)?,
                        load_now: None,
                    })
                },
            )
            .optional()
            .map_err(db_error)?;
        let Some(mut machine) = found else { return Ok(None) };
        if let Some(agent) = machine.name.strip_prefix(WORKER_PREFIX).map(str::to_owned) {
            if running {
                let now = self.store.now_ms();
                let state = self.agents.state();
                let seen = state.seen.get(&agent).filter(|seen| now - seen.at_ms <= CONNECTED_MS);
                machine.load_now =
                    seen.and_then(|seen| seen.hello.machine.as_ref()).and_then(Machine::load_per_cpu);
            }
            machine.name = agent;
        } else if running {
            let own = self.agents.own.lock().unwrap_or_else(PoisonError::into_inner);
            machine.load_now = own.seen.machine.load_per_cpu();
        }
        Ok(Some(machine))
    }

    /// The machine of this server, its last hour included, as its watch measures it.
    pub(crate) fn own_machine(&self) -> OwnMachine {
        self.agents.own.lock().unwrap_or_else(PoisonError::into_inner).seen.clone()
    }

    /// The last hour of the machine `name`, in slices of five minutes.
    pub(crate) fn machine_slices(&self, name: &str) -> Vec<crate::machines::Slice> {
        let now = self.store.now_ms();
        self.agents.state().histories.get(name).map(|history| history.slices(now)).unwrap_or_default()
    }

    /// The runs the agent `name` holds, the oldest first.
    pub(crate) fn runs_of(&self, name: &str) -> Result<Vec<String>, CiError> {
        self.runtime().held_by(&worker_of(name)).map_err(runtime_error)
    }

    /// The runs the server's own executors run.
    pub(crate) fn local_runs(&self) -> Vec<String> {
        self.agents.state().local.iter().cloned().collect()
    }

    /// For how long the agent `name` has said nothing: since its last hello, or since this server
    /// started.
    pub(crate) fn quiet_ms(&self, name: &str) -> u64 {
        let last = self.agents.state().seen.get(name).map_or(self.agents.base_ms, |seen| seen.at_ms);
        u64::try_from(self.store.now_ms() - last).unwrap_or(0)
    }

    /// What the running steps of `run` do, by step: from its scope, when the server runs it, else
    /// from the last hello of the agent that does.
    pub(crate) fn activities_of(&self, run: &str) -> BTreeMap<String, Activity> {
        if let Some(scope) = rpw_plugin_api::BuildScope::find(run) {
            return scope.activities();
        }
        let now = self.store.now_ms();
        let state = self.agents.state();
        let mut connected = state.seen.values().filter(|seen| now - seen.at_ms <= CONNECTED_MS);
        connected.find_map(|seen| seen.hello.activity.get(run).cloned()).unwrap_or_default()
    }

    /// The credential `name` (or `name:field`) of the vault.
    pub(crate) fn credential(&self, name: &str) -> Option<String> {
        self.agents.secrets.get(name)
    }

    /// How long the builds of an agent that went quiet wait for it.
    pub(crate) fn agent_grace_ms(&self) -> u64 {
        self.agents.grace_ms.load(Ordering::SeqCst)
    }

    /// The machines of every template whose launcher picks one of several, with the template.
    pub(crate) fn template_hosts(&self) -> Result<Vec<(AgentTemplate, HostView)>, CiError> {
        let mut hosts = Vec::new();
        for template in self.agent_templates()? {
            let Ok(launcher) = self.launcher(&template.launcher) else { continue };
            for host in launcher.hosts(&template.settings) {
                hosts.push((template.clone(), host));
            }
        }
        Ok(hosts)
    }

    /// Every machine of every template, tried now by its launcher, with the template's name. It waits
    /// for the machines. A template that cannot be tried gives what is wrong with it.
    pub(crate) fn try_template_hosts(&self) -> Result<Vec<(String, HostCheck)>, CiError> {
        let server = self.agents.server.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let templates = self.agent_templates()?;
        let tried: Vec<_> = std::thread::scope(|threads| {
            let tries: Vec<_> = templates
                .iter()
                .filter_map(|template| Some((template, self.launcher(&template.launcher).ok()?)))
                .map(|(template, launcher)| {
                    let server = server.as_str();
                    threads.spawn(move || (template.name.clone(), launcher.probe(&template.settings, server)))
                })
                .collect();
            tries.into_iter().filter_map(|thread| thread.join().ok()).collect()
        });
        let mut found = Vec::new();
        for (template, hosts) in tried {
            match hosts {
                Ok(hosts) => found.extend(hosts.into_iter().map(|host| (template.clone(), host))),
                Err(e) => {
                    let why = Some(e.to_string());
                    found.push((template.clone(), HostCheck { name: template, why, ..HostCheck::default() }));
                }
            }
        }
        Ok(found)
    }

    /// The order of the build of `run` for the agent `name`, which has it; `placed` is what was worked
    /// out for it, when it takes it now.
    fn task_of(
        &self,
        runtime: &Runtime,
        name: &str,
        run: &str,
        placed: Option<placing::Placed>,
    ) -> Result<Task, CiError> {
        let row = model::build_by_run(&self.db(), run)?
            .ok_or_else(|| CiError::unavailable(format!("o run {run} não é de um build")))?;
        let lease = runtime.lease(run, &worker_of(name)).map_err(runtime_error)?;
        let mut order = self.order_of(&row);
        let plugins = self.plugins_for(&order, &row.flow)?;
        let (host, machine) = {
            let mut state = self.agents.state();
            state.offers.taken(run);
            match state.seen.get_mut(name) {
                Some(seen) => {
                    seen.assigned.insert(run.to_owned());
                    seen.given.insert(run.to_owned(), Given { at_ms: self.store.now_ms(), missed: 0 });
                    (machine_name(name, &seen.hello).to_owned(), seen.hello.machine)
                }
                None => (name.to_owned(), None),
            }
        };
        self.note_machine(run, &worker_of(name), &host, machine.as_ref())?;
        // Given back to the agent that had it: what went with it is what went before.
        order.went = match self.went_of(run) {
            Some(went) if placed.is_none() && went.machine.as_deref() == Some(host.as_str()) => went,
            _ => self.went(&row, &host, machine.as_ref(), placed)?,
        };
        let load = machine.map(|machine| format!(" ({})", machine.load_words())).unwrap_or_default();
        self.log.write(&format!("{} #{} vai para o agente {name}{load}", row.job, row.number));
        Ok(Task { order, plugins, lease })
    }

    /// The plugins on that a build needs: those of its steps and post steps, its `scm`, its
    /// publishers, and every one with a hook. Each with what the server set for it.
    fn plugins_for(&self, order: &BuildOrder, flow: &str) -> Result<Vec<PluginUse>, CiError> {
        let mut names: BTreeSet<String> = BTreeSet::new();
        let owners = self.registry.step_owners();
        let extras = Extras::from_value(&order.extras);
        let mut flows = vec![FlowDefinition::from_json(flow).map_err(|e| CiError::failed(e.to_string()))?];
        for post in &extras.post {
            if let Ok(flow) = FlowDefinition::from_json(&post.flow) {
                flows.push(flow);
            }
        }
        let builtin = Catalog::builtin();
        for flow in &flows {
            for node in &flow.nodes {
                if let Some(owner) = owners.get(&node.kind) {
                    names.insert(owner.clone());
                } else if let Some(plugin) = node.parameters.get(PLUGIN_KEY).and_then(Value::as_str)
                    && builtin.get(&node.kind, node.version).is_none()
                {
                    names.insert(plugin.to_owned());
                }
            }
        }
        let on = self.registry.on();
        let scm = order.settings.pointer("/scm/id").and_then(Value::as_str);
        for plugin in &on {
            let has_scm = scm.is_some_and(|id| plugin.scms().iter().any(|s| s.id() == id));
            let has_publisher = extras
                .publishers
                .iter()
                .any(|wanted| plugin.publishers().iter().any(|p| p.id() == wanted.id));
            if has_scm || has_publisher || !plugin.build_hooks().is_empty() {
                names.insert(plugin.name().to_owned());
            }
        }
        names
            .into_iter()
            .map(|name| {
                let view = self.registry.info(&name)?;
                let revoked = view.declared.iter().copied().filter(|p| !view.granted.contains(p)).collect();
                Ok(PluginUse { name, settings: view.settings, revoked })
            })
            .collect()
    }

    fn held_by(&self, name: &str, run: &str) -> Result<(Arc<Runtime>, String), CiError> {
        let runtime = self.runtime();
        let worker = worker_of(name);
        let record = runtime.get(run).map_err(runtime_error)?;
        if record.worker.as_deref() != Some(worker.as_str()) {
            return Err(denied(format!("o run {run} não é do agente {name}")));
        }
        Ok((runtime, worker))
    }

    /// Writes the steps the agent `name` ran of `run`, in order; whether it still holds it.
    pub fn agent_steps(&self, name: &str, run: &str, records: &[StepRecord]) -> Result<Held, CiError> {
        let runtime = self.runtime();
        let worker = worker_of(name);
        let mut held = Held { held: true, cancel: None };
        for record in records {
            held = runtime.record(run, &worker, record).map_err(runtime_error)?;
            if !held.held {
                break;
            }
        }
        if records.is_empty() {
            held = runtime.renew(run, &worker).map_err(runtime_error)?;
        }
        Ok(held)
    }

    fn logger_of(&self, run: &str) -> Result<(BuildRow, BuildLogger), CiError> {
        let row = model::build_by_run(&self.db(), run)?
            .ok_or_else(|| CiError::unavailable(format!("o run {run} não é de um build")))?;
        let logger = BuildLogger::new(self.store.clone(), &row.job, row.number, self.log.clone())?;
        Ok((row, logger))
    }

    /// Keeps the lines of `batch` the server does not have yet; how many it has of the session.
    pub fn agent_log(&self, name: &str, batch: &LogBatch) -> Result<u64, CiError> {
        self.held_by(name, &batch.run)?;
        let (_, logger) = self.logger_of(&batch.run)?;
        let key = (batch.run.clone(), batch.session.clone());
        // In memory, or in the file when the server restarted since (#966): an agent that comes
        // back sends again what it is not sure arrived, and nothing repeats.
        let known = self.agents.state().lines.get(&key).copied();
        let mut taken = match known {
            Some(taken) => taken,
            None => self
                .db()
                .query_row(
                    "SELECT taken FROM ci_agent_log_marks WHERE run = ?1 AND session = ?2",
                    params![batch.run, batch.session],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(db_error)?
                .map_or(0, |taken| u64::try_from(taken).unwrap_or(0)),
        };
        for (place, line) in (batch.from..).zip(&batch.lines) {
            if place < taken {
                continue;
            }
            rpw_plugin_api::BuildLog::line(&logger, &line.step, &line.text);
            taken = place + 1;
        }
        self.agents.state().lines.insert(key, taken);
        self.db()
            .execute(
                "INSERT INTO ci_agent_log_marks (run, session, taken) VALUES (?1, ?2, ?3)
                 ON CONFLICT (run, session) DO UPDATE SET taken = excluded.taken",
                params![batch.run, batch.session, i64::try_from(taken).unwrap_or(i64::MAX)],
            )
            .map_err(db_error)?;
        Ok(taken)
    }

    /// The agent `name` fetched the code of `run` at `commit`: pending, and the notices.
    pub fn agent_code(&self, name: &str, run: &str, commit: Option<&str>) -> Result<(), CiError> {
        self.held_by(name, run)?;
        let (row, logger) = self.logger_of(run)?;
        self.announce_start(&self.order_of(&row), commit, &logger);
        Ok(())
    }

    /// A part of the attachment `attachment` (its bytes, so far, in `part`) of `run`; with `last`,
    /// the server keeps it with the build.
    pub fn agent_attach(
        &self,
        name: &str,
        run: &str,
        attachment: &Attachment,
        last: bool,
    ) -> Result<Option<i64>, CiError> {
        self.held_by(name, run)?;
        let key = (run.to_owned(), attachment.name.clone());
        let bytes = {
            let mut state = self.agents.state();
            let bytes = state.parts.entry(key.clone()).or_default();
            bytes.extend_from_slice(&attachment.bytes);
            if !last {
                return Ok(None);
            }
            state.parts.remove(&key).unwrap_or_default()
        };
        let row = model::build_by_run(&self.db(), run)?
            .ok_or_else(|| CiError::unavailable(format!("o run {run} não é de um build")))?;
        let whole = Attachment { bytes, ..attachment.clone() };
        self.attach(&row.job, row.number, &whole).map(Some)
    }

    /// The steps of `run` ended on the agent `name` as `outcome`; how the build ended.
    pub fn agent_outcome(&self, name: &str, run: &str, outcome: &RunOutcome) -> Result<BuildStatus, CiError> {
        let runtime = self.runtime();
        match runtime.finish(run, &worker_of(name), outcome) {
            Ok(_) => {}
            Err(StoreError::NotHeld(_)) => {
                return Err(denied(format!("o run {run} não é mais do agente {name}")));
            }
            Err(e) => return Err(runtime_error(e)),
        }
        let row = model::build_by_run(&self.db(), run)?
            .ok_or_else(|| CiError::unavailable(format!("o run {run} não é de um build")))?;
        Ok(self.build(&row.job, row.number)?.status)
    }

    /// The build of `end` ended on the agent `name`, with its post steps, publishers and hooks:
    /// its commit's status, the notices and the retention. The agent brought up for it goes.
    pub fn agent_end(&self, name: &str, end: &End) -> Result<(), CiError> {
        self.held_by(name, &end.run)?;
        let (row, logger) = self.logger_of(&end.run)?;
        self.announce_end(&self.order_of(&row), end.commit.as_deref(), end.status, &logger);
        {
            let mut state = self.agents.state();
            if let Some(seen) = state.seen.get_mut(name) {
                seen.assigned.remove(&end.run);
            }
            state.lines.retain(|(run, _), _| *run != end.run);
            let mut going = Vec::new();
            state.launched.retain(|launched| {
                if launched.build.as_deref() == Some(end.run.as_str()) {
                    going.push(launched.agent.name());
                    launched.agent.stop();
                    false
                } else {
                    true
                }
            });
            drop(state);
            for gone in going {
                self.log.write(&format!("agente {gone} parado: o build dele terminou"));
                // Its key goes and it leaves the list: it was of this build only (#934).
                let _ = self.remove_agent(&gone);
            }
        }
        self.prune_job(&row.job)?;
        Ok(())
    }

    /// The secret `secret`, for the agent `name` while it runs a build; what else the log hides
    /// with it. Every read goes to the audit.
    pub fn agent_secret(&self, name: &str, secret: &str) -> Result<(String, Vec<String>), CiError> {
        let running = self.agents.state().seen.get(name).is_some_and(|seen| !seen.assigned.is_empty());
        let who = format!("{USER_PREFIX}{name}");
        if !running {
            self.store.audit(&who, Permission::Secrets, &format!("ler o segredo {secret} sem build"), false);
            return Err(denied("um agente só lê segredos enquanto roda um build"));
        }
        let value = self.agents.secrets.get(secret);
        self.store.audit(&who, Permission::Secrets, &format!("ler o segredo {secret}"), value.is_some());
        let value = value.ok_or_else(|| CiError::unavailable(format!("não há o segredo {secret}")))?;
        let hidden = self.agents.secrets.hidden(secret);
        self.log.add_hidden(&value);
        for other in &hidden {
            self.log.add_hidden(other);
        }
        Ok((value, hidden))
    }

    /// Keeps `template`, made or changed.
    pub fn save_agent_template(&self, template: &AgentTemplate) -> Result<(), CiError> {
        check_name(&template.name)?;
        if template.labels.is_empty() {
            return Err(CiError::settings("rotulos", "um modelo de agente tem pelo menos um rótulo"));
        }
        self.check_agent_template(template)?;
        let body = serde_json::to_string(template).map_err(|e| CiError::failed(e.to_string()))?;
        self.db()
            .execute(
                "INSERT INTO ci_agent_templates (name, body) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET body = excluded.body",
                params![template.name, body],
            )
            .map_err(db_error)?;
        Ok(())
    }

    /// Whether `template` would bring an agent up: the rule of when a machine is idle, and what
    /// its launcher needs, when the launcher is on. `rpw validar` and the saving of a template
    /// ask it.
    pub fn check_agent_template(&self, template: &AgentTemplate) -> Result<(), CiError> {
        IdleRule::in_settings(&template.settings).map_err(|why| CiError::settings("max_load", why))?;
        match self.launcher(&template.launcher) {
            Ok(launcher) => launcher.check(&template.settings),
            Err(_) => Ok(()),
        }
    }

    /// Every template of agents, by name.
    pub fn agent_templates(&self) -> Result<Vec<AgentTemplate>, CiError> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT body FROM ci_agent_templates ORDER BY name").map_err(db_error)?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0)).map_err(db_error)?;
        let bodies: Vec<String> = rows.collect::<Result<_, _>>().map_err(db_error)?;
        Ok(bodies.iter().filter_map(|body| serde_json::from_str(body).ok()).collect())
    }

    /// Why `build` waits, when it is in the queue: [`Self::waiting_for`] for the answers that carry
    /// builds of every status.
    pub fn why_waits(&self, build: &crate::Build) -> Option<Waiting> {
        if build.status != rpw_plugin_api::BuildStatus::Queued {
            return None;
        }
        self.waiting_for(&build.job, build.number).ok()
    }

    /// Why a build of the queue still waits, in words for the panel, and the plugin that would let
    /// it go when one is switched off: a label no agent connected has, a template whose launcher is
    /// off, or only a free executor (#919).
    pub fn waiting_for(&self, job: &str, number: u64) -> Result<Waiting, CiError> {
        let row = model::build(&self.db(), job, number)?;
        if let Some(why) = self.drain_words() {
            return Ok(Waiting::new(why));
        }
        if for_server(&row) {
            return Ok(Waiting::new("espera um executor livre do servidor"));
        }
        let machines = self.why_none_idle(&row);
        if let Some(why) = self.why_nowhere(&row.run_id) {
            return Ok(Waiting::new(why));
        }
        let Some(wanted) = Extras::from_value(&row.extras).agent.filter(|wanted| wanted.id != MACHINE) else {
            return Ok(Waiting::new(machines.unwrap_or_else(|| "espera um executor livre".to_owned())));
        };
        let plugin_off = |name: &str| -> Result<bool, CiError> {
            let known = self.registry.list()?.into_iter().any(|p| p.name == name);
            Ok(known && !self.registry.on().iter().any(|p| p.name() == name))
        };
        if wanted.id != "label" {
            let launcher = wanted.plugin.clone().unwrap_or_else(|| wanted.id.clone());
            if plugin_off(&launcher)? {
                return Ok(Waiting::off(
                    &launcher,
                    format!("pede um agente {launcher} · o plugin {launcher} está desligado"),
                ));
            }
            return Ok(Waiting::new(format!("espera o agente {launcher} que sobe só para ele")));
        }
        let label = wanted.settings.get("label").and_then(Value::as_str).unwrap_or_default().to_owned();
        if let Some(machines) = machines {
            return Ok(Waiting::new(machines));
        }
        match self.agent_templates()?.into_iter().find(|t| t.labels.contains(&label)) {
            Some(template) if plugin_off(&template.launcher)? => Ok(Waiting::off(
                &template.launcher,
                format!("pede o rótulo {label} · o plugin {} está desligado", template.launcher),
            )),
            Some(template) => {
                Ok(Waiting::new(format!("pede o rótulo {label} · o modelo {} sobe um agente", template.name)))
            }
            None => Ok(Waiting::new(format!("pede o rótulo {label}, e nenhum agente conectado o tem"))),
        }
    }

    /// Why no machine takes `row` now, each with its reason: `esperando máquina ociosa: mac carga
    /// 4,6/CPU, fedora sem executor livre`. `None` when no agent that may take it is connected and
    /// no template of several machines looks for one.
    fn why_none_idle(&self, row: &BuildRow) -> Option<String> {
        let now = self.store.now_ms();
        let label = wanted_label(row);
        let templates = self.agent_templates().unwrap_or_default();
        let rooms = self.agent_rooms().unwrap_or_default();
        let asking = self.asking_of(row);
        // Why the server's own executors leave it there (#1162).
        let no_room = if needs_agent(row) { None } else { self.why_not_here(row) };
        let state = self.agents.state();
        let mut busy: BTreeMap<String, String> = BTreeMap::new();
        let mut idle: BTreeSet<String> = BTreeSet::new();
        let mut held: BTreeMap<String, String> = BTreeMap::new();
        for (name, seen) in &state.seen {
            if now - seen.at_ms > CONNECTED_MS
                || !may_take(row, &seen.hello.labels)
                || !placing::allows(&state, &row.run_id, name, &seen.hello)
            {
                continue;
            }
            let machine = machine_name(name, &seen.hello).to_owned();
            if let Some(pause) = state.held(&machine, now) {
                held.insert(machine, format!("está {}", pause.words(now)));
            } else if let Some(why) = rooms.get(name).and_then(|room| room.why_not(&asking)) {
                busy.insert(machine, why.words());
            } else if seen.spare() <= state.offers.held(name, &row.run_id) {
                busy.entry(machine).or_insert_with(|| "sem executor livre".to_owned());
            } else {
                idle.insert(machine);
            }
        }
        if !idle.is_empty() {
            return Some(format!("indo para {}", Vec::from_iter(idle).join(" ou ")));
        }
        // The server's own executors count too, beside the agents.
        let own = self.agents.own.lock().unwrap_or_else(PoisonError::into_inner).seen.name.clone();
        let local = !needs_agent(row) && self.agents.executors.load(Ordering::SeqCst) > 0;
        match state.held(&own, now).filter(|_| local) {
            // Stopped by somebody, the server's own machine takes none either (#1217).
            Some(pause) => {
                held.entry(own).or_insert_with(|| format!("está {}", pause.words(now)));
            }
            None if local && no_room.is_some() => {
                // Nobody else could take it: the reason is the whole of it, with no machine's name.
                let why = no_room.unwrap_or_default();
                if busy.is_empty() && held.is_empty() {
                    return Some(why);
                }
                busy.insert(own, why);
            }
            None if !busy.is_empty() && !needs_agent(row) && !state.local.is_empty() => {
                busy.entry(own).or_insert_with(|| "sem executor livre".to_owned());
            }
            None => {}
        }
        let mut whys: Vec<String> = busy.iter().map(|(machine, why)| format!("{machine} {why}")).collect();
        if whys.is_empty() && !held.is_empty() {
            return Some(placing::stopped(held.iter()));
        }
        whys.extend(held.iter().map(|(machine, why)| format!("{machine} {why}")));
        // What the launcher says of the machines that have no agent up.
        let template = label.and_then(|label| templates.iter().find(|t| t.labels.contains(&label)));
        whys.extend(
            template.and_then(|template| state.places.get(&template.name)).map(|(_, why)| why.clone()),
        );
        (!whys.is_empty()).then(|| format!("esperando máquina ociosa: {}", whys.join(", ")))
    }

    /// Forgets the template `name`; the agents it brought up stay until they are idle.
    pub fn delete_agent_template(&self, name: &str) -> Result<(), CiError> {
        self.db()
            .execute("DELETE FROM ci_agent_templates WHERE name = ?1", params![name])
            .map_err(db_error)?;
        let left = self
            .db()
            .execute("DELETE FROM ci_agent_leftovers WHERE template = ?1", params![name])
            .map_err(db_error)?;
        if left > 0 {
            self.log.write(&format!(
                "modelo {name} apagado: {left} pasta(s) de agentes derrubados ficaram sem quem as apague"
            ));
        }
        Ok(())
    }

    /// Takes the build due first that the server's own executors may run, for `worker`: one that
    /// names no agent, and is not held by an agent that went quiet. What [`Ci::work_once`] does.
    pub(crate) fn claim_local(
        &self,
        runtime: &Runtime,
        worker: &str,
        only_update: bool,
    ) -> Result<Option<String>, CiError> {
        // Draining (#1153): nothing new starts here. The same when somebody stopped this machine (#1217).
        let now = self.store.now_ms();
        if self.draining() || self.agents.state().held(&self.agents.own(now).name, now).is_some() {
            return Ok(None);
        }
        if self.agents.executors.load(Ordering::SeqCst) > 0 {
            self.place(&self.waiting_rows(runtime)?, self.store.now_ms())?;
        }
        let _admission = self.agents.admission.lock().unwrap_or_else(PoisonError::into_inner);
        // The queue first and the machine after: what is asked for once the machine changed is never
        // let in by how it was before.
        let due = runtime.due().map_err(runtime_error)?;
        let room = self.own_room()?;
        for run in due {
            let record = runtime.get(&run).map_err(runtime_error)?;
            if record.status == RunStatus::Running
                && record.worker.as_deref().is_some_and(|w| w.starts_with(WORKER_PREFIX))
            {
                continue;
            }
            let mut row = model::build_by_run(&self.db(), &run)?;
            if row.is_none() {
                // A build is queued and then written, both under `requests` (#1248): until it is
                // written no one knows whether it names an agent. A run with no row after the wait
                // is no build.
                drop(self.requests.lock().unwrap_or_else(PoisonError::into_inner));
                row = model::build_by_run(&self.db(), &run)?;
            }
            if row.as_ref().is_some_and(|row| needs_agent(row) || !self.own_allows(row)) {
                continue;
            }
            if only_update && !row.as_ref().is_some_and(for_server) {
                continue;
            }
            // The update of the server itself goes by its own rules (#1168).
            if let Some(row) = row.as_ref().filter(|row| !for_server(row)) {
                match room.why_not(&admission::asking(row, record.priority)) {
                    Some(NoRoom::Full(_)) if self.out_of_patience(row, now) => break,
                    Some(_) => continue,
                    None => {}
                }
            }
            let placed = self.placed(&run);
            if runtime.claim_id(&run, worker).map_err(runtime_error)? {
                {
                    let mut state = self.agents.state();
                    state.offers.taken(&run);
                    state.local.insert(run.clone());
                }
                let own = self.agents.own(self.store.now_ms());
                if let Some(row) = &row {
                    self.note_machine(&run, worker, &own.name, Some(&own.machine))?;
                    self.went(row, &own.name, Some(&own.machine), placed)?;
                }
                return Ok(Some(run));
            }
        }
        Ok(None)
    }

    /// One look at the agents: the leases of quiet agents within their grace, the builds past it
    /// (interrupted), the doorbells, agents to bring up and agents to take down. The watch
    /// ([`Ci::watch_agents`]) does it every second; a test does it when it moves its clock.
    pub fn tick_agents(&self) {
        if let Err(e) = self.tick() {
            self.log.write(&format!("os agentes: {e}"));
        }
        if let Err(e) = self.ask_remote_servers() {
            self.log.write(&format!("os outros servidores: {e}"));
        }
    }

    fn tick(&self) -> Result<(), CiError> {
        let runtime = self.runtime();
        let now = self.store.now_ms();
        let grace = i64::try_from(self.agents.grace_ms.load(Ordering::SeqCst)).unwrap_or(i64::MAX);
        // The builds each agent holds: renewed while it is within its grace, interrupted past it.
        for name in self.agent_names()? {
            let worker = worker_of(&name);
            let held = runtime.held_by(&worker).map_err(runtime_error)?;
            if held.is_empty() {
                continue;
            }
            let last = self.agents.state().seen.get(&name).map_or(self.agents.base_ms, |seen| seen.at_ms);
            for run in held {
                if now - last <= grace {
                    runtime.renew(&run, &worker).map_err(runtime_error)?;
                } else {
                    self.interrupt(&runtime, &run, &name, now - last)?;
                }
            }
        }
        self.watch_own(&runtime, now)?;
        self.end_pauses(now)?;
        let waiting = self.waiting_rows(&runtime)?;
        // Who went quiet: the topic of agents hears it once.
        {
            let mut state = self.agents.state();
            for (name, seen) in &mut state.seen {
                if now - seen.at_ms > CONNECTED_MS && seen.told.0 != "sumido" {
                    seen.told = ("sumido".to_owned(), seen.told.1);
                    self.agents.tell(name, "sumido", &seen.hello.labels, seen.told.1);
                }
            }
        }
        self.place(&waiting, now)?;
        self.dispatch(&waiting, now)?;
        self.tidy_launched(now);
        Ok(())
    }

    /// The builds that wait, in the order of the queue.
    fn waiting_rows(&self, runtime: &Runtime) -> Result<Vec<BuildRow>, CiError> {
        let mut waiting: Vec<BuildRow> = Vec::new();
        for run in runtime.due().map_err(runtime_error)? {
            let record = runtime.get(&run).map_err(runtime_error)?;
            let by_agent = record.worker.as_deref().is_some_and(|w| w.starts_with(WORKER_PREFIX));
            if record.status == RunStatus::Running && by_agent {
                continue;
            }
            if let Some(row) = model::build_by_run(&self.db(), &run)? {
                waiting.push(row);
            }
        }
        Ok(waiting)
    }

    /// Whether the agent `name` may take the build of `run`, as it was last worked out.
    fn agent_allowed(&self, run: &str, name: &str) -> bool {
        let state = self.agents.state();
        state.seen.get(name).is_none_or(|seen| placing::allows(&state, run, name, &seen.hello))
    }

    /// The folders of agents taken down that `name` is told to remove (#938, #962): those of its
    /// template, kept in the core's file until an agent says they are gone. `name` itself is
    /// alive, so it leaves the list; what `removed` names leaves it too.
    fn leftovers_for(&self, name: &str, removed: &[String]) -> Result<Vec<String>, CiError> {
        let launched =
            self.agents.state().launched.iter().find(|l| l.name == name).and_then(|l| l.template.clone());
        let db = self.db();
        db.execute("DELETE FROM ci_agent_leftovers WHERE name = ?1", params![name]).map_err(db_error)?;
        let template = match launched {
            Some(template) => Some(template),
            None => db
                .query_row("SELECT launched_by FROM ci_agents WHERE name = ?1", params![name], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(db_error)?
                .flatten(),
        };
        let Some(template) = template else { return Ok(Vec::new()) };
        for other in removed {
            let gone = db
                .execute(
                    "DELETE FROM ci_agent_leftovers WHERE template = ?1 AND name = ?2",
                    params![template, other],
                )
                .map_err(db_error)?;
            if gone > 0 && check_name(other).is_err() {
                self.log.write(&format!("sobra {other:?} do modelo {template} recusada pelo agente {name}"));
            }
        }
        let mut stmt = db
            .prepare(
                "SELECT name FROM ci_agent_leftovers WHERE template = ?1 AND name <> ?2 ORDER BY since_ms",
            )
            .map_err(db_error)?;
        let names = stmt.query_map(params![template, name], |row| row.get(0)).map_err(db_error)?;
        names.collect::<Result<_, _>>().map_err(db_error)
    }

    /// Keeps `names`, agents of `template` taken down, among the leftovers (#962).
    fn keep_leftovers(&self, left: &[(String, String)], now: i64) {
        let db = self.db();
        for (template, name) in left {
            let kept = db.execute(
                "INSERT OR IGNORE INTO ci_agent_leftovers (template, name, since_ms) VALUES (?1, ?2, ?3)",
                params![template, name, now],
            );
            if let Err(e) = kept {
                self.log.write(&format!("a sobra do agente {name} não foi guardada: {e}"));
            }
        }
    }

    /// Once, at the first tidy of this server: the agents a template brought up in a life before,
    /// still in the list, went down with it; their folders join the leftovers (#962). And the
    /// leftovers no agent removed in [`LEFTOVER_MS`] are forgotten, saying so.
    fn tidy_leftovers(&self, now: i64) {
        let first = !std::mem::replace(&mut self.agents.state().recovered, true);
        if first {
            let ours: BTreeSet<String> =
                self.agents.state().launched.iter().map(|l| l.name.clone()).collect();
            let templates: BTreeSet<String> =
                self.agent_templates().unwrap_or_default().into_iter().map(|t| t.name).collect();
            let before: Vec<(String, String)> = {
                let db = self.db();
                let rows = db
                    .prepare("SELECT launched_by, name FROM ci_agents WHERE launched_by IS NOT NULL")
                    .and_then(|mut stmt| {
                        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                            .collect::<Result<Vec<_>, _>>()
                    });
                rows.unwrap_or_default()
            };
            let left: Vec<(String, String)> = before
                .into_iter()
                .filter(|(template, name)| templates.contains(template) && !ours.contains(name))
                .collect();
            if !left.is_empty() {
                self.log.write(&format!(
                    "{} agente(s) de modelo de antes do reinício entram nas sobras",
                    left.len()
                ));
            }
            self.keep_leftovers(&left, now);
        }
        let old: Vec<(String, String)> = {
            let db = self.db();
            let rows = db
                .prepare("SELECT template, name FROM ci_agent_leftovers WHERE since_ms < ?1")
                .and_then(|mut stmt| {
                    stmt.query_map(params![now - LEFTOVER_MS], |row| Ok((row.get(0)?, row.get(1)?)))?
                        .collect::<Result<Vec<_>, _>>()
                });
            rows.unwrap_or_default()
        };
        for (template, name) in old {
            let _ = self.db().execute(
                "DELETE FROM ci_agent_leftovers WHERE template = ?1 AND name = ?2",
                params![template, name],
            );
            self.log.write(&format!(
                "sobra do agente {name} esquecida: o modelo {template} não subiu agente em 30 dias"
            ));
        }
    }

    /// Ends `run`, held by the agent `name` that went quiet `ago` ms ago, as interrupted.
    fn interrupt(&self, runtime: &Runtime, run: &str, name: &str, ago: i64) -> Result<(), CiError> {
        let reason = format!("{INTERRUPTED} o agente {name} sumiu há {} s", ago / 1000);
        self.end_held(runtime, run, name, reason)
    }

    /// An agent that came back as a new process (#1374): the builds the queue says it holds and
    /// it does not run are given to it again as just given. It takes them back at its next ask;
    /// when it does not, they go back to the queue as any build it did not confirm.
    fn expect_again(&self, runtime: &Runtime, name: &str, hello: &Hello, now: i64) -> Result<(), CiError> {
        let held = runtime.held_by(&worker_of(name)).map_err(runtime_error)?;
        let mut state = self.agents.state();
        let Some(seen) = state.seen.get_mut(name) else { return Ok(()) };
        for run in held {
            if !hello.running.contains(&run) && !hello.left.contains(&run) {
                seen.given.entry(run).or_insert(Given { at_ms: now, missed: 0 });
            }
        }
        Ok(())
    }

    /// The build of `run`, given to the agent `name` `ago` ms ago, never reached it: it goes back
    /// to the queue for any agent, saying so in its log (#1374). One somebody asked to cancel in
    /// the meantime ends cancelled instead.
    fn give_back(&self, runtime: &Runtime, run: &str, name: &str, ago: i64) -> Result<(), CiError> {
        let worker = worker_of(name);
        let held = runtime.renew(run, &worker).map_err(runtime_error)?;
        if !held.held || !runtime.release(run, &worker).map_err(runtime_error)? {
            return Ok(());
        }
        let (row, logger) = self.logger_of(run)?;
        let words = format!(
            "o agente {name} não disse que recebeu o build em {} s (a resposta se perdeu): ele volta à fila",
            ago / 1000
        );
        rpw_plugin_api::BuildLog::line(&logger, "", &words);
        self.log.write(&format!("{} #{}: {words}", row.job, row.number));
        if let Some(reason) = held.cancel {
            runtime.cancel(run, &reason).map_err(runtime_error)?;
            let status = self.build(&row.job, row.number)?.status;
            self.announce_end(&self.order_of(&row), None, status, &logger);
            rpw_plugin_api::BuildLog::line(&logger, "", &format!("terminou: {}", status.words()));
            self.prune_job(&row.job)?;
        }
        Ok(())
    }

    /// Ends at once a build an agent holds and does not run, asked to be cancelled for `reason`
    /// (#1374): its agent is connected, its hellos leave the build out and it was not given just
    /// now. Waiting for the agent would wait forever. Whether it ended it.
    pub(crate) fn cancel_not_run(&self, run: &str, reason: &str) -> Result<bool, CiError> {
        let runtime = self.runtime();
        let Ok(record) = runtime.get(run) else { return Ok(false) };
        if record.status != RunStatus::Running {
            return Ok(false);
        }
        let Some(name) = record.worker.as_deref().and_then(|w| w.strip_prefix(WORKER_PREFIX)) else {
            return Ok(false);
        };
        let now = self.store.now_ms();
        let not_run = {
            let state = self.agents.state();
            state.seen.get(name).is_some_and(|seen| {
                let connected = now - seen.at_ms <= CONNECTED_MS;
                let just_given = seen.given.get(run).is_some_and(|given| now - given.at_ms < CONFIRM_MS);
                connected && !just_given && !seen.hello.running.contains(&run.to_owned())
            })
        };
        if !not_run {
            return Ok(false);
        }
        let name = name.to_owned();
        if let Some(seen) = self.agents.state().seen.get_mut(&name) {
            seen.given.remove(run);
        }
        let words = format!("{reason} (o agente {name} não roda este build: terminou aqui mesmo)");
        self.end_held(&runtime, run, &name, words)?;
        Ok(true)
    }

    /// Ends `run`, held by the agent `name` and not run by it, as cancelled for `reason`, with
    /// what a build that ends does: its log, its announcement and the job pruned.
    fn end_held(&self, runtime: &Runtime, run: &str, name: &str, reason: String) -> Result<(), CiError> {
        match runtime.finish(run, &worker_of(name), &RunOutcome::Cancelled { reason: reason.clone() }) {
            Ok(_) | Err(StoreError::NotHeld(_)) => {}
            Err(e) => return Err(runtime_error(e)),
        }
        let (row, logger) = self.logger_of(run)?;
        rpw_plugin_api::BuildLog::line(&logger, "", &reason);
        let status = self.build(&row.job, row.number)?.status;
        self.announce_end(&self.order_of(&row), None, status, &logger);
        rpw_plugin_api::BuildLog::line(&logger, "", &format!("terminou: {}", status.words()));
        if let Some(seen) = self.agents.state().seen.get_mut(name) {
            seen.assigned.remove(run);
        }
        self.log.write(&format!("{} #{}: {reason}", row.job, row.number));
        self.prune_job(&row.job)?;
        Ok(())
    }

    /// Keeps how busy the machine of this server is, with the builds its own executors run, and
    /// forgets the machines not seen for an hour and the builds that ended.
    fn watch_own(&self, runtime: &Runtime, now: i64) -> Result<(), CiError> {
        let own = self.agents.own(now);
        let local: Vec<String> = self.agents.state().local.iter().cloned().collect();
        let mut running = Vec::new();
        for run in local {
            if runtime.get(&run).is_ok_and(|record| record.status == RunStatus::Running) {
                running.push(run);
            }
        }
        {
            let mut state = self.agents.state();
            let builds = u32::try_from(running.len()).unwrap_or(u32::MAX);
            state.histories.entry(own.name.clone()).or_default().push(now, own.machine, builds);
            state.histories.retain(|_, history| history.forget(now));
            state.local.retain(|run| running.contains(run));
            let held: BTreeSet<String> =
                state.seen.values().flat_map(|seen| seen.hello.running.iter().cloned()).collect();
            state.peaks.retain(|run, _| running.contains(run) || held.contains(run));
        }
        match own.machine.load_per_cpu() {
            Some(load) => self.note_load(running.iter(), load),
            None => Ok(()),
        }
    }

    /// Offers each waiting build to the idlest agent that may take it, and brings one up for a
    /// build none may.
    fn dispatch(&self, waiting: &[BuildRow], now: i64) -> Result<(), CiError> {
        let mut rung: BTreeSet<String> = BTreeSet::new();
        self.agents.state().offers.keep(|run| waiting.iter().any(|row| row.run_id == run));
        for row in waiting {
            let offered = self.offer(row, None, now);
            if !offered.is_empty() {
                for agent in offered {
                    if rung.insert(agent.clone()) {
                        self.agents.ring(&agent, "trabalho", json!({}));
                    }
                }
                continue;
            }
            let Some(wanted) = Extras::from_value(&row.extras).agent.filter(|wanted| wanted.id != SERVER)
            else {
                continue;
            };
            let Some(wanted) = self.launchable(row, wanted)? else { continue };
            // A connected agent with the label that is only busy takes it when it is free; a
            // template of several machines may bring one up on another meanwhile.
            let busy = {
                let state = self.agents.state();
                state.seen.iter().any(|(name, seen)| {
                    now - seen.at_ms <= CONNECTED_MS
                        && may_take(row, &seen.hello.labels)
                        && placing::meets(&state, &row.run_id, name, &seen.hello)
                })
            };
            let key = launch_key(row, &wanted, &self.agent_templates()?);
            if self.agents.state().backoff.get(&key).is_some_and(|until| now < *until) {
                continue;
            }
            if let Err(e) = self.launch_for(row, &wanted, busy, now) {
                let said = format!("{} #{}: subir um agente: {e}", row.job, row.number);
                self.log.write(&said);
                self.agents.state().backoff.insert(key, now + BACKOFF_MS);
            }
        }
        self.agents.state().places.retain(|_, (said_ms, _)| *said_ms == now);
        self.tell_quiet_hosts()
    }

    /// The agent to bring up for `row`. A job that only says what it needs of a machine asks for none
    /// while one connected has it; else it is the first template whose labels are what it needs.
    fn launchable(&self, row: &BuildRow, wanted: Use) -> Result<Option<Use>, CiError> {
        if wanted.id != MACHINE {
            return Ok(Some(wanted));
        }
        let needs = Wants::of(&wanted.settings).ok().and_then(|wants| wants.requires).unwrap_or_default();
        if needs.is_empty() || self.goes_somewhere(&row.run_id) {
            return Ok(None);
        }
        let templates = self.agent_templates()?;
        let of = templates.iter().find(|of| needs.iter().all(|need| of.labels.contains(need)));
        Ok(of.and_then(|of| of.labels.first()).map(|label| Use {
            id: "label".to_owned(),
            settings: json!({ "label": label }),
            ..wanted
        }))
    }

    /// Writes to the log each machine of a template that stopped answering, once, and that it
    /// answers again.
    fn tell_quiet_hosts(&self) -> Result<(), CiError> {
        let hosts = self.template_hosts()?;
        // One that left its template, or the tailnet, is news again when it comes back.
        self.agents.state().quiet_hosts.retain(|(template, name), _| {
            hosts.iter().any(|(of, host)| of.name == *template && host.name == *name)
        });
        for (template, host) in hosts {
            let key = (template.name.clone(), host.name.clone());
            let quiet = host.why.filter(|_| !host.online && host.checked_ms_ago.is_some());
            let mut state = self.agents.state();
            let line = match (quiet, state.quiet_hosts.contains_key(&key)) {
                (Some(why), false) => {
                    let line = format!("modelo {}: a máquina {} foi pulada: {why}", template.name, host.name);
                    state.quiet_hosts.insert(key, why);
                    line
                }
                (None, true) if host.online => {
                    state.quiet_hosts.remove(&key);
                    format!("modelo {}: a máquina {} voltou a responder", template.name, host.name)
                }
                _ => continue,
            };
            drop(state);
            self.log.write(&line);
        }
        Ok(())
    }

    fn launcher(&self, id: &str) -> Result<Arc<dyn AgentLauncher>, CiError> {
        self.registry
            .on()
            .iter()
            .flat_map(|plugin| plugin.agent_launchers())
            .find(|launcher| launcher.id() == id)
            .ok_or_else(|| CiError::unavailable(format!("falta o plugin que sobe agentes com {id}")))
    }

    /// Brings an agent up for `row`, which wants `wanted`, unless one is on its way. With `busy`,
    /// an agent that may take it is connected and only a template of several machines brings
    /// another up, on an idle one.
    fn launch_for(&self, row: &BuildRow, wanted: &Use, busy: bool, now: i64) -> Result<(), CiError> {
        if wanted.id == "label" {
            let label = wanted.settings.get("label").and_then(Value::as_str).unwrap_or_default();
            let found = self
                .agent_templates()?
                .into_iter()
                .find(|template| template.labels.iter().any(|l| l == label));
            let template = match found {
                Some(template) => template,
                None if busy => return Ok(()),
                None => {
                    return Err(CiError::unavailable(format!(
                        "nenhum agente conectado tem o rótulo {label}, e nenhum modelo o sobe"
                    )));
                }
            };
            let (up, coming) = {
                let state = self.agents.state();
                let mine: Vec<&Launched> = state
                    .launched
                    .iter()
                    .filter(|l| l.template.as_deref() == Some(template.name.as_str()))
                    .collect();
                let coming = mine.iter().any(|l| !state.seen.contains_key(&l.name));
                (mine.len(), coming)
            };
            if coming || up >= template.max_agents as usize {
                return Ok(());
            }
            let launcher = match self.launcher(&template.launcher) {
                Ok(launcher) => launcher,
                Err(_) if busy => return Ok(()),
                Err(e) => return Err(e),
            };
            // No agent comes up on a machine somebody stopped.
            let taken: Vec<String> = {
                let state = self.agents.state();
                let stopped = state.pauses.keys().filter(|machine| state.held(machine, now).is_some());
                state.launched.iter().filter_map(|l| l.host.clone()).chain(stopped.cloned()).collect()
            };
            let (host, settings) = match launcher.place(&template.settings, &taken) {
                Place::Only if busy => return Ok(()),
                Place::Only => (None, template.settings.clone()),
                Place::On { host, settings } => (Some(host), settings),
                Place::Wait { why } => {
                    self.agents.state().places.insert(template.name, (now, why));
                    return Ok(());
                }
            };
            let random = uuid::Uuid::new_v4().simple().to_string();
            let name = match &host {
                Some(host) => format!("{}-{host}-{}", template.name, &random[..4]),
                None => format!("{}-{}", template.name, &random[..8]),
            };
            let request = LaunchRequest {
                build: None,
                labels: template.labels.clone(),
                settings: with_agent(&settings, &name, template.executors),
                server: self.agents.server.lock().unwrap_or_else(PoisonError::into_inner).clone(),
                token: self.token_for(&name, &template.labels, template.executors, Some(&template.name))?,
            };
            let agent = launcher.launch(&request)?;
            let on = host.as_ref().map(|host| format!(", na máquina {host}")).unwrap_or_default();
            self.log.write(&format!(
                "agente {name} subindo pelo modelo {} ({}){on}",
                template.name, template.launcher
            ));
            self.agents.state().launched.push(Launched {
                name,
                host,
                template: Some(template.name),
                build: None,
                tries: LAUNCH_TRIES,
                agent,
                since_ms: now,
                idle_since_ms: None,
            });
            return Ok(());
        }
        if busy
            || self.agents.state().launched.iter().any(|l| l.build.as_deref() == Some(row.run_id.as_str()))
        {
            return Ok(());
        }
        let label = build_label(&row.job, row.number);
        let name =
            format!("{}-{}-{}", wanted.id, row.number, &uuid::Uuid::new_v4().simple().to_string()[..6]);
        let request = LaunchRequest {
            build: Some(format!("{}#{}", row.job, row.number)),
            labels: vec![label.clone()],
            settings: with_agent(&wanted.settings, &name, 1),
            server: self.agents.server.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            token: self.token_for(&name, std::slice::from_ref(&label), 1, Some(&wanted.id))?,
        };
        let tries = wanted
            .settings
            .get("tentativas")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(LAUNCH_TRIES)
            .max(1);
        let agent = match self.launcher(&wanted.id)?.launch(&request) {
            Ok(agent) => agent,
            Err(e) => {
                // A launch that fails counts as an agent that died before coming in; the error
                // keeps the launcher waiting before the next try.
                let _ = self.remove_agent(&name);
                self.agent_died(&row.run_id, &name, tries, &e.to_string());
                return Err(e);
            }
        };
        self.log.write(&format!("agente {name} subindo para {} #{} ({})", row.job, row.number, wanted.id));
        self.agents.state().launched.push(Launched {
            name,
            host: None,
            template: None,
            build: Some(row.run_id.clone()),
            tries,
            agent,
            since_ms: now,
            idle_since_ms: None,
        });
        Ok(())
    }

    /// Takes down the agents brought up that stayed idle past their template's time, that never
    /// came in, or that died.
    fn tidy_launched(&self, now: i64) {
        let templates: BTreeMap<String, AgentTemplate> =
            self.agent_templates().unwrap_or_default().into_iter().map(|t| (t.name.clone(), t)).collect();
        let mut going: Vec<(String, String)> = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        // Agents of one build that died before coming in: the run, the agent, its tries and why.
        let mut died: Vec<(String, String, u32, String)> = Vec::new();
        let mut left: Vec<(String, String)> = Vec::new();
        self.tidy_leftovers(now);
        {
            let mut state = self.agents.state();
            let seen: HashMap<String, (bool, bool)> = state
                .seen
                .iter()
                .map(|(name, seen)| {
                    // One of a machine somebody stopped is not idle: it waits to take builds again.
                    let idle = seen.assigned.is_empty()
                        && !state.taking.contains_key(name)
                        && state.agent_held(name, now).is_none();
                    (name.clone(), (idle, now - seen.at_ms <= CONNECTED_MS))
                })
                .collect();
            let gone = |left: &mut Vec<(String, String)>, launched: &Launched| {
                if let Some(template) = &launched.template {
                    left.push((template.clone(), launched.name.clone()));
                }
            };
            state.launched.retain_mut(|launched| {
                let (idle, connected) = seen.get(&launched.name).copied().unwrap_or((true, false));
                if !launched.agent.alive() {
                    let words = launched.agent.last_words();
                    let why = match &words {
                        Some(words) => format!("o processo dele acabou: {words}"),
                        None => "o processo dele acabou".to_owned(),
                    };
                    gone(&mut left, launched);
                    going.push((launched.name.clone(), why));
                    if !seen.contains_key(&launched.name) {
                        let key =
                            launched.template.clone().or_else(|| launched.build.clone()).unwrap_or_default();
                        failed.push(key);
                        if let Some(run) = &launched.build {
                            let words = words
                                .unwrap_or_else(|| "o processo dele acabou sem dizer por quê".to_owned());
                            died.push((run.clone(), launched.name.clone(), launched.tries, words));
                        }
                    }
                    launched.agent.stop();
                    return false;
                }
                if !seen.contains_key(&launched.name) && now - launched.since_ms > TOKEN_MS {
                    gone(&mut left, launched);
                    going.push((launched.name.clone(), "não conectou a tempo".to_owned()));
                    if let Some(run) = &launched.build {
                        let why = format!("não conectou em {} s", TOKEN_MS / 1000);
                        died.push((run.clone(), launched.name.clone(), launched.tries, why));
                    }
                    launched.agent.stop();
                    return false;
                }
                let Some(template) = launched.template.as_ref().and_then(|t| templates.get(t)) else {
                    return true;
                };
                if idle && connected {
                    let since = *launched.idle_since_ms.get_or_insert(now);
                    if now - since > i64::try_from(template.idle_ms).unwrap_or(i64::MAX) {
                        gone(&mut left, launched);
                        going.push((launched.name.clone(), "ficou ocioso".to_owned()));
                        launched.agent.stop();
                        return false;
                    }
                } else {
                    launched.idle_since_ms = None;
                }
                true
            });
            for key in failed {
                state.backoff.insert(key, now + BACKOFF_MS);
            }
            state.leaving.extend(going.iter().map(|(name, _)| name.clone()));
        }
        self.keep_leftovers(&left, now);
        for (name, why) in going {
            self.log.write(&format!("agente {name} parado: {why}"));
            let _ = self.remove_agent(&name);
            self.agents.state().leaving.remove(&name);
        }
        for (run, name, tries, why) in died {
            self.agent_died(&run, &name, tries, &why);
        }
    }

    /// The agent `name`, brought up for the build of `run`, died before coming in, saying `why`:
    /// the build's log says it, and after `tries` of them in a row the build ends as failed, with
    /// the reason, instead of waiting for an agent that will never come (#934).
    fn agent_died(&self, run: &str, name: &str, tries: u32, why: &str) {
        let count = {
            let mut state = self.agents.state();
            let count = state.failed_tries.entry(run.to_owned()).or_insert(0);
            *count += 1;
            *count
        };
        let Ok((row, logger)) = self.logger_of(run) else { return };
        let said = format!("o agente {name} não subiu (tentativa {count} de {tries}): {why}");
        rpw_plugin_api::BuildLog::line(&logger, "", &said);
        self.log.write(&format!("{} #{}: {said}", row.job, row.number));
        if count < tries {
            return;
        }
        self.agents.state().failed_tries.remove(run);
        let reason = format!("nenhum agente subiu em {tries} tentativas; a última: {why}");
        let runtime = self.runtime();
        let worker = "rpw:agentes";
        match runtime.claim_id(run, worker) {
            Ok(true) => {
                let _ = runtime.fail(run, worker, &reason);
            }
            _ => {
                let _ = runtime.cancel(run, &reason);
            }
        }
        rpw_plugin_api::BuildLog::line(&logger, "", &reason);
        if let Ok(status) = self.build(&row.job, row.number).map(|build| build.status) {
            self.announce_end(&self.order_of(&row), None, status, &logger);
            rpw_plugin_api::BuildLog::line(&logger, "", &format!("terminou: {}", status.words()));
        }
        self.log.write(&format!("{} #{}: {reason}", row.job, row.number));
        let _ = self.prune_job(&row.job);
    }

    /// Takes down every agent the server brought up: what it does before it stops.
    pub fn stop_launched_agents(&self) {
        let launched = std::mem::take(&mut self.agents.state().launched);
        for launched in launched {
            launched.agent.stop();
        }
    }

    /// Looks at the agents every `every`, on a thread of its own, until [`AgentWatch::stop`].
    pub fn watch_agents(self: &Arc<Self>, every: Duration) -> AgentWatch {
        let stop = Arc::new(AtomicBool::new(false));
        let (ci, stopping) = (self.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("rpw-agentes".to_owned())
            .spawn(move || {
                while !stopping.load(Ordering::SeqCst) {
                    ci.tick_agents();
                    ci.look_at_own(ci.store.now_ms());
                    let mut slept = Duration::ZERO;
                    while slept < every && !stopping.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(50));
                        slept += Duration::from_millis(50);
                    }
                }
            })
            .ok();
        AgentWatch { stop, thread }
    }
}

/// The name of the agent a launch is for: what the core put in its settings.
pub fn launch_name(request: &LaunchRequest) -> String {
    request.settings.get("name").and_then(Value::as_str).unwrap_or("agente").to_owned()
}

/// A text setting of a launch.
pub fn launch_text<'r>(request: &'r LaunchRequest, key: &str) -> Option<&'r str> {
    request.settings.get(key).and_then(Value::as_str).filter(|text| !text.is_empty())
}

/// The contract of the agent a launcher of the agent's own program starts for `request`, with its
/// folder `dir` where it runs: [`AgentArgs`] with the name and executors the core put in the
/// settings. Its words come from [`AgentArgs::to_args`] and the token from [`AgentArgs::env`].
pub fn launch_args(request: &LaunchRequest, dir: &str) -> AgentArgs {
    let executors = request.settings.get("executors").and_then(Value::as_u64).unwrap_or(1);
    AgentArgs::from_request(request, &launch_name(request), executors, dir)
}

/// The words of the limits a template gives its agents (`nucleos`, `memoria`, `disco`) and of when
/// their machine is idle (`max_load`, `min_free_memory`, #1215), which `rpw-agent` takes after the
/// words of its contract.
pub fn limit_arguments(request: &LaunchRequest) -> Vec<String> {
    let mut args = Vec::new();
    for (key, flag) in [
        ("nucleos", "--nucleos"),
        ("memoria", "--memoria"),
        ("disco", "--disco"),
        ("max_load", "--max-load"),
        ("min_free_memory", "--min-free-memory"),
        ("machine", "--machine"),
    ] {
        let value = match request.settings.get(key) {
            Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        };
        if let Some(value) = value {
            args.push(flag.to_owned());
            args.push(value);
        }
    }
    // The folders whose age says the machine has the last build at hand (#1216).
    let warm = request.settings.get("warm").and_then(Value::as_array);
    for path in warm.into_iter().flatten().filter_map(Value::as_str) {
        args.extend(["--warm".to_owned(), path.to_owned()]);
    }
    // The settings of plugins that are the agent's own (#930): `plugins = { lock = { dir = … } }` in
    // the template goes over what the server has, on that agent only.
    if let Some(Value::Object(plugins)) = request.settings.get("plugins")
        && !plugins.is_empty()
    {
        args.push("--plugins".to_owned());
        args.push(Value::Object(plugins.clone()).to_string());
    }
    args
}

/// An agent that is a program this server started: the agent itself (`agent-local`) or what
/// reaches it on another machine (`ssh`, for `agent-remote`). What it writes goes to `log`, a line
/// at a time; [`LaunchedAgent::stop`] stops it with what it started.
pub struct ChildAgent {
    name: String,
    control: ravenrs_process::Control,
    alive: Arc<AtomicBool>,
    at_stop: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    /// The last lines it wrote and how it ended: its last words (#934).
    last: Arc<Mutex<std::collections::VecDeque<String>>>,
}

/// How many of its last lines a [`ChildAgent`] keeps to say why it ended.
const LAST_LINES: usize = 12;

impl std::fmt::Debug for ChildAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChildAgent").field("name", &self.name).finish_non_exhaustive()
    }
}

impl ChildAgent {
    /// Starts `spec` as the agent `name`, telling `log` each line it writes.
    pub fn start(
        name: &str,
        spec: ravenrs_process::Spec,
        log: impl Fn(&str) + Send + 'static,
    ) -> Result<Self, CiError> {
        let running = spec.spawn().map_err(|e| CiError::failed(format!("subir o agente {name}: {e}")))?;
        let control = running.control();
        let alive = Arc::new(AtomicBool::new(true));
        let last: Arc<Mutex<std::collections::VecDeque<String>>> = Arc::default();
        let (watching, who, kept) = (alive.clone(), name.to_owned(), last.clone());
        std::thread::Builder::new()
            .name(format!("rpw-agente-{name}"))
            .spawn(move || {
                let keep = |line: String| {
                    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                    if kept.len() == LAST_LINES {
                        kept.pop_front();
                    }
                    kept.push_back(line);
                };
                for event in running.events() {
                    match event {
                        ravenrs_process::Event::Out(line) | ravenrs_process::Event::Err(line) => {
                            log(&format!("[{who}] {line}"));
                            if !line.trim().is_empty() {
                                keep(line);
                            }
                        }
                        ravenrs_process::Event::Ended(end) => {
                            log(&format!("[{who}] terminou: {end:?}"));
                            keep(match end {
                                ravenrs_process::End::Code(code) => format!("saiu com o código {code}"),
                                other => format!("terminou: {other:?}"),
                            });
                        }
                    }
                }
                watching.store(false, Ordering::SeqCst);
            })
            .map_err(|e| CiError::failed(e.to_string()))?;
        Ok(Self { name: name.to_owned(), control, alive, at_stop: Mutex::default(), last })
    }

    /// Writes `line` to its input, when it was started with one: a token it reads there.
    pub fn send(&self, line: &str) -> bool {
        self.control.send(line)
    }

    /// Runs `undo` once it stops: a key file removed, say.
    pub fn at_stop(self, undo: impl FnOnce() + Send + 'static) -> Self {
        self.at_stop.lock().unwrap_or_else(PoisonError::into_inner).push(Box::new(undo));
        self
    }
}

impl LaunchedAgent for ChildAgent {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn last_words(&self) -> Option<String> {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        (!last.is_empty()).then(|| last.iter().cloned().collect::<Vec<_>>().join(" · "))
    }

    fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Stops the agent and waits, a little past the grace of the polite stop, for it to be gone
    /// (#908): a server stopped by its service manager that only asked would leave its agents
    /// running on their own once it ends.
    fn stop(&self) {
        self.control.stop();
        let until = Instant::now() + ravenrs_process::GRACE + Duration::from_secs(1);
        while self.alive.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        for undo in std::mem::take(&mut *self.at_stop.lock().unwrap_or_else(PoisonError::into_inner)) {
            undo();
        }
    }
}

/// The start of the reason of a build whose agent went quiet past its grace: what the model reads
/// as [`BuildStatus::Interrupted`].
pub use crate::model::INTERRUPTED;

/// The settings a launcher gets: the template's, with the agent's name and executors.
fn with_agent(settings: &Value, name: &str, executors: u32) -> Value {
    let mut settings = match settings {
        Value::Object(map) => map.clone(),
        _ => serde_json::Map::new(),
    };
    settings.insert("name".to_owned(), json!(name));
    settings.entry("executors").or_insert(json!(executors));
    Value::Object(settings)
}

/// What a failed launch for `row` waits by: its template, or its run for a launcher of one build.
fn launch_key(row: &BuildRow, wanted: &Use, templates: &[AgentTemplate]) -> String {
    if wanted.id == "label" {
        let label = wanted.settings.get("label").and_then(Value::as_str).unwrap_or_default();
        if let Some(template) = templates.iter().find(|t| t.labels.iter().any(|l| l == label)) {
            return template.name.clone();
        }
    }
    row.run_id.clone()
}

/// Whether a build names an agent, so the server's own executors leave it.
fn needs_agent(row: &BuildRow) -> bool {
    Extras::from_value(&row.extras).agent.is_some_and(|wanted| wanted.id != MACHINE && wanted.id != SERVER)
}

/// Whether only the server's own process runs the build (#1168).
fn for_server(row: &BuildRow) -> bool {
    Extras::from_value(&row.extras).agent.is_some_and(|wanted| wanted.id == SERVER)
}

/// The label a build asks its agent for, when it asks for one.
fn wanted_label(row: &BuildRow) -> Option<String> {
    let wanted = Extras::from_value(&row.extras).agent.filter(|wanted| wanted.id == "label")?;
    wanted.settings.get("label").and_then(Value::as_str).map(str::to_owned)
}

/// Whether an agent with `labels` may take the build of `row`.
fn may_take(row: &BuildRow, labels: &[String]) -> bool {
    match Extras::from_value(&row.extras).agent {
        None => true,
        Some(wanted) if wanted.id == "label" => {
            let label = wanted.settings.get("label").and_then(Value::as_str).unwrap_or_default();
            labels.iter().any(|l| l == label)
        }
        Some(wanted) if wanted.id == MACHINE => true,
        Some(wanted) if wanted.id == SERVER => false,
        Some(_) => labels.iter().any(|l| *l == build_label(&row.job, row.number)),
    }
}

/// The field a refusal of access is said in, so the routes answer it with 403.
const ACCESS: &str = "acesso";

/// A refusal of access: a token or a run that is not the agent's.
fn denied(why: impl Into<String>) -> CiError {
    CiError::settings(ACCESS, why)
}

fn db_error(e: rusqlite::Error) -> CiError {
    db(e)
}

/// The thread that looks at the agents. Dropping it does not stop it; [`stop`](Self::stop) does.
#[derive(Debug)]
pub struct AgentWatch {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AgentWatch {
    /// Stops looking, and waits for the look that runs.
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread {
            let _ = thread.join();
        }
    }
}

// ----- The routes -----

fn reply(status: u16, value: &Value) -> ApiResponse {
    ApiResponse::json(status, value.clone())
}

fn refused(e: &CiError) -> ApiResponse {
    let status = match e {
        CiError::Unavailable(_) => 404,
        CiError::Settings { field, .. } if field == ACCESS => 403,
        CiError::Settings { .. } => 400,
        CiError::Denied { .. } => 403,
        _ => 500,
    };
    reply(status, &json!({ "error": "ci", "message": e.to_string() }))
}

fn parsed<T: for<'de> Deserialize<'de>>(request: &ApiRequest) -> Result<T, CiError> {
    serde_json::from_slice(&request.body)
        .map_err(|e| CiError::settings("corpo", format!("não deu para ler: {e}")))
}

fn answered<T: Serialize>(result: Result<T, CiError>) -> ApiResponse {
    match result {
        Ok(value) => reply(200, &serde_json::to_value(value).unwrap_or(Value::Null)),
        Err(e) => refused(&e),
    }
}

#[derive(Deserialize)]
struct RunOnly {
    run: String,
}

#[derive(Deserialize)]
struct StepsBody {
    run: String,
    #[serde(default)]
    records: Vec<StepRecord>,
}

#[derive(Deserialize)]
struct CodeBody {
    run: String,
    commit: Option<String>,
}

#[derive(Deserialize)]
struct OutcomeBody {
    run: String,
    outcome: RunOutcome,
}

#[derive(Deserialize)]
struct SecretBody {
    name: String,
}

/// The path of the route that lets an agent in with no key.
pub const JOIN_PATH: &str = "/api/ci/agentes/entrar";

/// What the routes of agents answer `request`, or `None` for a path that is not theirs.
pub(crate) fn answer(
    ci: &Ci,
    request: &ApiRequest,
    path: &[&str],
    who: &mut dyn FnMut() -> Option<Caller>,
) -> Option<ApiResponse> {
    if path == ["api", "ci", "agents"] && request.method == "GET" {
        return Some(match who() {
            None => reply(401, &json!({ "error": "unauthorized", "message": "Entre para ver isto." })),
            Some(_) => answered(ci.agents()),
        });
    }
    let ["api", "ci", "agentes", what] = path else { return None };
    if request.method != "POST" {
        return None;
    }
    if *what == "entrar" {
        return Some(
            answered(parsed::<Join>(request).and_then(|join| ci.agent_join(&join))).map_status_denied(),
        );
    }
    let Some(caller) = who() else {
        return Some(reply(
            401,
            &json!({ "error": "unauthorized", "message": "O agente apresenta a chave dele." }),
        ));
    };
    let Some(name) = agent_of(&caller) else {
        return Some(reply(403, &json!({ "error": "denied", "message": "só agentes usam estas rotas" })));
    };
    if let Err(e) = ci.known(&name) {
        return Some(refused(&e));
    }
    Some(match *what {
        "oi" => answered(parsed::<Hello>(request).and_then(|hello| ci.agent_hello(&name, &hello))),
        // With its machine busy there is no build, and it hears why (#1215). An older agent says
        // nothing of its machine, so it never gets this answer.
        "pegar" => answered(ci.agent_take(&name).map(|task| match (task, ci.agent_busy(&name)) {
            (None, Some(why)) => json!({ "why": why }),
            (task, _) => serde_json::to_value(task).unwrap_or(Value::Null),
        })),
        "passos" => {
            answered(parsed::<StepsBody>(request).and_then(|b| ci.agent_steps(&name, &b.run, &b.records)))
        }
        "log" => answered(parsed::<LogBatch>(request).and_then(|b| ci.agent_log(&name, &b))),
        "codigo" => answered(
            parsed::<CodeBody>(request).and_then(|b| ci.agent_code(&name, &b.run, b.commit.as_deref())),
        ),
        "anexo" => {
            let query = |key: &str| request.query.get(key).cloned().unwrap_or_default();
            let attachment = Attachment {
                kind: query("tipo"),
                name: query("nome"),
                mime: query("mime"),
                bytes: request.body.clone(),
                summary: serde_json::from_str(&query("resumo")).unwrap_or(Value::Null),
            };
            answered(ci.agent_attach(&name, &query("run"), &attachment, query("ultima") == "1"))
        }
        "desfecho" => {
            answered(parsed::<OutcomeBody>(request).and_then(|b| ci.agent_outcome(&name, &b.run, &b.outcome)))
        }
        "fim" => answered(parsed::<End>(request).and_then(|end| ci.agent_end(&name, &end))),
        "segredo" => answered(
            parsed::<SecretBody>(request)
                .and_then(|b| ci.agent_secret(&name, &b.name))
                .map(|(value, hidden)| json!({ "value": value, "hidden": hidden })),
        ),
        "esquecer" => answered(parsed::<RunOnly>(request).map(|b| {
            if let Some(seen) = ci.agents.state().seen.get_mut(&name) {
                seen.assigned.remove(&b.run);
            }
        })),
        _ => reply(
            404,
            &json!({ "error": "not_found", "message": format!("não há a rota de agentes {what}") }),
        ),
    })
}

/// A refusal to let an agent in is a 401, as any request without a good token.
trait DeniedIsUnauthorized {
    fn map_status_denied(self) -> Self;
}

impl DeniedIsUnauthorized for ApiResponse {
    fn map_status_denied(mut self) -> Self {
        if self.status == 403 {
            self.status = 401;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build is queued and then written, both under `requests`: an executor of the server that
    /// looks in between waits to know whether it names an agent.
    #[test]
    fn a_build_still_being_written_is_not_taken_by_the_servers_executor_before_it_says_its_agent() {
        use ravenrs_flows::NodeDef;
        use ravenrs_flows_runtime::Request;

        let ci = Arc::new(Ci::new(crate::CiOptions::default()).expect("a core"));
        let flow = FlowDefinition::new("apps/site", "apps/site").node(NodeDef::new("start", "manual"));
        let asking = ci.requests.lock().expect("the lock");
        let run_id =
            ci.runtime().enqueue(Request::new(flow.clone()).starting("start", Vec::new())).expect("queued");
        let looking = ci.clone();
        let executor =
            std::thread::spawn(move || looking.claim_local(&looking.runtime(), "executor-1", false));
        std::thread::sleep(Duration::from_millis(200));
        let agent = Some(Use { id: "label".into(), plugin: None, settings: json!({ "label": "linux" }) });
        model::insert_build(
            &ci.db(),
            &BuildRow {
                job: "apps/site".into(),
                number: 1,
                run_id: run_id.clone(),
                flow: flow.to_json(),
                cause: "teste".into(),
                actor: None,
                parameters: serde_json::Map::new(),
                origin: None,
                created_ms: 0,
                extras: Extras { agent, ..Extras::default() }.to_value(),
                objective: None,
            },
        )
        .expect("written");
        drop(asking);
        assert_eq!(executor.join().expect("no panic").expect("looked"), None, "it waits for its agent");
        assert_eq!(ci.runtime().get(&run_id).expect("the run").status, RunStatus::Queued);
    }

    #[test]
    fn a_key_of_an_agent_is_known_by_its_user_and_its_role() {
        let mut caller = Caller::default();
        caller.name = "agente:linux-1 (agente linux-1)".into();
        caller.roles = vec![ROLE_AGENT.into()];
        assert_eq!(agent_of(&caller).as_deref(), Some("linux-1"));
        let mut person = Caller::default();
        person.name = "agente:linux-1".into();
        person.roles = vec!["ci-leitura".into()];
        assert_eq!(agent_of(&person), None, "the name is not enough without the role");
    }

    #[test]
    fn names_of_agents_are_plain() {
        assert!(check_name("linux-1.local_2").is_ok());
        assert!(check_name("").is_err());
        assert!(check_name("a/b").is_err());
        assert!(check_name("um agente").is_err());
    }

    #[test]
    fn the_settings_of_a_launch_carry_the_agent() {
        let settings = with_agent(&json!({ "usuario": "ci", "executors": 3 }), "local-1", 1);
        assert_eq!(settings, json!({ "usuario": "ci", "executors": 3, "name": "local-1" }));
    }
}
