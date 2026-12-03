//! The plugin `agent-remote` of Raven Pennyworth: a build agent on another machine, through SSH.
//!
//! # Its role
//!
//! A build that needs another system (a Mac for an app, a Linux with a GPU) runs in a
//! `rpw-agent` on that machine. This plugin brings the agent up there through the SSH that
//! is there already, and the agent connects back to the server: nothing else is opened on the
//! machine, and nothing is installed by the plugin but what the template says to run.
//!
//! # How it works
//!
//! It is an [`AgentLauncher`] whose id is `agent-remote`. Asked for an agent, it runs
//!
//! ```text
//! ssh -T -o BatchMode=yes -o StrictHostKeyChecking=accept-new [-p PORTA] [-i CHAVE] USUARIO@HOST -- \
//!     'PROGRAMA' '--servidor' 'URL' '--nome' 'NOME' … '--token' '-'
//! ```
//!
//! through `ravenrs-process`, and writes the token used once on the input of `ssh`, which the agent
//! reads from its own (`--token -`): it shows in no list of processes on either machine. With
//! `BatchMode`, a machine that asks for a password fails at once instead of waiting.
//!
//! - `host`, `usuario`, `porta`: where to.
//! - `programa`: the agent's program there (`rpw-agent` in its `PATH` unless said); `pasta`, its
//!   folder there (`rpw-agente/<name>` in the user's home unless said).
//! - `chave`: a credential `ssh-key` of the vault, by name. Its key goes to a file of the plugin's,
//!   readable only by its owner, and is removed when the agent stops. Without it, `ssh` uses the
//!   keys of the server's user.
//! - `ssh`: the program; `ssh`, which Linux, macOS and Windows 10+ have, unless said.
//! - `sistema`: the other machine's shell, `posix` (the default) or `windows` (#906). The OpenSSH of
//!   Windows hands the line to `cmd.exe`, which reads no single quotes: with `windows`, each word
//!   goes in double quotes with a `"` inside doubled, the program is `rpw-agent.exe` and the
//!   folder `%USERPROFILE%\rpw-agente\<name>` unless said.
//!
//! # Several machines in one template
//!
//! With `hosts` in place of `host`, one template serves several machines (#1215) and the agent comes
//! up on the least loaded one that is idle, named after it (`frota-fedora-ab12`):
//!
//! ```toml
//! hosts = ["mac", "fedora", { host = "win11.local", name = "win11", system = "windows" }]
//! defaults = { user = "ci", program = "/usr/bin/rpw-agent" }
//! per_host = { mac = { user = "alex" } }
//! ```
//!
//! - Each machine takes `user`, `port`, `system`, `program`, `folder` and `key`, said beside its name,
//!   in `per_host`, or in `defaults` for all; the last two are `pasta` and `chave` above.
//! - `hosts = { tailscale = { tag = "tag:rpw" } }` takes the machines of the tailnet from `tailscale
//!   status --json`: only the ones online **with that tag**, at their MagicDNS name. There is no way
//!   to ask for every machine, so one of production never gets an agent by mistake. `program` beside
//!   `tag` says where `tailscale` is when it is not in the `PATH`.
//! - The load of each is asked over the same `ssh` (`/proc/loadavg`, `sysctl -n vm.loadavg`, or the
//!   CPU in use on Windows), all at once, at most 5 seconds each and never in the server's round. One
//!   that does not answer is left alone for 5 minutes.
//! - A machine is idle when its load for each CPU is under `max_load` (0.7 unless said), and it gets
//!   one agent at a time from the server, whatever the template.
//!
//! # A machine that stays
//!
//! The page "Máquinas" of the panel lists the machines of the tailnet with the tag `tag:rpw` (another one
//! in the plugin's settings, `tag`) that have no agent yet, and a click installs one there to stay
//! (#1217): its program, copied from this server when there is none and the system is the same, and its
//! service. The settings `user`, `key`, `program`, `ssh` and
//! `tailscale` say how they are reached.
//!
//! The server's address the agent connects to is the one `rpw servir --url-agentes URL` says:
//! it has to be reachable from the other machine. Stopping the agent ends the SSH session, and with
//! it the agent.

mod hosts;
mod join;
mod ssh;

use std::sync::{Arc, Mutex, PoisonError};

use ravenrs_app::{EntityInfo, FieldInfo, FieldKind, Module, ModuleManifest};
use ravenrs_process::Spec;
use rpw_core::agents::{ChildAgent, launch_args, launch_name, launch_text, limit_arguments};
use rpw_plugin_api::{
    AgentLauncher, CiError, CiPlugin, Host, HostCheck, HostView, LaunchRequest, LaunchedAgent, NewHost,
    Permission, Place,
};
use serde_json::Value;

use crate::hosts::Fleets;
pub use crate::ssh::{System, quoted, quoted_cmd};
use crate::ssh::{destination, key_file};

/// The id of the launcher.
pub const LAUNCHER: &str = "agent-remote";

/// The plugin `agent-remote`.
#[derive(Default)]
pub struct AgentRemotePlugin {
    host: Arc<Mutex<Option<Arc<dyn Host>>>>,
    fleets: Fleets,
}

impl std::fmt::Debug for AgentRemotePlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentRemotePlugin").finish_non_exhaustive()
    }
}

impl AgentRemotePlugin {
    /// The plugin, switched off until the core starts it.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Module for AgentRemotePlugin {
    fn name(&self) -> &str {
        LAUNCHER
    }

    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::new()
            .version(env!("CARGO_PKG_VERSION"))
            .unwrap_or_default()
            .capability(Permission::Process.capability())
            .capability(Permission::Network.capability())
            .capability(Permission::Secrets.capability())
            .capability(Permission::Disk.capability())
    }
}

impl CiPlugin for AgentRemotePlugin {
    fn summary(&self) -> String {
        "Sobe agentes de build em outra máquina por SSH; o agente conecta de volta ao servidor.".to_owned()
    }

    fn config(&self) -> Option<EntityInfo> {
        let fields = ["tag", "user", "key", "program", "ssh", "tailscale"];
        let info = EntityInfo::new("AgentRemoteSettings");
        Some(fields.into_iter().fold(info, |info, name| info.field(FieldInfo::new(name, FieldKind::Text))))
    }

    fn start(&self, host: Arc<dyn Host>) -> Result<(), CiError> {
        host.require(Permission::Process, "rodar o ssh que sobe os agentes")?;
        *self.host.lock().unwrap_or_else(PoisonError::into_inner) = Some(host);
        Ok(())
    }

    fn stop(&self) {
        self.host.lock().unwrap_or_else(PoisonError::into_inner).take();
        self.fleets.forget();
    }

    fn agent_launchers(&self) -> Vec<Arc<dyn AgentLauncher>> {
        vec![Arc::new(Remote { host: self.host.clone(), fleets: self.fleets.clone() })]
    }
}

/// The arguments of `ssh` for `request`, with the key in `key` when there is one: its options, the
/// destination and the agent's command line, every word quoted for the other machine's shell.
pub fn ssh_arguments(request: &LaunchRequest, key: Option<&str>) -> Result<Vec<String>, CiError> {
    let mut args = destination(&request.settings, key)?;
    let system = System::of(request)?;
    let name = launch_name(request);
    let dir = launch_text(request, "pasta").map_or_else(|| system.folder(&name), str::to_owned);
    let mut words = vec![launch_text(request, "programa").unwrap_or(system.program()).to_owned()];
    words.extend(launch_args(request, &dir).to_args());
    // The token on the input, which `ssh` carries and no variable of the other machine shows.
    words.extend(["--token".to_owned(), "-".to_owned()]);
    words.extend(limit_arguments(request));
    args.push(words.iter().map(|w| system.quote(w)).collect::<Vec<_>>().join(" "));
    Ok(args)
}

/// The launcher `agent-remote`. See the [crate](crate).
struct Remote {
    host: Arc<Mutex<Option<Arc<dyn Host>>>>,
    fleets: Fleets,
}

impl Remote {
    fn host(&self) -> Result<Arc<dyn Host>, CiError> {
        self.host
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| CiError::unavailable("o plugin agent-remote está desligado"))
    }
}

impl AgentLauncher for Remote {
    fn id(&self) -> &str {
        LAUNCHER
    }

    fn check(&self, settings: &Value) -> Result<(), CiError> {
        hosts::check(settings)
    }

    fn place(&self, settings: &Value, taken: &[String]) -> Place {
        match self.host() {
            Ok(host) => self.fleets.place(&host, settings, taken),
            Err(e) => Place::Wait { why: e.to_string() },
        }
    }

    fn hosts(&self, settings: &Value) -> Vec<HostView> {
        self.host().map(|host| self.fleets.views(&host, settings)).unwrap_or_default()
    }

    fn probe(&self, settings: &Value, server: &str) -> Result<Vec<HostCheck>, CiError> {
        hosts::probe(self.host()?.as_ref(), settings, server)
    }

    fn finds(&self) -> Result<Vec<NewHost>, CiError> {
        join::finds(&self.host()?.settings())
    }

    fn install(&self, name: &str, request: &LaunchRequest, say: &dyn Fn(String)) -> Result<(), CiError> {
        let host = self.host()?;
        join::install(host.as_ref(), &host.settings(), name, request, say)
    }

    fn launch(&self, request: &LaunchRequest) -> Result<Box<dyn LaunchedAgent>, CiError> {
        let host = self.host()?;
        let name = launch_name(request);
        let key = match launch_text(request, "chave") {
            Some(credential) => Some(key_file(host.as_ref(), credential, &name)?),
            None => None,
        };
        let args = ssh_arguments(request, key.as_ref().map(|k| k.display().to_string()).as_deref())?;
        let ssh = launch_text(request, "ssh").unwrap_or("ssh");
        let log = host.clone();
        let agent = ChildAgent::start(&name, Spec::new(ssh).args(args).stdin(), move |line| log.log(line));
        let agent = match agent {
            Ok(agent) => agent,
            Err(e) => {
                if let Some(key) = &key {
                    let _ = std::fs::remove_file(key);
                }
                return Err(e);
            }
        };
        agent.send(&request.token);
        let agent = match key {
            Some(key) => agent.at_stop(move || {
                let _ = std::fs::remove_file(key);
            }),
            None => agent,
        };
        Ok(Box::new(agent))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn request(settings: serde_json::Value) -> LaunchRequest {
        LaunchRequest {
            build: None,
            labels: vec!["mac".into(), "arm".into()],
            settings,
            server: "https://ci.local".into(),
            token: "rva_segredo".into(),
        }
    }

    #[test]
    fn the_command_of_ssh_has_the_machine_the_key_and_the_agent_quoted_with_no_token() {
        let asked = request(json!({
            "name": "mac-1", "executors": 2, "host": "mac-mini.local", "usuario": "ci", "porta": 2222,
            "programa": "/opt/raven pennyworth/rpw-agent", "memoria": "8G"
        }));
        let args = ssh_arguments(&asked, Some("/dados/chave-mac-1")).expect("arguments");
        assert_eq!(
            args[..11],
            [
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "StrictHostKeyChecking=accept-new",
                "-p",
                "2222",
                "-i",
                "/dados/chave-mac-1",
                "ci@mac-mini.local",
                "--"
            ]
        );
        assert_eq!(
            args[11],
            "'/opt/raven pennyworth/rpw-agent' '--servidor' 'https://ci.local' '--nome' 'mac-1' '--rotulos' \
             'mac,arm' '--executores' '2' '--pasta' 'rpw-agente/mac-1' '--token' '-' '--memoria' '8G'"
        );
        assert!(!args.iter().any(|a| a.contains("rva_segredo")), "the token goes on the input");
    }

    #[test]
    fn on_windows_every_word_goes_in_double_quotes_with_the_exe_and_the_profile_folder() {
        let asked = request(json!({ "name": "win-1", "host": "win11", "sistema": "windows" }));
        let args = ssh_arguments(&asked, None).expect("arguments");
        assert_eq!(
            args.last().map(String::as_str),
            Some(
                "\"rpw-agent.exe\" \"--servidor\" \"https://ci.local\" \"--nome\" \"win-1\" \"--rotulos\" \
                 \"mac,arm\" \"--executores\" \"1\" \"--pasta\" \"%USERPROFILE%\\rpw-agente\\win-1\" \
                 \"--token\" \"-\""
            )
        );
        let spaced = request(
            json!({ "name": "w", "host": "h", "sistema": "windows", "programa": "C:\\Program Files\\Raven \"CI\"\\a.exe" }),
        );
        let line = ssh_arguments(&spaced, None).expect("arguments");
        assert!(
            line.last().expect("the line").starts_with("\"C:\\Program Files\\Raven \"\"CI\"\"\\a.exe\""),
            "{line:?}"
        );
        assert!(
            ssh_arguments(&request(json!({ "name": "x", "host": "h", "sistema": "dos" })), None).is_err()
        );
    }

    #[test]
    fn a_template_with_no_machine_is_refused_and_quotes_survive() {
        assert!(ssh_arguments(&request(json!({ "name": "x" })), None).is_err());
        assert_eq!(quoted("it's"), "'it'\\''s'");
    }
}
