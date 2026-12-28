//! How busy the agent's machine is, and whether it takes a build now (#1215).
//!
//! At every hello the agent measures its machine, starting no program, and applies its own rule
//! ([`IdleRule`]): over the load, or with too little memory free, it stays connected and says
//! `free = 0` with why. The server then gives the build to another machine, or says which machine
//! it waits for.
//!
//! - `--max-load 0.7`: the load for each CPU it takes builds under; `off` for no limit.
//! - `--min-free-memory 15%`: the memory it must have more than free; `off` for no limit.
//! - `--capacidade cpu=8,memoria=12G`: how much of the machine its builds may take together, each by
//!   what its pipeline declares (#1162); the server gives it only what fits. Without `--executores`
//!   there are as many as its cores.
//! - `--machine NAME`: what the machine is called, for agents that share it. Without it, the
//!   machine has the agent's name.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use ravenrs_metrics::{MachineSampler, group_memory_in, parse_load_average};
use rpw_core::capacity::{Capacity, MemoryGroup};
use rpw_core::machines::{IdleRule, Machine};

use crate::limits::value;

/// What the agent's words say of its machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Load {
    /// When the machine is idle enough for a build.
    pub rule: IdleRule,
    /// How much of the machine its builds may take together; `None` counts only the executors.
    pub capacity: Option<Capacity>,
    /// What the machine is called, when it is not the agent's name.
    pub machine: Option<String>,
    /// The file the load average is read from, as `/proc/loadavg` has it, in place of the system's
    /// (`--load-from`, for tests). A second line, `FREE TOTAL` in bytes, says its memory too.
    pub from: Option<PathBuf>,
    /// The tree the control groups are read from, with the agent in `agent.service`, in place of the
    /// system's (`--groups-from`, for tests).
    pub groups_from: Option<PathBuf>,
}

impl Load {
    /// What `args` say: `--max-load 0.7`, `--min-free-memory 15%`, `--capacidade cpu=8,memoria=12G`,
    /// `--machine NAME`, `--load-from FILE` and `--groups-from FOLDER`.
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let capacity = value(args, "--capacidade")?
            .map(|text| Capacity::parse(text, &MachineSampler::new().sample().into()))
            .transpose()
            .map_err(|why| format!("--capacidade: {why}"))?;
        Ok(Self {
            capacity,
            rule: IdleRule::parse(value(args, "--max-load")?, value(args, "--min-free-memory")?)?,
            machine: value(args, "--machine")?
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty()),
            from: value(args, "--load-from")?.map(PathBuf::from),
            groups_from: value(args, "--groups-from")?.map(PathBuf::from),
        })
    }

    /// The control group that leaves the agent the least memory, when one has a limit.
    pub fn group(&self) -> Option<MemoryGroup> {
        match &self.groups_from {
            Some(root) => group_memory_in(root, "agent.service").map(MemoryGroup::from),
            None => MemoryGroup::here(),
        }
    }
}

/// Measures the machine, and remembers whether it was busy.
#[derive(Debug, Default)]
pub struct Gauge {
    sampler: Mutex<MachineSampler>,
    busy: Mutex<bool>,
}

/// What the agent says of its machine in a hello.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// How busy it is.
    pub machine: Machine,
    /// Why it takes no build now.
    pub busy: Option<String>,
    /// What to say in the agent's own output: only when it got busy or idle again.
    pub news: Option<String>,
}

impl Gauge {
    /// The machine now, by the rule of `load`.
    pub fn read(&self, load: &Load) -> Reading {
        let mut machine: Machine =
            self.sampler.lock().unwrap_or_else(PoisonError::into_inner).sample().into();
        if let Some(file) = &load.from {
            let told = std::fs::read_to_string(file).ok().and_then(|text| parse_load_average(&text));
            (machine.load1, machine.load5) = (told.map(|(one, _)| one), told.map(|(_, five)| five));
            // A second line says the memory free and all of it, in bytes.
            let memory = std::fs::read_to_string(file).ok().and_then(|text| {
                let mut sizes = text.lines().nth(1)?.split_whitespace().map(|size| size.parse::<u64>().ok());
                Some((sizes.next()??, sizes.next()??))
            });
            if let Some((free, total)) = memory {
                (machine.mem_free_bytes, machine.mem_total_bytes) = (Some(free), Some(total));
            }
        }
        let busy = load.rule.why_busy(&machine);
        let was =
            std::mem::replace(&mut *self.busy.lock().unwrap_or_else(PoisonError::into_inner), busy.is_some());
        let news = match (&busy, was) {
            (Some(why), false) => Some(format!(
                "máquina ocupada ({}): nenhum build novo até ela baixar",
                machine.busy_words(why)
            )),
            (None, true) => Some("máquina ociosa de novo: pegando builds".to_owned()),
            _ => None,
        };
        Reading { machine, busy, news }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn the_words_say_the_rule_and_the_machine_and_a_wrong_one_says_what_it_takes() {
        assert_eq!(Load::from_args(&[]).unwrap(), Load::default());
        let args = ["--max-load", "1.2", "--min-free-memory", "off", "--machine", "fedora"];
        let load = Load::from_args(&words(&args)).unwrap();
        assert_eq!(load.rule, IdleRule { max_load: Some(1.2), min_free_memory: None });
        assert_eq!(load.machine.as_deref(), Some("fedora"));
        let load = Load::from_args(&words(&["--capacidade", "cpu=6,memoria=2G"])).unwrap();
        assert_eq!(load.capacity, Some(Capacity { cpu: 6, memory_bytes: 2 << 30 }));
        assert!(Load::from_args(&words(&["--capacidade", "cpu=muitos"])).is_err());
        let error = Load::from_args(&words(&["--max-load", "alta"])).unwrap_err();
        assert!(error.starts_with("--max-load alta"), "{error}");
    }

    #[test]
    fn it_says_it_got_busy_once_and_idle_once() {
        let file = std::env::temp_dir().join(format!("rpw-agent-carga-{}", std::process::id()));
        let load = Load {
            rule: IdleRule { max_load: Some(0.7), min_free_memory: None },
            from: Some(file.clone()),
            ..Load::default()
        };
        let gauge = Gauge::default();
        std::fs::write(&file, "9999.00 9000.00 8000.00 1/389 12345\n").unwrap();
        let busy = gauge.read(&load);
        assert_eq!(busy.machine.load1, Some(9999.0));
        assert!(busy.busy.as_deref().is_some_and(|why| why.starts_with("load 9999 on ")), "{busy:?}");
        assert!(busy.news.is_some_and(|news| news.starts_with("máquina ocupada (carga ")));
        assert_eq!(gauge.read(&load).news, None, "said once");
        std::fs::write(&file, "0.00 0.00 0.00 1/389 12345\n").unwrap();
        let idle = gauge.read(&load);
        assert_eq!((idle.busy, idle.news.is_some()), (None, true));
        assert_eq!(gauge.read(&load).news, None);
        let _ = std::fs::remove_file(&file);
    }
}
