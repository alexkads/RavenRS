//! How much of a machine its builds may take, and which of the queue goes in now (#1162).
//!
//! # Its role
//!
//! A number of executors says how many builds run at once and not how much they weigh: one leaves a
//! machine idle beside a `lint`, two put it on its knees with two whole checks. Here the machine says
//! how many cores and how much memory it gives to builds ([`Capacity`]), each build says how much it
//! takes ([`Weight`]), and the first of the queue that fits goes in.
//!
//! # How it works
//!
//! - **What fits.** A build goes in when what is left of the capacity is enough for it. One larger than
//!   the whole capacity goes in alone, when nothing runs.
//! - **Nobody waits for good.** A build that does not fit lets the smaller ones behind it go first, but
//!   only for [`Rules::patience_ms`]: past it nothing goes in before it.
//! - **What really happens on the machine.** Over [`Pressure`] nothing new starts, whoever is using it:
//!   the builds, or a program outside.
//! - **The control groups.** On Linux the limit may be in a group above the one the server or the agent
//!   is in. A build that says how much memory it takes waits for the group to have it, even when the
//!   machine has ([`MemoryGroup`]).
//!
//! - **Priority while it runs** (#1438). A build of higher priority than every one that runs goes in
//!   over the cores that are left, and over the load, when all of them give the CPU
//!   ([`Yield::Yes`]): they get a smaller share while it runs ([`yielding`](crate::yielding)). Memory
//!   is not given: one that does not fit in it waits. A build that does not share the machine
//!   ([`Yield::Exclusive`]) lets nothing in while it runs, and goes in only with the machine empty.
//! - **Only with memory that is really free.** A build that goes in that way, and any build that
//!   comes while one gives the CPU, needs the machine to have, measured and with no swap counted,
//!   what it says it takes and [`MARGIN_PART`] of all the memory besides. Without it, or on a machine
//!   that does not say how much it has free, it waits and the queue says why.
//!
//! A server that says none of this, with builds that do not either, works as it always did: by the
//! number of its executors.

use ravenrs_metrics::{GroupMemory, group_memory, memory_pressure_pct};
use rpw_plugin_api::{CiError, Weight, Yield, memory_words, parse_size};
use serde::{Deserialize, Serialize};

use crate::machines::{Machine, decimal};
use crate::yielding::Alone;

/// How long a build that does not fit lets smaller ones go first, unless said.
pub const PATIENCE_MS: i64 = 10 * 60 * 1000;

/// The part of all the memory of a machine that stays free, measured, besides what a build says it
/// takes, for it to go in beside builds that give the CPU (#1438).
pub const MARGIN_PART: f64 = 0.10;

/// The part of the memory of a machine its builds may take, unless said.
const MEMORY_PART: f64 = 0.75;

/// How much of a machine its builds may take, all together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capacity {
    /// How many cores.
    pub cpu: u32,
    /// How much memory, in bytes.
    pub memory_bytes: u64,
}

impl Capacity {
    /// Reads `cpu=8,memoria=12G`; what is left out (and `auto` leaves both) is all the cores of
    /// `machine` and 75% of its memory.
    pub fn parse(text: &str, machine: &Machine) -> Result<Self, String> {
        let wrong = || format!("a capacidade é cpu=N,memoria=TAMANHO, ou auto, e não {text}");
        let here = || std::thread::available_parallelism().map_or(1, |n| u32::try_from(n.get()).unwrap_or(1));
        let total = machine.mem_total_bytes.unwrap_or(u64::MAX);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a part of a size")]
        let part = if total == u64::MAX { total } else { (total as f64 * MEMORY_PART) as u64 };
        let mut capacity = Self { cpu: machine.cpus.unwrap_or_else(here), memory_bytes: part };
        for said in text.split(',').map(str::trim).filter(|said| !said.is_empty() && *said != "auto") {
            let (name, value) = said.split_once('=').ok_or_else(wrong)?;
            match name.trim() {
                "cpu" => {
                    capacity.cpu = value.trim().parse().ok().filter(|cores| *cores > 0).ok_or_else(wrong)?;
                }
                "memoria" | "memory" => {
                    capacity.memory_bytes = parse_size(value).filter(|size| *size > 0).ok_or_else(wrong)?;
                }
                _ => return Err(wrong()),
            }
        }
        Ok(capacity)
    }

    /// `8 núcleos e 12,0 GB`.
    pub fn words(&self) -> String {
        let cores = cores(self.cpu);
        if self.memory_bytes == u64::MAX {
            return cores;
        }
        format!("{cores} e {}", memory_words(self.memory_bytes))
    }
}

/// Over what no new build starts. A part that is `None` is not looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pressure {
    /// The memory in use, from 0 to 100: of the machine, or of the tightest control group.
    pub memory_pct: Option<f64>,
    /// The load for each CPU.
    pub load: Option<f64>,
    /// How much of the last ten seconds programs waited for memory, from 0 to 100 (Linux).
    pub stall_pct: Option<f64>,
}

impl Pressure {
    /// Reads `85%` (the memory), or `memoria=85%,carga=1.5,espera=20%`, or `off`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let wrong = || {
            format!(
                "a pressão máxima é a memória em uso, como 85%, ou memoria=85%,carga=1.5,espera=20%, ou off, e não {text}"
            )
        };
        let number = |text: &str| {
            let text = text.trim().trim_end_matches('%').replace(',', ".");
            text.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0)
        };
        let part = |text: &str| number(text).filter(|n| *n <= 100.0).ok_or_else(wrong);
        let mut pressure = Self::default();
        if matches!(text.trim(), "off" | "") {
            return Ok(pressure);
        }
        for said in text.split(',').map(str::trim) {
            match said.split_once('=') {
                None => pressure.memory_pct = Some(part(said)?),
                Some(("memoria" | "memory", value)) => pressure.memory_pct = Some(part(value)?),
                Some(("carga" | "load", value)) => pressure.load = Some(number(value).ok_or_else(wrong)?),
                Some(("espera" | "stall", value)) => pressure.stall_pct = Some(part(value)?),
                Some(_) => return Err(wrong()),
            }
        }
        Ok(pressure)
    }

    /// Why nothing new starts on `seen`: `máquina ocupada (memória 82%)`.
    #[cfg(test)]
    pub(crate) fn why(&self, seen: &Reading) -> Option<String> {
        self.pressed(seen).map(|pressed| pressed.why)
    }

    /// [`why`](Self::why), with whether the load is all there is to it.
    pub(crate) fn pressed(&self, seen: &Reading) -> Option<Pressed> {
        let busy =
            |what: String, cpu_only| Some(Pressed { why: format!("máquina ocupada ({what})"), cpu_only });
        if let (Some(most), Some(used)) = (self.memory_pct, seen.machine_memory_pct())
            && used > most
        {
            return busy(format!("memória {used:.0}%"), false);
        }
        if let (Some(most), Some(group)) = (self.memory_pct, &seen.group)
            && group.used_pct() > most
        {
            return busy(format!("memória de {} {:.0}%", group.name, group.used_pct()), false);
        }
        let stalled = match (self.stall_pct, seen.stall_pct) {
            (Some(most), Some(stall)) if stall > most => Some(stall),
            _ => None,
        };
        if let (Some(most), Some(load)) = (self.load, seen.machine.load_per_cpu())
            && load > most
        {
            return busy(format!("carga {}/CPU", decimal(load)), stalled.is_none());
        }
        stalled.and_then(|stall| busy(format!("esperando memória {stall:.0}% do tempo"), false))
    }
}

/// Why nothing new starts on a machine, whatever it weighs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pressed {
    /// In words: `máquina ocupada (carga 1,2/CPU)`.
    pub(crate) why: String,
    /// It is only the load: a build the ones that run give the CPU to goes in all the same (#1438).
    pub(crate) cpu_only: bool,
}

/// A build that runs on a machine, for who decides what goes in beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Occupant {
    pub(crate) weight: Weight,
    pub(crate) priority: i32,
    pub(crate) yields: Yield,
    /// A stage of it has the machine alone, or waits for it.
    pub(crate) alone: Option<Alone>,
    /// `app #3`.
    pub(crate) name: String,
}

/// A build that asks to go in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Asking {
    pub(crate) weight: Weight,
    pub(crate) priority: i32,
    pub(crate) yields: Yield,
    /// A stage of it will have the machine alone, which an agent from before #1438 cannot do.
    pub(crate) stage_alone: bool,
}

/// The control group that leaves a process the least memory, as a hello says it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemoryGroup {
    /// What it is called: `user-1000.slice`.
    pub name: String,
    /// What its processes hold, in bytes.
    pub used_bytes: u64,
    /// The most they hold before the system holds them back, in bytes.
    pub limit_bytes: u64,
    /// How much of the last ten seconds some of them waited for memory, from 0 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stall_pct: Option<f64>,
}

impl From<GroupMemory> for MemoryGroup {
    fn from(group: GroupMemory) -> Self {
        Self {
            name: group.name,
            used_bytes: group.used_bytes,
            limit_bytes: group.limit_bytes,
            stall_pct: group.pressure_pct,
        }
    }
}

impl MemoryGroup {
    /// The tightest group of this process, when one has a limit.
    pub fn here() -> Option<Self> {
        group_memory().map(Self::from)
    }

    /// The memory left in it, in bytes.
    pub fn free_bytes(&self) -> u64 {
        self.limit_bytes.saturating_sub(self.used_bytes)
    }

    fn used_pct(&self) -> f64 {
        if self.limit_bytes == 0 { 100.0 } else { self.used_bytes as f64 / self.limit_bytes as f64 * 100.0 }
    }
}

/// How a machine is, for who decides what starts on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// Its load, CPU and memory.
    pub machine: Machine,
    /// The control group that leaves the least memory.
    pub group: Option<MemoryGroup>,
    /// How much of the last ten seconds programs waited for memory, from 0 to 100.
    pub stall_pct: Option<f64>,
}

impl Reading {
    /// `machine`, with the groups and the pressure as this process sees them now.
    pub(crate) fn around(machine: Machine) -> Self {
        let group = MemoryGroup::here();
        let stalls = [memory_pressure_pct(), group.as_ref().and_then(|group| group.stall_pct)];
        Self { machine, group, stall_pct: stalls.into_iter().flatten().reduce(f64::max) }
    }

    pub(crate) fn machine_memory_pct(&self) -> Option<f64> {
        self.machine.mem_free_ratio().map(|free| (1.0 - free) * 100.0)
    }
}

/// What a server lets in, besides its number of executors. Kept when somebody changes it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// How much of the machine its builds may take; `None` counts only the executors.
    pub capacity: Option<Capacity>,
    /// Over what nothing new starts.
    pub pressure: Pressure,
    /// How long a build that does not fit lets smaller ones go first.
    pub patience_ms: i64,
}

impl Default for Rules {
    fn default() -> Self {
        Self { capacity: None, pressure: Pressure::default(), patience_ms: PATIENCE_MS }
    }
}

impl Rules {
    /// These rules with what `capacity`, `pressure` and `patience` say in the place of theirs, each as
    /// it is written in a command; `off` takes the capacity away.
    pub fn with(
        mut self,
        capacity: Option<&str>,
        pressure: Option<&str>,
        patience: Option<&str>,
        machine: &Machine,
    ) -> Result<Self, CiError> {
        if let Some(text) = capacity {
            self.capacity = match text.trim() {
                "off" => None,
                text => {
                    Some(Capacity::parse(text, machine).map_err(|why| CiError::settings("capacity", why))?)
                }
            };
        }
        if let Some(text) = pressure {
            self.pressure = Pressure::parse(text).map_err(|why| CiError::settings("max_pressure", why))?;
        }
        if let Some(text) = patience {
            let wrong = || CiError::settings("max_wait", format!("é um prazo, como 10m ou 1h, e não {text}"));
            let period = ravenrs_schedule::parse_period(text).map_err(|_| wrong())?;
            self.patience_ms = i64::try_from(period.as_millis()).map_err(|_| wrong())?;
        }
        Ok(self)
    }

    /// `8 núcleos e 12,0 GB, nada novo com memória acima de 85%`.
    pub fn words(&self) -> String {
        let mut words = vec![
            self.capacity.map_or_else(|| "só o número de executores".to_owned(), |capacity| capacity.words()),
        ];
        let over = [
            self.pressure.memory_pct.map(|most| format!("memória acima de {most:.0}%")),
            self.pressure.load.map(|most| format!("carga acima de {}/CPU", decimal(most))),
            self.pressure.stall_pct.map(|most| format!("espera por memória acima de {most:.0}%")),
        ];
        let over: Vec<String> = over.into_iter().flatten().collect();
        if !over.is_empty() {
            words.push(format!("nada novo com {}", over.join(" ou ")));
        }
        words.join(", ")
    }

    /// Whether they say anything: without it the queue goes by the executors alone.
    pub fn any(&self) -> bool {
        self.capacity.is_some() || self.pressure != Pressure::default()
    }
}

/// Why a build does not start now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// It does not fit beside what runs: past its patience, nothing goes in before it.
    Full(String),
    /// The machine is busy, or its group has no memory: that is not for the order of the queue.
    Busy(String),
}

impl Held {
    pub(crate) fn words(self) -> String {
        match self {
            Self::Full(why) | Self::Busy(why) => why,
        }
    }
}

/// What a machine has left for builds.
#[derive(Clone, Debug, Default)]
pub(crate) struct Room {
    pub(crate) capacity: Option<Capacity>,
    /// Each build that runs on it.
    pub(crate) running: Vec<Occupant>,
    pub(crate) group: Option<MemoryGroup>,
    /// Why nothing new starts, whatever it weighs.
    pub(crate) pressed: Option<Pressed>,
    /// Whether the machine lowers the share of a build that gives the CPU: one that does not (an
    /// agent from before #1438) gets nothing over what it has left.
    pub(crate) lowers: bool,
    /// The memory a program can still take on the machine with no swap, and all its memory, in
    /// bytes, as measured there; `None` when the machine does not say.
    pub(crate) memory: Option<(u64, u64)>,
}

impl Room {
    pub(crate) fn used(&self) -> Weight {
        self.running.iter().fold(Weight { cpu: 0, memory_bytes: 0 }, |sum, one| Weight {
            cpu: sum.cpu.saturating_add(one.weight.cpu),
            memory_bytes: sum.memory_bytes.saturating_add(one.weight.memory_bytes),
        })
    }

    /// Whether every build that runs gives the CPU to `asking`: it is of higher priority than all
    /// of them and they all yield. `Err` names one that is of lower priority and does not.
    fn gives_way(&self, asking: &Asking) -> Result<bool, &str> {
        if !self.lowers || self.running.is_empty() || asking.yields == Yield::Exclusive {
            return Ok(false);
        }
        if self.running.iter().any(|one| one.priority >= asking.priority) {
            return Ok(false);
        }
        match self.running.iter().find(|one| one.yields != Yield::Yes) {
            Some(one) => Err(&one.name),
            None => Ok(true),
        }
    }

    /// Whether a build of lower priority runs beside one of higher: it gives the CPU now.
    fn somebody_gives(&self) -> bool {
        let mut priorities = self.running.iter().map(|one| one.priority);
        let first = priorities.next();
        self.lowers && priorities.any(|other| Some(other) != first)
    }

    /// Why the memory that is really free does not let a build of `weight` in beside builds that
    /// give the CPU; `over` when it goes in over the cores or the load.
    fn short_of_memory(&self, weight: &Weight, over: bool) -> Option<Held> {
        let Some((free, total)) = self.memory else {
            return over.then(|| {
                Held::Busy("a máquina não diz quanta memória tem livre: nada entra acima do que sobra".into())
            });
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a part of a size")]
        let margin = (total as f64 * MARGIN_PART) as u64;
        let needed = weight.memory_bytes.saturating_add(margin);
        if free >= needed {
            return None;
        }
        let parts = if weight.memory_bytes == 0 {
            format!("{} de folga", memory_words(margin))
        } else {
            format!("{} dele e {} de folga", memory_words(weight.memory_bytes), memory_words(margin))
        };
        Some(Held::Busy(format!(
            "pouca memória livre para rodar ao lado de quem cede a CPU: há {}, e são precisos {parts}",
            memory_words(free)
        )))
    }

    /// Why the build `asking` does not start now; `None` when it does.
    pub(crate) fn why_not(&self, asking: &Asking) -> Option<Held> {
        let keeps = |one: &&Occupant| one.yields == Yield::Exclusive || one.alone == Some(Alone::Has);
        if let Some(one) = self.running.iter().find(keeps) {
            return Some(Held::Busy(format!("espera {}, que não divide a máquina", one.name)));
        }
        // One that waits for the machine would wait for ever if others kept coming; one of higher
        // priority still goes ahead of it.
        let waits = |one: &&Occupant| one.alone == Some(Alone::Waits) && one.priority >= asking.priority;
        if let Some(one) = self.running.iter().find(waits) {
            return Some(Held::Busy(format!("espera {}, que espera a máquina só para ele", one.name)));
        }
        if asking.stage_alone && !self.lowers {
            return Some(Held::Busy(
                "o agente é de uma versão que não reserva a máquina para um estágio (exclusive): atualize-o"
                    .into(),
            ));
        }
        if asking.yields == Yield::Exclusive && !self.running.is_empty() {
            let who = match self.running.as_slice() {
                [one] => format!("{} terminar", one.name),
                many => format!("{} builds terminarem", many.len()),
            };
            return Some(Held::Full(format!("não divide a máquina: espera {who}")));
        }
        let gives_way = self.gives_way(asking);
        let ahead = gives_way == Ok(true);
        let weight = &asking.weight;
        if let Some(pressed) = self.pressed.as_ref().filter(|pressed| !(pressed.cpu_only && ahead)) {
            return Some(Held::Busy(pressed.why.clone()));
        }
        // Over the load or over the cores, or beside one that already gives: only with memory
        // really free on the machine, whatever the builds said they take.
        let over_cores =
            self.capacity.is_some_and(|capacity| weight.cpu > capacity.cpu.saturating_sub(self.used().cpu));
        let over = ahead && (self.pressed.is_some() || over_cores);
        if (over || self.somebody_gives())
            && let Some(held) = self.short_of_memory(weight, over)
        {
            return Some(held);
        }
        if let Some(capacity) = self.capacity.filter(|_| !self.running.is_empty()) {
            let used = self.used();
            let left = capacity.cpu.saturating_sub(used.cpu);
            if weight.cpu > left && !ahead {
                let keeps =
                    gives_way.err().map(|name| format!(", e {name} não cede a CPU")).unwrap_or_default();
                return Some(Held::Full(format!(
                    "não cabe: pede {}, {}{keeps}",
                    cores(weight.cpu),
                    left_over(left)
                )));
            }
            let left = capacity.memory_bytes.saturating_sub(used.memory_bytes);
            if weight.memory_bytes > left {
                return Some(Held::Full(format!(
                    "não cabe: pede {} de memória, sobram {}",
                    memory_words(weight.memory_bytes),
                    memory_words(left)
                )));
            }
        }
        // A build the group never has room for goes in alone, as one larger than the capacity does.
        let group = self.group.as_ref().filter(|group| {
            weight.memory_bytes > group.free_bytes()
                && !(self.running.is_empty() && weight.memory_bytes >= group.limit_bytes)
        })?;
        Some(Held::Busy(format!(
            "não cabe: pede {} de memória, e {} está em {} de {}",
            memory_words(weight.memory_bytes),
            group.name,
            memory_words(group.used_bytes),
            memory_words(group.limit_bytes)
        )))
    }
}

pub(crate) fn cores(count: u32) -> String {
    format!("{count} {}", if count == 1 { "núcleo" } else { "núcleos" })
}

fn left_over(left: u32) -> String {
    match left {
        0 => "não sobra nenhum".to_owned(),
        1 => "sobra 1".to_owned(),
        n => format!("sobram {n}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn machine() -> Machine {
        Machine {
            cpus: Some(10),
            mem_total_bytes: Some(16 * GB),
            mem_free_bytes: Some(4 * GB),
            load1: Some(5.0),
            ..Machine::default()
        }
    }

    fn weight(cpu: u32, gb: u64) -> Asking {
        Asking { weight: Weight { cpu, memory_bytes: gb * GB }, ..Asking::default() }
    }

    fn runs(name: &str, cpu: u32, gb: u64, priority: i32, yields: Yield) -> Occupant {
        Occupant { weight: weight(cpu, gb).weight, priority, yields, alone: None, name: name.to_owned() }
    }

    fn urgent(cpu: u32, gb: u64) -> Asking {
        Asking { priority: 5, ..weight(cpu, gb) }
    }

    #[test]
    fn one_of_higher_priority_goes_in_over_the_cores_when_all_that_run_give_way() {
        let capacity = Some(Capacity { cpu: 8, memory_bytes: 12 * GB });
        let long = runs("longo #1", 8, 4, 0, Yield::Yes);
        let memory = Some((12 * GB, 16 * GB));
        let mut room =
            Room { capacity, running: vec![long.clone()], lowers: true, memory, ..Room::default() };
        assert_eq!(room.why_not(&urgent(2, 1)), None, "over the cores");
        assert!(matches!(room.why_not(&weight(2, 1)), Some(Held::Full(_))), "the same priority waits");
        assert_eq!(
            room.why_not(&urgent(2, 9)),
            Some(Held::Full("não cabe: pede 9,0 GB de memória, sobram 8,0 GB".into())),
            "memory is not given"
        );
        // Over the load too, and over nothing else.
        room.pressed = Some(Pressed { why: "máquina ocupada (carga 1,2/CPU)".into(), cpu_only: true });
        assert_eq!(room.why_not(&urgent(2, 1)), None);
        assert!(matches!(room.why_not(&weight(1, 0)), Some(Held::Busy(_))));
        room.pressed = Some(Pressed { why: "máquina ocupada (memória 91%)".into(), cpu_only: false });
        assert!(matches!(room.why_not(&urgent(2, 1)), Some(Held::Busy(_))));
        room.pressed = None;
        // A machine that does not lower anybody takes nothing over what it has.
        room.lowers = false;
        assert!(matches!(room.why_not(&urgent(2, 1)), Some(Held::Full(_))));
        room.lowers = true;
        // One that runs with the same priority, or more: nobody gives way.
        room.running.push(runs("outro #2", 0, 0, 5, Yield::Yes));
        assert!(matches!(room.why_not(&urgent(2, 1)), Some(Held::Full(_))));
    }

    #[test]
    fn nothing_goes_in_beside_one_that_gives_the_cpu_without_memory_really_free() {
        let capacity = Some(Capacity { cpu: 8, memory_bytes: 12 * GB });
        let long = runs("longo #1", 8, 4, 0, Yield::Yes);
        let room = |free_gb: u64, running: Vec<Occupant>| Room {
            capacity,
            running,
            lowers: true,
            memory: Some((free_gb * GB / 2, 16 * GB)),
            ..Room::default()
        };
        // 16 GB: 1,6 GB stay free besides what the build takes. It says 1 GB: 2,6 GB are needed.
        assert_eq!(room(6, vec![long.clone()]).why_not(&urgent(2, 1)), None, "3 GB free");
        assert_eq!(
            room(5, vec![long.clone()]).why_not(&urgent(2, 1)),
            Some(Held::Busy(
                "pouca memória livre para rodar ao lado de quem cede a CPU: há 2,5 GB, e são precisos 1,0 GB dele e 1,6 GB de folga"
                    .into()
            )),
            "what the builds said they take is not enough: the machine is measured"
        );
        assert_eq!(
            room(3, vec![long.clone()]).why_not(&urgent(2, 0)),
            Some(Held::Busy(
                "pouca memória livre para rodar ao lado de quem cede a CPU: há 1,5 GB, e são precisos 1,6 GB de folga"
                    .into()
            )),
            "one that says nothing of memory still leaves the margin"
        );
        // A machine that does not say how much it has free takes nothing over what it has left.
        let blind = Room { memory: None, ..room(6, vec![long.clone()]) };
        assert!(matches!(blind.why_not(&urgent(2, 1)), Some(Held::Busy(why)) if why.contains("não diz")));
        // With the two running, a third comes only with the memory free: whatever its priority, and
        // even when it fits in what the capacity has left.
        let both = vec![runs("longo #1", 2, 1, 0, Yield::Yes), runs("curto #2", 2, 1, 5, Yield::Yes)];
        assert!(
            matches!(room(3, both.clone()).why_not(&weight(1, 0)), Some(Held::Busy(why)) if why.contains("pouca memória"))
        );
        assert!(matches!(
            room(3, both.clone()).why_not(&Asking { priority: 9, ..weight(1, 0) }),
            Some(Held::Busy(_))
        ));
        assert_eq!(room(6, both).why_not(&weight(1, 0)), None);
        // One build alone, or builds of one priority: as it always was, with nothing measured.
        assert_eq!(room(0, vec![runs("a #1", 2, 1, 0, Yield::Yes)]).why_not(&weight(1, 0)), None);
        assert_eq!(room(0, Vec::new()).why_not(&urgent(8, 4)), None);
    }

    #[test]
    fn one_that_never_yields_keeps_its_share_and_one_that_is_exclusive_keeps_the_machine() {
        let capacity = Some(Capacity { cpu: 8, memory_bytes: 12 * GB });
        let firm = runs("firme #7", 6, 0, 0, Yield::No);
        let mut room = Room { capacity, running: vec![firm], lowers: true, ..Room::default() };
        assert_eq!(room.why_not(&urgent(2, 0)), None, "it fits: beside it");
        assert_eq!(
            room.why_not(&urgent(4, 0)),
            Some(Held::Full("não cabe: pede 4 núcleos, sobram 2, e firme #7 não cede a CPU".into()))
        );
        room.running = vec![runs("medida #3", 1, 0, 0, Yield::Exclusive)];
        let top = Asking { priority: i32::MAX, ..weight(1, 0) };
        assert_eq!(
            room.why_not(&top),
            Some(Held::Busy("espera medida #3, que não divide a máquina".into())),
            "not even the highest priority"
        );
        // And one that is exclusive waits for the machine to be empty, with or without a capacity.
        let alone = Asking { yields: Yield::Exclusive, ..urgent(1, 0) };
        let mut room =
            Room { running: vec![runs("longo #1", 1, 0, 0, Yield::Yes)], lowers: true, ..Room::default() };
        assert_eq!(
            room.why_not(&alone),
            Some(Held::Full("não divide a máquina: espera longo #1 terminar".into()))
        );
        room.running.clear();
        assert_eq!(room.why_not(&alone), None);
    }

    #[test]
    fn a_stage_that_has_the_machine_alone_keeps_everybody_out_and_one_that_waits_lets_the_urgent_ahead() {
        let bench = |alone| Occupant { alone: Some(alone), ..runs("bateria #97", 1, 0, 0, Yield::Yes) };
        let memory = Some((12 * GB, 16 * GB));
        let room = |alone| Room { running: vec![bench(alone)], lowers: true, memory, ..Room::default() };
        assert_eq!(
            room(Alone::Has).why_not(&urgent(1, 0)),
            Some(Held::Busy("espera bateria #97, que não divide a máquina".into()))
        );
        assert_eq!(
            room(Alone::Waits).why_not(&weight(1, 0)),
            Some(Held::Busy("espera bateria #97, que espera a máquina só para ele".into()))
        );
        assert_eq!(room(Alone::Waits).why_not(&urgent(1, 0)), None, "the urgent one goes ahead");
        // An agent that does not know such a stage does not get the build.
        let asks = Asking { stage_alone: true, ..weight(1, 0) };
        assert!(matches!(Room::default().why_not(&asks), Some(Held::Busy(why)) if why.contains("atualize")));
        assert_eq!(Room { lowers: true, ..Room::default() }.why_not(&asks), None);
    }

    #[test]
    fn the_capacity_is_what_was_said_and_the_machine_for_the_rest() {
        let read = |text: &str| Capacity::parse(text, &machine());
        assert_eq!(read("cpu=8,memoria=12G"), Ok(Capacity { cpu: 8, memory_bytes: 12 * GB }));
        assert_eq!(read("auto"), Ok(Capacity { cpu: 10, memory_bytes: 12 * GB }));
        assert_eq!(read("memory=2G"), Ok(Capacity { cpu: 10, memory_bytes: 2 * GB }));
        for wrong in ["cpu=0", "cpu=muitos", "disco=3G", "8"] {
            assert!(read(wrong).is_err_and(|why| why.contains(wrong)), "{wrong}");
        }
        assert_eq!(read("cpu=8,memoria=12G").map(|c| c.words()), Ok("8 núcleos e 12,0 GB".to_owned()));
    }

    #[test]
    fn over_the_pressure_the_reason_has_the_number() {
        let seen = Reading { machine: machine(), ..Reading::default() };
        let why = |text: &str, seen: &Reading| Pressure::parse(text).ok().and_then(|p| p.why(seen));
        assert_eq!(why("70%", &seen).as_deref(), Some("máquina ocupada (memória 75%)"));
        assert_eq!(why("80", &seen), None);
        assert_eq!(why("carga=0.4", &seen).as_deref(), Some("máquina ocupada (carga 0,50/CPU)"));
        assert_eq!(why("off", &seen), None);
        let group = MemoryGroup {
            name: "user-1000.slice".into(),
            used_bytes: 9 * GB,
            limit_bytes: 10 * GB,
            stall_pct: None,
        };
        let seen = Reading { group: Some(group), stall_pct: Some(41.0), ..seen };
        assert_eq!(why("85%", &seen).as_deref(), Some("máquina ocupada (memória de user-1000.slice 90%)"));
        assert_eq!(
            why("espera=20%", &seen).as_deref(),
            Some("máquina ocupada (esperando memória 41% do tempo)")
        );
        for wrong in ["muita", "120%", "disco=3"] {
            assert!(Pressure::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn what_fits_goes_in_and_one_too_large_goes_in_alone() {
        let capacity = Some(Capacity { cpu: 8, memory_bytes: 12 * GB });
        let mut room = Room { capacity, ..Room::default() };
        assert_eq!(room.why_not(&weight(16, 64)), None, "alone, whatever it weighs");
        room.running = vec![runs("a #1", 6, 8, 0, Yield::Yes)];
        assert_eq!(room.why_not(&weight(2, 4)), None);
        assert_eq!(
            room.why_not(&weight(8, 0)),
            Some(Held::Full("não cabe: pede 8 núcleos, sobram 2".into()))
        );
        assert_eq!(
            room.why_not(&weight(1, 6)),
            Some(Held::Full("não cabe: pede 6,0 GB de memória, sobram 4,0 GB".into()))
        );
        room.pressed = Some(Pressed { why: "máquina ocupada (memória 82%)".into(), cpu_only: false });
        assert!(matches!(room.why_not(&weight(1, 0)), Some(Held::Busy(_))));
    }

    #[test]
    fn the_group_above_counts_even_with_memory_on_the_machine_and_no_capacity() {
        let group = MemoryGroup {
            name: "user-1000.slice".into(),
            used_bytes: 8 * GB,
            limit_bytes: 9 * GB,
            stall_pct: None,
        };
        let room = Room { group: Some(group), ..Room::default() };
        assert_eq!(room.why_not(&weight(4, 1)), None);
        assert_eq!(room.why_not(&Asking::default()), None, "one that declares no memory is as it was");
        let why = room.why_not(&weight(4, 6)).map(Held::words).unwrap_or_default();
        assert_eq!(why, "não cabe: pede 6,0 GB de memória, e user-1000.slice está em 8,0 GB de 9,0 GB");
        assert_eq!(room.why_not(&weight(4, 20)), None, "it would never have the room: alone, it goes");
    }
}
