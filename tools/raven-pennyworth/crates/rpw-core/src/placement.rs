//! Where each build runs (#1216): which machines can run it, when it would end on each of them, and
//! whether a build that waits in the queue goes to another one.
//!
//! Everything here is arithmetic over what the server already knows: it reads no database, asks no
//! agent and takes no lock. [`crate::agents`] feeds it every ten seconds with the queue, the
//! machines ([`Place`]) and what each job did before ([`History`]), and follows what comes out
//! ([`Placement`]): who may take the build, and the explanation kept with it.
//!
//! - **What a build needs** ([`Requirement`]) are tags a machine has or has not. The pipeline says
//!   them (`requires`), or they follow from what its steps do ([`deduce`]): `xcodebuild` needs
//!   `os:macos`, a parameter with a path needs the machine where the path is.
//! - **When it would end** ([`estimate`]): the wait for an executor there, the preparation, and how
//!   long the job takes there, made longer by a busy CPU and a short memory.
//! - **Where it goes** ([`Placement::settle`]): the machine where it ends first, unless the gain is
//!   small, the job says otherwise ([`Wants`]) or whoever asked for the build said where.

use std::collections::{BTreeMap, BTreeSet};

use rpw_plugin_api::CiError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::machines::{Machine, decimal, span};

/// What a build of no known duration is taken to last: ten minutes.
pub const UNKNOWN_MS: u64 = 10 * 60_000;

/// What a machine busy with something that is not a build is taken to stay so.
const BUSY_MS: u64 = 5 * 60_000;

/// How long after a move a build is looked at again.
const SETTLE_MS: i64 = 60_000;

/// How many of the last builds of a job that passed count for how long it takes.
const SAMPLE: usize = 10;

/// How much better a machine the job prefers looks.
const PREFERS: f64 = 0.15;

/// How much later a build may end on a less loaded machine, with the strategy `spread`.
const SPREAD: f64 = 1.25;

/// The most a busy CPU and a short memory make a build slower.
const SLOWEST: f64 = 4.0;

/// How much more memory than its highest use a build needs to find free.
const MEMORY_ROOM: f64 = 1.2;

/// What the server does with what it works out (`rpw servir --redistribute`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Nothing: a build goes to the least loaded of the machines that can take it.
    Off,
    /// Works out where each build would end first and says so, and moves none.
    #[default]
    Suggest,
    /// Sends each build there.
    Act,
}

impl Mode {
    /// `off`, `suggest` or `act`.
    pub fn parse(text: &str) -> Result<Self, CiError> {
        match text {
            "off" => Ok(Self::Off),
            "suggest" => Ok(Self::Suggest),
            "act" => Ok(Self::Act),
            _ => Err(CiError::settings("redistribute", format!("{text:?}: use off, suggest ou act"))),
        }
    }

    /// Its word, as [`parse`](Self::parse) reads it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Suggest => "suggest",
            Self::Act => "act",
        }
    }
}

/// How a job wants its builds placed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Strategy {
    /// Where it ends first.
    #[default]
    Fastest,
    /// On the machine it was asked on, unless it waits longer than `max_wait`.
    LocalFirst,
    /// On the least loaded machine, even when it ends a little later.
    Spread,
    /// Where it is: it never moves.
    Stay,
}

impl Strategy {
    /// `fastest`, `local-first`, `spread` or `stay`.
    pub fn parse(text: &str) -> Result<Self, CiError> {
        match text {
            "fastest" => Ok(Self::Fastest),
            "local-first" => Ok(Self::LocalFirst),
            "spread" => Ok(Self::Spread),
            "stay" => Ok(Self::Stay),
            _ => Err(CiError::settings(
                "placement",
                format!("{text:?}: use fastest, local-first, spread ou stay"),
            )),
        }
    }

    /// Its word, as [`parse`](Self::parse) reads it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Fastest => "fastest",
            Self::LocalFirst => "local-first",
            Self::Spread => "spread",
            Self::Stay => "stay",
        }
    }
}

/// How much each part of the estimate weighs: 1 as it is worked out, 0 not at all.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weights {
    /// How much slower a build gets where its memory barely fits.
    pub memory: f64,
    /// How much slower it gets where the CPU is busy.
    pub cpu: f64,
    /// How much sooner it ends where its caches are warm.
    pub warm: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self { memory: 1.0, cpu: 1.0, warm: 1.0 }
    }
}

/// What a job says about where its builds run, as the pipeline has it in `agent` and `[placement]`.
/// The durations are in milliseconds here: the format read them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wants {
    /// The tags the machine must have. `None` when the job says nothing: then they are deduced.
    pub requires: Option<Vec<String>>,
    /// The tags that make a machine look better.
    pub prefers: Vec<String>,
    /// The tags of the machines to take only when there is no other.
    pub avoid: Vec<String>,
    /// The build stays on the machine it was first given.
    pub pin: bool,
    /// Whether its builds may be moved at all.
    pub redistribute: bool,
    /// How it wants them placed.
    pub strategy: Strategy,
    /// The least part of the time a move must save: 0.2 is 20%.
    pub min_gain: f64,
    /// The least time a move must save.
    pub min_gain_ms: u64,
    /// The most times a build moves.
    pub max_moves: u32,
    /// How long a build waits before it goes to a machine where it ends later but starts sooner.
    pub max_wait_ms: Option<u64>,
    /// How much each part of the estimate weighs.
    pub weights: Weights,
    /// The script of the job that chooses among the machines.
    pub decide: Option<String>,
}

impl Default for Wants {
    fn default() -> Self {
        Self {
            requires: None,
            prefers: Vec::new(),
            avoid: Vec::new(),
            pin: false,
            redistribute: true,
            strategy: Strategy::Fastest,
            min_gain: 0.2,
            min_gain_ms: 60_000,
            max_moves: 2,
            max_wait_ms: None,
            weights: Weights::default(),
            decide: None,
        }
    }
}

/// How long a build of `local-first` waits where it was asked, when the job does not say.
const LOCAL_WAIT_MS: u64 = 5 * 60_000;

impl Wants {
    /// What `settings`, the table `agent` of a pipeline, says: `label = "x"` is `requires = ["x"]`,
    /// and its `placement` is the table of that name.
    pub fn of(settings: &Value) -> Result<Self, CiError> {
        let mut table = settings.as_object().cloned().unwrap_or_default();
        if let Some(Value::Object(placement)) = table.remove("placement") {
            table.extend(placement);
        }
        let label = table.remove("label").and_then(|l| l.as_str().map(str::to_owned));
        table.retain(|_, value| !value.is_null());
        let mut wants: Self = serde_json::from_value(Value::Object(table))
            .map_err(|e| CiError::settings("agent", e.to_string()))?;
        if let Some(label) = label.filter(|l| !l.is_empty()) {
            let requires = wants.requires.get_or_insert_default();
            if !requires.contains(&label) {
                requires.insert(0, label);
            }
        }
        wants.check()?;
        Ok(wants)
    }

    fn check(&self) -> Result<(), CiError> {
        let wrong = |field: &str, why: &str| Err(CiError::settings(field, why.to_owned()));
        if !(0.0..1.0).contains(&self.min_gain) {
            return wrong("placement.min_gain", "use de 0% a 99%");
        }
        let weights = [self.weights.memory, self.weights.cpu, self.weights.warm];
        if weights.iter().any(|w| !(0.0..=10.0).contains(w)) {
            return wrong("placement.weights", "cada peso vai de 0 a 10");
        }
        Ok(())
    }

    /// How long it waits in the queue before any machine that starts sooner does.
    fn patience_ms(&self) -> Option<u64> {
        match self.strategy {
            Strategy::LocalFirst => Some(self.max_wait_ms.unwrap_or(LOCAL_WAIT_MS)),
            _ => self.max_wait_ms,
        }
    }
}

/// What whoever asked for a build said about where it runs (`rpw rodar --on`, `--placement`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// The one machine it may run on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Who sent it there while it waited, when it was not asked with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// How to place it, over what the job says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Strategy>,
}

// ----- What a build needs -----

/// Something the machine of a build must have.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirement {
    /// The tag: `os:macos`, `tool:cargo`, `path:/Users/alex/Projects/app`, a label.
    pub tag: String,
    /// What it follows from, when the pipeline does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deduced: Option<String>,
}

impl Requirement {
    /// What the pipeline says it needs.
    pub fn said(tag: &str) -> Self {
        Self { tag: tag.to_owned(), deduced: None }
    }

    /// What follows from `from`.
    pub fn deduced(tag: impl Into<String>, from: impl Into<String>) -> Self {
        Self { tag: tag.into(), deduced: Some(from.into()) }
    }

    /// Whether it is about a path that is on one machine.
    pub fn path(&self) -> Option<&str> {
        self.tag.strip_prefix(PATH_TAG)
    }

    /// Whether a machine with none of it is out even when no known machine has it: a path, or an
    /// operating system, or what the pipeline itself says. The tools and the plugins that were
    /// deduced are dropped instead when nobody has them.
    fn strict(&self) -> bool {
        self.deduced.is_none() || self.tag.starts_with("os:")
    }

    /// How it is said: `os:macos (deduzido de xcodebuild)`.
    pub fn words(&self) -> String {
        match &self.deduced {
            Some(from) => format!("{} (deduzido de {from})", self.tag),
            None => self.tag.clone(),
        }
    }

    /// Why a machine without it is out: `sem tool:cargo`, `não tem /Users/alex/app`.
    fn missing(&self) -> String {
        match self.path() {
            Some(path) => format!("não tem {path}"),
            None if self.deduced.is_some() => format!("sem {} (deduzido)", self.tag),
            None => format!("sem {}", self.tag),
        }
    }
}

/// How the tag of a path starts: `path:/Users/alex/app`.
pub const PATH_TAG: &str = "path:";

/// A step of a pipeline, as [`deduce`] reads it.
#[derive(Clone, Copy, Debug)]
pub struct Step<'a> {
    /// The plugin that has its kind.
    pub plugin: &'a str,
    /// What it was given.
    pub parameters: &'a Map<String, Value>,
}

/// The commands only macOS has.
const MAC_ONLY: [&str; 4] = ["xcodebuild", "xcrun", "simctl", "pod"];

/// What `steps` need of a machine, from what they do: `xcodebuild` needs `os:macos`, `docker` needs
/// `tool:docker`, and a step of a plugin needs `plugin:<id>`.
pub fn deduce<'a>(steps: impl IntoIterator<Item = Step<'a>>) -> Vec<Requirement> {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    let mut add = |tag: String, from: &str| {
        found.entry(tag).or_insert_with(|| from.to_owned());
    };
    for step in steps {
        if !step.plugin.is_empty() {
            add(format!("plugin:{}", step.plugin), "um passo do plugin");
        }
        // The script of a step in a container runs in the image, not on the machine.
        let contained =
            step.plugin == "docker" || step.parameters.get("container").is_some_and(|c| !c.is_null());
        if contained {
            add("tool:docker".to_owned(), "um passo em contêiner");
            continue;
        }
        if step.plugin == "cargo" {
            add("tool:cargo".to_owned(), "um passo do cargo");
        }
        let Some(script) = step.parameters.get("script").and_then(Value::as_str) else { continue };
        for command in commands(script) {
            if MAC_ONLY.contains(&command.as_str()) {
                add("os:macos".to_owned(), &command);
            } else if command == "docker" {
                add("tool:docker".to_owned(), "docker");
            }
        }
    }
    found.into_iter().map(|(tag, from)| Requirement::deduced(tag, from)).collect()
}

/// Whether `text` is a path that means something on one machine only: `/srv/app`, `~/app`,
/// `C:\app`.
pub fn is_local_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    match bytes {
        [b'/', next, ..] => *next != b'/' && !text.contains('\n'),
        [b'~', b'/', _, ..] => !text.contains('\n'),
        [drive, b':', b'\\' | b'/', _, ..] => drive.is_ascii_alphabetic(),
        _ => false,
    }
}

/// The programs `script` runs, by the name in the place of a command: what is in a string, in a
/// comment or after another command's name is no command.
pub fn commands(script: &str) -> BTreeSet<String> {
    Commands::default().read(script)
}

#[derive(Default)]
struct Commands {
    found: BTreeSet<String>,
    word: String,
    /// The word is where a command goes.
    first: bool,
    /// Where a `$(` in a string came from, so its end gives the string back.
    outer: Vec<bool>,
}

impl Commands {
    fn read(mut self, script: &str) -> BTreeSet<String> {
        self.first = true;
        let mut quoted = false;
        let mut chars = script.chars().peekable();
        while let Some(c) = chars.next() {
            if quoted {
                match c {
                    '"' => quoted = false,
                    '\\' => {
                        chars.next();
                        self.word.push('_');
                    }
                    '$' if chars.peek() == Some(&'(') => {
                        chars.next();
                        self.outer.push(true);
                        self.word.clear();
                        self.first = true;
                        quoted = false;
                    }
                    other => self.word.push(other),
                }
                continue;
            }
            match c {
                '\'' => {
                    self.word.push('_');
                    for inner in chars.by_ref() {
                        if inner == '\'' {
                            break;
                        }
                        self.word.push(inner);
                    }
                }
                '"' => {
                    self.word.push('_');
                    quoted = true;
                }
                '\\' if chars.peek() == Some(&'\n') => {
                    chars.next();
                }
                '#' if self.word.is_empty() => {
                    for inner in chars.by_ref() {
                        if inner == '\n' {
                            break;
                        }
                    }
                    self.start();
                }
                '$' if chars.peek() == Some(&'(') => {
                    chars.next();
                    self.outer.push(false);
                    self.start();
                }
                ')' => {
                    self.end();
                    // After `$(…)` the words of the command outside go on.
                    self.first = false;
                    quoted = self.outer.pop().unwrap_or(false);
                }
                ';' | '&' | '|' | '(' | '`' | '\n' => self.start(),
                c if c.is_whitespace() => self.end(),
                other => self.word.push(other),
            }
        }
        self.end();
        self.found
    }

    /// A new command starts here.
    fn start(&mut self) {
        self.end();
        self.first = true;
    }

    /// The word ended.
    fn end(&mut self) {
        let word = std::mem::take(&mut self.word);
        if word.is_empty() || !self.first {
            return;
        }
        // What comes before the command: `FOO=bar cmd`, `then cmd`, `sudo -E cmd`.
        const BEFORE: [&str; 15] = [
            "then",
            "do",
            "else",
            "elif",
            "if",
            "while",
            "until",
            "!",
            "time",
            "{",
            "sudo",
            "env",
            "exec",
            "nohup",
            "caffeinate",
        ];
        let assigns = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
        if assigns || word.starts_with('-') || BEFORE.contains(&word.as_str()) {
            return;
        }
        self.first = false;
        self.found.insert(word.rsplit('/').next().unwrap_or(&word).to_owned());
    }
}

// ----- What a job did before -----

/// A build of the job that ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PastRun {
    /// Where it ran.
    pub machine: String,
    /// Whether it passed: one that failed says nothing of how long the job takes.
    pub passed: bool,
    /// How long it took once its first step started.
    pub steps_ms: u64,
    /// How long from taking it to its first step.
    pub prep_ms: u64,
    /// Whether the machine's caches were warm.
    pub warm: bool,
    /// The most memory it held, in bytes.
    pub rss_peak: Option<u64>,
    /// How much CPU it used on average: 100 is one core.
    pub cpu_pct: Option<f64>,
    /// How much its folder took at the end, in bytes.
    pub disk_bytes: Option<u64>,
}

/// What a job did before, the newest build first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// The last builds whose machine is known.
    pub runs: Vec<PastRun>,
    /// How long its builds take on average, whatever the machine.
    pub mean_ms: Option<u64>,
}

impl History {
    fn passed(&self) -> impl Iterator<Item = &PastRun> {
        self.runs.iter().filter(|run| run.passed)
    }

    /// The memory its builds need to find free: the 95th percentile of their peaks, and some room.
    pub fn memory_needed(&self) -> Option<u64> {
        let peaks: Vec<u64> = self.runs.iter().filter_map(|run| run.rss_peak).collect();
        Some((percentile(&peaks, 0.95)? as f64 * MEMORY_ROOM) as u64)
    }

    fn cores_needed(&self) -> Option<f64> {
        let used: Vec<f64> = self.passed().filter_map(|run| run.cpu_pct).take(SAMPLE).collect();
        (!used.is_empty()).then(|| used.iter().sum::<f64>() / used.len() as f64 / 100.0)
    }

    fn disk_needed(&self) -> Option<u64> {
        self.runs.iter().find_map(|run| run.disk_bytes)
    }

    /// How much sooner it ends with warm caches than without.
    fn warm_saves(&self) -> u64 {
        let of = |warm: bool| -> Vec<u64> {
            self.passed().filter(|r| r.warm == warm).take(SAMPLE).map(|r| r.prep_ms + r.steps_ms).collect()
        };
        match (percentile(&of(false), 0.5), percentile(&of(true), 0.5)) {
            (Some(cold), Some(warm)) => cold.saturating_sub(warm),
            _ => 0,
        }
    }
}

/// The value under which `part` of `values` are, between the two closest ones.
pub fn percentile(values: &[u64], part: f64) -> Option<u64> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let last = sorted.len().checked_sub(1)?;
    let at = part.clamp(0.0, 1.0) * last as f64;
    let (low, high) = (sorted[at.floor() as usize] as f64, sorted[at.ceil() as usize] as f64);
    Some((low + (high - low) * at.fract()).round() as u64)
}

// ----- The machines -----

/// A build a machine has to end before another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ahead {
    /// Which: `appogi/ios-simulador #2`.
    pub build: String,
    /// How long it still takes.
    pub left_ms: u64,
}

/// A machine a build may go to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    /// Its name.
    pub name: String,
    /// What it has: its labels, `os:`, `arch:`, `tool:`, `plugin:`, `host:` and `path:`.
    pub tags: BTreeSet<String>,
    /// How many builds it runs at once.
    pub executors: u32,
    /// What it runs now.
    pub running: Vec<Ahead>,
    /// What waits for it, in the order of the queue.
    pub waiting: Vec<Ahead>,
    /// How busy it is.
    pub machine: Option<Machine>,
    /// How fast its CPU is, as [`crate::capabilities`] measures it.
    pub speed: Option<f64>,
    /// The free room on its disk, in bytes.
    pub disk_free: Option<u64>,
    /// The free room it keeps: with less, it takes no build.
    pub disk_min: u64,
    /// Its caches for builds are warm.
    pub warm: bool,
    /// It takes no build now for being over its load or short of memory.
    pub busy: bool,
    /// The load for each CPU over which it takes none.
    pub max_load: Option<f64>,
    /// Why no build is sent to it: it is paused, it is leaving.
    pub barred: Option<String>,
    /// Its estimates have been off: it is only suggested, with how far off they were.
    pub off_by: Option<f64>,
}

impl Place {
    fn has(&self, tags: &[String]) -> bool {
        tags.iter().any(|tag| self.tags.contains(tag))
    }

    /// When it has an executor free, and the build that frees it.
    fn wait(&self) -> (u64, Option<String>) {
        let mut slots: Vec<(u64, Option<String>)> = vec![(0, None); self.executors.max(1) as usize];
        let mut running: Vec<&Ahead> = self.running.iter().collect();
        running.sort_by_key(|ahead| ahead.left_ms);
        let first_to_end = running.first().map(|ahead| (ahead.left_ms, Some(ahead.build.clone())));
        for ahead in running {
            if let Some(slot) = slots.iter_mut().min_by_key(|slot| slot.0) {
                *slot = (slot.0 + ahead.left_ms, Some(ahead.build.clone()));
            }
        }
        for ahead in &self.waiting {
            if let Some(slot) = slots.iter_mut().min_by_key(|slot| slot.0) {
                *slot = (slot.0 + ahead.left_ms, Some(ahead.build.clone()));
            }
        }
        let free = slots.into_iter().min_by_key(|slot| slot.0).unwrap_or((0, None));
        // A machine over its load takes nothing until something there ends, whatever its executors.
        let (until, what) = first_to_end.unwrap_or((BUSY_MS, None));
        if self.busy && free.0 < until { (until, what) } else { free }
    }
}

// ----- When it would end -----

/// What the estimate of how long a build takes comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    /// What the job did on this machine.
    Here,
    /// What it did on another, by how fast each CPU is.
    Elsewhere,
    /// The average of the job, whatever the machine.
    Average,
    /// Nothing: ten minutes.
    Unknown,
}

/// When a build would end on a machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    /// The machine.
    pub machine: String,
    /// In how long it ends.
    pub end_ms: u64,
    /// In how long, when it goes well (the 25th percentile).
    pub low_ms: u64,
    /// In how long, when it does not (the 75th).
    pub high_ms: u64,
    /// How much of it is waiting for an executor.
    pub wait_ms: u64,
    /// How much of it is getting ready.
    pub prep_ms: u64,
    /// How much of it is the steps.
    pub steps_ms: u64,
    /// The build whose end it waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<String>,
    /// What it comes from.
    pub basis: Basis,
    /// How busy the machine is, in words.
    pub load: String,
    /// Its load for each CPU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_per_cpu: Option<f64>,
    /// Its free memory, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mem_free_bytes: Option<u64>,
    /// Whether its caches are warm.
    #[serde(default)]
    pub warm: bool,
    /// Whether it has something the job prefers.
    #[serde(default)]
    pub preferred: bool,
    /// Whether the job would rather not use it.
    #[serde(default)]
    pub avoided: bool,
}

impl Estimate {
    /// How it compares: its end, better for a machine the job prefers.
    fn score(&self) -> f64 {
        self.end_ms as f64 * if self.preferred { 1.0 - PREFERS } else { 1.0 }
    }

    /// `~6 min (5–8)`, `~40 s`.
    pub fn end_words(&self) -> String {
        about(self.end_ms, self.low_ms, self.high_ms)
    }

    /// `~26 min (espera o appogi/ios-simulador #2, ~20 min, carga 4,6/CPU)`.
    pub fn words(&self) -> String {
        let mut why = Vec::new();
        if self.wait_ms > 0 {
            match &self.waits_for {
                Some(build) => why.push(format!("espera o {build}, ~{}", span(self.wait_ms))),
                None => why.push(format!("espera ~{}", span(self.wait_ms))),
            }
        }
        if self.wait_ms > 0 || self.load_per_cpu.is_some_and(|load| load > 1.0) {
            why.push(self.load.clone());
        }
        match self.basis {
            Basis::Unknown => why.push("sem histórico".to_owned()),
            Basis::Average => why.push("pela média do job".to_owned()),
            Basis::Here | Basis::Elsewhere => {}
        }
        let end = self.end_words();
        if why.is_empty() { end } else { format!("{end} ({})", why.join(", ")) }
    }
}

fn about(mid: u64, low: u64, high: u64) -> String {
    let unit = |ms: u64| if mid < 120_000 { ms / 1000 } else { (ms + 30_000) / 60_000 };
    let mid_words = match mid {
        ms if ms < 120_000 => format!("{} s", ms / 1000),
        ms if ms < 2 * 60 * 60_000 => format!("{} min", unit(ms)),
        ms => return format!("~{}h{:02}", ms / 3_600_000, ms % 3_600_000 / 60_000),
    };
    let (low, high) = (unit(low), unit(high));
    if low == high { format!("~{mid_words}") } else { format!("~{mid_words} ({low}–{high})") }
}

/// A machine a build cannot go to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discarded {
    /// The machine.
    pub machine: String,
    /// Why: `sem tool:cargo`, `memória: precisa ~5,2 GB, livre 1,1 GB`.
    pub why: String,
    /// It will never take the build: it has not what the build needs. Otherwise it is only so now.
    #[serde(default)]
    pub never: bool,
}

/// Why a build cannot go to `place` for what it needs, or `None`.
pub fn lacks(needs: &[Requirement], place: &Place) -> Option<String> {
    let missing: Vec<String> =
        needs.iter().filter(|need| !place.tags.contains(&need.tag)).map(Requirement::missing).collect();
    (!missing.is_empty()).then(|| missing.join(", "))
}

/// `needs` without what was deduced and nobody in `places` has: a tool the servers do not look
/// for, a plugin of an older agent. What was left out comes second.
pub fn known_needs(needs: Vec<Requirement>, places: &[Place]) -> (Vec<Requirement>, Vec<Requirement>) {
    needs.into_iter().partition(|need| need.strict() || places.iter().any(|p| p.tags.contains(&need.tag)))
}

/// When a build of a job with `history` would end on `place`, or why it cannot run there. `places`
/// are all the machines, for how fast this one is beside the others.
pub fn estimate(
    history: &History,
    needs: &[Requirement],
    place: &Place,
    places: &[Place],
    wants: &Wants,
) -> Result<Estimate, Discarded> {
    let out = |why: String, never: bool| Err(Discarded { machine: place.name.clone(), why, never });
    if let Some(why) = lacks(needs, place) {
        return out(why, true);
    }
    if let Some(why) = &place.barred {
        return out(why.clone(), false);
    }
    if place.executors == 0 {
        return out("sem executor".to_owned(), true);
    }
    let machine = place.machine.unwrap_or_default();
    let needed = history.memory_needed();
    // A build that fits no machine's whole memory would wait for ever: then its memory says nothing.
    let fits_somewhere = |needed: u64| {
        places.iter().any(|p| p.machine.and_then(|m| m.mem_total_bytes).is_none_or(|total| total >= needed))
    };
    if let (Some(needed), Some(free)) = (needed, machine.mem_free_bytes)
        && free < needed
        && fits_somewhere(needed)
    {
        return out(format!("memória: precisa ~{}, livre {}", gb(needed), gb(free)), false);
    }
    if let (Some(needed), Some(free)) = (history.disk_needed(), place.disk_free)
        && free < needed.saturating_add(place.disk_min)
    {
        let kept =
            if place.disk_min > 0 { format!(" e sobrar {}", gb(place.disk_min)) } else { String::new() };
        return out(format!("disco: precisa ~{}{kept}, livre {}", gb(needed), gb(free)), false);
    }
    let (wait_ms, waits_for) = place.wait();
    let lasts = Lasts::of(history, place, places);
    // Someone else's load is gone by the time a build that waits starts.
    let slow = if wait_ms == 0 { slowness(history, &machine, place.max_load, wants) } else { 1.0 };
    let tight = match (needed, machine.mem_free_bytes) {
        (Some(needed), Some(free)) if free > 0 => {
            1.0 + wants.weights.memory * (needed as f64 / free as f64 - 0.7).clamp(0.0, 0.3)
        }
        _ => 1.0,
    };
    let factor = (slow * tight).min(SLOWEST);
    let saved = if place.warm {
        (history.warm_saves() as f64 * lasts.cold_part * wants.weights.warm) as u64
    } else {
        0
    };
    let ends = |steps: u64| {
        let work = (steps as f64 * factor) as u64 + lasts.prep_ms;
        // Warm caches never make a build take less than a tenth of its time.
        wait_ms + work.saturating_sub(saved).max(work / 10)
    };
    Ok(Estimate {
        machine: place.name.clone(),
        end_ms: ends(lasts.mid_ms),
        low_ms: ends(lasts.low_ms),
        high_ms: ends(lasts.high_ms),
        wait_ms,
        prep_ms: lasts.prep_ms,
        steps_ms: lasts.mid_ms,
        waits_for,
        basis: lasts.basis,
        load: machine.load_words(),
        load_per_cpu: machine.load_per_cpu(),
        mem_free_bytes: machine.mem_free_bytes,
        warm: place.warm,
        preferred: place.has(&wants.prefers),
        avoided: place.has(&wants.avoid),
    })
}

/// How long the job takes on a machine, before its load.
struct Lasts {
    mid_ms: u64,
    low_ms: u64,
    high_ms: u64,
    prep_ms: u64,
    /// How many of the builds it comes from had cold caches, from 0 to 1.
    cold_part: f64,
    basis: Basis,
}

impl Lasts {
    fn of(history: &History, place: &Place, places: &[Place]) -> Self {
        let on = |machine: &str| -> Vec<&PastRun> {
            history.passed().filter(|run| run.machine == machine).take(SAMPLE).collect()
        };
        let here = on(&place.name);
        if !here.is_empty() {
            return Self::from_runs(&here, 1.0, Basis::Here);
        }
        // The other machine the job ran on the most, by how fast it is beside this one.
        let other = places
            .iter()
            .filter(|other| other.name != place.name)
            .map(|other| (on(&other.name), other))
            .filter(|(runs, _)| !runs.is_empty())
            .max_by_key(|(runs, _)| runs.len());
        if let Some((runs, other)) = other {
            let ratio = match (other.speed, place.speed) {
                (Some(there), Some(here)) if here > 0.0 && there > 0.0 => (there / here).clamp(0.1, 10.0),
                _ => 1.0,
            };
            return Self::from_runs(&runs, ratio, Basis::Elsewhere);
        }
        // A machine that is no longer here still tells how long the job takes.
        let gone: Vec<&PastRun> = history.passed().take(SAMPLE).collect();
        if !gone.is_empty() {
            return Self::from_runs(&gone, 1.0, Basis::Elsewhere);
        }
        let (ms, basis) = match history.mean_ms {
            Some(mean) if mean > 0 => (mean, Basis::Average),
            _ => (UNKNOWN_MS, Basis::Unknown),
        };
        Self { mid_ms: ms, low_ms: ms, high_ms: ms, prep_ms: 0, cold_part: 0.0, basis }
    }

    fn from_runs(runs: &[&PastRun], ratio: f64, basis: Basis) -> Self {
        let steps: Vec<u64> = runs.iter().map(|run| run.steps_ms).collect();
        let prep: Vec<u64> = runs.iter().map(|run| run.prep_ms).collect();
        let at = |part: f64| (percentile(&steps, part).unwrap_or(UNKNOWN_MS) as f64 * ratio) as u64;
        Self {
            mid_ms: at(0.5),
            low_ms: at(0.25),
            high_ms: at(0.75),
            prep_ms: percentile(&prep, 0.5).unwrap_or_default(),
            cold_part: runs.iter().filter(|run| !run.warm).count() as f64 / runs.len() as f64,
            basis,
        }
    }
}

/// How many times slower a build gets where the CPU is busy: by the cores it needs beside the free
/// ones, and by how far the machine is over its load.
fn slowness(history: &History, machine: &Machine, max_load: Option<f64>, wants: &Wants) -> f64 {
    let Some(load) = machine.load_per_cpu() else { return 1.0 };
    let mut factor = 1.0;
    if let (Some(need), Some(cpus)) = (history.cores_needed(), machine.cpus) {
        let free = (f64::from(cpus) * (1.0 - load)).max(0.25);
        // A job never uses more cores than there are, so it is not slower for wanting them.
        factor += wants.weights.cpu * (need.min(f64::from(cpus)) / free - 1.0).max(0.0);
    }
    if let Some(most) = max_load.filter(|most| *most > 0.0 && load > *most) {
        factor += wants.weights.cpu * (load / most - 1.0);
    }
    factor.min(SLOWEST)
}

/// `5,2 GB`.
fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / f64::from(1u32 << 30)).replace('.', ",")
}

// ----- Where it goes -----

/// What the server suggests for a build it does not move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    /// The machine where it would end first.
    pub machine: String,
    /// How much sooner.
    pub saves_ms: u64,
}

impl Suggestion {
    /// `sugestão: fedora, termina ~20 min antes`.
    pub fn words(&self) -> String {
        format!("sugestão: {}, termina ~{} antes", self.machine, span(self.saves_ms))
    }
}

/// What the script `decide` of a job answered.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    /// `{"machine": "fedora"}`.
    Machine {
        /// The machine it chose.
        machine: String,
    },
    /// `{"stay": true}`.
    Stay {
        /// Whether the build stays where it is.
        stay: bool,
    },
    /// `{"veto": ["win11"]}`.
    Veto {
        /// The machines it does not want.
        veto: Vec<String>,
    },
}

/// Where a build was sent until now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    /// The machine it goes to, once one was chosen for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// How many times it went to another.
    #[serde(default)]
    pub moves: u32,
    /// The machine it left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    /// When it may move again.
    #[serde(default)]
    pub next_ms: i64,
}

/// A build that waits, when it is looked at.
#[derive(Clone, Debug, Default)]
pub struct Waits<'a> {
    /// The machine it was asked on, or where its path is: it stays there unless moved. Without one,
    /// the first machine chosen is no move.
    pub origin: Option<&'a str>,
    /// How long it has waited.
    pub queued_ms: u64,
    /// Now.
    pub now_ms: i64,
    /// What whoever asked for it said.
    pub asked: Asked,
    /// What its script answered.
    pub answer: Option<&'a Answer>,
    /// It comes from an agent that went away in the middle of it: it is not moved.
    pub resumed: bool,
}

/// Where a build goes and why, as it is kept with it and told by the API.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlacementView {
    /// What the server was doing with what it worked out.
    pub mode: Mode,
    /// The machine it goes to, or went to; `None` when any of the candidates may take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Who decided: `padrão`, `job: local-first`, `gancho decide`, `pedido: --on fedora`.
    #[serde(default)]
    pub by: String,
    /// The build already went: this is what was known when it did.
    #[serde(default)]
    pub started: bool,
    /// When it would end on each machine that can run it, the soonest first.
    #[serde(default)]
    pub candidates: Vec<Estimate>,
    /// The machines that cannot, and why.
    #[serde(default)]
    pub discarded: Vec<Discarded>,
    /// The machine it would go to, when the server moves none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<Suggestion>,
    /// What it needs of a machine.
    #[serde(default)]
    pub requires: Vec<Requirement>,
    /// How many times it was moved.
    #[serde(default)]
    pub moves: u32,
    /// The machine it left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    /// What else there is to say: why it is not moved, what the script answered.
    #[serde(default)]
    pub notes: Vec<String>,
}

impl PlacementView {
    /// The estimate on the machine it goes to.
    pub fn chosen(&self) -> Option<&Estimate> {
        let machine = self.machine.as_deref()?;
        self.candidates.iter().find(|c| c.machine == machine)
    }

    /// The line `máquina:` of `rpw status`: `fedora, termina em ~6 min (5–8)`.
    pub fn line(&self) -> Option<String> {
        let machine = self.machine.as_deref()?;
        let mut text = machine.to_owned();
        if let Some(chosen) = self.chosen() {
            text.push_str(&format!(", termina em {}", chosen.end_words()));
        }
        if let Some(suggestion) = &self.suggestion {
            text.push_str(&format!(" ({})", suggestion.words()));
        }
        Some(text)
    }

    /// It all, a line for each machine, as at the start of the log of the build.
    pub fn words(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let chosen = self.chosen();
        if let Some(machine) = &self.machine {
            let verb = match (self.started, self.mode) {
                (true, _) => "foi para",
                (false, Mode::Act) => "vai para",
                (false, _) => "fica em",
            };
            let mut line = format!("{verb} {machine}");
            if let Some(chosen) = chosen {
                line.push_str(&format!(": termina em {}", chosen.words()));
            }
            if !self.by.is_empty() && self.by != BY_DEFAULT {
                line.push_str(&format!(" [{}]", self.by));
            }
            lines.push(line);
        }
        if let Some(from) = &self.moved_from {
            lines.push(format!("saiu de {from}"));
        }
        let others = self.candidates.iter().filter(|c| Some(&c.machine) != self.machine.as_ref());
        lines.extend(others.map(|c| format!("{}: {}", c.machine, c.words())));
        lines.extend(self.discarded.iter().map(|d| format!("{}: descartada, {}", d.machine, d.why)));
        lines.extend(self.suggestion.as_ref().map(Suggestion::words));
        lines.extend(self.notes.iter().cloned());
        lines
    }
}

const BY_DEFAULT: &str = "padrão";

impl Placement {
    /// Looks at a build again and says where it goes, with `candidates` and `discarded` from
    /// [`estimate`]: what comes back is kept as it is, and its `machine` is the only one that may
    /// take the build in the mode [`Mode::Act`]. `limited` are the machines whose estimates were
    /// off: a build is suggested to them and not moved.
    pub fn settle(
        &mut self,
        mode: Mode,
        wants: &Wants,
        waits: &Waits<'_>,
        mut candidates: Vec<Estimate>,
        discarded: Vec<Discarded>,
        limited: &BTreeSet<String>,
    ) -> PlacementView {
        candidates.sort_by(|a, b| a.score().total_cmp(&b.score()).then_with(|| a.machine.cmp(&b.machine)));
        let mut view = PlacementView { mode, discarded, ..PlacementView::default() };
        let choice = self.choose(wants, waits, &candidates, &mut view.notes);
        view.by = choice.by;
        let stays = match (mode, &choice.machine) {
            (Mode::Act, Some(machine)) if limited.contains(machine) && self.machine.is_some() => {
                view.notes.push(format!(
                    "a previsão de {machine} tem errado mais de 50%: o build não vai para lá sozinho"
                ));
                true
            }
            (Mode::Act, _) => false,
            _ => true,
        };
        // Who asked for one machine is always served: that is no redistribution.
        if stays && waits.asked.on.is_none() {
            let now = self.machine.clone().or_else(|| waits.origin.map(str::to_owned));
            view.suggestion = choice.machine.filter(|m| Some(m) != now.as_ref()).and_then(|machine| {
                let best = candidates.iter().find(|c| c.machine == machine)?;
                let against = match &now {
                    Some(now) => candidates.iter().find(|c| c.machine == *now),
                    None => candidates.iter().filter(|c| c.machine != machine).min_by_key(|c| c.end_ms),
                };
                let saves_ms = against?.end_ms.saturating_sub(best.end_ms);
                (saves_ms > 0).then_some(Suggestion { machine, saves_ms })
            });
            view.machine = now;
        } else {
            self.go(choice.machine, waits, &candidates);
            view.machine = self.machine.clone();
        }
        view.candidates = candidates;
        view.moves = self.moves;
        view.moved_from = self.moved_from.clone();
        view
    }

    /// Goes to `machine`, counting the move when the build was somewhere it still could run.
    fn go(&mut self, machine: Option<String>, waits: &Waits<'_>, candidates: &[Estimate]) {
        let from = self.machine.clone().or_else(|| waits.origin.map(str::to_owned));
        if let (Some(from), Some(to)) = (&from, &machine)
            && from != to
        {
            self.moved_from = Some(from.clone());
            // Its machine went away or cannot take it now: that is no move of the server's making.
            if candidates.iter().any(|c| c.machine == *from) {
                self.moves += 1;
                self.next_ms = waits.now_ms + SETTLE_MS;
            }
        }
        self.machine = machine.or(from);
    }

    fn choose(
        &self,
        wants: &Wants,
        waits: &Waits<'_>,
        candidates: &[Estimate],
        notes: &mut Vec<String>,
    ) -> Choice {
        let current = self.machine.as_deref().or(waits.origin);
        let stays = |by: String| Choice { machine: current.map(str::to_owned), by };
        if let Some(on) = &waits.asked.on {
            let by = match &waits.asked.by {
                Some(who) => format!("pedido: {who}"),
                None => format!("pedido: --on {on}"),
            };
            return Choice { machine: Some(on.clone()), by };
        }
        let strategy = waits.asked.placement.unwrap_or(wants.strategy);
        let by = match waits.asked.placement {
            Some(asked) => format!("pedido: --placement {}", asked.word()),
            None if strategy == Strategy::Fastest && wants.max_wait_ms.is_none() => BY_DEFAULT.to_owned(),
            None => format!("job: {}", strategy.word()),
        };
        let here = current.and_then(|current| candidates.iter().find(|c| c.machine == current));
        if waits.resumed {
            notes.push("o agente deste build caiu: ele espera a máquina dele e não muda".to_owned());
            return stays(by);
        }
        if wants.pin && self.machine.is_some() || wants.pin && waits.origin.is_some() {
            return stays("job: pin".to_owned());
        }
        if strategy == Strategy::Stay || !wants.redistribute {
            // Only where the build cannot run at all is there something else to choose.
            if here.is_some() || current.is_some() {
                return stays(if wants.redistribute { by } else { "job: redistribute = false".to_owned() });
            }
        }
        let mut open: Vec<&Estimate> = candidates.iter().collect();
        if let Some(Answer::Veto { veto }) = waits.answer {
            let left: Vec<&Estimate> = open.iter().copied().filter(|c| !veto.contains(&c.machine)).collect();
            if left.is_empty() {
                notes.push("o gancho decide recusou todas as máquinas: vale a decisão padrão".to_owned());
            } else {
                open = left;
            }
        }
        if open.iter().any(|c| !c.avoided) {
            // The one it is on stays to compare with, so a build only leaves it for a gain.
            open.retain(|c| !c.avoided || Some(c.machine.as_str()) == current);
        }
        let may_move = self.moves < wants.max_moves && waits.now_ms >= self.next_ms;
        match waits.answer {
            Some(Answer::Stay { stay: true }) => return stays(BY_HOOK.to_owned()),
            Some(Answer::Machine { machine }) => {
                if candidates.iter().any(|c| c.machine == *machine) {
                    return if may_move || here.is_none() || current == Some(machine) {
                        Choice { machine: Some(machine.clone()), by: BY_HOOK.to_owned() }
                    } else {
                        stays(BY_HOOK.to_owned())
                    };
                }
                notes.push(format!(
                    "o gancho decide pediu {machine}, que não é candidata: vale a decisão padrão"
                ));
            }
            _ => {}
        }
        let by = match waits.answer {
            Some(Answer::Veto { .. }) => BY_HOOK.to_owned(),
            _ => by,
        };
        let Some(best) = best_of(strategy, &open) else { return stays(by) };
        // Where it is, it cannot run now: it goes to the best, and that counts as no move.
        let Some(here) = here else {
            return Choice { machine: Some(best.machine.clone()), by };
        };
        let vetoed = !open.iter().any(|c| c.machine == here.machine);
        if !may_move && !vetoed {
            return stays(by);
        }
        let waited = wants.patience_or(strategy).is_some_and(|most| waits.queued_ms >= most);
        if waited && here.wait_ms > 0 {
            // It waited enough: whoever starts it first, even when it ends later there.
            let sooner = open.iter().filter(|c| c.wait_ms < here.wait_ms);
            if let Some(sooner) = sooner.min_by_key(|c| (c.wait_ms, c.end_ms)) {
                return Choice { machine: Some(sooner.machine.clone()), by };
            }
        }
        if strategy == Strategy::LocalFirst {
            return stays(by);
        }
        let moves = vetoed
            || match strategy {
                Strategy::Spread => {
                    let load = |c: &Estimate| c.load_per_cpu.unwrap_or(1.0);
                    !within_spread(here, &open) || load(here) - load(best) >= 0.2
                }
                _ => worth(here, best, wants),
            };
        if moves { Choice { machine: Some(best.machine.clone()), by } } else { stays(by) }
    }
}

const BY_HOOK: &str = "gancho decide";

struct Choice {
    machine: Option<String>,
    by: String,
}

impl Wants {
    fn patience_or(&self, strategy: Strategy) -> Option<u64> {
        Self { strategy, ..self.clone() }.patience_ms()
    }
}

/// Whether `best` ends enough sooner than `here` to be worth a move: by the part the job says and by
/// the time it says, both.
fn worth(here: &Estimate, best: &Estimate, wants: &Wants) -> bool {
    best.score() <= here.score() * (1.0 - wants.min_gain)
        && here.end_ms >= best.end_ms.saturating_add(wants.min_gain_ms)
}

fn within_spread(one: &Estimate, all: &[&Estimate]) -> bool {
    let first = all.iter().map(|c| c.score()).fold(f64::INFINITY, f64::min);
    one.score() <= first * SPREAD
}

fn best_of<'a>(strategy: Strategy, open: &[&'a Estimate]) -> Option<&'a Estimate> {
    match strategy {
        Strategy::Spread => open.iter().copied().filter(|c| within_spread(c, open)).min_by(|a, b| {
            let load = |c: &Estimate| c.load_per_cpu.unwrap_or(1.0);
            load(a).total_cmp(&load(b)).then_with(|| a.score().total_cmp(&b.score()))
        }),
        _ => open.iter().copied().min_by(|a, b| a.score().total_cmp(&b.score())),
    }
}

/// The shortest build whose time says something of a forecast: a cron with nothing to do, or a
/// command that ends at once, takes less, whatever the machine (#1370).
pub const LEAST_MEASURED_MS: u64 = 10_000;

/// How far the estimates of a machine were off from what the builds took, as the build in the
/// middle was: 0.5 is 50%. Of each pair, the first is what was expected and the second what it
/// was. Builds shorter than [`LEAST_MEASURED_MS`] are left out, and the median, not the mean, is
/// taken: one build forecast at 7 minutes that ended in a third of a second was 1421 times off,
/// and alone it made the mean of fifty of them 64, the "6402%" of #1370.
pub fn mean_error(pairs: &[(u64, u64)]) -> Option<f64> {
    let mut errors: Vec<f64> = pairs
        .iter()
        .filter(|(_, real)| *real >= LEAST_MEASURED_MS)
        .map(|(expected, real)| (*expected as f64 - *real as f64).abs() / *real as f64)
        .collect();
    if errors.is_empty() {
        return None;
    }
    errors.sort_by(f64::total_cmp);
    let middle = errors.len() / 2;
    Some(if errors.len().is_multiple_of(2) {
        (errors[middle - 1] + errors[middle]) / 2.0
    } else {
        errors[middle]
    })
}

/// Over how much error a machine is only suggested.
pub const MOST_ERROR: f64 = 0.5;

/// How many estimates there must be before their error says anything.
pub const LEAST_ESTIMATES: usize = 5;

/// `erro médio da previsão 32%`.
pub fn error_words(error: f64) -> String {
    format!("erro médio da previsão {:.0}%", error * 100.0)
}

/// `1,2×`, how much faster a CPU is than the one the score was made on.
pub fn speed_words(speed: f64) -> String {
    format!("{}×", decimal(speed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60_000;
    const GB: u64 = 1 << 30;

    fn step<'a>(plugin: &'a str, parameters: &'a Value) -> Step<'a> {
        Step { plugin, parameters: parameters.as_object().unwrap() }
    }

    fn tags(needs: &[Requirement]) -> Vec<&str> {
        needs.iter().map(|need| need.tag.as_str()).collect()
    }

    fn machine(load1: f64, cpus: u32, free: u64, total: u64) -> Machine {
        Machine {
            load1: Some(load1),
            load5: Some(load1),
            cpus: Some(cpus),
            cpu_free_pct: None,
            mem_free_bytes: Some(free),
            mem_total_bytes: Some(total),
        }
    }

    fn place(name: &str, of: &[&str]) -> Place {
        Place {
            name: name.to_owned(),
            tags: of.iter().map(|tag| (*tag).to_owned()).collect(),
            executors: 1,
            machine: Some(machine(0.4, 8, 10 * GB, 16 * GB)),
            speed: Some(1.0),
            ..Place::default()
        }
    }

    fn ran(machine: &str, minutes: &[u64]) -> Vec<PastRun> {
        let of = |m: &u64| PastRun {
            machine: machine.to_owned(),
            passed: true,
            steps_ms: m * MIN,
            ..PastRun::default()
        };
        minutes.iter().map(of).collect()
    }

    fn all(
        history: &History,
        needs: &[Requirement],
        places: &[Place],
        wants: &Wants,
    ) -> (Vec<Estimate>, Vec<Discarded>) {
        let mut out = (Vec::new(), Vec::new());
        for place in places {
            match estimate(history, needs, place, places, wants) {
                Ok(candidate) => out.0.push(candidate),
                Err(discarded) => out.1.push(discarded),
            }
        }
        out
    }

    fn guess(machine: &str, minutes: f64) -> Estimate {
        let end_ms = (minutes * MIN as f64) as u64;
        Estimate {
            machine: machine.to_owned(),
            end_ms,
            low_ms: end_ms,
            high_ms: end_ms,
            wait_ms: 0,
            prep_ms: 0,
            steps_ms: end_ms,
            waits_for: None,
            basis: Basis::Here,
            load: String::new(),
            load_per_cpu: Some(0.1),
            mem_free_bytes: None,
            warm: false,
            preferred: false,
            avoided: false,
        }
    }

    fn settled(wants: &Wants, waits: &Waits<'_>, candidates: &[Estimate]) -> PlacementView {
        Placement::default().settle(
            Mode::Act,
            wants,
            waits,
            candidates.to_vec(),
            Vec::new(),
            &BTreeSet::new(),
        )
    }

    fn from_mac() -> Waits<'static> {
        Waits { origin: Some("mac"), ..Waits::default() }
    }

    // ----- What a build needs -----

    #[test]
    fn what_a_step_runs_says_what_the_machine_needs() {
        let xcode = serde_json::json!({ "script": "cd ios && xcodebuild -scheme App build" });
        let needs = deduce([step("shell", &xcode)]);
        assert_eq!(tags(&needs), ["os:macos", "plugin:shell"]);
        assert_eq!(needs[0].words(), "os:macos (deduzido de xcodebuild)");

        let docker = serde_json::json!({ "script": "docker build ." });
        assert_eq!(tags(&deduce([step("shell", &docker)])), ["plugin:shell", "tool:docker"]);

        let cargo = serde_json::json!({ "command": "nextest" });
        assert_eq!(tags(&deduce([step("cargo", &cargo)])), ["plugin:cargo", "tool:cargo"]);

        // In a container, the script runs in the image: it says nothing of the machine.
        let contained = serde_json::json!({ "script": "xcodebuild", "container": "macos" });
        assert_eq!(tags(&deduce([step("shell", &contained)])), ["plugin:shell", "tool:docker"]);
    }

    #[test]
    fn a_command_is_only_what_is_in_the_place_of_one() {
        let has = |script: &str, command: &str| commands(script).contains(command);
        assert!(has("xcodebuild", "xcodebuild"));
        assert!(has("/usr/bin/xcodebuild -version", "xcodebuild"));
        assert!(has("FOO=1 BAR=x xcodebuild", "xcodebuild"));
        assert!(has("if true; then\n  xcodebuild\nfi", "xcodebuild"));
        assert!(has("sudo -E xcodebuild", "xcodebuild"));
        assert!(has("V=\"$(xcodebuild -version | head -1)\"", "xcodebuild"));
        assert!(has("cargo build | docker load", "docker"));
        assert!(has("(cd x && docker ps)", "docker"));
        assert!(has("a \\\n  b\ndocker ps", "docker"));

        assert!(!has("echo xcodebuild", "xcodebuild"));
        assert!(!has("echo 'use: ; xcodebuild'", "xcodebuild"));
        assert!(!has("echo \"a; xcodebuild\"", "xcodebuild"));
        assert!(!has("# xcodebuild\ntrue", "xcodebuild"));
        assert!(!has("command -v xcodebuild", "xcodebuild"));
        assert!(!has("test -x /usr/bin/xcodebuild", "xcodebuild"));
        assert!(!has("xcodebuild-wrapper", "xcodebuild"));
    }

    #[test]
    fn a_path_of_one_machine_is_told_from_a_text() {
        for path in ["/Users/alex/app", "~/app", "C:\\app", "d:/app"] {
            assert!(is_local_path(path), "{path}");
        }
        for text in ["", "/", "//", "main", "a/b", "https://x.dev/y", "~", "C:", "/a\nb"] {
            assert!(!is_local_path(text), "{text}");
        }
    }

    #[test]
    fn what_nobody_has_is_dropped_only_when_it_was_deduced_from_a_tool() {
        let needs = vec![
            Requirement::deduced("tool:cargo", "um passo do cargo"),
            Requirement::deduced("os:macos", "xcodebuild"),
            Requirement::said("gpu"),
        ];
        let (kept, dropped) = known_needs(needs, &[place("mac", &["os:macos"])]);
        assert_eq!(tags(&kept), ["os:macos", "gpu"]);
        assert_eq!(tags(&dropped), ["tool:cargo"]);
    }

    #[test]
    fn a_machine_without_what_is_needed_is_out_for_good() {
        let needs = [Requirement::said("tool:cargo"), Requirement::said("path:/app")];
        let out =
            estimate(&History::default(), &needs, &place("win11", &["os:windows"]), &[], &Wants::default())
                .unwrap_err();
        assert_eq!(out.why, "sem tool:cargo, não tem /app");
        assert!(out.never);
    }

    // ----- When it ends -----

    #[test]
    fn the_middle_of_the_last_builds_there_is_how_long_it_takes() {
        let mut history = History { runs: ran("mac", &[6, 5, 8, 6, 7]), mean_ms: Some(30 * MIN) };
        history.runs.push(PastRun { machine: "mac".to_owned(), steps_ms: 1, ..PastRun::default() });
        let places = [place("mac", &[])];
        let (found, _) = all(&history, &[], &places, &Wants::default());
        assert_eq!((found[0].low_ms, found[0].end_ms, found[0].high_ms), (6 * MIN, 6 * MIN, 7 * MIN));
        assert_eq!(found[0].basis, Basis::Here);
        assert_eq!(found[0].end_words(), "~6 min (6–7)");
    }

    #[test]
    fn another_machine_tells_it_by_how_fast_each_is() {
        let history = History { runs: ran("mac", &[10, 10]), mean_ms: None };
        let mut slow = place("fedora", &[]);
        slow.speed = Some(0.5);
        let places = [place("mac", &[]), slow];
        let (found, _) = all(&history, &[], &places, &Wants::default());
        assert_eq!(found[1].end_ms, 20 * MIN);
        assert_eq!(found[1].basis, Basis::Elsewhere);
    }

    #[test]
    fn with_no_build_of_it_the_average_counts_and_then_ten_minutes() {
        let places = [place("mac", &[])];
        let average = History { mean_ms: Some(3 * MIN), ..History::default() };
        let (found, _) = all(&average, &[], &places, &Wants::default());
        assert_eq!((found[0].end_ms, found[0].basis), (3 * MIN, Basis::Average));
        let (found, _) = all(&History::default(), &[], &places, &Wants::default());
        assert_eq!((found[0].end_ms, found[0].basis), (UNKNOWN_MS, Basis::Unknown));
        assert_eq!(found[0].words(), "~10 min (sem histórico)");
    }

    #[test]
    fn the_wait_is_for_the_executor_that_frees_first() {
        let mut mac = place("mac", &[]);
        mac.executors = 2;
        mac.running = vec![
            Ahead { build: "ios #2".to_owned(), left_ms: 20 * MIN },
            Ahead { build: "web #9".to_owned(), left_ms: 3 * MIN },
        ];
        assert_eq!(mac.wait(), (3 * MIN, Some("web #9".to_owned())));
        mac.waiting = vec![Ahead { build: "api #4".to_owned(), left_ms: 5 * MIN }];
        assert_eq!(mac.wait(), (8 * MIN, Some("api #4".to_owned())));
        mac.executors = 3;
        assert_eq!(mac.wait(), (3 * MIN, Some("web #9".to_owned())), "api #4 starts now");
    }

    #[test]
    fn a_machine_over_its_load_waits_for_what_it_runs() {
        let mut mac = place("mac", &[]);
        mac.executors = 2;
        mac.busy = true;
        assert_eq!(mac.wait(), (BUSY_MS, None), "something that is not a build keeps it busy");
        mac.running = vec![Ahead { build: "ios #2".to_owned(), left_ms: 20 * MIN }];
        assert_eq!(mac.wait(), (20 * MIN, Some("ios #2".to_owned())));
    }

    #[test]
    fn a_machine_with_no_memory_for_it_is_out_until_there_is() {
        let mut history = History { runs: ran("fedora", &[6, 6]), mean_ms: None };
        for run in &mut history.runs {
            run.rss_peak = Some(6 * GB);
        }
        let mut full = place("fedora", &[]);
        full.machine = Some(machine(0.4, 8, GB, 16 * GB));
        let places = [place("mac", &[]), full];
        let (found, out) = all(&history, &[], &places, &Wants::default());
        assert_eq!(found.len(), 1);
        assert_eq!(out[0].why, "memória: precisa ~7,2 GB, livre 1,0 GB");
        assert!(!out[0].never, "it may have it later");

        // More than any machine has: it runs where it can, as it did before.
        for run in &mut history.runs {
            run.rss_peak = Some(60 * GB);
        }
        let (found, out) = all(&history, &[], &places, &Wants::default());
        assert_eq!((found.len(), out.len()), (2, 0));
    }

    #[test]
    fn a_machine_keeps_the_room_it_needs_on_its_disk() {
        let mut history = History { runs: ran("fedora", &[6, 6]), mean_ms: None };
        for run in &mut history.runs {
            run.disk_bytes = Some(6 * GB);
        }
        let mut fedora = place("fedora", &[]);
        fedora.disk_free = Some(8 * GB);
        let (found, _) = all(&history, &[], std::slice::from_ref(&fedora), &Wants::default());
        assert_eq!(found.len(), 1, "it fits");
        fedora.disk_min = 5 * GB;
        let (_, out) = all(&history, &[], &[fedora], &Wants::default());
        assert_eq!(out[0].why, "disco: precisa ~6,0 GB e sobrar 5,0 GB, livre 8,0 GB");
        assert!(!out[0].never, "it may have it later");
    }

    #[test]
    fn a_machine_whose_memory_barely_fits_ends_later() {
        let mut history = History { runs: ran("mac", &[10, 10]), mean_ms: None };
        for run in &mut history.runs {
            run.rss_peak = Some(5 * GB);
        }
        let mut tight = place("mac", &[]);
        tight.machine = Some(machine(0.4, 8, 6 * GB + GB / 4, 16 * GB));
        let places = [tight];
        let (found, _) = all(&history, &[], &places, &Wants::default());
        assert!(found[0].end_ms > 12 * MIN, "{found:?}");
        let blind = Wants { weights: Weights { memory: 0.0, ..Weights::default() }, ..Wants::default() };
        let (found, _) = all(&history, &[], &places, &blind);
        assert_eq!(found[0].end_ms, 10 * MIN);
    }

    #[test]
    fn a_busy_cpu_makes_it_slower_by_the_cores_it_needs() {
        let mut history = History { runs: ran("mac", &[10, 10]), mean_ms: None };
        for run in &mut history.runs {
            run.cpu_pct = Some(400.0);
        }
        let mut busy = place("mac", &[]);
        busy.machine = Some(machine(6.0, 8, 10 * GB, 16 * GB));
        let (found, _) = all(&history, &[], std::slice::from_ref(&busy), &Wants::default());
        assert_eq!(found[0].end_ms, 20 * MIN, "it needs four cores and two are free");
        busy.machine = Some(machine(80.0, 8, 10 * GB, 16 * GB));
        let (found, _) = all(&history, &[], &[busy], &Wants::default());
        assert_eq!(found[0].end_ms, 40 * MIN, "no more than four times slower");
    }

    #[test]
    fn a_warm_cache_takes_off_what_it_did_before() {
        let mut history = History { runs: ran("mac", &[4, 4, 10, 10]), mean_ms: None };
        history.runs[0].warm = true;
        history.runs[1].warm = true;
        let mut fedora = place("fedora", &[]);
        history.runs.extend(ran("fedora", &[10, 10]));
        let cold = all(&history, &[], &[fedora.clone()], &Wants::default()).0[0].end_ms;
        fedora.warm = true;
        let warm = all(&history, &[], &[fedora], &Wants::default()).0[0].end_ms;
        assert_eq!((cold, warm), (10 * MIN, 4 * MIN));
    }

    // ----- Where it goes -----

    #[test]
    fn a_build_moves_only_for_a_fifth_of_its_time_and_a_minute() {
        let goes = |here: f64, there: f64| {
            let view = settled(&Wants::default(), &from_mac(), &[guess("mac", here), guess("fedora", there)]);
            (view.machine.unwrap(), view.moves)
        };
        assert_eq!(goes(10.0, 8.0), ("fedora".to_owned(), 1), "exactly a fifth");
        assert_eq!(goes(10.0, 8.1), ("mac".to_owned(), 0), "less than a fifth");
        assert_eq!(goes(3.0, 2.0), ("fedora".to_owned(), 1), "exactly a minute");
        assert_eq!(goes(2.0, 1.1), ("mac".to_owned(), 0), "almost half, and not a minute");
        assert_eq!(goes(26.0, 6.0), ("fedora".to_owned(), 1));
    }

    #[test]
    fn a_build_does_not_go_back_and_forth() {
        let mut at = Placement::default();
        let wants = Wants::default();
        let mut look = |now_ms: i64, mac: f64, fedora: f64| {
            let waits = Waits { now_ms, ..from_mac() };
            let view = at.settle(
                Mode::Act,
                &wants,
                &waits,
                vec![guess("mac", mac), guess("fedora", fedora)],
                Vec::new(),
                &BTreeSet::new(),
            );
            (view.machine.unwrap(), view.moves)
        };
        assert_eq!(look(0, 20.0, 5.0), ("fedora".to_owned(), 1));
        assert_eq!(look(10_000, 5.0, 20.0), ("fedora".to_owned(), 1), "a minute between moves");
        assert_eq!(look(60_000, 5.0, 20.0), ("mac".to_owned(), 2));
        assert_eq!(look(600_000, 20.0, 5.0), ("mac".to_owned(), 2), "two moves at most");
    }

    #[test]
    fn a_machine_that_went_away_is_no_move_of_the_server() {
        let mut at = Placement { machine: Some("fedora".to_owned()), moves: 2, ..Placement::default() };
        let view = at.settle(
            Mode::Act,
            &Wants::default(),
            &Waits::default(),
            vec![guess("mac", 20.0)],
            Vec::new(),
            &BTreeSet::new(),
        );
        assert_eq!((view.machine.as_deref(), view.moves), (Some("mac"), 2));
        assert_eq!(view.moved_from.as_deref(), Some("fedora"));
    }

    #[test]
    fn suggesting_moves_nothing_and_says_what_would_be_won() {
        let mut at = Placement::default();
        let view = at.settle(
            Mode::Suggest,
            &Wants::default(),
            &from_mac(),
            vec![guess("mac", 26.0), guess("fedora", 6.0)],
            Vec::new(),
            &BTreeSet::new(),
        );
        assert_eq!(view.machine.as_deref(), Some("mac"));
        assert_eq!(view.suggestion.as_ref().unwrap().words(), "sugestão: fedora, termina ~20 min antes");
        assert_eq!(view.line().unwrap(), "mac, termina em ~26 min (sugestão: fedora, termina ~20 min antes)");
        assert_eq!(at, Placement::default());
    }

    #[test]
    fn a_build_of_local_first_leaves_only_after_its_wait() {
        let wants = Wants { strategy: Strategy::LocalFirst, ..Wants::default() };
        let mut here = guess("mac", 26.0);
        here.wait_ms = 20 * MIN;
        let both = [here, guess("fedora", 6.0)];
        let early = Waits { queued_ms: 4 * MIN, ..from_mac() };
        let view = settled(&wants, &early, &both);
        assert_eq!((view.machine.as_deref(), view.by.as_str()), (Some("mac"), "job: local-first"));
        let late = Waits { queued_ms: 5 * MIN, ..from_mac() };
        assert_eq!(settled(&wants, &late, &both).machine.as_deref(), Some("fedora"));
    }

    #[test]
    fn a_build_that_waited_enough_goes_where_it_starts_sooner() {
        let wants = Wants { max_wait_ms: Some(10 * MIN), ..Wants::default() };
        let mut here = guess("mac", 10.0);
        here.wait_ms = 4 * MIN;
        // It ends later there, but it starts now.
        let both = [here, guess("fedora", 12.0)];
        let waits = Waits { queued_ms: 11 * MIN, ..from_mac() };
        assert_eq!(settled(&wants, &waits, &both).machine.as_deref(), Some("fedora"));
        let waits = Waits { queued_ms: 2 * MIN, ..from_mac() };
        assert_eq!(settled(&wants, &waits, &both).machine.as_deref(), Some("mac"));
    }

    #[test]
    fn a_job_that_spreads_takes_the_least_loaded_of_those_that_end_soon() {
        let wants = Wants { strategy: Strategy::Spread, ..Wants::default() };
        let (mut mac, mut fedora) = (guess("mac", 10.0), guess("fedora", 12.0));
        mac.load_per_cpu = Some(0.9);
        fedora.load_per_cpu = Some(0.1);
        let view = settled(&wants, &from_mac(), &[mac.clone(), fedora.clone()]);
        assert_eq!(view.machine.as_deref(), Some("fedora"));
        let slow = Estimate { end_ms: 13 * MIN, ..fedora };
        assert_eq!(settled(&wants, &from_mac(), &[mac, slow]).machine.as_deref(), Some("mac"));
    }

    #[test]
    fn a_build_that_stays_is_pinned_or_was_sent_somewhere_does_not_move() {
        let both = [guess("mac", 60.0), guess("fedora", 1.0)];
        let stay = Wants { strategy: Strategy::Stay, ..Wants::default() };
        assert_eq!(settled(&stay, &from_mac(), &both).machine.as_deref(), Some("mac"));
        let off = Wants { redistribute: false, ..Wants::default() };
        assert_eq!(settled(&off, &from_mac(), &both).machine.as_deref(), Some("mac"));

        // Pinned, it takes the best the first time and that is it.
        let pin = Wants { pin: true, ..Wants::default() };
        let mut at = Placement::default();
        let mut look = |candidates: Vec<Estimate>| {
            let waits = Waits::default();
            let view = at.settle(Mode::Act, &pin, &waits, candidates, Vec::new(), &BTreeSet::new());
            view.machine.unwrap()
        };
        assert_eq!(look(both.to_vec()), "fedora");
        assert_eq!(look(vec![guess("mac", 1.0), guess("fedora", 60.0)]), "fedora");

        let asked = Asked { on: Some("mac".to_owned()), ..Asked::default() };
        let view = settled(&Wants::default(), &Waits { asked, ..Waits::default() }, &both);
        assert_eq!((view.machine.as_deref(), view.by.as_str()), (Some("mac"), "pedido: --on mac"));
    }

    #[test]
    fn the_script_of_the_job_chooses_among_the_candidates() {
        let wants = Wants { decide: Some("where.sh".to_owned()), ..Wants::default() };
        let both = [guess("mac", 5.0), guess("fedora", 6.0)];
        let says = |text: &str| {
            let answer: Answer = serde_json::from_str(text).unwrap();
            let view = settled(&wants, &Waits { answer: Some(&answer), ..from_mac() }, &both);
            (view.machine.unwrap(), view.by, view.notes)
        };
        let (machine, by, _) = says(r#"{"machine":"fedora"}"#);
        assert_eq!((machine.as_str(), by.as_str()), ("fedora", "gancho decide"));
        assert_eq!(says(r#"{"stay":true}"#).0, "mac");
        assert_eq!(says(r#"{"veto":["mac"]}"#).0, "fedora");
        let (machine, by, notes) = says(r#"{"machine":"balcao"}"#);
        assert_eq!((machine.as_str(), by.as_str()), ("mac", "padrão"));
        assert!(notes[0].contains("balcao, que não é candidata"), "{notes:?}");
    }

    #[test]
    fn a_preferred_machine_looks_better_and_an_avoided_one_is_the_last() {
        let preferred = Estimate { preferred: true, ..guess("fedora", 11.0) };
        let free = Waits::default();
        let both = [guess("mac", 10.0), preferred];
        assert_eq!(settled(&Wants::default(), &free, &both).machine.as_deref(), Some("fedora"));
        let avoided = Estimate { avoided: true, ..guess("balcao", 1.0) };
        let view = settled(&Wants::default(), &free, &[avoided.clone(), guess("mac", 10.0)]);
        assert_eq!(view.machine.as_deref(), Some("mac"));
        assert_eq!(settled(&Wants::default(), &free, &[avoided]).machine.as_deref(), Some("balcao"));
    }

    #[test]
    fn a_machine_whose_estimates_were_off_is_only_suggested() {
        let limited = BTreeSet::from(["fedora".to_owned()]);
        let mut at = Placement { machine: Some("mac".to_owned()), ..Placement::default() };
        let view = at.settle(
            Mode::Act,
            &Wants::default(),
            &from_mac(),
            vec![guess("mac", 26.0), guess("fedora", 6.0)],
            Vec::new(),
            &limited,
        );
        assert_eq!(view.machine.as_deref(), Some("mac"));
        assert_eq!(view.suggestion.unwrap().machine, "fedora");
        assert_eq!(mean_error(&[(10_000, 20_000), (30_000, 20_000)]), Some(0.5));
        assert_eq!(mean_error(&[]), None);
        // A build that ends at once says nothing of the forecast, and one far off does not
        // make the error of all the others (#1370).
        let mac =
            [(416_664, 293), (5_391_968, 31_962), (435_375, 454_229), (410_676, 419_151), (402_420, 451_600)];
        let error = mean_error(&mac).expect("an error");
        assert!(error < 0.2, "{error}");
        assert_eq!(mean_error(&[(60_000, 2_000)]), None, "only builds of seconds");
        assert_eq!(error_words(0.32), "erro médio da previsão 32%");
    }

    #[test]
    fn the_placement_of_a_build_is_told_a_line_for_each_machine() {
        let mut mac = guess("mac", 26.0);
        mac.wait_ms = 20 * MIN;
        mac.waits_for = Some("appogi/ios-simulador #2".to_owned());
        mac.load = "carga 4,6/CPU".to_owned();
        let fedora = Estimate { low_ms: 5 * MIN, high_ms: 8 * MIN, ..guess("fedora", 6.0) };
        let mut at = Placement::default();
        let mut view = at.settle(
            Mode::Act,
            &Wants::default(),
            &from_mac(),
            vec![mac, fedora],
            vec![Discarded { machine: "win11".to_owned(), why: "sem tool:cargo".to_owned(), never: true }],
            &BTreeSet::new(),
        );
        assert_eq!(view.words()[0], "vai para fedora: termina em ~6 min (5–8)");
        view.started = true;
        assert_eq!(
            view.words(),
            [
                "foi para fedora: termina em ~6 min (5–8)",
                "saiu de mac",
                "mac: ~26 min (espera o appogi/ios-simulador #2, ~20 min, carga 4,6/CPU)",
                "win11: descartada, sem tool:cargo",
            ]
        );
    }

    // ----- What the job says -----

    #[test]
    fn the_settings_of_a_job_are_read_with_what_they_had_before() {
        let wants = Wants::of(&serde_json::json!({
            "label": "docker",
            "requires": ["os:linux"],
            "prefers": ["host:fedora"],
            "placement": { "strategy": "local-first", "min_gain": 0.3, "weights": { "warm": 2.0 } },
        }))
        .unwrap();
        assert_eq!(wants.requires.unwrap(), ["docker", "os:linux"]);
        assert_eq!(wants.strategy, Strategy::LocalFirst);
        assert_eq!((wants.min_gain, wants.weights.warm, wants.weights.cpu), (0.3, 2.0, 1.0));
        assert_eq!(Wants::of(&Value::Null).unwrap(), Wants::default());
        assert!(Wants::of(&serde_json::json!({ "placement": { "strategy": "best" } })).is_err());
        assert!(Wants::of(&serde_json::json!({ "placement": { "min_gain": 1.5 } })).is_err());
    }

    #[test]
    fn the_modes_are_read_and_said() {
        for word in ["off", "suggest", "act"] {
            assert_eq!(Mode::parse(word).unwrap().word(), word);
        }
        assert_eq!(Mode::default(), Mode::Suggest);
        assert!(Mode::parse("on").is_err());
    }
}
