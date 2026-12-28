//! Priority that holds while builds run: the long one gives the CPU to the short one (#1438).
//!
//! # Its role
//!
//! The priority of a build orders the queue. Once a build started it meant nothing: a short, urgent
//! build waited an hour for a long one, or ran beside it with both slow. Here the builds that run on
//! this machine are known to each other, and one of lower priority runs with a smaller share of the
//! CPU while one of higher priority is beside it. Nobody is stopped or paused.
//!
//! # How it works
//!
//! - **Who gives.** A build whose pipeline lets it ([`Yield::Yes`], what a pipeline that says
//!   nothing is), while any build of higher priority runs on the same machine. Two of the same
//!   priority change nothing. [`Yield::No`] and [`Yield::Exclusive`] never give.
//! - **How.** [`ravenrs_process::Kin::lower`]: the weight of the cgroup of the build on Linux
//!   (`cpu.weight`, `io.weight`), the background band on macOS, `renice` where the user may undo it.
//!   Where none can be done the builds still run side by side and the log says the share stayed.
//! - **Getting it back.** When the last build above it ends, or it ends itself.
//! - **Never without CPU.** The share goes down to a tenth of the usual weight, never to none, and
//!   for [`MAX_GIVING`] in a row at most: past it the build has its whole share back beside the
//!   urgent one, and keeps it for as long again before it gives once more.
//! - **What is kept.** Each period, with to whom, in an attachment of kind [`KIND`] of the build that
//!   gave: the summary, the status and the MCP read it. A build that never gave has none.
//!
//! - **A stage alone.** A stage that is [`Yield::Exclusive`] has the step [`AloneStep`] before it: it
//!   waits until no other build runs a step here, and from then to [`SharedStep`] nothing else does.
//!   While it waits no build comes but one of higher priority ([`capacity`](crate::capacity)). Builds
//!   that wait for the same have it one at a time, the first that asked first, so two of them never
//!   wait for each other. As a lock, it is let go when the build ends, however it ends.
//!
//! The admission that lets the urgent build in beside the long one is in
//! [`capacity`](crate::capacity). This runs where the steps run: on the server for its own
//! executors, on each agent for its builds.

use std::collections::BTreeMap;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ravenrs_flows::{NodeContext, NodeError, NodeKind, NodeSpec, Ports, Reconciled};
use ravenrs_process::Lowered;
use rpw_plugin_api::{ALONE, Attachment, BuildLog, BuildScope, SHARED, Yield};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::leftovers::Sweep;

/// The kind of the attachment with the periods a build gave the CPU.
pub const KIND: &str = "cedeu";
/// The longest a build runs with a smaller share in a row; after it, how long it keeps its whole
/// share whoever comes.
pub const MAX_GIVING: Duration = Duration::from_secs(30 * 60);
/// How often the processes a lowered build started since are lowered too, where each has to be told.
const AGAIN: Duration = Duration::from_secs(2);
/// How often a stage that waits for the machine alone looks again, in milliseconds.
const LOOK_EVERY_MS: u64 = 100;

/// How a stage has the machine for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Alone {
    /// It waits for the other builds of the machine to end.
    Waits,
    /// It has it: nothing else runs until the stage ends.
    Has,
}

/// How a build shares the machine it runs on now, as an agent says it in its hello.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sharing {
    /// The build of higher priority it gives the CPU to: `site/publicar #2186`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gives_to: Option<String>,
    /// Whether a stage of it has the machine alone, or waits for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alone: Option<Alone>,
}

impl Sharing {
    /// It in words, for a build whose pipeline is `whole`; `None` when it shares as any other.
    pub fn words(&self, whole: Yield) -> Option<String> {
        match (self.alone, &self.gives_to) {
            (Some(Alone::Has), _) => Some("não divide a máquina neste estágio".to_owned()),
            _ if whole == Yield::Exclusive => Some("não divide a máquina".to_owned()),
            (Some(Alone::Waits), _) => Some("esperando a máquina só para ele".to_owned()),
            (None, Some(to)) => Some(format!("cedendo a CPU a {to}")),
            (None, None) => None,
        }
    }
}

/// A stretch of time a build ran with a smaller share of the CPU.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    /// The job of the build it gave the CPU to.
    pub job: String,
    /// And its number.
    pub number: u64,
    /// When it began, in milliseconds since 1970.
    pub from_ms: i64,
    /// When it ended.
    pub to_ms: i64,
}

/// What a build gave of the CPU to builds of higher priority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Yielded {
    /// All of it, in milliseconds.
    pub total_ms: i64,
    /// Each stretch, the first first.
    pub periods: Vec<Period>,
    /// How its share went down: `cpu.weight 100 → 10`.
    #[serde(default)]
    pub how: String,
}

impl Yielded {
    /// The `periods`, with their sum.
    pub fn new(periods: Vec<Period>, how: String) -> Self {
        let total_ms = periods.iter().map(|period| (period.to_ms - period.from_ms).max(0)).sum();
        Self { total_ms, periods, how }
    }

    /// `cedeu a CPU por 42 s a recordarfotos/play #2186`.
    pub fn words(&self) -> String {
        let mut to: Vec<String> = Vec::new();
        for period in &self.periods {
            let name = format!("{} #{}", period.job, period.number);
            if !to.contains(&name) {
                to.push(name);
            }
        }
        let to = match to.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} e {last}", rest.join(", ")),
            _ => to.join(""),
        };
        format!("cedeu a CPU por {} a {to}", span_words(self.total_ms))
    }

    /// It as the attachment of the build, of kind [`KIND`].
    pub fn attachment(&self) -> Option<Attachment> {
        let bytes = serde_json::to_vec_pretty(self).ok()?;
        Some(
            Attachment::new(KIND, "cedeu.json", "application/json", bytes)
                .summary(json!({ "words": self.words(), "total_ms": self.total_ms })),
        )
    }
}

/// `42 s`, `3 min 05 s`, `1h02min`.
fn span_words(ms: i64) -> String {
    let seconds = (ms.max(0) + 500) / 1000;
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min {:02} s", seconds / 60, seconds % 60),
        _ => format!("{}h{:02}min", seconds / 3600, seconds % 3600 / 60),
    }
}

fn wall_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(now.as_millis()).unwrap_or(i64::MAX)
}

/// A build that gives the CPU now.
struct Giving {
    /// The build it gives it to.
    to: (String, u64),
    from_ms: i64,
    since: Instant,
    /// What to undo; `None` when its share could not be lowered here.
    lowered: Option<Lowered>,
}

/// A build that runs on this machine.
struct Entry {
    run: String,
    job: String,
    number: u64,
    priority: i32,
    mode: Yield,
    sweep: Arc<Sweep>,
    log: Arc<dyn BuildLog>,
    giving: Option<Giving>,
    periods: Vec<Period>,
    how: String,
    /// Since when its share is down, through every build it gave to in a row.
    low_since: Option<Instant>,
    /// It gave for as long as it may: until then it keeps its whole share.
    rests_until: Option<Instant>,
    /// How a stage of it has the machine alone, and since when it asks.
    alone: Option<(Alone, Instant)>,
}

impl Entry {
    fn alone(&self) -> Option<Alone> {
        self.alone.map(|(how, _)| how)
    }

    fn name(&self) -> String {
        format!("{} #{}", self.job, self.number)
    }

    /// Whether it gave for `most` in a row: its share comes back with the urgent build still beside
    /// it, and stays for as long again.
    fn rest_past(&mut self, most: Duration) {
        if self.low_since.is_none_or(|since| since.elapsed() < most) {
            return;
        }
        if let Some(giving) = self.giving.take() {
            self.close(giving, Some(BackFor::Rest(most)));
        }
        self.rests_until = Some(Instant::now() + most);
    }

    /// Gives the CPU to the build `above`, or takes it back when there is none.
    fn turn_to(&mut self, above: Option<(String, u64)>) {
        let above = above.filter(|_| self.rests_until.is_none_or(|until| Instant::now() >= until));
        match (self.giving.take(), above) {
            (None, None) => {}
            (None, Some(to)) => self.give(to),
            (Some(giving), Some(to)) if giving.to == to => self.giving = Some(giving),
            // Another took the place of the one that ended: the share stays down.
            (Some(giving), Some(to)) => {
                let lowered = self.close(giving, None);
                self.giving = Some(Giving { to, from_ms: wall_ms(), since: Instant::now(), lowered });
            }
            (Some(giving), None) => {
                self.close(giving, Some(BackFor::Ended));
            }
        }
    }

    fn give(&mut self, to: (String, u64)) {
        let name = format!("{} #{}", to.0, to.1);
        let lowered = match self.sweep.kin().lower() {
            Ok(lowered) => {
                self.how = lowered.words();
                self.log.line(
                    "",
                    &format!(
                        "cedendo a CPU a {name}, de prioridade maior ({}); volta quando ele terminar",
                        self.how
                    ),
                );
                self.low_since.get_or_insert_with(Instant::now);
                Some(lowered)
            }
            Err(_) => {
                self.log.line(
                    "",
                    &format!("{name}, de prioridade maior, roda ao lado; a parte deste build na CPU não baixou: {NO_WAY}"),
                );
                None
            }
        };
        self.giving = Some(Giving { to, from_ms: wall_ms(), since: Instant::now(), lowered });
    }

    /// Ends the period of `giving`, giving the share back when `back` says why; what is still to undo.
    fn close(&mut self, giving: Giving, back: Option<BackFor>) -> Option<Lowered> {
        let lowered = giving.lowered?;
        let spent = i64::try_from(giving.since.elapsed().as_millis()).unwrap_or(i64::MAX);
        self.periods.push(Period {
            job: giving.to.0.clone(),
            number: giving.to.1,
            from_ms: giving.from_ms,
            to_ms: giving.from_ms.saturating_add(spent),
        });
        let Some(back) = back else { return Some(lowered) };
        self.sweep.kin().raise(lowered);
        self.low_since = None;
        let rest = match back {
            BackFor::Ended => String::new(),
            BackFor::Rest(most) => format!(
                ", que segue ao lado; {} é o máximo cedendo, e a parte inteira fica por outro tanto",
                span_words(i64::try_from(most.as_millis()).unwrap_or(i64::MAX))
            ),
        };
        self.log.line(
            "",
            &format!(
                "CPU de volta: cedeu por {} a {} #{}{rest}",
                span_words(spent),
                giving.to.0,
                giving.to.1
            ),
        );
        None
    }
}

/// Why a build has its share back.
enum BackFor {
    /// The build it gave to ended.
    Ended,
    /// It gave for as long as it may, which is this.
    Rest(Duration),
}

/// Why the share of a build stays as it was on this system.
const NO_WAY: &str = if cfg!(target_os = "linux") {
    "o cgroup do build não tem cpu.weight, e este usuário não devolve um nice (LimitNICE=20 na unidade do serviço resolve)"
} else if cfg!(unix) {
    "este usuário não devolve a prioridade de um processo"
} else {
    "neste sistema isso espera os Job Objects (#1297)"
};

/// The builds that run on this machine, each with what it gives.
pub(crate) struct Table {
    entries: Mutex<Vec<Entry>>,
    /// The longest a build gives in a row: [`MAX_GIVING`] unless said.
    most: Mutex<Duration>,
}

impl Default for Table {
    fn default() -> Self {
        Self { entries: Mutex::default(), most: Mutex::new(MAX_GIVING) }
    }
}

impl std::fmt::Debug for Table {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Table").finish_non_exhaustive()
    }
}

/// What a build that begins says of itself.
pub(crate) struct Entering {
    pub(crate) run: String,
    pub(crate) job: String,
    pub(crate) number: u64,
    pub(crate) priority: i32,
    pub(crate) mode: Yield,
}

impl Table {
    /// The build `entering` runs here from now until its [`Turn`] is left.
    pub(crate) fn enter(
        self: &Arc<Self>,
        entering: Entering,
        sweep: Arc<Sweep>,
        log: Arc<dyn BuildLog>,
    ) -> Turn {
        let run = entering.run.clone();
        {
            let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
            entries.retain(|entry| entry.run != run);
            entries.push(Entry {
                run: entering.run,
                job: entering.job,
                number: entering.number,
                priority: entering.priority,
                mode: entering.mode,
                sweep,
                log,
                giving: None,
                periods: Vec::new(),
                how: String::new(),
                low_since: None,
                rests_until: None,
                alone: None,
            });
            settle(&mut entries);
        }
        let (stop, stopped) = channel::<()>();
        let (table, watched) = (self.clone(), run.clone());
        let again = std::thread::Builder::new().name("rpw-cede".to_owned()).spawn(move || {
            while stopped.recv_timeout(AGAIN) == Err(RecvTimeoutError::Timeout) {
                table.again(&watched);
            }
        });
        Turn { table: self.clone(), run, stop: Some(stop), again: again.ok() }
    }

    /// The processes the build of `run` started since it gave the CPU give it too.
    fn again(&self, run: &str) {
        let most = *self.most.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(entry) = entries.iter_mut().find(|entry| entry.run == run) else { return };
        entry.rest_past(most);
        if let Some(lowered) = entry.giving.as_mut().and_then(|giving| giving.lowered.as_mut())
            && !lowered.holds_by_itself()
        {
            entry.sweep.kin().lower_again(lowered);
        }
    }

    /// The build of `run` ends: its share comes back, and so does the share of who gave to it alone.
    fn leave(&self, run: &str) -> Option<Yielded> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let at = entries.iter().position(|entry| entry.run == run)?;
        let mut entry = entries.remove(at);
        if let Some(giving) = entry.giving.take() {
            entry.close(giving, Some(BackFor::Ended));
        }
        settle(&mut entries);
        (!entry.periods.is_empty()).then(|| Yielded::new(entry.periods, entry.how))
    }

    /// How each build shares the machine, by run, for the ones with something to say.
    pub(crate) fn sharing(&self) -> BTreeMap<String, Sharing> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let said = entries.iter().filter_map(|entry| {
            let giving = entry.giving.as_ref().filter(|giving| giving.lowered.is_some());
            let sharing = Sharing {
                gives_to: giving.map(|giving| format!("{} #{}", giving.to.0, giving.to.1)),
                alone: entry.alone(),
            };
            (sharing != Sharing::default()).then(|| (entry.run.clone(), sharing))
        });
        said.collect()
    }

    /// Asks for the machine for the build of `run` alone: `Ok` when it has it, from now on, and who
    /// it waits for when it does not yet. The ones that wait for the same run nothing: the first
    /// that asked goes, and never one while another has it.
    fn ask_alone(&self, run: &str) -> Result<(), Vec<String>> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(at) = entries.iter().position(|entry| entry.run == run) else { return Ok(()) };
        let (_, since) = *entries[at].alone.get_or_insert_with(|| (Alone::Waits, Instant::now()));
        let ahead: Vec<String> = entries
            .iter()
            .enumerate()
            .filter(|(other, entry)| match entry.alone {
                _ if *other == at => false,
                Some((Alone::Waits, asked)) => (asked, *other) < (since, at),
                Some((Alone::Has, _)) | None => true,
            })
            .map(|(_, entry)| entry.name())
            .collect();
        if ahead.is_empty() {
            entries[at].alone = Some((Alone::Has, since));
        }
        settle(&mut entries);
        if ahead.is_empty() { Ok(()) } else { Err(ahead) }
    }

    /// The build of `run` shares the machine again; whether it had it alone.
    fn share(&self, run: &str) -> bool {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(entry) = entries.iter_mut().find(|entry| entry.run == run) else { return false };
        let had = entry.alone.take().is_some_and(|(how, _)| how == Alone::Has);
        settle(&mut entries);
        had
    }

    /// The longest a build gives the CPU in a row from now on, in the place of [`MAX_GIVING`].
    pub(crate) fn set_most(&self, most: Duration) {
        *self.most.lock().unwrap_or_else(PoisonError::into_inner) = most;
    }

    /// Who gives the CPU now and to whom, as `(job, number, to)`: for tests and for who shows it.
    pub(crate) fn giving(&self) -> Vec<(String, u64, String)> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let giving = entries.iter().filter_map(|entry| {
            let giving = entry.giving.as_ref().filter(|giving| giving.lowered.is_some())?;
            Some((entry.job.clone(), entry.number, format!("{} #{}", giving.to.0, giving.to.1)))
        });
        giving.collect()
    }
}

/// Each build that yields gives the CPU to the one of highest priority above it, if any. One that
/// waits for the machine alone uses no CPU: nobody gives it any, and it has none to give.
fn settle(entries: &mut [Entry]) {
    let above: Vec<Option<(String, u64)>> = entries
        .iter()
        .map(|entry| {
            let runs = |other: &&Entry| other.alone() != Some(Alone::Waits);
            let higher = entries.iter().filter(runs).filter(|other| other.priority > entry.priority);
            let top = higher.max_by_key(|other| other.priority)?;
            (entry.mode == Yield::Yes && entry.alone.is_none()).then(|| (top.job.clone(), top.number))
        })
        .collect();
    for (entry, above) in entries.iter_mut().zip(above) {
        entry.turn_to(above);
    }
}

/// A build while it runs on this machine: left when it ends, however it ends.
pub(crate) struct Turn {
    table: Arc<Table>,
    run: String,
    stop: Option<Sender<()>>,
    again: Option<JoinHandle<()>>,
}

impl Turn {
    /// The build ended: what it gave of the CPU, when it gave any.
    pub(crate) fn leave(mut self) -> Option<Yielded> {
        self.end()
    }

    fn end(&mut self) -> Option<Yielded> {
        drop(self.stop.take()?);
        if let Some(again) = self.again.take() {
            let _ = again.join();
        }
        self.table.leave(&self.run)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.end();
    }
}

/// The step [`ALONE`]: waits for the machine to be of its build alone, and keeps it so until
/// [`SharedStep`]. See the [module](self).
pub(crate) struct AloneStep(pub(crate) Arc<Table>);

impl NodeKind for AloneStep {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new(ALONE, 1).title("Máquina só para o estágio").input("main").output("main")
    }

    /// What a worker that died had is gone with it: asking again is right.
    fn reconcile(&self, _: &NodeContext<'_>) -> Reconciled {
        Reconciled::NotDone
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let build = BuildScope::of(cx)?;
        let (step, run) = (&cx.node().id, build.context().run.clone());
        let mut said = Vec::new();
        while let Err(ahead) = self.0.ask_alone(&run) {
            if ahead != said {
                build.log(
                    step,
                    &format!("esperando a máquina só para este estágio, com {}", ahead.join(", ")),
                );
                said = ahead;
            }
            if let Err(stopped) = cx.sleep(LOOK_EVERY_MS) {
                self.0.share(&run);
                return Err(stopped);
            }
        }
        build.log(step, "a máquina é só deste estágio até ele terminar");
        Ok(BuildScope::pass_on(cx))
    }
}

/// The step [`SHARED`]: the machine is of every build again.
pub(crate) struct SharedStep(pub(crate) Arc<Table>);

impl NodeKind for SharedStep {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new(SHARED, 1).title("Volta a dividir a máquina").input("main").output("main")
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let build = BuildScope::of(cx)?;
        if self.0.share(&build.context().run) {
            build.log(&cx.node().id, "o estágio terminou: a máquina volta a ser dividida");
        }
        Ok(BuildScope::pass_on(cx))
    }
}

/// Lets the builds of this process have a weight of CPU of their own, where the system has cgroups
/// (see [`ravenrs_process::Cgroup::enable_weights`]); what to say when it could not. What a server or
/// an agent does once, as it starts.
pub fn prepare() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    ravenrs_process::Cgroup::enable_weights().err().map(|why| {
        format!(
            "sem peso de CPU por build ({why}): um build que cede a CPU cede pela prioridade dos processos"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_given_reads_as_people_say_it() {
        let period =
            |job: &str, number, from_ms, to_ms| Period { job: job.to_owned(), number, from_ms, to_ms };
        let one = Yielded::new(vec![period("recordarfotos/play", 2186, 1000, 43_000)], String::new());
        assert_eq!(one.total_ms, 42_000);
        assert_eq!(one.words(), "cedeu a CPU por 42 s a recordarfotos/play #2186");
        let more = Yielded::new(
            vec![
                period("a", 1, 0, 60_000),
                period("a", 1, 70_000, 135_000),
                period("b", 2, 200_000, 4_000_000),
            ],
            String::new(),
        );
        assert_eq!(more.words(), "cedeu a CPU por 1h05min a a #1 e b #2");
        assert_eq!(span_words(185_000), "3 min 05 s");
        let kept = one.attachment().expect("an attachment");
        assert_eq!(kept.kind, KIND);
    }
}
