//! What a build leaves running, found and stopped at its end (#964).
//!
//! # Its role
//!
//! A step stops what stayed in its process group. A daemon does not stay in it: the one of Gradle
//! detaches and lives for three hours, with gigabytes of memory, and the next builds of the
//! machine wait for a disk and a memory that nobody uses. The build sweeps them once its `post`
//! steps are done, however it ended.
//!
//! # How it works
//!
//! - **Whose a process is.** Every program of a build gets [`COOKIE`] in its environment, worth one
//!   text of this build in this folder; on Linux, where the system lets the server or the agent make
//!   one, it also starts in a cgroup of the build. While the steps run, a thread notes who descends
//!   from them, for a program that loses the mark. The three are added
//!   ([`ravenrs_process::Kin`]). Nothing is chosen by its name, so what someone else runs, and what
//!   another build runs, stays.
//! - **Stopping.** `TERM`, up to [`GRACE`], then `KILL`. The log names each one.
//! - **Keeping.** `keep_daemons = true` in `[pipeline]` only lists them. A step with
//!   `keep_daemons = true` gives its programs neither mark nor cgroup, and they are not the build's.
//! - **What is kept of it** is an attachment of kind [`KIND`], which an agent sends as any other:
//!   the summary, the panel and the metrics read it.

use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use ravenrs_process::{Cgroup, Kin, Relative};
use rpw_plugin_api::{Attachment, BuildContext, BuildLog, COOKIE, memory_words};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The kind of the attachment with what a build left running.
pub const KIND: &str = "processos";
/// How long a process has between the polite stop and the forced one: a JVM takes a few seconds.
const GRACE: Duration = Duration::from_secs(10);
/// How often the descendants of the steps are noted, and how often right after a step began, when a
/// daemon detaches.
const LOOK_EVERY: Duration = Duration::from_secs(1);
const LOOK_SOON: Duration = Duration::from_millis(200);
const SOON: Duration = Duration::from_secs(3);
/// How many processes the log and the summary name.
const MOST_NAMED: usize = 20;
/// How the cgroup of a build begins; after it, the process that made it and the build.
const CGROUP: &str = "rpw-build-";
/// The same for a build that keeps its daemons: nobody stops what is in it later.
const KEPT_CGROUP: &str = "rpw-fica-";

/// What was done with a process a build left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// It was stopped.
    #[serde(rename = "encerrado")]
    Stopped,
    /// It was left running, as the pipeline asks.
    #[serde(rename = "mantido")]
    Kept,
}

impl Action {
    /// The value of the label `action` of the metric.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Kept => "kept",
        }
    }
}

/// A process a build left running.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leftover {
    /// The name of its program: `java`.
    pub name: String,
    /// Its id, on the machine of the build.
    pub pid: u32,
    /// The memory it held, in bytes.
    pub rss_bytes: u64,
    /// How long it had been running, in seconds.
    pub alive_s: u64,
    /// Whether it had to be stopped by force.
    #[serde(default)]
    pub forced: bool,
}

impl Leftover {
    /// `java (pid 41230, 3,4 GB, vivo há 1h02min)`.
    pub fn words(&self) -> String {
        format!(
            "{} (pid {}, {}, vivo há {})",
            self.name,
            self.pid,
            memory_words(self.rss_bytes),
            alive_words(self.alive_s)
        )
    }
}

impl From<Relative> for Leftover {
    fn from(one: Relative) -> Self {
        Self {
            name: one.name,
            pid: one.pid,
            rss_bytes: one.rss_bytes,
            alive_s: one.alive.as_secs(),
            forced: one.forced,
        }
    }
}

/// What a build left running and what was done with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leftovers {
    /// What was done with them.
    pub action: Action,
    /// How many there were.
    pub count: u64,
    /// The memory of them all, in bytes.
    pub rss_bytes: u64,
    /// The first of them, the oldest first.
    pub processes: Vec<Leftover>,
}

impl Leftovers {
    /// The processes `found`, the oldest first, with what was done with them.
    pub fn new(action: Action, found: Vec<Leftover>) -> Self {
        let rss_bytes = found.iter().map(|one| one.rss_bytes).sum();
        let count = u64::try_from(found.len()).unwrap_or(u64::MAX);
        Self { action, count, rss_bytes, processes: found.into_iter().take(MOST_NAMED).collect() }
    }

    /// `2 processo(s) vivo(s) (5,8 GB); encerrados`.
    pub fn words(&self) -> String {
        let done = match self.action {
            Action::Stopped => "encerrados",
            Action::Kept => "ficam vivos, como o pipeline pede",
        };
        format!("{} processo(s) vivo(s) ({}); {done}", self.count, memory_words(self.rss_bytes))
    }

    /// It as the attachment of the build, of kind [`KIND`].
    pub fn attachment(&self) -> Option<Attachment> {
        let bytes = serde_json::to_vec_pretty(self).ok()?;
        let names: Vec<String> = self.processes.iter().map(Leftover::words).collect();
        Some(
            Attachment::new(KIND, "processos.json", "application/json", bytes)
                .summary(json!({ "words": self.words(), "processes": names })),
        )
    }
}

/// `45 s`, `3 min`, `1h02min`.
fn alive_words(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{}h{:02}min", seconds / 3600, seconds % 3600 / 60),
    }
}

/// The value of [`COOKIE`] for the build of `context`: its run, and the folder it has on this
/// machine, which no other agent has.
fn cookie(context: &BuildContext) -> String {
    let folder = context.workspace.as_os_str().to_string_lossy();
    // FNV-1a: the same in every version, so whoever takes the build up again finds what it left.
    let hash = folder.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let run: String =
        context.run.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    format!("{run}-{hash:016x}")
}

/// The processes of one build.
pub(crate) struct Sweep {
    cookie: String,
    kin: Kin,
    cgroup: Option<Cgroup>,
    keep: bool,
}

impl Sweep {
    /// Of the build of `context`, which stops what an earlier life of this same build left, and
    /// keeps what it leaves when `keep`.
    pub(crate) fn begin(context: &BuildContext, keep: bool, log: &dyn BuildLog) -> Self {
        let cookie = cookie(context);
        let kin = Kin::marked(COOKIE, &cookie);
        // Only a build that began here before left something: the others need no look at the machine.
        let before = if context.workspace.exists() { kin.stop(GRACE) } else { Vec::new() };
        if !before.is_empty() {
            let names: Vec<String> = before.into_iter().map(|one| Leftover::from(one).words()).collect();
            log.line("", &format!("encerrei o que sobrou de antes deste build: {}", names.join(", ")));
        }
        let kin = kin.noted_in(context.groups_dir());
        let name = format!("{}{}-{cookie}", if keep { KEPT_CGROUP } else { CGROUP }, std::process::id());
        match Cgroup::make(&name) {
            Ok(cgroup) => Self { kin: kin.in_cgroup(cgroup.path()), cookie, cgroup: Some(cgroup), keep },
            Err(why) => {
                if cfg!(target_os = "linux") {
                    log.line(
                        "",
                        &format!(
                            "sem cgroup do build ({why}): o que sobrar dele é achado pela marca {COOKIE}"
                        ),
                    );
                }
                Self { kin, cookie, cgroup: None, keep }
            }
        }
    }

    /// Its processes, for who lowers their share of the CPU (#1438).
    pub(crate) fn kin(&self) -> &Kin {
        &self.kin
    }

    /// The value of [`COOKIE`] its programs get.
    pub(crate) fn cookie(&self) -> &str {
        &self.cookie
    }

    /// The cgroup its programs start in, when it has one.
    pub(crate) fn cgroup(&self) -> Option<&Path> {
        self.cgroup.as_ref().map(Cgroup::path)
    }

    /// Runs `work`, noting meanwhile who descends from its steps. With a cgroup there is no need:
    /// it has them all.
    pub(crate) fn during<T>(&self, work: impl FnOnce() -> T) -> T {
        if self.cgroup.is_some() || !cfg!(unix) {
            return work();
        }
        let (done, ended) = channel::<()>();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let mut known = std::collections::BTreeSet::new();
                let (mut began, mut looked) = (Instant::now(), Instant::now());
                while ended.recv_timeout(LOOK_SOON) == Err(RecvTimeoutError::Timeout) {
                    let groups = self.kin.groups();
                    if groups.iter().any(|group| !known.contains(group)) {
                        began = Instant::now();
                    }
                    known = groups;
                    if began.elapsed() < SOON || looked.elapsed() >= LOOK_EVERY {
                        self.kin.look();
                        looked = Instant::now();
                    }
                }
            });
            let result = work();
            drop(done);
            result
        })
    }

    /// Stops what the build left, or only finds it when it keeps its daemons, saying each in `log`;
    /// what to keep with the build, when there was something.
    pub(crate) fn end(&self, log: &dyn BuildLog) -> Option<Attachment> {
        let (action, found) =
            if self.keep { (Action::Kept, self.kin.find()) } else { (Action::Stopped, self.kin.stop(GRACE)) };
        if let Some(cgroup) = &self.cgroup {
            cgroup.remove();
        }
        if found.is_empty() {
            return None;
        }
        let left = Leftovers::new(action, found.into_iter().map(Leftover::from).collect());
        for one in &left.processes {
            let done = match (action, one.forced) {
                (Action::Kept, _) => "fica vivo",
                (Action::Stopped, false) => "encerrado",
                (Action::Stopped, true) => "encerrado à força (KILL)",
            };
            log.line("", &format!("o build deixou {} rodando; {done}", one.words()));
        }
        let start = if action == Action::Kept { "keep_daemons: " } else { "" };
        log.line("", &format!("{start}o build deixou {}", left.words()));
        left.attachment()
    }
}

/// Stops what builds of a server or agent that died left in their cgroups, and takes away the ones
/// with nobody; what was stopped, in words. What a server or an agent does as it starts.
pub fn sweep_abandoned() -> Vec<String> {
    let mut said = Vec::new();
    for cgroup in Cgroup::left(KEPT_CGROUP) {
        cgroup.remove();
    }
    for cgroup in Cgroup::left(CGROUP) {
        let name = cgroup.name();
        let owner = name[CGROUP.len()..].split('-').next().and_then(|pid| pid.parse::<u32>().ok());
        // Of one that lives: another server or agent beside this one, or this one itself.
        if owner.is_none_or(|pid| pid == std::process::id() || ravenrs_process::started(pid).is_some()) {
            continue;
        }
        // By the cgroup alone: a mark nobody has.
        let left = Kin::marked(COOKIE, &name).in_cgroup(cgroup.path()).stop(GRACE);
        if !left.is_empty() {
            let names: Vec<String> = left.into_iter().map(|one| Leftover::from(one).words()).collect();
            said.push(format!("encerrei o que sobrou de um build interrompido: {}", names.join(", ")));
        }
        cgroup.remove();
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(run: &str, folder: &str) -> BuildContext {
        BuildContext { job: "app".to_owned(), number: 1, workspace: folder.into(), run: run.to_owned() }
    }

    #[test]
    fn the_cookie_is_the_same_for_the_same_build_and_no_other_has_it() {
        let one = cookie(&context("r/1", "/a/app/1"));
        assert_eq!(one, cookie(&context("r/1", "/a/app/1")));
        assert_ne!(one, cookie(&context("r/2", "/a/app/1")), "another build");
        assert_ne!(one, cookie(&context("r/1", "/b/app/1")), "another agent");
        assert!(one.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "{one}");
    }

    #[test]
    fn what_was_left_reads_as_people_say_it() {
        let java = Leftover {
            name: "java".to_owned(),
            pid: 41230,
            rss_bytes: 3_650_722_201,
            alive_s: 3725,
            forced: false,
        };
        assert_eq!(java.words(), "java (pid 41230, 3,4 GB, vivo há 1h02min)");
        let left = Leftovers::new(Action::Stopped, vec![java; 30]);
        assert_eq!((left.count, left.processes.len()), (30, MOST_NAMED));
        assert!(
            left.words().starts_with("30 processo(s) vivo(s) (102,0 GB); encerrados"),
            "{}",
            left.words()
        );
    }
}
