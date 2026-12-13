//! How busy the whole machine is: its load, its CPU and its memory, with no program started.

/// How busy a machine is at one moment. A field the system does not tell is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MachineSample {
    /// The load average of the last minute: how many threads ran or waited for a CPU. `None` on
    /// Windows, which has no load average.
    pub load1: Option<f64>,
    /// The load average of the last five minutes. `None` on Windows.
    pub load5: Option<f64>,
    /// How many logical CPUs it has.
    pub cpus: Option<u32>,
    /// How much of its CPU was free since the sample before, from 0 to 100. `None` in the first
    /// sample, which has nothing to compare with.
    pub cpu_free_pct: Option<f64>,
    /// The memory a program can still take without the system swapping, in bytes: free plus what
    /// the caches give back.
    pub mem_free_bytes: Option<u64>,
    /// All its memory, in bytes.
    pub mem_total_bytes: Option<u64>,
}

/// Takes samples of the machine it runs on: what a build agent does every few seconds to know
/// whether there is room for a build. It keeps the sample before, for the CPU, and starts no
/// program: Linux reads `/proc`, macOS and Windows ask the kernel. Needs the feature `machine`.
#[cfg(feature = "machine")]
pub struct MachineSampler {
    system: sysinfo::System,
    /// Whether there is a sample before, which the CPU is compared with.
    warm: bool,
}

#[cfg(feature = "machine")]
impl std::fmt::Debug for MachineSampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MachineSampler").field("warm", &self.warm).finish_non_exhaustive()
    }
}

#[cfg(feature = "machine")]
impl Default for MachineSampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "machine")]
impl MachineSampler {
    /// A sampler with no sample yet. It holds a few kilobytes, with the processes left out.
    pub fn new() -> Self {
        Self { system: sysinfo::System::new(), warm: false }
    }

    /// What the machine is called, without its domain: `fedora` for `fedora.local`.
    pub fn host_name() -> Option<String> {
        let name = sysinfo::System::host_name()?;
        let short = name.split('.').next().unwrap_or_default().trim();
        (!short.is_empty()).then(|| short.to_owned())
    }

    /// The machine now. The CPU is counted since the sample before, so take them at least a
    /// quarter of a second apart.
    pub fn sample(&mut self) -> MachineSample {
        use sysinfo::{CpuRefreshKind, MemoryRefreshKind, System};
        self.system.refresh_cpu_specifics(CpuRefreshKind::nothing().with_cpu_usage());
        self.system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        let used = f64::from(self.system.global_cpu_usage());
        let cpu_free_pct = (self.warm && used.is_finite()).then(|| (100.0 - used).clamp(0.0, 100.0));
        self.warm = true;
        let load = (!cfg!(windows)).then(System::load_average);
        let total = self.system.total_memory();
        // On macOS what `sysinfo` calls available counts the memory in use as well: what is left
        // of the total, as Activity Monitor counts it, says whether there is room.
        let free = if cfg!(target_os = "macos") {
            total.saturating_sub(self.system.used_memory())
        } else {
            self.system.available_memory()
        };
        let cpus = match self.system.cpus().len() {
            0 => std::thread::available_parallelism().ok().map(std::num::NonZero::get),
            count => Some(count),
        };
        MachineSample {
            load1: load.as_ref().map(|load| load.one),
            load5: load.as_ref().map(|load| load.five),
            cpus: cpus.and_then(|count| u32::try_from(count).ok()),
            cpu_free_pct,
            mem_free_bytes: (total > 0).then_some(free),
            mem_total_bytes: (total > 0).then_some(total),
        }
    }
}

/// The load averages of one and five minutes in the text a machine gives of them: `/proc/loadavg`
/// on Linux (`0.52 0.58 0.59 1/389 12345`) and `sysctl -n vm.loadavg` on macOS
/// (`{ 4.60 3.10 2.00 }`, with a comma in some languages). For a machine asked over SSH. `None`
/// when it is neither.
pub fn parse_load_average(text: &str) -> Option<(f64, f64)> {
    let mut numbers = text.split_whitespace().filter(|word| !matches!(*word, "{" | "}")).map(|word| {
        word.replace(',', ".").parse::<f64>().ok().filter(|load| load.is_finite() && *load >= 0.0)
    });
    Some((numbers.next()??, numbers.next()??))
}
