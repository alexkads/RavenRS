//! The build agent of Raven Pennyworth: `rpw-agent`.
//!
//! # Its role
//!
//! The server keeps the queue, the log, the attachments and the status of every build; the agent
//! runs builds, on another machine or as another user, so the server does not compile and a build
//! does not read the server's files. It connects out to the server: nothing has to be open where
//! it runs. It brings compiled in the plugins of steps, of fetching code and of hooks (`shell`,
//! `git`, `lock`, `workspace-cleanup`), and the external ones of its folder `plugins/`, all switched
//! off: each build switches on only those it needs, with the settings the server has for them.
//!
//! # How it works
//!
//! 1. **It gets in.** The first time, with the token used once the server gave
//!    (`rpw agentes token NOME`, or the launcher that brought it up), it asks
//!    `POST /api/ci/agentes/entrar` and keeps the key it gets in its folder (`chave`, read only by
//!    its owner). After that it comes back with the key, even after it falls.
//! 2. **It says hello** every few seconds: its labels, its executors and how many are free, the
//!    builds it runs and what their steps are doing, its memory, how busy its machine is ([`load`]),
//!    and what its machine can do when that changed ([`able`]).
//!    With the machine busy it takes no build, but for one of higher priority than all it runs,
//!    when they all give the CPU: it runs beside them, and they get a smaller share meanwhile
//!    ([`rpw_core::yielding`], #1438). The server renews the leases of those builds and says which to
//!    cancel or forget.
//! 3. **It hears the doorbell** on the topic `agente-<name>` of the server's live channel (SSE,
//!    through `ravenrs-app-remote`, which comes back by itself when the stream is lost).
//! 4. **Each free executor takes a build** (`pegar`): first one of its own it lost when it fell, else
//!    the one due first that its labels allow. It runs the build's life
//!    ([`Ci::run_order`](rpw_core::Ci::run_order)) with an [`AgentSite`]: the steps here, from
//!    the checkpoint of the queue; the log, the steps, the attachments and the end to the server.
//!    A folder of another machine comes as its commit ([`checkouts`]).
//!
//! # How to use it
//!
//! To stay on a machine, as a service of its system, `rpw-agent servico instalar` with the same words
//! ([`service`]); on the terminal:
//!
//! ```text
//! rpw agentes token linux-1 --rotulos linux,x64        # on the server, prints the token
//! RPW_AGENT_TOKEN=rva_… rpw-agent --servidor https://ci.local \
//!     --nome linux-1 --rotulos linux,x64 --executores 2 --pasta /var/lib/rpw-agente
//! ```

pub mod able;
pub mod checkouts;
mod journal;
pub mod limits;
pub mod link;
pub mod load;
pub mod plugins;
pub mod service;
pub mod site;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use ravenrs_flows::CancelToken;
use rpw_core::agents::{HELLO_MS, Hello, HelloAnswer, Join, Joined, Task, home_path, topic_of};
use rpw_core::{Ci, CiOptions};
use rpw_plugin_api::{AgentArgs, BuildScope};
use serde_json::json;

use crate::able::Able;
use crate::checkouts::{Brought, Checkouts};
pub use crate::limits::Limits;
use crate::link::{Answer, Link};
use crate::load::Gauge;
pub use crate::load::Load;
use crate::plugins::Plugins;
pub use crate::site::AgentSite;
use crate::site::RemoteSecrets;

pub use rpw_plugin_api::TOKEN_VARIABLE;

/// The version of Raven Pennyworth this agent is of, the same of the server it came with.
pub const VERSION: &str = env!("RPW_VERSION");

/// The file, in the agent's folder, that keeps its key.
pub const KEY_FILE: &str = "chave";

/// How an agent runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The server's address: `https://ci.local`.
    pub server: String,
    /// The agent's name.
    pub name: String,
    /// The token used once, for the first time.
    pub token: Option<String>,
    /// Its folder: the key, the builds' folders, its plugins.
    pub dir: PathBuf,
    /// Its labels.
    pub labels: Vec<String>,
    /// How many builds it runs at once.
    pub executors: u32,
    /// Its limits.
    pub limits: Limits,
    /// Its machine, and when it is idle enough for a build.
    pub load: Load,
    /// The settings of plugins that are its own, by plugin (`--plugins JSON`, from its template),
    /// over what the server has for them (#930).
    pub plugins: serde_json::Map<String, serde_json::Value>,
    /// The folders where it keeps what a build makes faster the next time (`--warm PATH`, once for
    /// each): a machine with the cache of a job warm ends that job sooner (#1216).
    pub warm: Vec<PathBuf>,
}

/// The words of the contract between a launcher and the agent ([`AgentArgs`]); every other word
/// is the agent's own (its limits and its machine). One the agent does not know is left alone, so
/// a newer server can bring up an older agent.
const CONTRACT: [&str; 6] = ["--servidor", "--nome", "--token", "--rotulos", "--executores", "--pasta"];

impl Config {
    /// What `args` say, with the variables of `env`: the words of the contract,
    /// [`AgentArgs::from_args`] (`--servidor URL --nome NOME --pasta DIR [--rotulos a,b]
    /// [--executores N]`, and the token in `--token T`, `--token -` for the first line of the input,
    /// or [`TOKEN_VARIABLE`]), then the agent's own words: its limits ([`Limits::from_args`]) and its
    /// machine ([`Load::from_args`]). Those are taken apart first: they are the agent's own business
    /// (in a container or a pod, the container limits). The token is needed only the first time: an agent with no token and no key kept in
    /// its folder is refused when it starts.
    pub fn from_args(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let (mut contract, mut own) = (Vec::new(), Vec::new());
        let mut plugins = serde_json::Map::new();
        let mut warm = Vec::new();
        let mut words = args.iter();
        while let Some(word) = words.next() {
            if word == "--plugins" {
                let text = words.next().ok_or("--plugins precisa de um JSON")?;
                match serde_json::from_str(text) {
                    Ok(serde_json::Value::Object(map)) => plugins = map,
                    _ => return Err(format!("--plugins é um objeto JSON, por plugin: {text}")),
                }
                continue;
            }
            if word == "--warm" {
                warm.push(home_path(words.next().ok_or("--warm precisa de uma pasta")?));
                continue;
            }
            let to = if CONTRACT.contains(&word.as_str()) { &mut contract } else { &mut own };
            to.push(word.clone());
            if let Some(value) = words.next() {
                to.push(value.clone());
            }
        }
        if !contract.iter().any(|w| w == "--pasta") {
            contract.extend(["--pasta".to_owned(), "rpw-agente".to_owned()]);
        }
        let parsed = AgentArgs::from_args(&contract, env).map_err(|e| e.to_string())?;
        let token = match parsed.token.as_deref() {
            // From the first line of the input: what a launcher through SSH sends, so the token
            // shows in no list of processes on either machine.
            Some("-") => {
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).map_err(|e| format!("o token na entrada: {e}"))?;
                Some(line.trim().to_owned()).filter(|t| !t.is_empty())
            }
            other => other.map(str::to_owned),
        };
        let limits = Limits::from_args(&own)?;
        let load = Load::from_args(&own)?;
        // With a capacity, what limits the builds is what they weigh (#1162).
        let said = args.iter().any(|word| word == "--executores");
        let asked = match load.capacity.filter(|_| !said) {
            Some(capacity) => capacity.cpu,
            None => u32::try_from(parsed.executors).unwrap_or(u32::MAX),
        };
        let executors = limits.executors(asked);
        Ok(Self {
            server: parsed.server,
            name: parsed.name,
            token,
            dir: PathBuf::from(parsed.folder),
            labels: parsed.labels,
            executors,
            limits,
            load,
            plugins,
            warm,
        })
    }
}

/// Rings the executors: there may be a build.
#[derive(Debug, Default)]
struct Doorbell {
    rung: Mutex<bool>,
    heard: Condvar,
}

impl Doorbell {
    fn ring(&self) {
        *self.rung.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.heard.notify_all();
    }

    /// Waits for a ring or `within`.
    fn wait(&self, within: Duration) {
        let rung = self.rung.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut rung, _) = self
            .heard
            .wait_timeout_while(rung, within, |rung| !*rung)
            .unwrap_or_else(PoisonError::into_inner);
        *rung = false;
    }
}

/// A running agent: what its threads share.
struct Agent {
    config: Config,
    link: Arc<Link>,
    ci: Arc<Ci>,
    plugins: Plugins,
    running: Mutex<HashMap<String, Arc<AgentSite>>>,
    /// The folders of builds a life before left, by run: given back or forgotten.
    left: Mutex<HashMap<String, PathBuf>>,
    /// The agents taken down whose folders are no longer there, for the next hello (#962).
    removed: Mutex<Vec<String>>,
    watching: Arc<limits::Watching>,
    gauge: Gauge,
    able: Able,
    checkouts: Checkouts,
    doorbell: Arc<Doorbell>,
    stopping: Arc<AtomicBool>,
    /// Set by the first `SIGTERM` (#1153): no build is taken from here, the ones running end and
    /// send their result, and then the agent stops.
    finishing: Arc<AtomicBool>,
}

fn say(name: &str, text: &str) {
    eprintln!("rpw-agent {name}: {text}");
}

/// Reads the key the agent keeps in `dir`.
fn read_key(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(KEY_FILE))
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|k| !k.is_empty())
}

/// Keeps `key` in `dir`, read only by the agent's user where the system says so.
fn write_key(dir: &Path, key: &str) -> Result<(), String> {
    let file = dir.join(KEY_FILE);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    std::io::Write::write_all(&mut out, key.as_bytes()).map_err(|e| format!("{}: {e}", file.display()))
}

impl Agent {
    fn hello(&self) -> Hello {
        let running: Vec<String> =
            self.running.lock().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect();
        let busy = u32::try_from(running.len()).unwrap_or(u32::MAX);
        let reading = self.gauge.read(&self.config.load);
        if let Some(news) = &reading.news {
            say(&self.config.name, news);
        }
        // A step that ended is no longer in its build's scope, so the server sees it go.
        let activity = running
            .iter()
            .filter_map(|run| Some((run.clone(), BuildScope::find(run)?.activities())))
            .filter(|(_, steps)| !steps.is_empty())
            .collect();
        Hello {
            labels: self.config.labels.clone(),
            executors: self.config.executors,
            free: if reading.busy.is_some() { 0 } else { self.config.executors.saturating_sub(busy) },
            running,
            left: self.left.lock().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect(),
            removed: self.removed.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect(),
            memory_bytes: limits::memory_now(),
            machine: Some(reading.machine),
            host: self.config.load.machine.clone(),
            busy_cpu: reading.busy.is_some() && self.config.load.rule.only_load(&reading.machine),
            yields: true,
            sharing: self.ci.sharing(),
            busy_reason: reading.busy,
            activity,
            capabilities: self.able.news(),
            paths: self.able.paths(),
            limits: self.config.limits.report(&self.config.dir),
            capacity: self.config.load.capacity,
            group: self.config.load.group(),
            version: VERSION.to_owned(),
            session: self.link.session.clone(),
        }
    }

    /// Gets in with the token, keeping the key; or comes back with the key it kept.
    fn get_in(&self) -> Result<(), String> {
        if let Some(key) = read_key(&self.config.dir) {
            self.link.use_key(&key);
            return Ok(());
        }
        self.join()
    }

    fn join(&self) -> Result<(), String> {
        let token = self.config.token.clone().ok_or_else(|| {
            format!(
                "o agente não tem chave em {} e não veio com token ({TOKEN_VARIABLE} ou --token)",
                self.config.dir.display()
            )
        })?;
        let join = Join { name: self.config.name.clone(), token, hello: self.hello() };
        match self.link.call::<Joined>("entrar", &join) {
            Some(Ok(joined)) => {
                write_key(&self.config.dir, &joined.key)?;
                self.link.use_key(&joined.key);
                say(&self.config.name, &format!("entrou em {}", self.link.base()));
                Ok(())
            }
            Some(Err((status, said))) => {
                Err(format!("o servidor não deixou o agente entrar ({status}): {said}"))
            }
            None => Err("o agente parou antes de entrar".to_owned()),
        }
    }

    /// Says hello once and does what the server answers.
    fn say_hello(&self) -> Result<(), String> {
        let hello = self.hello();
        match self.link.post("oi", &hello) {
            Answer::Ok(value) => {
                let answer: HelloAnswer = serde_json::from_value(value).unwrap_or_default();
                self.able.answered(hello.capabilities.as_ref(), answer.paths);
                if answer.tell {
                    self.able.say_again();
                }
                let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
                for cancel in answer.cancel {
                    if let Some(site) = running.get(&cancel.run) {
                        site.cancel_steps(&cancel.reason);
                    }
                }
                for other in &answer.leftovers {
                    if let Some(said) = remove_leftover(&self.config.dir, other) {
                        say(&self.config.name, &said);
                    }
                    // Gone or never a folder of its own: the server forgets it. One in use or
                    // touched lately stays, and comes again in a later hello (#962).
                    if leftover_settled(&self.config.dir, other) {
                        self.removed.lock().unwrap_or_else(PoisonError::into_inner).push(other.clone());
                    }
                }
                for run in answer.forget {
                    if let Some(site) = running.get(&run) {
                        site.forget("o servidor terminou o build sem este agente");
                    }
                    let left = self.left.lock().unwrap_or_else(PoisonError::into_inner).remove(&run);
                    if let Some(workspace) = left {
                        let _ = std::fs::remove_dir_all(&workspace);
                        let _ = std::fs::remove_file(workspace.with_extension("estado"));
                        let _ = std::fs::remove_file(workspace.with_extension("saida"));
                        say(
                            &self.config.name,
                            &format!("{}: esquecido, a pasta foi apagada", workspace.display()),
                        );
                    }
                }
                Ok(())
            }
            Answer::Refused(401 | 403, said) => {
                // A key that no longer works: removed, or the server lost it. A token gets in again.
                say(&self.config.name, &format!("a chave foi recusada: {said}"));
                let _ = std::fs::remove_file(self.config.dir.join(KEY_FILE));
                self.join()
            }
            Answer::Refused(status, said) => Err(format!("oi recusado ({status}): {said}")),
            Answer::Down(why) => {
                say(&self.config.name, &format!("o servidor não respondeu: {why}"));
                Ok(())
            }
        }
    }

    /// Takes builds while there are, as one executor.
    fn take_builds(self: &Arc<Self>) {
        while !self.stopping.load(Ordering::SeqCst) && !self.finishing.load(Ordering::SeqCst) {
            let free = {
                let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
                running.len() < self.config.executors as usize
            };
            // A stage has the machine alone (#1438): nothing is asked for, and the next hello says why.
            let alone =
                self.ci.sharing().values().any(|how| how.alone == Some(rpw_core::yielding::Alone::Has));
            if !free || alone || !self.config.limits.room(&self.config.dir) {
                return;
            }
            match self.link.post("pegar", &json!({})) {
                // The machine is busy: the server says why, as this agent told it at the last hello.
                Answer::Ok(value) if value.get("why").is_some() => return,
                Answer::Ok(value) => match serde_json::from_value::<Option<Task>>(value) {
                    Ok(Some(task)) => self.run_task(task),
                    Ok(None) => return,
                    Err(e) => {
                        say(&self.config.name, &format!("não entendi o build que o servidor mandou: {e}"));
                        return;
                    }
                },
                Answer::Refused(status, said) => {
                    say(&self.config.name, &format!("pegar recusado ({status}): {said}"));
                    return;
                }
                Answer::Down(_) => return,
            }
        }
    }

    /// What this machine can do, seen again, and the checkouts nobody used for long, gone.
    fn look(&self) {
        self.able.look(&self.config.dir, self.plugin_names(), &self.config.warm);
        self.checkouts.sweep(&self.config.dir);
    }

    fn plugin_names(&self) -> Vec<String> {
        let plugins = self.ci.registry().list().unwrap_or_default();
        plugins.into_iter().map(|plugin| plugin.name).collect()
    }

    /// Runs the steps of `task`, with its plugins on and the folders it brings in place.
    fn run_order(&self, task: &Task, brought: &[Brought], site: &AgentSite) -> Result<(), String> {
        self.plugins.take(&task.plugins).map_err(|e| e.to_string())?;
        let fetched = brought.iter().try_for_each(|one| {
            let said = one.fetch().map_err(|e| e.to_string())?;
            rpw_core::BuildSite::log(site).line("", &said);
            Ok(())
        });
        if fetched.is_ok()
            && let Err(e) = self.ci.run_order(&task.order, site)
        {
            say(&self.config.name, &format!("{} #{}: {e}", task.order.job, task.order.number));
        }
        self.plugins.give(&task.plugins);
        fetched
    }

    fn run_task(self: &Arc<Self>, mut task: Task) {
        let run = task.lease.id.clone();
        // Before the queue's side of the build is made: its steps start from the item placed here.
        let brought = self.checkouts.place(&self.config.dir, &mut task);
        let task = task;
        self.left.lock().unwrap_or_else(PoisonError::into_inner).remove(&run);
        let token = CancelToken::new();
        let environment = self.config.limits.environment();
        let journal = self.ci.workspace(&task.order.job, task.order.number).with_extension("saida");
        let site = Arc::new(AgentSite::new(
            self.ci.clone(),
            self.link.clone(),
            task.lease.clone(),
            token,
            environment,
            Some(&journal),
        ));
        self.running.lock().unwrap_or_else(PoisonError::into_inner).insert(run.clone(), site.clone());
        let watch = self.config.limits.watch(
            &self.ci.workspace(&task.order.job, task.order.number),
            site.clone(),
            &self.watching,
        );
        let order = &task.order;
        say(&self.config.name, &format!("{} #{}", order.job, order.number));
        if let Err(reason) = self.run_order(&task, &brought, &site) {
            rpw_core::BuildSite::log(site.as_ref()).line("", &reason);
            let _ = rpw_core::BuildSite::fail(site.as_ref(), &reason);
        }
        self.checkouts.give(&brought);
        drop(watch);
        if site.lost() {
            let workspace = self.ci.workspace(&order.job, order.number);
            let _ = std::fs::remove_dir_all(&workspace);
            let _ = std::fs::remove_file(workspace.with_extension("estado"));
            let _ = std::fs::remove_file(workspace.with_extension("saida"));
            say(
                &self.config.name,
                &format!("{} #{} esquecido: a pasta foi apagada", order.job, order.number),
            );
        }
        site.close();
        self.running.lock().unwrap_or_else(PoisonError::into_inner).remove(&run);
    }
}

/// How long a key not written makes its agent's folder free: an agent says hello every few
/// seconds and rewrites nothing, so the key is not the clock; it is the time since the folder was
/// last touched by anything (#938).
const LEFT_FOR: std::time::Duration = std::time::Duration::from_secs(120);

/// Removes `<folder of the templates>/<other>`, the folder of an agent of the same template the
/// server took down (#938), when nothing uses it: nothing under it written in the last two minutes
/// and, on Linux, no process with its directory there. What it says, when it removed it.
fn remove_leftover(own: &std::path::Path, other: &str) -> Option<String> {
    if other.is_empty() || other.contains(['/', '\\']) || other.starts_with('.') {
        return None;
    }
    let folder = own.parent()?.join(other);
    if folder == own || !folder.is_dir() || touched_lately(&folder) || in_use(&folder) {
        return None;
    }
    let bytes = size_of(&folder);
    std::fs::remove_dir_all(&folder).ok()?;
    Some(format!(
        "a pasta do agente {other} ({}) saiu: {} MB liberados",
        folder.display(),
        bytes / (1024 * 1024)
    ))
}

/// Whether the server may forget the leftover `other`: its folder is not there, or the name is
/// not one of a folder beside `own` (#962).
fn leftover_settled(own: &std::path::Path, other: &str) -> bool {
    if other.is_empty() || other.contains(['/', '\\']) || other.starts_with('.') {
        return true;
    }
    own.parent().is_none_or(|parent| !parent.join(other).is_dir())
}

fn touched_lately(dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let recent = |path: &std::path::Path| {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < LEFT_FOR)
    };
    recent(dir)
        || entries.filter_map(Result::ok).any(|entry| {
            let path = entry.path();
            recent(&path) || (path.is_dir() && touched_lately(&path))
        })
}

/// Whether a process has its directory under `dir` (Linux, through `/proc`).
fn in_use(dir: &std::path::Path) -> bool {
    let Ok(processes) = std::fs::read_dir("/proc") else { return false };
    processes
        .filter_map(Result::ok)
        .any(|p| std::fs::read_link(p.path().join("cwd")).is_ok_and(|cwd| cwd.starts_with(dir)))
}

fn size_of(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .filter_map(Result::ok)
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size_of(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Gets in with the token of `config` and keeps the key in its folder, without running anything: what a
/// service is installed with.
pub fn enter(config: Config) -> Result<(), String> {
    std::fs::create_dir_all(&config.dir).map_err(|e| format!("{}: {e}", config.dir.display()))?;
    let token = config.token.clone().ok_or("falta o token")?;
    let session = uuid::Uuid::new_v4().simple().to_string();
    let link = Link::new(&config.server, session.clone(), Arc::new(AtomicBool::new(false)));
    // No executor is free: no build comes before the service is up.
    let hello = Hello {
        labels: config.labels.clone(),
        executors: config.executors,
        host: config.load.machine.clone(),
        version: VERSION.to_owned(),
        session,
        ..Hello::default()
    };
    link::answers(&config.server)?;
    match link.call::<Joined>("entrar", &Join { name: config.name.clone(), token, hello }) {
        Some(Ok(joined)) => write_key(&config.dir, &joined.key),
        Some(Err((status, said))) => Err(format!("o servidor não deixou o agente entrar ({status}): {said}")),
        None => Err("o servidor não respondeu".to_owned()),
    }
}

/// Runs the agent of `config` until `stopping` is set.
pub fn run(config: Config, stopping: Arc<AtomicBool>) -> Result<(), String> {
    run_finishing(config, stopping, Arc::new(AtomicBool::new(false)))
}

/// [`run`], and when `finishing` is set (the first `SIGTERM` of a service manager, #1153) it takes
/// no build more, lets the ones running end and send their result, and then stops by itself.
pub fn run_finishing(
    config: Config,
    stopping: Arc<AtomicBool>,
    finishing: Arc<AtomicBool>,
) -> Result<(), String> {
    std::fs::create_dir_all(&config.dir).map_err(|e| format!("{}: {e}", config.dir.display()))?;
    let dir = std::path::absolute(&config.dir).unwrap_or_else(|_| config.dir.clone());
    let config = Config { dir, ..config };
    let session = uuid::Uuid::new_v4().simple().to_string();
    let link = Arc::new(Link::new(&config.server, session, stopping.clone()));
    let ci = Arc::new(
        Ci::new(CiOptions {
            data_dir: Some(config.dir.join("dados")),
            secrets: Arc::new(RemoteSecrets::new(link.clone())),
            ..CiOptions::default()
        })
        .map_err(|e| e.to_string())?,
    );
    // The cores its builds are told they have go no further than its capacity.
    ci.set_rules(rpw_core::capacity::Rules { capacity: config.load.capacity, ..Default::default() });
    for plugin in plugins::builtin() {
        ci.add_plugin(plugin);
    }
    let external = config.dir.join("plugins");
    if external.is_dir() {
        ci.discover_plugins(&external);
    }
    ci.apply_plugins().map_err(|e| e.to_string())?;
    let plugins = Plugins::new(ci.clone(), config.plugins.clone()).map_err(|e| e.to_string())?;
    let limits = config.limits.apply(&config.name);
    // Before anything is started: the builds get a weight of CPU of their own (#1438).
    for said in rpw_core::yielding::prepare().into_iter().chain(rpw_core::leftovers::sweep_abandoned()) {
        say(&config.name, &said);
    }
    let ci_workspaces = config.dir.join("dados").join(rpw_core::WORKSPACES_DIR);
    let agent = Arc::new(Agent {
        config,
        link,
        ci,
        plugins,
        running: Mutex::default(),
        left: Mutex::new(left_behind(&ci_workspaces)),
        removed: Mutex::new(Vec::new()),
        watching: Arc::default(),
        gauge: Gauge::default(),
        able: Able::default(),
        checkouts: Checkouts::default(),
        doorbell: Arc::new(Doorbell::default()),
        stopping: stopping.clone(),
        finishing: finishing.clone(),
    });
    for line in limits {
        say(&agent.config.name, &line);
    }
    agent.able.glance(&agent.config.dir, agent.plugin_names(), &agent.config.warm);
    agent.get_in()?;
    agent.say_hello()?;
    say(&agent.config.name, &format!("pronto, com {} executor(es)", agent.config.executors));

    let mut threads = Vec::new();
    let hello = agent.clone();
    threads.push(std::thread::spawn(move || {
        while !hello.link.rest(Duration::from_millis(HELLO_MS)) {
            if let Err(e) = hello.say_hello() {
                say(&hello.config.name, &e);
            }
            hello.doorbell.ring();
        }
    }));
    let looking = agent.clone();
    threads.push(std::thread::spawn(move || {
        looking.look();
        while !looking.link.rest(able::LOOK) {
            looking.look();
        }
    }));
    let listening = agent.clone();
    threads.push(std::thread::spawn(move || listen(&listening)));
    let mut executors = Vec::new();
    for _ in 0..agent.config.executors {
        let executor = agent.clone();
        executors.push(std::thread::spawn(move || {
            while !executor.stopping.load(Ordering::SeqCst) && !executor.finishing.load(Ordering::SeqCst) {
                executor.take_builds();
                executor.doorbell.wait(Duration::from_millis(HELLO_MS));
            }
        }));
    }
    agent.doorbell.ring();
    let mut said = false;
    while !stopping.load(Ordering::SeqCst) {
        if finishing.load(Ordering::SeqCst) {
            if !said {
                say(
                    &agent.config.name,
                    "parando: nenhum build novo; os que rodam terminam e mandam o resultado",
                );
                said = true;
                agent.doorbell.ring();
            }
            // A build runs on its executor's thread: once they all left their loop, none runs.
            if executors.iter().all(std::thread::JoinHandle::is_finished) {
                stopping.store(true, Ordering::SeqCst);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    threads.extend(executors);
    agent.doorbell.ring();
    for thread in threads {
        let _ = thread.join();
    }
    Ok(())
}

/// The builds whose folders a life before left in `root`, by run: the notes beside the folders
/// (`<number>.estado`) say the run.
fn left_behind(root: &Path) -> HashMap<String, PathBuf> {
    fn walk(folder: &Path, found: &mut HashMap<String, PathBuf>) {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|e| e == "estado")
                && let Ok(text) = std::fs::read_to_string(&path)
                && let Ok(note) = serde_json::from_str::<serde_json::Value>(&text)
                && let Some(run) = note.get("run").and_then(serde_json::Value::as_str)
            {
                found.insert(run.to_owned(), path.with_extension(""));
            }
        }
    }
    let mut found = HashMap::new();
    walk(root, &mut found);
    found
}

/// Hears the doorbell of the server's live channel until the agent stops.
fn listen(agent: &Arc<Agent>) {
    while !agent.stopping.load(Ordering::SeqCst) {
        let Some(key) = agent.link.key() else {
            agent.link.rest(Duration::from_secs(1));
            continue;
        };
        let client = ravenrs_app_remote::RemoteClient::http(agent.link.base()).with_token(key);
        let doorbell = agent.doorbell.clone();
        let feed = client.listen_with(&topic_of(&agent.config.name), None, move || doorbell.ring());
        loop {
            if agent.link.rest(Duration::from_millis(250)) {
                return;
            }
            for event in feed.drain() {
                if event.kind == "cancelar"
                    && let (Some(run), Some(reason)) = (event.data.get("run"), event.data.get("reason"))
                {
                    let running = agent.running.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(site) = run.as_str().and_then(|run| running.get(run)) {
                        site.cancel_steps(reason.as_str().unwrap_or_default());
                    }
                }
            }
            if matches!(feed.state(), ravenrs_app_remote::LiveState::Refused(_)) {
                // Refused (a topic not open yet, a key not good yet): try again after a while.
                agent.link.rest(Duration::from_secs(5));
                break;
            }
        }
    }
}

#[cfg(test)]
mod leftovers {
    use super::{leftover_settled, remove_leftover};

    #[test]
    fn a_folder_left_long_ago_goes_and_one_touched_lately_or_named_wrong_stays() {
        let base = std::env::temp_dir().join(format!("rpw-sobras-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let own = base.join("modelo-b");
        let old = base.join("modelo-a");
        let fresh = base.join("modelo-c");
        for dir in [&own, &old, &fresh] {
            std::fs::create_dir_all(dir.join("espacos")).expect("a folder");
            std::fs::write(dir.join("chave"), "x").expect("a key");
        }
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        for path in [old.join("espacos"), old.join("chave"), old.clone()] {
            std::fs::File::options()
                .write(true)
                .open(&path)
                .or_else(|_| std::fs::File::open(&path))
                .and_then(|f| f.set_modified(long_ago))
                .expect("aged");
        }
        assert!(remove_leftover(&own, "modelo-c").is_none(), "touched in the last two minutes: it stays");
        assert!(fresh.is_dir());
        assert!(remove_leftover(&own, "../fora").is_none(), "only a name beside its own");
        assert!(remove_leftover(&own, "modelo-b").is_none(), "never its own");
        assert!(!leftover_settled(&own, "modelo-a"), "still there: the server tells it again");
        let said = remove_leftover(&own, "modelo-a").expect("removed");
        assert!(said.contains("modelo-a") && said.contains("MB liberados"), "{said}");
        assert!(!old.exists());
        assert!(leftover_settled(&own, "modelo-a"), "gone: the server forgets it");
        assert!(!leftover_settled(&own, "modelo-c"), "in use: it comes again");
        assert!(leftover_settled(&own, "../fora"), "a name refused is forgotten too");
        let _ = std::fs::remove_dir_all(&base);
    }
}
