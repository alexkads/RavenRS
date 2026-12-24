//! What a machine has for the builds (#1216): its system, its tools, its plugins and which of its
//! caches are warm. An agent says it when it joins and every minute; the server reads its own the
//! same way. The scheduler reads them as tags, the way it reads the labels somebody gave the
//! agent: `os:macos`, `arch:arm64`, `tool:cargo`, `plugin:docker`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How long after a write a cache is still warm.
const WARM_FOR_MS: i64 = 24 * 60 * 60_000;

/// How long a tool has to say its version.
const ASK: Duration = Duration::from_secs(5);

/// How long the benchmark of the CPU takes.
const BENCH: Duration = Duration::from_millis(200);

/// The rounds in a millisecond of the machine the score is 1.0 on (an M2 Pro, a release build).
const ROUNDS_PER_MS: f64 = 900_000.0;

/// The programs an agent looks for, with what asks each for its version.
const TOOLS: [(&str, &[&str]); 11] = [
    ("cargo", &["--version"]),
    ("rustc", &["--version"]),
    ("node", &["--version"]),
    ("pnpm", &["--version"]),
    ("docker", &["--version"]),
    ("podman", &["--version"]),
    ("xcodebuild", &["-version"]),
    ("xcrun", &["--version"]),
    ("git", &["--version"]),
    ("java", &["--version"]),
    ("flutter", &[]),
];

/// The names of the programs an agent looks for on its `PATH` (`tool:<name>`).
pub fn tool_names() -> impl Iterator<Item = &'static str> {
    TOOLS.iter().map(|(name, _)| *name)
}

/// What a machine has for the builds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    /// Its system: `macos`, `linux`, `windows`.
    pub os: String,
    /// Its processor: `arm64`, `x86_64`.
    pub arch: String,
    /// How many CPUs it has.
    pub cpus: u32,
    /// How fast one of them is: 1.0 is an M2 Pro.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// The free room where the builds run, in bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_free_bytes: Option<u64>,
    /// The programs it has, by name, with the version each said: `cargo`, `docker`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, String>,
    /// The plugins whose steps it runs.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub plugins: BTreeSet<String>,
    /// The simulators of macOS that are on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub simulators: Vec<String>,
    /// Its caches for builds, as it was told them (`rpw-agent --warm`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warm: Vec<Warm>,
}

/// A cache of a machine that makes its builds shorter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warm {
    /// Its folder.
    pub path: String,
    /// What it takes, in bytes.
    #[serde(default)]
    pub bytes: u64,
    /// When it was last written; 0 when it is not there.
    #[serde(default)]
    pub at_ms: i64,
}

impl Warm {
    /// `folder` now. Only its first levels are looked at for the last write: a cache of compiled
    /// code has hundreds of thousands of files.
    pub fn read(folder: &Path, now_ms: i64) -> Self {
        let path = folder.display().to_string();
        if !folder.is_dir() {
            return Self { path, ..Self::default() };
        }
        let mut seen = Seen { budget: 20_000, ..Seen::default() };
        seen.walk(folder, 0);
        Self { path, bytes: seen.bytes, at_ms: seen.last_ms.min(now_ms) }
    }

    /// Whether it was written in the last day.
    pub fn is_warm(&self, now_ms: i64) -> bool {
        self.at_ms > 0 && now_ms - self.at_ms < WARM_FOR_MS
    }
}

#[derive(Default)]
struct Seen {
    bytes: u64,
    last_ms: i64,
    budget: usize,
}

impl Seen {
    fn walk(&mut self, folder: &Path, depth: usize) {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        for entry in entries.flatten() {
            if self.budget == 0 {
                return;
            }
            self.budget -= 1;
            let Ok(meta) = entry.metadata() else { continue };
            if let Some(at) = meta.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()) {
                self.last_ms = self.last_ms.max(i64::try_from(at.as_millis()).unwrap_or(i64::MAX));
            }
            if meta.is_dir() {
                if depth < 4 {
                    self.walk(&entry.path(), depth + 1);
                }
            } else {
                self.bytes += meta.len();
            }
        }
    }
}

impl Capabilities {
    /// What this machine has, running no program: a tool is there, whatever its version.
    pub fn glance(folder: &Path, plugins: impl IntoIterator<Item = String>, warm: &[PathBuf]) -> Self {
        let now = now_ms();
        Self {
            os: std::env::consts::OS.to_owned(),
            arch: this_arch().to_owned(),
            cpus: std::thread::available_parallelism().map_or(1, |n| u32::try_from(n.get()).unwrap_or(1)),
            disk_free_bytes: ravenrs_metrics::free_disk_bytes(folder),
            tools: TOOLS
                .iter()
                .filter(|(tool, _)| ravenrs_process::resolve(tool).is_some())
                .map(|(tool, _)| ((*tool).to_owned(), String::new()))
                .collect(),
            plugins: plugins.into_iter().collect(),
            warm: warm.iter().map(|folder| Warm::read(folder, now)).collect(),
            ..Self::default()
        }
    }

    /// The look number `turn` at this machine, one a minute: the tools, which have to be run to say
    /// what they are, are asked again every tenth time; its room and its caches, always.
    pub fn look(
        turn: u32,
        last: Option<Self>,
        folder: &Path,
        version: &str,
        plugins: impl IntoIterator<Item = String>,
        warm: &[PathBuf],
    ) -> Self {
        match last {
            Some(last) if !turn.is_multiple_of(10) => {
                let now = now_ms();
                Self {
                    disk_free_bytes: ravenrs_metrics::free_disk_bytes(folder),
                    warm: warm.iter().map(|folder| Warm::read(folder, now)).collect(),
                    ..last
                }
            }
            _ => Self::read(folder, Some(speed(folder, version)), plugins, warm),
        }
    }

    /// What this machine has now. It runs each tool to ask its version, so it takes a second or
    /// two: never on the thread that answers.
    ///
    /// - `folder` is where its builds run.
    /// - `speed` is what [`speed`] said, which is asked once.
    pub fn read(
        folder: &Path,
        speed: Option<f64>,
        plugins: impl IntoIterator<Item = String>,
        warm: &[PathBuf],
    ) -> Self {
        let here = Self::glance(folder, plugins, warm);
        let tools: BTreeMap<String, String> = std::thread::scope(|scope| {
            let asked: Vec<_> = TOOLS
                .iter()
                .filter(|(tool, _)| here.tools.contains_key(*tool))
                .map(|(tool, args)| (*tool, scope.spawn(move || version_of(tool, args))))
                .collect();
            asked.into_iter().filter_map(|(tool, said)| Some((tool.to_owned(), said.join().ok()??))).collect()
        });
        let simulators =
            if tools.contains_key("xcrun") { simulators_on(&booted_simulators()) } else { Vec::new() };
        Self { speed, tools, simulators, ..here }
    }

    /// Its tags, as a job asks for them: `os:macos`, `arch:arm64`, `tool:cargo`, `plugin:docker`.
    pub fn tags(&self) -> impl Iterator<Item = String> + '_ {
        let system = [("os", &self.os), ("arch", &self.arch)];
        system
            .into_iter()
            .filter(|(_, what)| !what.is_empty())
            .map(|(kind, what)| format!("{kind}:{what}"))
            .chain(self.tools.keys().map(|tool| format!("tool:{tool}")))
            .chain(self.plugins.iter().map(|plugin| format!("plugin:{plugin}")))
    }

    /// Whether any of its caches is warm.
    pub fn is_warm(&self, now_ms: i64) -> bool {
        self.warm.iter().any(|cache| cache.is_warm(now_ms))
    }
}

/// The processor of this machine, as everybody writes it.
pub(crate) fn this_arch() -> &'static str {
    arch(std::env::consts::ARCH)
}

/// `aarch64` as everybody writes it: `arm64`.
fn arch(of: &str) -> &str {
    if of == "aarch64" { "arm64" } else { of }
}

/// The version a tool says, or `None` when it does not work: macOS has a `java` and a `git` that
/// only offer to install the real ones.
fn version_of(tool: &str, args: &[&str]) -> Option<String> {
    if args.is_empty() {
        // Too slow to ask: being there is enough.
        return Some(String::new());
    }
    ravenrs_process::version(tool, args, ASK).ok().map(|said| said.trim().to_owned())
}

fn booted_simulators() -> Vec<String> {
    let asked = ravenrs_process::Spec::new("xcrun")
        .args(["simctl", "list", "devices", "booted"])
        .timeout(ASK)
        .output();
    asked.ok().filter(|said| said.end.success()).map(|said| said.stdout).unwrap_or_default()
}

/// The names in what `simctl list devices booted` says: `iPhone 18 Pro Max (UDID) (Booted)`.
fn simulators_on(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.contains("(Booted)"))
        .filter_map(|line| line.split(" (").next())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// How fast a CPU of this machine is beside an M2 Pro, kept in `folder` for each version of the
/// program: it takes 200 ms, and the same version on another machine does the same work.
pub fn speed(folder: &Path, version: &str) -> f64 {
    #[derive(Serialize, Deserialize)]
    struct Kept {
        version: String,
        speed: f64,
    }
    let file = folder.join("cpu-speed.json");
    let kept = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str::<Kept>(&text).ok());
    if let Some(kept) = kept.filter(|kept| kept.version == version && kept.speed > 0.0) {
        return kept.speed;
    }
    let speed = measure();
    let kept = Kept { version: version.to_owned(), speed };
    let Ok(text) = serde_json::to_string(&kept) else { return speed };
    // Not kept, it is only measured again the next time.
    let _ = std::fs::write(&file, &text);
    // The number as it reads back, so the next call says the same one: reading a decimal can
    // differ from the measure in the last digit (seen on Linux in the check of #1237).
    serde_json::from_str::<Kept>(&text).map_or(speed, |kept| kept.speed)
}

/// Runs a fixed work for 200 ms and says how much of it was done. The best of its slices counts, so
/// a build that runs at the same time makes little difference.
fn measure() -> f64 {
    let start = Instant::now();
    let (mut state, mut best) = (0x9E37_79B9_7F4A_7C15_u64, 0.0_f64);
    while start.elapsed() < BENCH {
        const ROUNDS: u32 = 2_000_000;
        let slice = Instant::now();
        for round in 0..ROUNDS {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state = state.wrapping_add(u64::from(round));
        }
        std::hint::black_box(state);
        let ms = slice.elapsed().as_secs_f64() * 1000.0;
        best = best.max(f64::from(ROUNDS) / ms.max(0.001));
    }
    best / ROUNDS_PER_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_says_its_system_and_its_tools_as_tags() {
        let machine = Capabilities {
            os: "macos".to_owned(),
            arch: "arm64".to_owned(),
            tools: BTreeMap::from([("cargo".to_owned(), "cargo 1.95.0".to_owned())]),
            plugins: BTreeSet::from(["docker".to_owned()]),
            ..Capabilities::default()
        };
        let tags: Vec<String> = machine.tags().collect();
        assert_eq!(tags, ["os:macos", "arch:arm64", "tool:cargo", "plugin:docker"]);
        assert_eq!(Capabilities::default().tags().count(), 0, "an older agent says nothing");
    }

    #[test]
    fn this_machine_is_read() {
        let folder = std::env::temp_dir();
        let here = Capabilities::read(&folder, Some(1.0), ["shell".to_owned()], &[]);
        assert_eq!(here.os, std::env::consts::OS);
        assert!(here.cpus >= 1);
        assert!(here.disk_free_bytes.is_some_and(|free| free > 0));
        // Whoever runs this test has cargo.
        assert!(here.tools.contains_key("cargo"), "{:?}", here.tools);
        assert!(here.tags().any(|tag| tag == "plugin:shell"));
    }

    #[test]
    fn a_cache_is_warm_for_a_day_after_its_last_write() {
        let folder = std::env::temp_dir().join(format!("rpw-warm-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(folder.join("debug")).unwrap();
        std::fs::write(folder.join("debug/lib.rlib"), [0u8; 2048]).unwrap();
        let now = now_ms();
        let warm = Warm::read(&folder, now);
        assert_eq!(warm.bytes, 2048);
        assert!(warm.is_warm(now));
        assert!(!warm.is_warm(now + WARM_FOR_MS));
        std::fs::remove_dir_all(&folder).unwrap();
        let gone = Warm::read(&folder, now);
        assert_eq!((gone.bytes, gone.at_ms), (0, 0));
        assert!(!gone.is_warm(now));
    }

    #[test]
    fn the_speed_is_measured_once_for_each_version() {
        let folder = std::env::temp_dir().join(format!("rpw-speed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = speed(&folder, "0.1.22");
        assert!(first > 0.0);
        assert_eq!(speed(&folder, "0.1.22"), first, "kept");
        std::fs::write(folder.join("cpu-speed.json"), r#"{"version":"0.1.21","speed":42.0}"#).unwrap();
        assert!(speed(&folder, "0.1.22") < 42.0, "measured again for another version");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_simulators_that_are_on_are_read_from_simctl() {
        let said = [
            "== Devices ==",
            "-- iOS 27.1 --",
            "    iPhone 18 Pro Max (2F1C0B1E-1111-2222-3333-444455556666) (Booted) ",
            "-- tvOS 27.1 --",
        ]
        .map(str::to_owned);
        assert_eq!(simulators_on(&said), ["iPhone 18 Pro Max"]);
    }
}
