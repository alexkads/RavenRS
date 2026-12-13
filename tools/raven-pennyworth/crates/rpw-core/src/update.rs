//! The server updating itself through its own queue (#1168).
//!
//! # Its role
//!
//! A new version of the server is one more thing to run on this machine: it compiles for a while, and
//! then the server has to stop and start again without killing what others asked for. So it is a build
//! like any other, of the job [`JOB`], with its log in the history, and the restart is a drain (#1153)
//! that ends by itself.
//!
//! # How it works
//!
//! - **Who knows how** to look for a version, install it and restart is an [`Upgrader`], which the
//!   binary gives with [`Ci::start_updates`]. A server started with `--sem-atualizacao` gives none, and
//!   nothing here asks the network for anything.
//! - **[`Ci::request_update`]** puts the build in the queue, behind the others. Its pipeline is the core's
//!   own ([`FORMAT`]): one step, [`STEP`], that only the server's process takes, never an agent, as it
//!   swaps the program of this process. Only this way in makes one, so who may run builds but is no
//!   administrator cannot restart the server by asking for the job.
//! - **The step** runs the installer, which leaves the program that works alone until the new one opens.
//!   One that fails leaves everything as it was, and the end of its log in the build and in the
//!   [`UpdateView`].
//! - **[`Ci::tend_update`]**, called every second by the server, does the rest once the new version is in
//!   place: it drains saying why, waits for the builds that run, and restarts. Past its time it gives the
//!   queue back and waits for a moment when nothing runs, as a build is never killed for this.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ravenrs_flows::{FlowDefinition, NodeContext, NodeDef, NodeError, NodeKind, NodeSpec, Ports};
use rpw_plugin_api::{
    BuildRequest, BuildScope, CiError, FormatError, Pipeline, PipelineFormat, STAGE_KEY, Use,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Ci, JobSpec, Ticket};

/// The job whose builds update the server.
pub const JOB: &str = "rpw/atualizar";

/// The format of its pipeline, which is the core's own.
pub const FORMAT: &str = "rpw-update";

/// The kind of its step.
pub const STEP: &str = "server-update";

/// The agent of a build only the process of the server takes.
pub(crate) const SERVER: &str = "server";

/// Why the server drains while a new version waits to start.
pub const DRAIN_REASON: &str = "atualizando o servidor";

/// Behind every build asked with no priority.
const PRIORITY: i32 = -10;

/// How long a restart may be put off.
const MOST_LATER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How often it looks whether nothing runs, once it stopped draining for it.
const PATIENT_EVERY: Duration = Duration::from_secs(30);

/// Whether `version` is older than `than`, each `27.1.10`; `false` for what is no version.
pub fn is_older(version: &str, than: &str) -> bool {
    let read = |text: &str| -> Option<Vec<u32>> {
        text.trim().split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>()
    };
    matches!((read(version), read(than)), (Some(version), Some(than)) if version < than)
}

/// A version published.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Its number.
    pub version: String,
    /// What it is about, in a sentence.
    #[serde(default)]
    pub title: String,
    /// Whether it fixes something that matters to who has the one before.
    #[serde(default)]
    pub important: bool,
    /// What changed, one by one.
    #[serde(default)]
    pub news: Vec<String>,
    /// Why to update.
    #[serde(default)]
    pub why: String,
    /// The issues it closes.
    #[serde(default)]
    pub issues: Vec<u32>,
    /// The day it came out, `2026-12-04`, when its history says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

/// How this server was put on the machine, which says how it is updated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstalledBy {
    /// The installer of the house: it updates itself.
    Installer,
    /// A package of the system, for `dnf`: the command that updates it.
    Package(String),
    /// Whoever compiled it.
    Hand,
}

/// What did not work, and the end of what the installer said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpgradeFailure {
    /// Why, in words.
    pub why: String,
    /// The last lines of the installer's log.
    pub log: Option<String>,
}

/// Who knows how to update this server. See the [module](self).
pub trait Upgrader: Send + Sync {
    /// The version running.
    fn version(&self) -> String;

    /// How this server was installed.
    fn installed_by(&self) -> InstalledBy;

    /// The newest version published, when it is newer than the one running; `Err` when the network
    /// gave no answer, with why.
    fn look(&self) -> Result<Option<Release>, String>;

    /// What each version up to the newest one brought, the newest first. It may wait for the network.
    fn history(&self) -> Vec<Release> {
        Vec::new()
    }

    /// Installs `release` beside the program that runs and puts it in its place only when it opens,
    /// telling `on_stage` where it is. It may take many minutes, and stops when `go_on` says no.
    fn install(
        &self,
        release: &Release,
        on_stage: &dyn Fn(String),
        go_on: &dyn Fn() -> bool,
    ) -> Result<(), UpgradeFailure>;

    /// Whether [`restart`](Self::restart) brings the server back: something looks after its process.
    fn restarts(&self) -> bool;

    /// Asks the server to stop and come back as the version installed, with the same words.
    fn restart(&self);
}

/// Where the update is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    /// This server does not look for versions.
    #[default]
    Off,
    /// It did not look yet.
    Unknown,
    /// The version running is the newest.
    UpToDate,
    /// There is a newer one.
    Available,
    /// The update waits in the queue.
    Queued,
    /// The installer runs.
    Installing,
    /// The new version is in place, and starts when the server restarts.
    Ready,
    /// The server is going down to come back as the new version.
    Restarting,
    /// The installer failed; the version running is the one from before.
    Failed,
    /// The network gave no answer.
    NoAnswer,
}

/// How a part of the update is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartState {
    /// It ended.
    Done,
    /// It is the one going on.
    Now,
    /// It comes after.
    Later,
    /// It did not work.
    Failed,
}

/// A part of the update, in the order they happen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePart {
    /// What it is: "Compilar".
    pub title: String,
    /// How it goes: "há 6 min, com prioridade baixa".
    pub detail: String,
    /// Where it is.
    pub state: PartState,
}

/// What `GET /api/ci/update` answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateView {
    /// Where it is.
    pub status: UpdateStatus,
    /// The version running.
    pub version: String,
    /// The newer version, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<Release>,
    /// Whether asking for the update does it. Not on a server a package of the system installed.
    #[serde(default)]
    pub can_update: bool,
    /// The same in words.
    #[serde(default)]
    pub message: String,
    /// What the installer does now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// Why it failed, or there was no answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The end of the installer's log, when it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
    /// The build of [`JOB`] that does it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    /// When it last looked, by the core's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_ms: Option<i64>,
    /// The command that updates it, when a package of the system installed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The parts of the update, from when it is asked for until the server restarts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<UpdatePart>,
    /// Whether the restart may be put off, or made now.
    #[serde(default)]
    pub can_restart: bool,
    /// Whether no build starts until it restarts.
    #[serde(default)]
    pub holds_queue: bool,
    /// When it restarts, once somebody put it off to then, by the core's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_ms: Option<i64>,
    /// Who asked for the update going on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_by: Option<String>,
    /// What each version brought, the newest first, until the one before the one running.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Release>,
}

/// How the wait for the restart goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waiting {
    /// Draining since then.
    Draining(Instant),
    /// The queue moves; it looked then.
    Patient(Instant),
    /// The queue moves until then, when it drains again: the same on the two clocks.
    Until(Instant, i64),
}

#[derive(Debug, Default)]
struct Now {
    status: UpdateStatus,
    latest: Option<Release>,
    stage: Option<String>,
    failure: UpgradeFailure,
    number: Option<u64>,
    checked_ms: Option<i64>,
    waiting: Option<Waiting>,
    /// Who asked for it.
    asked_by: String,
    history: Vec<Release>,
    /// When the installer began to compile; before that it downloads.
    compiling: Option<Instant>,
    /// How long it compiled.
    compiled: Option<Duration>,
    /// How many builds it waits for.
    left: usize,
}

impl Now {
    /// The parts of the update, while there is one.
    fn parts(&self, restarts: bool) -> Vec<UpdatePart> {
        use PartState::{Done, Failed, Later, Now as Going};
        use UpdateStatus::{Installing, Queued, Ready, Restarting};
        let long = |time: Duration| match time.as_secs() {
            seconds @ 0..60 => format!("{seconds} s"),
            seconds => format!("{} min", seconds / 60),
        };
        let took = || self.compiled.map(long).unwrap_or_default();
        let wait = match (self.waiting, self.left) {
            (Some(Waiting::Patient(_) | Waiting::Until(..)), _) => "a fila segue andando".to_owned(),
            (_, 0) => "nada roda".to_owned(),
            (_, 1) => "falta 1 build terminar".to_owned(),
            (_, n) => format!("faltam {n} builds terminarem"),
        };
        let seconds = "alguns segundos".to_owned();
        let not_there = || "não chegou aqui".to_owned();
        let parts = match (self.status, self.compiling.or(self.compiled.map(|_| Instant::now()))) {
            (Queued, _) => [
                (Going, "espera a vez na fila".to_owned()),
                (Later, "com prioridade baixa".to_owned()),
                (Later, "nenhum build é derrubado".to_owned()),
                (Later, seconds),
            ],
            (Installing, None) => [
                (Going, self.stage.clone().unwrap_or_else(|| "começando".to_owned())),
                (Later, "com prioridade baixa".to_owned()),
                (Later, "nenhum build é derrubado".to_owned()),
                (Later, seconds),
            ],
            (Installing, Some(since)) => [
                (Done, String::new()),
                // In whole minutes: it is told each time it changes.
                (
                    Going,
                    match since.elapsed().as_secs() / 60 {
                        0 => "começou agora, com prioridade baixa".to_owned(),
                        n => format!("há {n} min, com prioridade baixa"),
                    },
                ),
                (Later, "os builds continuam enquanto compila".to_owned()),
                (Later, seconds),
            ],
            (Ready, _) if !restarts => [
                (Done, String::new()),
                (Done, took()),
                (Done, String::new()),
                (Going, "reinicie o servidor: nada o traz de volta sozinho".to_owned()),
            ],
            (Ready, _) => [(Done, String::new()), (Done, took()), (Going, wait), (Later, seconds)],
            (Restarting, _) => {
                [(Done, String::new()), (Done, took()), (Done, String::new()), (Going, seconds)]
            }
            (UpdateStatus::Failed, None) => [
                (Failed, self.failure.why.clone()),
                (Later, not_there()),
                (Later, not_there()),
                (Later, not_there()),
            ],
            (UpdateStatus::Failed, Some(_)) => [
                (Done, String::new()),
                (Failed, format!("falhou depois de {}", took())),
                (Later, not_there()),
                (Later, not_there()),
            ],
            _ => return Vec::new(),
        };
        ["Baixar o código", "Compilar", "Esperar os builds", "Reiniciar"]
            .into_iter()
            .zip(parts)
            .map(|(title, (state, detail))| UpdatePart { title: title.to_owned(), detail, state })
            .collect()
    }

    /// An update is going on.
    fn under_way(&self) -> bool {
        use UpdateStatus::{Installing, Queued, Ready, Restarting};
        matches!(self.status, Queued | Installing | Ready | Restarting)
    }
}

/// The update of this server: who does it and where it is.
#[derive(Default)]
pub(crate) struct Updates {
    upgrader: OnceLock<Arc<dyn Upgrader>>,
    now: Mutex<Now>,
}

impl Updates {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks for a newer version, unless one is being installed. A version that failed stays failed
    /// until there is another or somebody asks for it again.
    fn look(&self, at_ms: i64) {
        let Some(upgrader) = self.upgrader.get() else { return };
        if self.now().under_way() {
            return;
        }
        let said = upgrader.look();
        let known = self.now().latest.clone();
        let history = match &said {
            Ok(Some(release)) if known.as_ref() != Some(release) => Some(upgrader.history()),
            _ => None,
        };
        let mut now = self.now();
        if now.under_way() {
            return;
        }
        now.checked_ms = Some(at_ms);
        if let Some(history) = history {
            now.history = history;
        }
        match said {
            Ok(Some(release)) => {
                if now.status == UpdateStatus::Failed && now.latest.as_ref() == Some(&release) {
                    return;
                }
                now.status = UpdateStatus::Available;
                now.latest = Some(release);
                now.failure = UpgradeFailure::default();
            }
            Ok(None) => {
                now.status = UpdateStatus::UpToDate;
                now.latest = None;
                now.history = Vec::new();
                now.failure = UpgradeFailure::default();
            }
            // What it knew is still true.
            Err(_) if now.latest.is_some() => {}
            Err(why) => {
                now.status = UpdateStatus::NoAnswer;
                now.failure = UpgradeFailure { why, log: None };
            }
        }
    }

    /// Installs the newer version, saying each stage to `log`, while `go_on` says so.
    fn install(&self, log: &dyn Fn(&str), go_on: &dyn Fn() -> bool) -> Result<(), String> {
        let upgrader = self.upgrader.get().ok_or("este servidor não procura versões novas")?;
        let release = {
            let mut now = self.now();
            now.status = UpdateStatus::Installing;
            now.stage = None;
            now.compiling = None;
            now.compiled = None;
            now.failure = UpgradeFailure::default();
            now.latest.clone().ok_or("não há versão nova para instalar")?
        };
        log(&format!("instala a versão {}; roda a {}", release.version, upgrader.version()));
        let done = upgrader.install(
            &release,
            &|stage| {
                log(&stage);
                let mut now = self.now();
                if now.compiling.is_none() && stage.to_lowercase().contains("compilando") {
                    now.compiling = Some(Instant::now());
                }
                now.stage = Some(stage);
            },
            go_on,
        );
        let mut now = self.now();
        now.stage = None;
        now.compiled = now.compiling.take().map(|since| since.elapsed());
        match done {
            Ok(()) => {
                now.status = UpdateStatus::Ready;
                now.waiting = None;
                log(&if upgrader.restarts() {
                    format!(
                        "a versão {} está pronta: o servidor reinicia quando nada mais rodar",
                        release.version
                    )
                } else {
                    format!("a versão {} está pronta: reinicie o servidor para usá-la", release.version)
                });
                Ok(())
            }
            // Cancelled: the version did not fail, and may be asked for again.
            Err(failure) if !go_on() => {
                now.status = UpdateStatus::Available;
                now.number = None;
                Err(failure.why)
            }
            Err(failure) => {
                for line in failure.log.iter().flat_map(|log| log.lines()) {
                    log(line);
                }
                let why = failure.why.clone();
                now.status = UpdateStatus::Failed;
                now.failure = failure;
                Err(format!(
                    "a versão {} não foi instalada, e a {} continua: {why}",
                    release.version,
                    upgrader.version()
                ))
            }
        }
    }

    pub(crate) fn view(&self) -> UpdateView {
        let Some(upgrader) = self.upgrader.get() else {
            return UpdateView {
                message: "este servidor não procura versões novas".to_owned(),
                ..UpdateView::default()
            };
        };
        let now = self.now();
        let version = upgrader.version();
        let installed_by = upgrader.installed_by();
        let newer = now.latest.as_ref().map(|release| release.version.as_str()).unwrap_or_default();
        let why = &now.failure.why;
        let message = match now.status {
            UpdateStatus::Off | UpdateStatus::Unknown => "ainda não procurou versão nova".to_owned(),
            UpdateStatus::UpToDate => format!("a versão {version} é a mais nova"),
            UpdateStatus::Available => match &installed_by {
                InstalledBy::Installer => format!("versão {newer} disponível"),
                InstalledBy::Package(how) => format!("versão {newer} disponível: atualize pelo dnf: {how}"),
                InstalledBy::Hand => {
                    format!(
                        "versão {newer} disponível: este rpw foi compilado à mão, e se atualiza do mesmo jeito"
                    )
                }
            },
            UpdateStatus::Queued => format!("a atualização para a {newer} espera na fila"),
            UpdateStatus::Installing => match &now.stage {
                Some(stage) => format!("instalando a versão {newer}: {stage}"),
                None => format!("instalando a versão {newer}"),
            },
            UpdateStatus::Ready if !upgrader.restarts() => {
                format!("a versão {newer} está pronta: reinicie o servidor para usá-la")
            }
            UpdateStatus::Ready if matches!(now.waiting, Some(Waiting::Patient(_))) => {
                format!("a versão {newer} está pronta: reinicia quando nada estiver rodando")
            }
            UpdateStatus::Ready => match now.waiting {
                Some(Waiting::Until(_, at_ms)) => {
                    let at = crate::agents::clock(at_ms, at_ms);
                    format!("a versão {newer} está pronta: espera os builds e reinicia a partir das {at}")
                }
                _ => format!("a versão {newer} está pronta: reinicia quando os builds terminarem"),
            },
            UpdateStatus::Restarting => format!("reiniciando na versão {newer}"),
            UpdateStatus::Failed => format!("a atualização para a {newer} falhou: {why}"),
            UpdateStatus::NoAnswer => format!("não deu para saber se há versão nova: {why}"),
        };
        UpdateView {
            status: now.status,
            can_update: installed_by == InstalledBy::Installer
                && matches!(now.status, UpdateStatus::Available | UpdateStatus::Failed),
            version,
            latest: now.latest.clone(),
            message,
            stage: now.stage.clone(),
            error: Some(why.clone()).filter(|why| !why.is_empty()),
            log: now.failure.log.clone(),
            number: now.number,
            checked_ms: now.checked_ms,
            command: match installed_by {
                InstalledBy::Package(command) => Some(command),
                _ => None,
            },
            parts: now.parts(upgrader.restarts()),
            can_restart: now.status == UpdateStatus::Ready && upgrader.restarts(),
            holds_queue: now.status == UpdateStatus::Ready
                && upgrader.restarts()
                && matches!(now.waiting, None | Some(Waiting::Draining(_))),
            restart_ms: match now.waiting {
                Some(Waiting::Until(_, at_ms)) if now.status == UpdateStatus::Ready => Some(at_ms),
                _ => None,
            },
            history: now.history.clone(),
            asked_by: Some(now.asked_by.clone()).filter(|by| !by.is_empty() && now.under_way()),
        }
    }
}

impl Ci {
    /// Makes this server one that looks for versions and updates itself, through `upgrader`. The first
    /// one given is the one kept.
    pub fn start_updates(&self, upgrader: Arc<dyn Upgrader>) {
        if self.updates.upgrader.set(upgrader).is_ok() {
            self.updates.now().status = UpdateStatus::Unknown;
        }
    }

    /// Looks for a newer version now. It waits for the network, and does nothing on a server that does
    /// not look for versions or that is already updating.
    pub fn look_for_update(&self) {
        self.updates.look(self.store().now_ms());
    }

    /// Where the update of this server is.
    pub fn update_view(&self) -> UpdateView {
        self.updates.view()
    }

    /// Asks for the update, as `actor`: the build of [`JOB`] that installs the newest version, or the
    /// one already doing it. It looks for a version first, so it waits for the network.
    pub fn request_update(&self, actor: &str) -> Result<Ticket, CiError> {
        let refused = |why: String| CiError::settings("atualizar", why);
        let Some(upgrader) = self.updates.upgrader.get() else {
            return Err(refused(
                "este servidor não procura versões novas: subiu com --sem-atualizacao".to_owned(),
            ));
        };
        match upgrader.installed_by() {
            InstalledBy::Installer => {}
            InstalledBy::Package(how) => {
                return Err(refused(format!(
                    "este servidor foi instalado por um pacote do sistema: atualize pelo dnf: {how}"
                )));
            }
            InstalledBy::Hand => {
                return Err(refused("este rpw foi compilado à mão, e se atualiza do mesmo jeito".to_owned()));
            }
        }
        self.look_for_update();
        let before = {
            let mut now = self.updates.now();
            if now.under_way() {
                return match now.number {
                    Some(number) => Ok(Ticket { number, joined: true }),
                    None => Err(refused("outra atualização acaba de ser pedida".to_owned())),
                };
            }
            match now.status {
                UpdateStatus::Available | UpdateStatus::Failed => {}
                UpdateStatus::NoAnswer => {
                    return Err(CiError::failed(format!(
                        "não deu para saber se há versão nova: {}",
                        now.failure.why
                    )));
                }
                _ => {
                    return Err(refused(format!(
                        "este servidor já roda a versão mais nova, a {}",
                        upgrader.version()
                    )));
                }
            }
            now.number = None;
            now.asked_by = actor.to_owned();
            now.compiled = None;
            now.waiting = None;
            std::mem::replace(&mut now.status, UpdateStatus::Queued)
        };
        let to = self.updates.now().latest.clone().unwrap_or_default().version;
        let asked = self.keep_update_job().and_then(|()| {
            self.ask_build(BuildRequest {
                job: JOB.to_owned(),
                cause: format!("atualização pedida por {actor}"),
                actor: Some(actor.to_owned()),
                priority: PRIORITY,
                objective: Some(format!("leva o servidor da versão {} para a {to}", upgrader.version())),
                ..BuildRequest::default()
            })
        });
        let mut now = self.updates.now();
        match &asked {
            Ok(ticket) => now.number = Some(ticket.number),
            Err(_) if now.status == UpdateStatus::Queued => now.status = before,
            Err(_) => {}
        }
        asked
    }

    /// The job [`JOB`], made when there is none. One with its name made by hand keeps its pipeline under
    /// another, as the name is the server's now.
    fn keep_update_job(&self) -> Result<(), CiError> {
        let mut job = JobSpec::new(JOB, FORMAT, "");
        if let Ok(old) = self.job(JOB) {
            if old.format == FORMAT {
                return Ok(());
            }
            let name = format!("{JOB}-de-antes");
            self.log().write(&format!(
                "o job {JOB} agora é do servidor: o que havia ficou como {name}, sem os gatilhos"
            ));
            let mut kept = JobSpec { name, ..old.clone() };
            if let Some(settings) = kept.settings.as_object_mut() {
                settings.remove("triggers");
            }
            self.save_job(kept)?;
            job.keep_builds = old.keep_builds;
        }
        self.save_job(job)
    }

    /// Takes the update on, once the new version is in place: drains, waits for the builds that run and
    /// restarts the server. Past `limit` it stops draining and waits for a moment when nothing runs. The
    /// server calls it every second.
    pub fn tend_update(&self, limit: Duration) -> Result<(), CiError> {
        let (status, number, waiting) = {
            let now = self.updates.now();
            (now.status, now.number, now.waiting)
        };
        match status {
            UpdateStatus::Ready => {}
            UpdateStatus::Queued | UpdateStatus::Installing => {
                // Cancelled in the queue, or interrupted in the middle.
                if let Some(number) = number
                    && self.build(JOB, number)?.status.ended()
                {
                    let mut now = self.updates.now();
                    if matches!(now.status, UpdateStatus::Queued | UpdateStatus::Installing) {
                        now.status = UpdateStatus::Available;
                        now.number = None;
                    }
                }
                return Ok(());
            }
            _ => return Ok(()),
        }
        let Some(upgrader) = self.updates.upgrader.get().filter(|upgrader| upgrader.restarts()) else {
            return Ok(());
        };
        let next = match waiting {
            None => {
                self.drain_for(DRAIN_REASON)?;
                self.log()
                    .write(&format!("a versão nova está pronta: {DRAIN_REASON}, nenhum build novo começa"));
                Waiting::Draining(Instant::now())
            }
            // Somebody sent the queue on again: they know better.
            Some(Waiting::Draining(_)) if !self.draining() => Waiting::Patient(Instant::now()),
            Some(Waiting::Draining(since)) => {
                if self.nothing_runs()? {
                    self.go_down(upgrader.as_ref());
                    return Ok(());
                }
                if since.elapsed() < limit {
                    return Ok(());
                }
                self.set_draining(false)?;
                self.log().write(&format!(
                    "o prazo de {} s para os builds terminarem passou: a fila volta a andar, e o servidor reinicia quando nada estiver rodando",
                    limit.as_secs()
                ));
                Waiting::Patient(Instant::now())
            }
            Some(Waiting::Until(at, _)) => {
                if Instant::now() < at {
                    return Ok(());
                }
                self.drain_for(DRAIN_REASON)?;
                self.log().write(&format!("chegou a hora marcada: {DRAIN_REASON}"));
                Waiting::Draining(Instant::now())
            }
            Some(Waiting::Patient(looked)) => {
                if looked.elapsed() < PATIENT_EVERY || !self.nothing_runs()? {
                    return Ok(());
                }
                // One may have started between looking and draining.
                self.drain_for(DRAIN_REASON)?;
                if self.nothing_runs()? {
                    self.go_down(upgrader.as_ref());
                    return Ok(());
                }
                self.set_draining(false)?;
                Waiting::Patient(Instant::now())
            }
        };
        let mut now = self.updates.now();
        // Put off in the meantime: that is what counts.
        if now.waiting == waiting {
            now.waiting = Some(next);
        }
        Ok(())
    }

    /// Puts the restart of an update off, as `actor`: the queue goes on, and the server restarts after
    /// `time`, waiting for the builds again, or, with none, at the first moment when nothing runs.
    pub fn postpone_restart(&self, time: Option<Duration>, actor: &str) -> Result<(), CiError> {
        self.restarting_upgrader()?;
        if time.is_some_and(|time| time > MOST_LATER) {
            return Err(CiError::settings("minutos", "o reinício se adia por até 7 dias"));
        }
        let at_ms = time.map(|time| self.store().now_ms() + time.as_millis() as i64);
        self.updates.now().waiting = Some(match (time, at_ms) {
            (Some(time), Some(at_ms)) => Waiting::Until(Instant::now() + time, at_ms),
            _ => Waiting::Patient(Instant::now()),
        });
        self.set_draining(false)?;
        self.log().write(&format!("{actor} adiou o reinício da atualização: a fila volta a andar"));
        Ok(())
    }

    /// Restarts now on the version installed, as `actor`, with builds running: those of the agents go on and
    /// are followed again, and those of the server get the time it gives them when it stops.
    pub fn restart_updated(&self, actor: &str) -> Result<(), CiError> {
        let upgrader = self.restarting_upgrader()?;
        self.log().write(&format!("{actor} pediu o reinício agora"));
        self.go_down(upgrader.as_ref());
        Ok(())
    }

    /// Who restarts the server, when a version waits for it.
    fn restarting_upgrader(&self) -> Result<&Arc<dyn Upgrader>, CiError> {
        let ready = self.updates.now().status == UpdateStatus::Ready;
        self.updates
            .upgrader
            .get()
            .filter(|upgrader| ready && upgrader.restarts())
            .ok_or_else(|| CiError::settings("atualizar", "não há versão nova esperando o reinício"))
    }

    fn nothing_runs(&self) -> Result<bool, CiError> {
        let left = self.drain_report()?.running.len();
        self.updates.now().left = left;
        Ok(left == 0)
    }

    fn go_down(&self, upgrader: &dyn Upgrader) {
        self.updates.now().status = UpdateStatus::Restarting;
        self.log().write("nada roda: o servidor reinicia na versão nova");
        upgrader.restart();
    }
}

/// The pipeline of [`JOB`]: the core's own, with nothing to write.
pub(crate) struct UpdateFormat;

impl PipelineFormat for UpdateFormat {
    fn id(&self) -> &str {
        FORMAT
    }

    fn file_names(&self) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, job: &str, _: &str) -> Result<Pipeline, Vec<FormatError>> {
        let step = NodeDef::new("atualiza", STEP)
            .title("Instala a versão nova")
            .parameter(STAGE_KEY, json!("Atualização"));
        let flow = FlowDefinition::new(job, job)
            .node(NodeDef::new("start", "manual").title("Início"))
            .node(step)
            .connect("start", "main", "atualiza", "main");
        let mut pipeline = Pipeline::new(flow, "start");
        pipeline.description = Some("Atualiza o próprio Raven Pennyworth".to_owned());
        pipeline.agent = Some(Use { id: SERVER.to_owned(), plugin: None, settings: json!({}) });
        Ok(pipeline)
    }
}

/// The step that installs the new version.
pub(crate) struct UpdateStep(pub(crate) Arc<Updates>);

impl NodeKind for UpdateStep {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new(STEP, 1).title("Instala a versão nova do servidor").input("main").output("main")
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let scope = BuildScope::of(cx)?;
        let step = cx.node().id.clone();
        self.0
            .install(&|line| scope.log(&step, line), &|| !cx.cancelled())
            .map_err(|why| if cx.cancelled() { NodeError::cancelled(why) } else { NodeError::new(why) })?;
        Ok(Ports::from([("main".to_owned(), cx.input("main").to_vec())]))
    }
}
