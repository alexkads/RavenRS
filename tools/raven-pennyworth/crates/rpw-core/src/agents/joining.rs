//! Machines that become one of the server with a click (#1217): the ones a launcher finds marked for it,
//! and the installation of an agent to stay on one.
//!
//! The server never goes to a machine nobody marked: what there is to add is what
//! [`AgentLauncher::finds`] says, and for `agent-remote` that is the tailnet's machines with a tag. An
//! installation runs on its own thread, so leaving the page stops nothing, and says what it does line by
//! line; the machine is one of the fleet when its agent says hello.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use rpw_plugin_api::{AgentLauncher, CiError, LaunchRequest, NewHost};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Ci;
use crate::panel::record;

/// How an installation goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallState {
    /// It is going on.
    Running,
    /// It ended, and the agent's hello is awaited.
    Done,
    /// It did not work; the last line says why.
    Failed,
}

/// The installation of an agent on a machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Install {
    /// How it goes.
    pub state: InstallState,
    /// What was done, the oldest first.
    pub lines: Vec<String>,
}

/// A machine that may become one of the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewMachine {
    /// The machine.
    #[serde(flatten)]
    pub host: NewHost,
    /// Its installation, when one was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<Install>,
}

/// The machines that may become one of the server, or why they are not known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewMachines {
    /// The machines, by name.
    pub machines: Vec<NewMachine>,
    /// Why there may be others: no `tailscale` on the server, the plugin switched off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// The installations asked for since the server started, by machine.
pub(super) type Installs = Arc<Mutex<BTreeMap<String, Install>>>;

impl Ci {
    /// The machines a launcher finds marked for the server that have no agent yet.
    pub fn new_machines(&self) -> Result<NewMachines, CiError> {
        let known = self.known_machines()?;
        let installs = self.agents.installs.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut new = NewMachines::default();
        let launchers = self.every_launcher();
        if launchers.is_empty() {
            new.why = Some("ligue o plugin agent-remote para achar máquinas pela Tailscale".to_owned());
        }
        for launcher in launchers {
            match launcher.finds() {
                Ok(hosts) => new.machines.extend(
                    hosts
                        .into_iter()
                        .filter(|host| !known.contains(&host.name))
                        .map(|host| NewMachine { install: installs.get(&host.name).cloned(), host }),
                ),
                Err(e) => new.why = Some(e.to_string()),
            }
        }
        new.machines.sort_by(|a, b| a.host.name.cmp(&b.host.name));
        Ok(new)
    }

    /// Puts an agent to stay on the machine `name`, one of [`new_machines`](Self::new_machines), for `by`.
    /// It returns at once; [`new_machines`](Self::new_machines) says how it goes.
    pub fn install_machine(&self, name: &str, by: &str) -> Result<(), CiError> {
        if self.known_machines()?.iter().any(|known| known == name) {
            return Err(CiError::settings("name", format!("{name} já é uma máquina deste servidor")));
        }
        let mut found = None;
        for launcher in self.every_launcher() {
            if launcher.finds()?.iter().any(|host| host.name == name) {
                found = Some(launcher);
                break;
            }
        }
        // One that was not marked is refused as one that is not there.
        let launcher = found
            .ok_or_else(|| CiError::unavailable(format!("não há máquina {name} marcada para entrar")))?;
        {
            let mut installs = self.agents.installs.lock().unwrap_or_else(PoisonError::into_inner);
            if installs.get(name).is_some_and(|install| install.state == InstallState::Running) {
                return Err(CiError::settings("name", format!("{name} já está sendo instalada")));
            }
            installs.insert(name.to_owned(), Install { state: InstallState::Running, lines: Vec::new() });
        }
        let request = LaunchRequest {
            build: None,
            labels: Vec::new(),
            settings: json!({ "name": name }),
            server: self.agents.server.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            token: self.agent_token(name, &[], 1)?,
        };
        record(self, by, &format!("instala o agente na máquina {name}"));
        let (installs, log, host) = (self.agents.installs.clone(), self.log.clone(), name.to_owned());
        let started = std::thread::Builder::new().name("rpw-instala".to_owned()).spawn(move || {
            let say = |line: String| {
                let mut installs = installs.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(install) = installs.get_mut(&host) {
                    install.lines.push(line);
                }
            };
            let done = launcher.install(&host, &request, &say);
            let (state, last) = match done {
                Ok(()) => (InstallState::Done, "serviço no ar: esperando o primeiro oi".to_owned()),
                Err(e) => (InstallState::Failed, e.to_string()),
            };
            log.write(&format!("instalação em {host}: {last}"));
            say(last);
            let mut installs = installs.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(install) = installs.get_mut(&host) {
                install.state = state;
            }
        });
        started.map(|_| ()).map_err(|e| CiError::failed(format!("a thread da instalação: {e}")))
    }

    fn every_launcher(&self) -> Vec<Arc<dyn AgentLauncher>> {
        self.registry().on().iter().flat_map(|plugin| plugin.agent_launchers()).collect()
    }

    /// Every machine with an agent, and this one, by machine and by agent.
    fn known_machines(&self) -> Result<Vec<String>, CiError> {
        let mut known = vec![self.own_machine().name];
        for agent in self.agents()? {
            known.push(agent.machine_name().to_owned());
            known.push(agent.name);
        }
        Ok(known)
    }
}
