//! How busy a machine is and whether a build goes to it (#1215): what an agent measures at every
//! hello, the rule that says it is idle, and the last hour of it, kept in memory.
//!
//! The agent decides with its own rule and says `free = 0` with why; the server only reads it, so
//! there is one place where the rule is applied.

use std::collections::{HashMap, VecDeque};

use ravenrs_metrics::MachineSample;
use serde::{Deserialize, Serialize};

/// How long the server keeps of a machine's load.
pub const HISTORY_MS: i64 = 60 * 60 * 1000;
/// How far apart the samples it keeps are, at least.
pub const SAMPLE_MS: i64 = 5_000;
/// The slices the last hour is summed in.
pub const SLICE_MS: i64 = 5 * 60 * 1000;
/// How long the idlest machine has to take a build before the next one is offered it too.
pub const OFFER_MS: i64 = 10_000;

/// How busy a machine is, as its agent says at every hello. A field the system does not tell is
/// left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    /// The load average of the last minute. Windows has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load1: Option<f64>,
    /// The load average of the last five minutes. Windows has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load5: Option<f64>,
    /// How many logical CPUs it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// How much of its CPU was free in the last seconds, from 0 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_free_pct: Option<f64>,
    /// The memory a program can still take, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mem_free_bytes: Option<u64>,
    /// All its memory, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mem_total_bytes: Option<u64>,
}

impl From<MachineSample> for Machine {
    fn from(sample: MachineSample) -> Self {
        Self {
            load1: sample.load1,
            load5: sample.load5,
            cpus: sample.cpus,
            cpu_free_pct: sample.cpu_free_pct,
            mem_free_bytes: sample.mem_free_bytes,
            mem_total_bytes: sample.mem_total_bytes,
        }
    }
}

impl Machine {
    /// Its load for each CPU: 1 is every CPU taken. Without a load average (Windows) it is how much
    /// of the CPU is in use.
    pub fn load_per_cpu(&self) -> Option<f64> {
        match (self.load1, self.cpus) {
            (Some(load), Some(cpus)) if cpus > 0 => Some(load / f64::from(cpus)),
            (None, _) => self.cpu_free_pct.map(|free| (100.0 - free) / 100.0),
            _ => None,
        }
    }

    /// How much of its memory is free, from 0 to 1.
    pub fn mem_free_ratio(&self) -> Option<f64> {
        let (free, total) = (self.mem_free_bytes?, self.mem_total_bytes?);
        (total > 0).then(|| free as f64 / total as f64)
    }

    /// How busy it is, in the words of the panel: `carga 4,6/CPU`, or `CPU 93% em uso` without a
    /// load average.
    pub fn load_words(&self) -> String {
        match self.load_per_cpu() {
            Some(load) if self.load1.is_some() => format!("carga {}/CPU", decimal(load)),
            Some(used) => format!("CPU {:.0}% em uso", used * 100.0),
            None => "carga desconhecida".to_owned(),
        }
    }

    /// Why it takes no build now, in the words of the panel, from the reason its agent gave
    /// ([`IdleRule::why_busy`]).
    pub fn busy_words(&self, reason: &str) -> String {
        match self.mem_free_ratio() {
            Some(free) if reason.starts_with(MEMORY_REASON) => {
                format!("memória livre {:.0}%", free * 100.0)
            }
            _ if reason.starts_with(LOAD_REASON) || reason.starts_with(CPU_REASON) => self.load_words(),
            _ => reason.to_owned(),
        }
    }
}

/// `4.6` as `4,6`; under 1, with two places.
pub(crate) fn decimal(value: f64) -> String {
    let text = if value < 1.0 { format!("{value:.2}") } else { format!("{value:.1}") };
    text.replace('.', ",")
}

const LOAD_REASON: &str = "load ";
const CPU_REASON: &str = "CPU ";
const MEMORY_REASON: &str = "memory ";

/// When a machine is idle enough for another build: its load for each CPU under `max_load` **and**
/// more than `min_free_memory` of its memory free. What the machine does not tell does not stop a
/// build, and a part that is `None` is switched off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IdleRule {
    /// The load for each CPU it must be under (`--max-load 0.7`).
    pub max_load: Option<f64>,
    /// The part of the memory it must have more than free, from 0 to 1 (`--min-free-memory 15%`).
    pub min_free_memory: Option<f64>,
}

impl Default for IdleRule {
    fn default() -> Self {
        Self { max_load: Some(0.7), min_free_memory: Some(0.15) }
    }
}

impl IdleRule {
    /// No rule: a free executor is enough.
    pub fn off() -> Self {
        Self { max_load: None, min_free_memory: None }
    }

    /// Reads `max_load` (`0.7`, or `off`) and `min_free_memory` (`15%`, `0.15`, or `off`), each the
    /// default when not given. The error names the option and what it takes.
    pub fn parse(max_load: Option<&str>, min_free_memory: Option<&str>) -> Result<Self, String> {
        let mut rule = Self::default();
        if let Some(text) = max_load {
            rule.max_load = match text.trim() {
                "off" => None,
                number => Some(
                    number.parse::<f64>().ok().filter(|load| load.is_finite() && *load > 0.0).ok_or_else(
                        || {
                            format!(
                                "--max-load {text} não é uma carga por CPU maior que 0, como 0.7, nem off"
                            )
                        },
                    )?,
                ),
            };
        }
        if let Some(text) = min_free_memory {
            let wrong = || format!("--min-free-memory {text} não é uma parte da memória, como 15%, nem off");
            rule.min_free_memory = match text.trim() {
                "off" => None,
                part => {
                    let (number, scale) = match part.strip_suffix('%') {
                        Some(number) => (number, 100.0),
                        None => (part, 1.0),
                    };
                    let free = number.trim().parse::<f64>().map_err(|_| wrong())? / scale;
                    if !(0.0..1.0).contains(&free) {
                        return Err(wrong());
                    }
                    Some(free)
                }
            };
        }
        Ok(rule)
    }

    /// The rule the settings of a template of agents say, `max_load` and `min_free_memory`, as text
    /// or as numbers.
    pub fn in_settings(settings: &serde_json::Value) -> Result<Self, String> {
        let text = |key: &str| match &settings[key] {
            serde_json::Value::String(text) => Some(text.clone()),
            serde_json::Value::Number(number) => Some(number.to_string()),
            _ => None,
        };
        Self::parse(text("max_load").as_deref(), text("min_free_memory").as_deref())
    }

    /// Whether the load is all that keeps `machine` from being idle: its memory is as the rule asks
    /// (#1438).
    pub fn only_load(&self, machine: &Machine) -> bool {
        let memory = Self { max_load: None, min_free_memory: self.min_free_memory };
        self.why_busy(machine).is_some() && memory.why_busy(machine).is_none()
    }

    /// Why `machine` is not idle, as the agent says it in its hello (`load 56 on 12 CPUs`); `None`
    /// when it is.
    pub fn why_busy(&self, machine: &Machine) -> Option<String> {
        if let (Some(max), Some(load)) = (self.max_load, machine.load_per_cpu())
            && load >= max
        {
            return Some(match (machine.load1, machine.cpus) {
                (Some(load1), Some(cpus)) => {
                    let load1 = if load1 < 10.0 { format!("{load1:.1}") } else { format!("{load1:.0}") };
                    format!("{LOAD_REASON}{load1} on {cpus} CPUs")
                }
                _ => format!("{CPU_REASON}{:.0}% in use", load * 100.0),
            });
        }
        if let (Some(min), Some(free)) = (self.min_free_memory, machine.mem_free_ratio())
            && free <= min
        {
            return Some(format!("{MEMORY_REASON}{:.0}% free", free * 100.0));
        }
        None
    }
}

/// A machine at one moment of its last hour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    at_ms: i64,
    machine: Machine,
    builds: u32,
}

/// The least, the mean and the most of something in a slice of time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Range {
    /// The least.
    pub min: f64,
    /// The mean.
    pub avg: f64,
    /// The most.
    pub max: f64,
}

impl Range {
    fn of(values: impl Iterator<Item = f64>) -> Option<Self> {
        let (mut count, mut sum, mut min, mut max) = (0.0, 0.0, f64::INFINITY, f64::NEG_INFINITY);
        for value in values {
            count += 1.0;
            sum += value;
            min = min.min(value);
            max = max.max(value);
        }
        (count > 0.0).then(|| Self { min, avg: sum / count, max })
    }
}

/// Five minutes of a machine.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slice {
    /// When it starts, in milliseconds since 1970.
    pub from_ms: i64,
    /// Its load for each CPU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_per_cpu: Option<Range>,
    /// How much of its memory was free, from 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mem_free: Option<Range>,
    /// The most builds it ran at once.
    pub builds: u32,
}

/// The last hour of a machine, in memory: a sample every five seconds.
#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    samples: VecDeque<Sample>,
}

impl History {
    /// Keeps `machine` as it is at `at_ms`, with how many `builds` it ran, and forgets what is past
    /// an hour. Two agents of one machine, or a hello sent twice, count once.
    pub(crate) fn push(&mut self, at_ms: i64, machine: Machine, builds: u32) {
        match self.samples.back_mut() {
            Some(last) if at_ms - last.at_ms < SAMPLE_MS / 2 => {
                *last = Sample { at_ms: last.at_ms, machine, builds: builds.max(last.builds) };
            }
            _ => self.samples.push_back(Sample { at_ms, machine, builds }),
        }
        self.forget(at_ms);
    }

    /// Forgets what is past an hour at `now`; whether something is left.
    pub(crate) fn forget(&mut self, now: i64) -> bool {
        while self.samples.front().is_some_and(|sample| now - sample.at_ms > HISTORY_MS) {
            self.samples.pop_front();
        }
        !self.samples.is_empty()
    }

    /// The last hour up to `now`, in slices of five minutes from the oldest to the newest. A slice
    /// with no sample (the machine was away) is left out.
    pub(crate) fn slices(&self, now: i64) -> Vec<Slice> {
        let mut slices: Vec<(i64, Vec<&Sample>)> = Vec::new();
        for sample in self.samples.iter().filter(|sample| now - sample.at_ms <= HISTORY_MS) {
            let from = sample.at_ms.div_euclid(SLICE_MS) * SLICE_MS;
            match slices.last_mut() {
                Some((last, samples)) if *last == from => samples.push(sample),
                _ => slices.push((from, vec![sample])),
            }
        }
        slices
            .into_iter()
            .map(|(from_ms, samples)| Slice {
                from_ms,
                load_per_cpu: Range::of(samples.iter().filter_map(|s| s.machine.load_per_cpu())),
                mem_free: Range::of(samples.iter().filter_map(|s| s.machine.mem_free_ratio())),
                builds: samples.iter().map(|s| s.builds).max().unwrap_or(0),
            })
            .collect()
    }
}

/// An agent that may take a build now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate {
    pub(crate) name: String,
    load: Option<f64>,
    mem_free: Option<f64>,
}

impl Candidate {
    pub(crate) fn new(name: &str, machine: Option<&Machine>) -> Self {
        Self {
            name: name.to_owned(),
            load: machine.and_then(Machine::load_per_cpu),
            mem_free: machine.and_then(Machine::mem_free_ratio),
        }
    }

    /// The idlest first: the least load for each CPU, then the most memory free. One that does not
    /// tell its load goes last.
    fn order(&self, other: &Self) -> std::cmp::Ordering {
        let load = |c: &Self| c.load.unwrap_or(f64::INFINITY);
        let memory = |c: &Self| c.mem_free.unwrap_or(0.0);
        load(self).total_cmp(&load(other)).then_with(|| memory(other).total_cmp(&memory(self)))
    }
}

/// A build offered to the agents in `to`, the last of them at `since_ms`.
#[derive(Clone, Debug)]
struct Offer {
    to: Vec<String>,
    since_ms: i64,
}

/// Who each waiting build is offered to: the idlest agent first, and the next one too when it is
/// not taken within [`OFFER_MS`].
#[derive(Clone, Debug, Default)]
pub(crate) struct Offers {
    by_run: HashMap<String, Offer>,
}

impl Offers {
    /// Who may take `run` at `now`, among those `able` to. Agents that tie (two of the same
    /// machine, or that tell nothing of it) are offered it together.
    pub(crate) fn offer(&mut self, run: &str, mut able: Vec<Candidate>, now: i64) -> Vec<String> {
        if able.is_empty() {
            self.by_run.remove(run);
            return Vec::new();
        }
        able.sort_by(Candidate::order);
        let offer =
            self.by_run.entry(run.to_owned()).or_insert_with(|| Offer { to: Vec::new(), since_ms: now });
        // One that got busy or left since is out, and the next takes its place at once.
        offer.to.retain(|name| able.iter().any(|candidate| candidate.name == *name));
        if offer.to.is_empty() || now - offer.since_ms >= OFFER_MS {
            able.retain(|candidate| !offer.to.contains(&candidate.name));
            if let Some(first) = able.first().cloned() {
                offer.since_ms = now;
                offer.to.extend(
                    able.into_iter().take_while(|c| c.order(&first).is_eq()).map(|candidate| candidate.name),
                );
            }
        }
        offer.to.clone()
    }

    /// How many builds besides `run` are offered to the agent `name`: executors it is expected to
    /// use.
    pub(crate) fn held(&self, name: &str, run: &str) -> usize {
        self.by_run
            .iter()
            .filter(|(other, offer)| *other != run && offer.to.iter().any(|n| n == name))
            .count()
    }

    /// `run` was taken.
    pub(crate) fn taken(&mut self, run: &str) {
        self.by_run.remove(run);
    }

    /// Forgets every build `waits` says no longer waits.
    pub(crate) fn keep(&mut self, waits: impl Fn(&str) -> bool) {
        self.by_run.retain(|run, _| waits(run));
    }
}

/// `ms` as people read it: `41 s`, `4 min`, `2 h`.
pub fn span(ms: u64) -> String {
    match ms / 1000 {
        seconds if seconds < 120 => format!("{seconds} s"),
        seconds if seconds < 2 * 60 * 60 => format!("{} min", seconds / 60),
        seconds => format!("{} h", seconds / (60 * 60)),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn machine(load1: f64, cpus: u32, free: f64) -> Machine {
        Machine {
            load1: Some(load1),
            load5: Some(load1),
            cpus: Some(cpus),
            cpu_free_pct: Some(10.0),
            mem_free_bytes: Some((free * 100.0 * GIB as f64) as u64),
            mem_total_bytes: Some(100 * GIB),
        }
    }

    #[test]
    fn a_machine_is_idle_under_the_load_and_over_the_memory() {
        let rule = IdleRule::default();
        assert_eq!(rule.why_busy(&machine(6.9, 10, 0.5)), None, "0,69");
        assert_eq!(rule.why_busy(&machine(7.0, 10, 0.5)).as_deref(), Some("load 7.0 on 10 CPUs"), "0,70");
        assert_eq!(rule.why_busy(&machine(7.1, 10, 0.5)).as_deref(), Some("load 7.1 on 10 CPUs"), "0,71");
        assert_eq!(rule.why_busy(&machine(56.0, 12, 0.5)).as_deref(), Some("load 56 on 12 CPUs"));
        assert_eq!(rule.why_busy(&machine(1.0, 10, 0.16)), None, "16% livre");
        assert_eq!(rule.why_busy(&machine(1.0, 10, 0.15)).as_deref(), Some("memory 15% free"));
        assert_eq!(rule.why_busy(&machine(1.0, 10, 0.02)).as_deref(), Some("memory 2% free"));
        assert_eq!(IdleRule::off().why_busy(&machine(560.0, 12, 0.0)), None);
        assert_eq!(rule.why_busy(&Machine::default()), None, "what is not told does not stop a build");
    }

    #[test]
    fn windows_is_judged_by_the_cpu_in_use() {
        let windows = Machine { cpu_free_pct: Some(7.0), cpus: Some(8), ..Machine::default() };
        assert_eq!(IdleRule::default().why_busy(&windows).as_deref(), Some("CPU 93% in use"));
        assert_eq!(windows.busy_words("CPU 93% in use"), "CPU 93% em uso");
        let free = Machine { cpu_free_pct: Some(60.0), ..windows };
        assert_eq!(IdleRule::default().why_busy(&free), None);
    }

    #[test]
    fn the_reason_is_said_in_the_words_of_the_panel() {
        let busy = machine(55.2, 12, 0.5);
        let reason = IdleRule::default().why_busy(&busy).unwrap();
        assert_eq!(busy.busy_words(&reason), "carga 4,6/CPU");
        let full = machine(1.0, 12, 0.08);
        let reason = IdleRule::default().why_busy(&full).unwrap();
        assert_eq!(full.busy_words(&reason), "memória livre 8%");
        assert_eq!(full.load_words(), "carga 0,08/CPU");
        assert_eq!(Machine::default().busy_words("maintenance"), "maintenance");
    }

    #[test]
    fn the_rule_is_read_from_its_options() {
        assert_eq!(IdleRule::parse(None, None).unwrap(), IdleRule::default());
        let rule = IdleRule::parse(Some("1.5"), Some("20%")).unwrap();
        assert_eq!(rule, IdleRule { max_load: Some(1.5), min_free_memory: Some(0.2) });
        assert_eq!(IdleRule::parse(Some("off"), Some("off")).unwrap(), IdleRule::off());
        assert_eq!(IdleRule::parse(None, Some("0.1")).unwrap().min_free_memory, Some(0.1));
        for (load, memory) in
            [(Some("0"), None), (Some("muito"), None), (None, Some("100%")), (None, Some("x"))]
        {
            let error = IdleRule::parse(load, memory).unwrap_err();
            assert!(
                error.starts_with(if load.is_some() { "--max-load" } else { "--min-free-memory" }),
                "{error}"
            );
        }
    }

    #[test]
    fn the_last_hour_is_summed_in_slices_of_five_minutes() {
        let mut history = History::default();
        // Two hours of samples every five seconds: the first is gone.
        for step in 0..(2 * 720) {
            let load = if step % 2 == 0 { 2.0 } else { 4.0 };
            history.push(step * SAMPLE_MS, machine(load, 10, 0.5), u32::from(step % 3 == 0));
        }
        let now = (2 * 720 - 1) * SAMPLE_MS;
        assert!(history.samples.len() <= 721, "{}", history.samples.len());
        let slices = history.slices(now);
        assert!((12..=13).contains(&slices.len()), "{}", slices.len());
        let load = slices[5].load_per_cpu.unwrap();
        assert!((load.min - 0.2).abs() < 1e-9 && (load.max - 0.4).abs() < 1e-9, "{load:?}");
        assert!((load.avg - 0.3).abs() < 0.01, "{load:?}");
        assert_eq!(slices[5].builds, 1);
        assert!(slices.windows(2).all(|pair| pair[1].from_ms - pair[0].from_ms == SLICE_MS));
        // Away for more than an hour: nothing is left.
        assert!(!history.forget(now + HISTORY_MS + SAMPLE_MS));
    }

    #[test]
    fn hellos_sent_together_count_once() {
        let mut history = History::default();
        history.push(1_000, machine(1.0, 10, 0.5), 2);
        history.push(1_500, machine(3.0, 10, 0.5), 1);
        assert_eq!(history.samples.len(), 1);
        let slice = history.slices(1_500)[0];
        assert_eq!(slice.load_per_cpu.unwrap().max, 0.3);
        assert_eq!(slice.builds, 2);
    }

    fn able(agents: &[(&str, f64, f64)]) -> Vec<Candidate> {
        agents
            .iter()
            .map(|(name, load, free)| Candidate::new(name, Some(&machine(*load, 10, *free))))
            .collect()
    }

    #[test]
    fn a_build_is_offered_to_the_idlest_and_then_to_the_next() {
        let mut offers = Offers::default();
        let agents = [("mac", 4.0, 0.5), ("fedora", 1.0, 0.5), ("win", 6.0, 0.5)];
        assert_eq!(offers.offer("r1", able(&agents), 0), ["fedora"]);
        assert_eq!(offers.offer("r1", able(&agents), OFFER_MS - 1), ["fedora"], "it still has time");
        assert_eq!(offers.offer("r1", able(&agents), OFFER_MS), ["fedora", "mac"]);
        assert_eq!(offers.offer("r1", able(&agents), 2 * OFFER_MS), ["fedora", "mac", "win"]);
        // The one offered got busy: the next takes its place at once.
        assert_eq!(offers.offer("r2", able(&agents), 0), ["fedora"]);
        assert_eq!(offers.offer("r2", able(&[("mac", 4.0, 0.5)]), 1_000), ["mac"]);
        assert_eq!((offers.held("mac", "r1"), offers.held("mac", "r2")), (1, 1));
        offers.taken("r1");
        assert_eq!(offers.held("mac", "outro"), 1);
        offers.keep(|run| run != "r2");
        assert_eq!(offers.held("mac", "outro"), 0);
        assert!(offers.offer("r3", Vec::new(), 0).is_empty());
    }

    #[test]
    fn a_tie_in_load_goes_to_the_one_with_more_memory_and_those_that_tell_nothing_go_together() {
        let mut offers = Offers::default();
        assert_eq!(offers.offer("r1", able(&[("a", 1.0, 0.3), ("b", 1.0, 0.6)]), 0), ["b"]);
        let mut silent = vec![Candidate::new("a", None), Candidate::new("b", None)];
        assert_eq!(offers.offer("r2", silent.clone(), 0), ["a", "b"]);
        silent.extend(able(&[("c", 6.0, 0.2)]));
        assert_eq!(offers.offer("r3", silent, 0), ["c"], "who tells its load goes first");
    }
}
