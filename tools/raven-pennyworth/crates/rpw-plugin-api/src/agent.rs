//! How an agent comes up: the [`AgentLauncher`] point, and [`AgentArgs`], what a launcher gives
//! the `rpw-agent` it starts.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::CiError;

/// What the core asks an [`AgentLauncher`] to bring up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaunchRequest {
    /// The build it is for, as `job#number`, when it is brought up for one build.
    pub build: Option<String>,
    /// The labels the agent has to have.
    pub labels: Vec<String>,
    /// The launcher's settings of the job or of the node: image, resources, machine.
    pub settings: Value,
    /// Where the agent connects to: the server's address.
    pub server: String,
    /// What the agent says to be let in, used once.
    pub token: String,
}

/// An agent a launcher brought up.
pub trait LaunchedAgent: Send + Sync {
    /// What it is called in the list of agents: the container's or the pod's name.
    fn name(&self) -> String;

    /// Whether it is still up.
    fn alive(&self) -> bool;

    /// Takes it down, with whatever it started.
    fn stop(&self);

    /// Why it ended, once it is not [`alive`](Self::alive): its exit code and the last lines it
    /// wrote, as the launcher still has them (#934). The core puts them in the log of the build it
    /// was for and of the server, so an agent that dies at once says why. `None` when the launcher
    /// keeps nothing.
    fn last_words(&self) -> Option<String> {
        None
    }
}

/// A machine a launcher of several may bring an agent up on (#1215), as it last saw it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostView {
    /// What it is called, as the template names it.
    pub name: String,
    /// Whether it answered the last time it was asked.
    pub online: bool,
    /// Why no agent comes up on it now, in words: it did not answer, it is busy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The load average of its last minute, when it answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load1: Option<f64>,
    /// How many CPUs it has, when it answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// How long ago it was asked, in milliseconds; `None` before the first time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_ms_ago: Option<u64>,
}

/// What [`AgentLauncher::probe`] found on one machine: whether it is reached, whether the agent is
/// there and whether the machine reaches the server back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostCheck {
    /// What the machine is called, as the template names it.
    pub name: String,
    /// Whether the machine was reached.
    pub reached: bool,
    /// The version of the agent there, when it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Whether the agent there reaches the server; `None` when it was not asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaches_server: Option<bool>,
    /// What went wrong first, in words; `None` when nothing did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A machine a launcher knows of that may become one of the server: [`AgentLauncher::finds`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewHost {
    /// What it is called.
    pub name: String,
    /// Its system, as people read it: `Linux`, `macOS`.
    pub system: String,
    /// Whether it is reached now.
    pub online: bool,
}

/// Where a launcher brings the next agent up: [`AgentLauncher::place`].
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// It has one place only: the settings already say it.
    Only,
    /// On the machine `host`, with these settings.
    On {
        /// What the machine is called.
        host: String,
        /// The settings to launch with.
        settings: Value,
    },
    /// On none now, and why: its machines are being asked, or none is idle.
    Wait {
        /// Why, in words.
        why: String,
    },
}

/// A way of bringing agents up: on this machine, on another, in a container, in a pod.
///
/// **Its role.** An agent runs the steps of builds and connects to the server; the core does not
/// know how one starts.
///
/// **How it works.** When a build needs an agent with labels no agent connected has, the core
/// calls [`launch`](Self::launch) on the launcher the labels name. The agent connects out to
/// [`LaunchRequest::server`] with the token, so nothing has to be open where it runs. When the
/// build ends, or the agent passes its time, the core calls [`LaunchedAgent::stop`].
///
/// **How to write one.** Start the agent with the address and the token, and return at once; do
/// not wait for it to connect. `stop` must work even when the start failed halfway.
///
/// **With several machines** (#1215), [`place`](Self::place) picks the one the next agent goes to
/// and [`hosts`](Self::hosts) lists them. The core calls both every second while a build waits, so
/// they answer from what the launcher already knows and ask the machines on a thread of their own.
pub trait AgentLauncher: Send + Sync {
    /// What a job or a node names it by: `docker`.
    fn id(&self) -> &str;

    /// Brings up an agent for `request`.
    fn launch(&self, request: &LaunchRequest) -> Result<Box<dyn LaunchedAgent>, CiError>;

    /// Whether `settings` can ever work, before a template is kept with them: what is missing or
    /// makes no sense, said at once instead of at the first build.
    fn check(&self, settings: &Value) -> Result<(), CiError> {
        let _ = settings;
        Ok(())
    }

    /// Where the next agent of a template with `settings` comes up. `taken` are the machines that
    /// already have one of this launcher. It returns at once.
    fn place(&self, settings: &Value, taken: &[String]) -> Place {
        let _ = (settings, taken);
        Place::Only
    }

    /// The machines a template with `settings` has, as the launcher last saw them; none for a
    /// launcher of one place. It returns at once.
    fn hosts(&self, settings: &Value) -> Vec<HostView> {
        let _ = settings;
        Vec::new()
    }

    /// Goes to each machine a template with `settings` has and tries what an agent there needs: the
    /// way in, the agent's program, and the way back to `server`. Unlike [`hosts`](Self::hosts) it
    /// waits for the answers, for seconds. None for a launcher that goes to no other machine.
    fn probe(&self, settings: &Value, server: &str) -> Result<Vec<HostCheck>, CiError> {
        let _ = (settings, server);
        Ok(Vec::new())
    }

    /// The machines it knows of that were marked for the server (#1217), an agent on them or not. None
    /// for a launcher that finds none by itself. It waits for the answer, for seconds.
    fn finds(&self) -> Result<Vec<NewHost>, CiError> {
        Ok(Vec::new())
    }

    /// Puts an agent to stay on `host`, one of [`finds`](Self::finds): its program when it is not there,
    /// and its service. The agent is named `host` and gets in with the token of `request`. `say` hears
    /// each thing that is done.
    fn install(&self, host: &str, request: &LaunchRequest, say: &dyn Fn(String)) -> Result<(), CiError> {
        let _ = (request, say);
        Err(CiError::unavailable(format!("{} não instala agentes em {host}", self.id())))
    }
}

/// The variable that carries the agent's token, so it is never on a command line.
pub const TOKEN_VARIABLE: &str = "RPW_AGENT_TOKEN";

/// What a launcher gives the `rpw-agent` it starts, and what the agent reads back: the
/// contract between the two (#893), in one place.
///
/// **Its role.** A launcher (a container, a pod, another machine) starts the agent with words
/// and an environment; the agent reads them. Both sides use this type, so they never drift
/// apart.
///
/// **How it works.** [`to_args`](Self::to_args) gives the words `--servidor`, `--nome`,
/// `--rotulos`, `--executores` and `--pasta`; [`env`](Self::env) gives the token in
/// [`TOKEN_VARIABLE`]. The token never goes on a command line, where `ps` shows it. Where a
/// launcher has to write the environment down (`docker inspect` shows it to whoever reaches
/// the engine; a pod's spec to whoever reads pods), the token is still of one use and lasts 10
/// minutes, so it is worth nothing once the agent is in. [`from_args`](Self::from_args) reads
/// the words and the variable back, and also takes `--token T` from a person starting an agent
/// by hand. The token is needed only the first time: an agent that comes back has none
/// ([`AgentArgs::token`] is `None`) and presents the key it kept when it got in. Only the agent
/// knows whether it kept one, so the agent is who refuses to start with neither.
///
/// **How to use it.**
///
/// ```
/// use rpw_plugin_api::{AgentArgs, LaunchRequest};
///
/// let request = LaunchRequest {
///     build: Some("site#1".into()),
///     labels: vec!["build:site#1".into()],
///     settings: serde_json::json!({}),
///     server: "https://ci.casa".into(),
///     token: "tok".into(),
/// };
/// let args = AgentArgs::from_request(&request, "agente-1", 1, "/var/lib/rpw-agent");
/// let env: Vec<(String, String)> = args.env();
/// let back = AgentArgs::from_args(&args.to_args(), |name| {
///     env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
/// })?;
/// assert_eq!(back, args);
/// # Ok::<(), rpw_plugin_api::CiError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentArgs {
    /// Where the agent connects to.
    pub server: String,
    /// What it is called in the list of agents.
    pub name: String,
    /// What it says to be let in, used once: the first time only. An agent that comes back (it
    /// fell, its machine started again) has none and presents the key it kept when it got in.
    pub token: Option<String>,
    /// Its labels.
    pub labels: Vec<String>,
    /// How many builds it runs at once.
    pub executors: u64,
    /// Where it keeps its builds.
    pub folder: String,
}

impl AgentArgs {
    /// The arguments of an agent called `name` for `request`, running `executors` builds at once
    /// in `folder`.
    pub fn from_request(request: &LaunchRequest, name: &str, executors: u64, folder: &str) -> Self {
        // The name the core gave the token to (`settings.name`), when it gave one: the token is
        // for that name only. A launcher that names its container or pod otherwise (docker,
        // kubernetes) sent that name instead, and the agent was refused at the door (401).
        let name = request
            .settings
            .get("name")
            .and_then(serde_json::Value::as_str)
            .filter(|n| !n.is_empty())
            .unwrap_or(name);
        Self {
            server: request.server.clone(),
            name: name.to_owned(),
            token: Some(request.token.clone()),
            labels: request.labels.clone(),
            executors: executors.max(1),
            folder: folder.to_owned(),
        }
    }

    /// The words of `rpw-agent`, without the token: `--servidor S --nome N [--rotulos a,b]
    /// --executores E --pasta P`.
    pub fn to_args(&self) -> Vec<String> {
        let mut words =
            vec!["--servidor".to_owned(), self.server.clone(), "--nome".to_owned(), self.name.clone()];
        if !self.labels.is_empty() {
            words.extend(["--rotulos".to_owned(), self.labels.join(",")]);
        }
        words.extend([
            "--executores".to_owned(),
            self.executors.to_string(),
            "--pasta".to_owned(),
            self.folder.clone(),
        ]);
        words
    }

    /// The environment the agent gets: the token in [`TOKEN_VARIABLE`], when there is one.
    pub fn env(&self) -> Vec<(String, String)> {
        self.token.iter().map(|token| (TOKEN_VARIABLE.to_owned(), token.clone())).collect()
    }

    /// The arguments read back from `args` and the variables `env` gives: the token from
    /// `--token` or [`TOKEN_VARIABLE`], or none. What else is missing is refused by the name of its
    /// argument, and so is a word the contract does not have.
    pub fn from_args(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Self, CiError> {
        let mut found: std::collections::HashMap<&str, String> = std::collections::HashMap::new();
        let mut words = args.iter();
        while let Some(word) = words.next() {
            let key = match word.as_str() {
                "--servidor" | "--nome" | "--token" | "--rotulos" | "--executores" | "--pasta" => {
                    word.as_str()
                }
                other => return Err(CiError::settings(other, "o rpw-agent não conhece este argumento")),
            };
            let value = words.next().ok_or_else(|| CiError::settings(key, "falta o valor depois dele"))?;
            found.insert(key, value.clone());
        }
        let needed = |key: &str| {
            found
                .get(key)
                .filter(|v| !v.is_empty())
                .cloned()
                .ok_or_else(|| CiError::settings(key, "o rpw-agent precisa dele"))
        };
        let token = found
            .get("--token")
            .filter(|t| !t.is_empty())
            .cloned()
            .or_else(|| env(TOKEN_VARIABLE).filter(|t| !t.is_empty()));
        let executors = match found.get("--executores") {
            Some(n) => {
                n.parse::<u64>().map_err(|_| CiError::settings("--executores", "um número inteiro"))?.max(1)
            }
            None => 1,
        };
        Ok(Self {
            server: needed("--servidor")?,
            name: needed("--nome")?,
            token,
            labels: found
                .get("--rotulos")
                .map(|l| l.split(',').map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect())
                .unwrap_or_default(),
            executors,
            folder: needed("--pasta")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args() -> AgentArgs {
        let request = LaunchRequest {
            build: Some("site#1".into()),
            labels: vec!["build:site#1".into(), "linux".into()],
            settings: Value::Null,
            server: "https://ci.casa".into(),
            token: "tok-uso-unico".into(),
        };
        AgentArgs::from_request(&request, "agente-1", 2, "/var/lib/rpw-agent")
    }

    #[test]
    fn the_words_and_the_environment_read_back_to_the_same_arguments() {
        let args = args();
        let words = args.to_args();
        assert!(
            !words.iter().any(|w| w.contains("tok-uso-unico")),
            "the token is not on the command line: {words:?}"
        );
        let env = args.env();
        let back =
            AgentArgs::from_args(&words, |name| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()))
                .expect("read back");
        assert_eq!(back, args);
    }

    #[test]
    fn a_token_on_the_command_line_is_taken_too_and_what_is_missing_is_named() {
        let mut words = args().to_args();
        words.extend(["--token".to_owned(), "tok-manual".to_owned()]);
        assert_eq!(
            AgentArgs::from_args(&words, |_| None).expect("read").token.as_deref(),
            Some("tok-manual")
        );
        // An agent that comes back has no token: the key it kept is what it presents.
        let back = AgentArgs::from_args(&args().to_args(), |_| None).expect("no token is no error");
        assert_eq!(back.token, None);
        assert!(back.env().is_empty(), "no variable for a token that is not there");
        let words: Vec<String> = ["--servidor", "https://x", "--pasta", "/p"].map(str::to_owned).into();
        let missing = AgentArgs::from_args(&words, |_| Some("t".into())).expect_err("no name");
        assert!(missing.to_string().contains("--nome"), "{missing}");
        let odd: Vec<String> = ["--porta", "1"].map(str::to_owned).into();
        assert!(AgentArgs::from_args(&odd, |_| None).expect_err("unknown").to_string().contains("--porta"));
    }
}
