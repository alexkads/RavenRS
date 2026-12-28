//! Every machine of one place (#1215): this server's own, those of its agents, those a template
//! may bring an agent up on, and the other servers it reads. What `rpw machines`, the tools
//! `machines`, `machine` and `overview` of the MCP and the panel show, all from the same lines.
//!
//! A machine that said nothing for [`QUIET_MS`] is shown as such, with the builds it held and how
//! long they still wait for it. Another server is only read, with the key of a reader, by one
//! `GET` every [`REMOTE_MS`]; what it last said is kept in memory, so a server that is down holds
//! no one up.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rpw_plugin_api::{CiError, HostCheck};
use serde::{Deserialize, Serialize};

use crate::agents::{AgentView, MachineState, Pause};
pub use crate::machines::span;
use crate::machines::{IdleRule, Machine, Slice};
use crate::placement::Suggestion;
use crate::update::is_older;
use crate::{Ci, model};

/// After how long without a hello a machine is said not to answer.
pub const QUIET_MS: u64 = 30_000;
/// How often another server is asked.
pub const REMOTE_MS: i64 = 10_000;
/// How long another server has to answer.
const REMOTE_LIMIT: Duration = Duration::from_secs(5);
/// Where a server tells its machines and its queue.
pub const FLEET_PATH: &str = "/api/ci/fleet";
/// The key of the core's file where the other servers are.
const SETTING: &str = "remote_servers";
/// Where a server passes a reading on to another server it reads (#1370):
/// `GET /api/ci/remote?server=NOME&path=/api/ci/...&...`.
pub const REMOTE_PATH: &str = "/api/ci/remote";
/// The paths of another server that this one passes on, all of them only reading: the jobs, the
/// queue, the builds, a build with its summary and its log, the history and the placement.
pub const REMOTE_READS: [&str; 11] = [
    "/api/ci/jobs",
    "/api/ci/queue",
    "/api/ci/builds",
    "/api/ci/build",
    "/api/ci/build/summary",
    "/api/ci/log",
    "/api/ci/history",
    "/api/ci/occupancy",
    "/api/ci/placement",
    "/api/ci/machine",
    "/api/ci/overview",
];
/// How long another server has to answer a reading passed on: a log can be long.
const READ_LIMIT: Duration = Duration::from_secs(30);

/// What a machine is to this server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineKind {
    /// The one this server runs on.
    Server,
    /// One with an agent.
    #[default]
    Agent,
    /// One a template may bring an agent up on, with none up now.
    Host,
}

/// A build that runs on a machine, or that the machine held when it went quiet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MachineBuild {
    /// Its job.
    pub job: String,
    /// Its number.
    pub number: u64,
    /// What it is for, in words (#1214).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective: Option<String>,
    /// The agent that runs it; none for an executor of the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The stage it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// What its running steps do, in words (#1208).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// The warning of a step proven stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stalled: Option<String>,
    /// How it shares the machine: `cedendo a CPU a site/publicar #2186`, `não divide a máquina`
    /// (#1438).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharing: Option<String>,
    /// When it was asked for.
    #[serde(default)]
    pub created_ms: i64,
    /// The load for each CPU when it got there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_start: Option<f64>,
    /// The highest load for each CPU since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_peak: Option<f64>,
}

/// A machine of the fleet, as it is now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FleetMachine {
    /// What it is called.
    pub name: String,
    /// What it is to this server.
    #[serde(default)]
    pub kind: MachineKind,
    /// Whether it answered in the last [`QUIET_MS`].
    #[serde(default)]
    pub online: bool,
    /// Whether it takes a build now.
    #[serde(default)]
    pub idle: bool,
    /// Why it does not: its load, no free executor, or for how long it does not answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The agents on it.
    #[serde(default)]
    pub agents: Vec<String>,
    /// The labels of those agents.
    #[serde(default)]
    pub labels: Vec<String>,
    /// How busy it is.
    #[serde(flatten)]
    pub load: Machine,
    /// Its load for each CPU: 1 is every CPU taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_per_cpu: Option<f64>,
    /// How many builds it runs at once.
    #[serde(default)]
    pub executors: u32,
    /// How many more it takes now.
    #[serde(default)]
    pub free: u32,
    /// The version of what runs builds there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The version of this server, when what runs builds there is older: it works, and should be updated (#1168).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted_version: Option<String>,
    /// How long ago it was heard of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_ms_ago: Option<u64>,
    /// The builds it runs, or held when it went quiet.
    #[serde(default)]
    pub builds: Vec<MachineBuild>,
    /// How long the builds of a machine that went quiet still wait for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grace_ms_left: Option<u64>,
    /// How far off the forecasts of where its builds end have been: 0.3 is 30% (#1216). `None`
    /// until there are some to tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forecast_error: Option<f64>,
    /// Whether somebody stopped it (#1217).
    #[serde(default)]
    pub state: MachineState,
    /// Until when, why and who, when somebody did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause: Option<Pause>,
}

/// A build that waits, and why.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WaitingBuild {
    /// Its job.
    pub job: String,
    /// Its number.
    pub number: u64,
    /// What it is for, in words (#1214).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective: Option<String>,
    /// Why it waits: "esperando máquina ociosa: mac carga 4,6/CPU, fedora sem executor livre".
    #[serde(default)]
    pub why: String,
    /// When it was asked for.
    #[serde(default)]
    pub created_ms: i64,
    /// The machine it goes to, as things are now (#1216).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// In how long it would end there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u64>,
    /// The machine where it would end sooner, when the server only says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<Suggestion>,
}

/// Another server, read and never acted on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FleetServer {
    /// What the configuration calls it.
    pub name: String,
    /// Its address.
    pub url: String,
    /// Whether it answered the last time it was asked.
    pub online: bool,
    /// What is wrong with it: for how long it does not answer, a key it does not take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// How long ago it last said what follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_ms_ago: Option<u64>,
    /// Its machines, as it last said.
    #[serde(default)]
    pub machines: Vec<FleetMachine>,
    /// Its queue, as it last said.
    #[serde(default)]
    pub queue: Vec<WaitingBuild>,
}

/// All of it at once: what runs on each machine, what waits and why, and the other servers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fleet {
    /// The machines: this server's own first, then the others by name.
    #[serde(default)]
    pub machines: Vec<FleetMachine>,
    /// The builds that wait, in the order they leave.
    #[serde(default)]
    pub queue: Vec<WaitingBuild>,
    /// The other servers.
    #[serde(default)]
    pub servers: Vec<FleetServer>,
}

/// One machine a template brings agents up on, tried: `rpw machines check`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MachineCheck {
    /// The template it is of.
    pub template: String,
    /// What was found there.
    #[serde(flatten)]
    pub host: HostCheck,
    /// Whether an agent comes up there and works: the machine is reached, its `rpw-agent` runs, and
    /// this server is reached from it.
    pub ready: bool,
    /// The version of this server, when the agent there has another: it works, and should be updated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted_version: Option<String>,
}

/// One machine, with its last hour.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MachineDetail {
    /// The machine.
    #[serde(flatten)]
    pub machine: FleetMachine,
    /// Its last hour, in slices of five minutes, the oldest first.
    pub last_hour: Vec<Slice>,
}

/// Another server to read, as the configuration says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteServer {
    /// What it is called here.
    pub name: String,
    /// Its address: `http://fedora:8090`.
    pub url: String,
    /// The credential with the key of a reader of that server.
    pub key: String,
}

impl RemoteServer {
    /// Refuses `servers` when one has no name, a name of another, or an address that is none.
    pub(crate) fn check(servers: &[Self]) -> Result<(), CiError> {
        let mut seen = std::collections::BTreeSet::new();
        for server in servers {
            let field = format!("{SETTING}.{}", server.name);
            if server.name.trim().is_empty() {
                return Err(CiError::settings(SETTING, "um servidor sem nome"));
            }
            if !seen.insert(server.name.as_str()) {
                return Err(CiError::settings(field, "aparece duas vezes"));
            }
            if !(server.url.starts_with("http://") || server.url.starts_with("https://")) {
                return Err(CiError::settings(
                    field,
                    format!("{} não é um endereço: use http://máquina:porta", server.url),
                ));
            }
            if server.key.trim().is_empty() {
                return Err(CiError::settings(
                    field,
                    "falta key, a credencial com a chave de um leitor de lá",
                ));
            }
        }
        Ok(())
    }
}

/// What another server last said.
#[derive(Debug, Default)]
struct Said {
    asking: bool,
    asked_ms: Option<i64>,
    answered_ms: Option<i64>,
    /// Whether it was reached the last time, even if only to refuse.
    reached: bool,
    /// What went wrong the last time.
    wrong: Option<String>,
    fleet: Fleet,
}

/// The other servers, as the thread that asks them leaves them.
#[derive(Debug, Default)]
pub(crate) struct Remotes {
    said: Mutex<BTreeMap<String, Said>>,
}

impl Remotes {
    fn said(&self) -> MutexGuard<'_, BTreeMap<String, Said>> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Why another server gave no answer.
struct NoAnswer {
    reached: bool,
    why: String,
}

/// Asks the server at `url` for its machines and its queue.
fn ask(url: &str, key: &str) -> Result<Fleet, NoAnswer> {
    let down = |why: String| NoAnswer { reached: false, why };
    let refused = |why: String| NoAnswer { reached: true, why };
    let client = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(REMOTE_LIMIT))
        .build()
        .new_agent();
    let mut answer = client
        .get(format!("{}{FLEET_PATH}", url.trim_end_matches('/')))
        .header("Authorization", &format!("Bearer {key}"))
        .call()
        .map_err(|e| down(e.to_string()))?;
    let body = answer.body_mut().read_to_string().map_err(|e| down(e.to_string()))?;
    match answer.status().as_u16() {
        200 => serde_json::from_str(&body)
            .map_err(|e| refused(format!("respondeu o que este servidor não lê: {e}"))),
        401 | 403 => Err(refused("não aceita a chave: faça uma chave de leitor lá".to_owned())),
        404 => Err(refused("a versão de lá não diz as máquinas: atualize o rpw dela".to_owned())),
        status => Err(refused(format!("respondeu {status}"))),
    }
}

/// `text` as a value of a query: what is not a letter, a digit or `-._~` goes as `%XX`.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl Ci {
    /// What the other server `name` answers the reading `path` with `query` (#1370), asked with
    /// the key of a reader that the configuration gives it. Only the paths of [`REMOTE_READS`] go:
    /// a session that reads through this server never acts on the other one.
    pub fn read_remote(
        &self,
        name: &str,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<serde_json::Value, CiError> {
        if !REMOTE_READS.contains(&path) {
            let paths = REMOTE_READS.join(", ");
            return Err(CiError::settings("path", format!("{path} não se lê de outro servidor; só {paths}")));
        }
        let servers = self.remote_servers()?;
        let Some(server) = servers.iter().find(|server| server.name == name) else {
            let known: Vec<&str> = servers.iter().map(|server| server.name.as_str()).collect();
            let said = if known.is_empty() { "nenhum".to_owned() } else { known.join(", ") };
            return Err(CiError::unavailable(format!(
                "este servidor não lê nenhum servidor chamado {name} (lê: {said}); acrescente-o em [[remote_servers]]"
            )));
        };
        let Some(key) = self.credential(&server.key) else {
            return Err(CiError::unavailable(format!("a credencial {} não está no cofre", server.key)));
        };
        let mut url = format!("{}{path}", server.url.trim_end_matches('/'));
        for (i, (field, value)) in query.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(&format!("{}={}", encode(field), encode(value)));
        }
        let client = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(READ_LIMIT))
            .build()
            .new_agent();
        let mut answer =
            client
                .get(&url)
                .header("Authorization", &format!("Bearer {}", key.trim()))
                .call()
                .map_err(|e| CiError::unavailable(format!("o servidor {name} não respondeu: {e}")))?;
        let body = answer
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| CiError::failed(format!("a resposta de {name}: {e}")))?;
        let status = answer.status().as_u16();
        let said = || {
            serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|value| value.get("message").and_then(|m| m.as_str()).map(str::to_owned))
                .unwrap_or_else(|| body.chars().take(200).collect())
        };
        match status {
            200..=299 => serde_json::from_str(&body)
                .map_err(|e| CiError::failed(format!("{name} respondeu o que este servidor não lê: {e}"))),
            401 | 403 => {
                Err(CiError::failed(format!("{name} não aceita a chave: faça uma chave de leitor lá")))
            }
            404 => Err(CiError::unavailable(format!("{name}: {}", said()))),
            400 => Err(CiError::settings("consulta", format!("{name}: {}", said()))),
            status => Err(CiError::failed(format!("{name} respondeu {status}: {}", said()))),
        }
    }

    /// The machines of this server, its own first: those of the agents, and those a template may
    /// bring one up on. `executors` and `version` are this server's.
    pub fn machines(&self, executors: usize, version: &str) -> Result<Vec<FleetMachine>, CiError> {
        let mut machines = BTreeMap::new();
        let own = self.this_machine(executors, version)?;
        let own_name = own.name.clone();
        let mut groups: BTreeMap<String, Vec<AgentView>> = BTreeMap::new();
        // Whose agent is older than this server (#1168): the agent on this very machine too.
        let mut old = BTreeSet::new();
        for agent in self.agents()? {
            if agent.hello.as_ref().is_some_and(|hello| is_older(&hello.version, version)) {
                old.insert(agent.machine_name().to_owned());
            }
            groups.entry(agent.machine_name().to_owned()).or_default().push(agent);
        }
        for (name, agents) in groups {
            machines.insert(name.clone(), self.machine_of_agents(name, &agents)?);
        }
        for (template, host) in self.template_hosts()? {
            let load = Machine { load1: host.load1, cpus: host.cpus, ..Machine::default() };
            let machine = machines.entry(host.name.clone()).or_insert_with(|| FleetMachine {
                name: host.name.clone(),
                kind: MachineKind::Host,
                online: host.online,
                idle: host.online && host.why.is_none(),
                why: host.why.clone(),
                load_per_cpu: load.load_per_cpu(),
                load,
                executors: template.executors,
                seen_ms_ago: host.checked_ms_ago,
                ..FleetMachine::default()
            });
            if machine.kind == MachineKind::Host {
                for label in &template.labels {
                    if !machine.labels.contains(label) {
                        machine.labels.push(label.clone());
                    }
                }
                machine.free = if machine.idle { machine.executors } else { 0 };
            }
        }
        // An agent on this very machine is told with it.
        let own = match machines.remove(&own_name) {
            Some(agents) => together(own, agents),
            None => own,
        };
        let errors = self.forecast_errors()?;
        let now = self.store.now_ms();
        let known = |mut machine: FleetMachine| {
            machine.forecast_error = errors.get(&machine.name).copied();
            machine.wanted_version = old.contains(&machine.name).then(|| version.to_owned());
            if let Some(pause) = self.machine_pause(&machine.name) {
                let words = pause.words(now);
                // One that went away while it was stopped did both.
                machine.why = Some(match machine.why.take().filter(|_| !machine.online) {
                    Some(quiet) => format!("{words}, {quiet}"),
                    None => words,
                });
                (machine.idle, machine.free) = (false, 0);
                machine.state = pause.state;
                machine.pause = Some(pause);
            }
            machine
        };
        Ok(std::iter::once(own).chain(machines.into_values()).map(known).collect())
    }

    /// The machine `name`, or the one the agent `name` is on, with its last hour.
    pub fn machine(&self, name: &str, executors: usize, version: &str) -> Result<MachineDetail, CiError> {
        let machines = self.machines(executors, version)?;
        let names: Vec<String> = machines.iter().map(|machine| machine.name.clone()).collect();
        let found = machines
            .into_iter()
            .find(|machine| machine.name == name || machine.agents.iter().any(|agent| agent == name));
        let Some(machine) = found else {
            return Err(CiError::unavailable(format!(
                "não há máquina {name}: este servidor conhece {}",
                names.join(", ")
            )));
        };
        Ok(MachineDetail { last_hour: self.machine_slices(&machine.name), machine })
    }

    /// Every machine of the templates of agents, tried now: whether it is reached, the version of its
    /// agent beside this server's `version`, and whether this server is reached from it. It waits for
    /// the machines, some seconds at most, and changes nothing.
    pub fn check_machines(&self, version: &str) -> Result<Vec<MachineCheck>, CiError> {
        let check = |(template, host): (String, HostCheck)| {
            let ready = host.reached && host.version.is_some() && host.reaches_server == Some(true);
            let other = host.version.as_deref().is_some_and(|there| !version.is_empty() && there != version);
            MachineCheck { template, ready, wanted_version: other.then(|| version.to_owned()), host }
        };
        Ok(self.try_template_hosts()?.into_iter().map(check).collect())
    }

    /// What runs on each machine, what waits and why, and the other servers.
    pub fn fleet(&self, executors: usize, version: &str) -> Result<Fleet, CiError> {
        let queue = self
            .queue()?
            .into_iter()
            .map(|build| {
                let why = self.waiting_for(&build.job, build.number).map(|waiting| waiting.why);
                let goes = self.placement(&build.job, build.number).unwrap_or_default();
                WaitingBuild {
                    why: why.unwrap_or_default(),
                    job: build.job,
                    number: build.number,
                    objective: build.objective,
                    created_ms: build.created_ms,
                    end_ms: goes.chosen().map(|chosen| chosen.end_ms),
                    machine: goes.machine,
                    suggestion: goes.suggestion,
                }
            })
            .collect();
        Ok(Fleet { machines: self.machines(executors, version)?, queue, servers: self.other_servers()? })
    }

    fn this_machine(&self, executors: usize, version: &str) -> Result<FleetMachine, CiError> {
        let own = self.own_machine();
        let builds = self.builds_of_runs(&self.local_runs(), None)?;
        let executors = u32::try_from(executors).unwrap_or(u32::MAX);
        let running = u32::try_from(builds.len()).unwrap_or(u32::MAX);
        let draining = self.drain_words();
        let free = if draining.is_some() { 0 } else { executors.saturating_sub(running) };
        let why = if draining.is_some() {
            draining
        } else if executors == 0 {
            Some("não roda builds, só os agentes".to_owned())
        } else if free == 0 {
            Some("sem executor livre".to_owned())
        } else {
            // Its own executors follow no rule; whoever reads still wants to know it is busy.
            IdleRule::default().why_busy(&own.machine).map(|reason| own.machine.busy_words(&reason))
        };
        Ok(FleetMachine {
            name: own.name,
            kind: MachineKind::Server,
            online: true,
            idle: why.is_none(),
            why,
            load_per_cpu: own.machine.load_per_cpu(),
            load: own.machine,
            executors,
            free,
            version: Some(version.to_owned()).filter(|version| !version.is_empty()),
            seen_ms_ago: Some(0),
            builds,
            ..FleetMachine::default()
        })
    }

    /// The machine `name` as its `agents` say it, at least one.
    fn machine_of_agents(&self, name: String, agents: &[AgentView]) -> Result<FleetMachine, CiError> {
        let quiet = agents.iter().map(|agent| self.quiet_ms(&agent.name)).min().unwrap_or_default();
        let online = quiet <= QUIET_MS;
        let newest = agents.iter().min_by_key(|agent| self.quiet_ms(&agent.name));
        let load = newest.and_then(|agent| agent.hello.as_ref()).and_then(|h| h.machine).unwrap_or_default();
        let mut machine = FleetMachine {
            name,
            online,
            load_per_cpu: load.load_per_cpu(),
            load,
            version: newest
                .and_then(|agent| agent.hello.as_ref())
                .map(|hello| hello.version.clone())
                .filter(|version| !version.is_empty()),
            seen_ms_ago: newest.and_then(|agent| agent.seen_ms_ago),
            ..FleetMachine::default()
        };
        let any_connected = agents.iter().any(|agent| agent.connected);
        let mut busy = None;
        for agent in agents {
            let runs = self.runs_of(&agent.name)?;
            machine.builds.extend(self.builds_of_runs(&runs, Some(&agent.name))?);
            machine.agents.push(agent.name.clone());
            for label in &agent.labels {
                if !machine.labels.contains(label) {
                    machine.labels.push(label.clone());
                }
            }
            if agent.connected || !any_connected {
                machine.executors += agent.executors;
            }
            let Some(hello) = agent.hello.as_ref().filter(|_| agent.connected) else { continue };
            let running = u32::try_from(runs.len()).unwrap_or(u32::MAX);
            machine.free += hello.free.min(agent.executors.saturating_sub(running));
            if let Some(reason) = &hello.busy_reason {
                busy = Some(hello.machine.unwrap_or_default().busy_words(reason));
            }
        }
        machine.idle = machine.free > 0;
        machine.why = if machine.idle {
            None
        } else if any_connected {
            busy.or_else(|| Some("sem executor livre".to_owned()))
        } else if online {
            Some(format!("sem oi há {}", span(quiet)))
        } else if machine.seen_ms_ago.is_some() {
            Some(format!("sem resposta há {}", span(quiet)))
        } else {
            Some(format!("sem resposta desde que o servidor subiu, há {}", span(quiet)))
        };
        if !any_connected && !machine.builds.is_empty() {
            machine.grace_ms_left = Some(self.agent_grace_ms().saturating_sub(quiet));
        }
        Ok(machine)
    }

    /// The builds of `runs`, each with what it is doing.
    fn builds_of_runs(&self, runs: &[String], agent: Option<&str>) -> Result<Vec<MachineBuild>, CiError> {
        let mut builds = Vec::new();
        let sharing = match agent {
            Some(name) => self.agent_sharing(name),
            None => self.sharing(),
        };
        for run in runs {
            let found = model::build_by_run(&self.db(), run)?;
            let Some(row) = found else { continue };
            let whole = crate::lifecycle::Extras::from_value(&row.extras).yield_cpu;
            let shares = sharing.get(run).cloned().unwrap_or_default().words(whole);
            let build = self.view(row)?;
            let stages = self.stages(&build.job, build.number)?;
            let stage = stages
                .iter()
                .find(|stage| stage.status == "running")
                .or_else(|| stages.iter().find(|stage| stage.status == "pending"));
            let doing: Vec<_> = stages
                .iter()
                .flat_map(|stage| &stage.steps)
                .filter_map(|step| Some((step.title.as_str(), step.activity.as_ref()?)))
                .collect();
            let words: Vec<String> =
                doing.iter().map(|(title, activity)| format!("{title}: {}", activity.words)).collect();
            builds.push(MachineBuild {
                objective: build.objective,
                agent: agent.map(str::to_owned),
                stage: stage.map(|stage| stage.name.clone()),
                activity: (!words.is_empty()).then(|| words.join("; ")),
                stalled: doing.iter().find_map(|(_, activity)| activity.stalled.clone()),
                sharing: shares,
                created_ms: build.created_ms,
                load_start: build.machine.as_ref().and_then(|machine| machine.load_start),
                load_peak: build.machine.as_ref().and_then(|machine| machine.load_peak),
                job: build.job,
                number: build.number,
            });
        }
        Ok(builds)
    }

    /// The other servers this one reads.
    pub fn remote_servers(&self) -> Result<Vec<RemoteServer>, CiError> {
        let kept = self.store.setting(SETTING)?;
        Ok(kept.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default())
    }

    /// Reads these other servers from now on, and no more the ones that were read before.
    pub fn set_remote_servers(&self, servers: &[RemoteServer]) -> Result<(), CiError> {
        RemoteServer::check(servers)?;
        let text = serde_json::to_string(servers).map_err(|e| CiError::failed(e.to_string()))?;
        self.store.set_setting(SETTING, &text)
    }

    /// Asks each other server whose last answer is old, without waiting for it: a thread each,
    /// that ends within its limit of time. Called by [`watch_agents`](Self::watch_agents).
    pub fn ask_remote_servers(&self) -> Result<(), CiError> {
        let servers = self.remote_servers()?;
        let now = self.store.now_ms();
        self.remotes.said().retain(|name, _| servers.iter().any(|server| server.name == *name));
        for server in servers {
            {
                let mut all = self.remotes.said();
                let said = all.entry(server.name.clone()).or_default();
                if said.asking || said.asked_ms.is_some_and(|at| now.saturating_sub(at) < REMOTE_MS) {
                    continue;
                }
                said.asking = true;
                said.asked_ms = Some(now);
            }
            let key = self.credential(&server.key);
            let (remotes, store) = (Arc::clone(&self.remotes), self.store.clone());
            let name = server.name.clone();
            let asked = std::thread::Builder::new().name("rpw-remoto".to_owned()).spawn(move || {
                let answer = match key {
                    Some(key) => ask(&server.url, key.trim()),
                    None => Err(NoAnswer {
                        reached: false,
                        why: format!("a credencial {} não está no cofre", server.key),
                    }),
                };
                let mut all = remotes.said();
                let Some(said) = all.get_mut(&server.name) else { return };
                said.asking = false;
                match answer {
                    Ok(fleet) => {
                        said.reached = true;
                        said.wrong = None;
                        said.answered_ms = Some(store.now_ms());
                        // What that server reads of others is not told again here.
                        said.fleet = Fleet { servers: Vec::new(), ..fleet };
                    }
                    Err(no) => {
                        said.reached = no.reached;
                        said.wrong = Some(no.why);
                    }
                }
            });
            if let Err(e) = asked
                && let Some(said) = self.remotes.said().get_mut(&name)
            {
                said.asking = false;
                said.wrong = Some(e.to_string());
            }
        }
        Ok(())
    }

    fn other_servers(&self) -> Result<Vec<FleetServer>, CiError> {
        let now = self.store.now_ms();
        let servers = self.remote_servers()?;
        let all = self.remotes.said();
        Ok(servers
            .into_iter()
            .map(|server| {
                let said = all.get(&server.name);
                let ago = said
                    .and_then(|said| said.answered_ms)
                    .map(|at| u64::try_from(now.saturating_sub(at)).unwrap_or(0));
                let online = said.is_some_and(|said| said.reached);
                let why = match (said.and_then(|said| said.wrong.as_ref()), ago) {
                    (None, None) => Some("ainda sem a primeira resposta".to_owned()),
                    (None, Some(_)) => None,
                    (Some(wrong), _) if online => Some(wrong.clone()),
                    (Some(wrong), Some(ago)) => Some(format!("sem resposta há {}: {wrong}", span(ago))),
                    (Some(wrong), None) => Some(format!("sem resposta: {wrong}")),
                };
                FleetServer {
                    name: server.name,
                    url: server.url,
                    online,
                    why,
                    seen_ms_ago: ago,
                    machines: said.map(|said| said.fleet.machines.clone()).unwrap_or_default(),
                    queue: said.map(|said| said.fleet.queue.clone()).unwrap_or_default(),
                }
            })
            .collect())
    }
}

/// The server's own machine with the agents that run on it.
fn together(own: FleetMachine, agents: FleetMachine) -> FleetMachine {
    let idle = own.idle || agents.idle;
    FleetMachine {
        idle,
        why: own.why.or(agents.why).filter(|_| !idle),
        agents: agents.agents,
        labels: agents.labels,
        executors: own.executors + agents.executors,
        free: own.free + agents.free,
        builds: own.builds.into_iter().chain(agents.builds).collect(),
        grace_ms_left: agents.grace_ms_left,
        ..own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_in_the_unit_people_read() {
        assert_eq!(span(41_900), "41 s");
        assert_eq!(span(119_000), "119 s");
        assert_eq!(span(4 * 60_000), "4 min");
        assert_eq!(span(2 * 60 * 60_000 + 1), "2 h");
    }

    #[test]
    fn another_server_needs_a_name_of_its_own_an_address_and_a_key() {
        let server = |name: &str, url: &str, key: &str| RemoteServer {
            name: name.to_owned(),
            url: url.to_owned(),
            key: key.to_owned(),
        };
        let good = server("fedora", "http://fedora:8090", "rpw-fedora");
        assert!(RemoteServer::check(std::slice::from_ref(&good)).is_ok());
        for (bad, said) in [
            (vec![good.clone(), good], "duas vezes"),
            (vec![server(" ", "http://fedora", "k")], "sem nome"),
            (vec![server("fedora", "fedora:8090", "k")], "não é um endereço"),
            (vec![server("fedora", "http://fedora", "")], "falta key"),
        ] {
            let e = RemoteServer::check(&bad).expect_err("refused").to_string();
            assert!(e.contains(said), "{e}");
        }
    }

    #[test]
    fn what_an_older_server_does_not_say_is_left_out() {
        let fleet: Fleet = serde_json::from_str(
            r#"{"machines":[{"name":"fedora","load1":0.4,"cpus":8,"novo":1}],"servers":[],"depois":true}"#,
        )
        .expect("reads");
        assert_eq!(fleet.machines[0].name, "fedora");
        assert_eq!(fleet.machines[0].load.load1, Some(0.4));
        assert!(fleet.queue.is_empty());
    }
}
