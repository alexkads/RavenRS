//! The room for memory a program has in the control groups it is in (Linux, cgroup v2).
//!
//! A machine can have memory free while the group a program is in has none: over its `memory.high`
//! the kernel slows every process of the group down, and at `memory.max` it stops one. The limit
//! may be in any group from the program's own to the root, put there by whoever keeps the machine.
//! What a program can still take is the least of them all.
//!
//! What a group holds is its `memory.current` less the cache of files nobody read lately
//! (`inactive_file` of `memory.stat`): the kernel gives that back before slowing anyone down, so it
//! is room, not use. It is the "working set" containers are measured by (#1378).

use std::path::{Path, PathBuf};

/// Where the system keeps its control groups.
pub const CGROUPS: &str = "/sys/fs/cgroup";

/// The control group that leaves a program the least memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupMemory {
    /// What it is called: the last part of its path (`user-1000.slice`).
    pub name: String,
    /// Its folder.
    pub folder: PathBuf,
    /// The memory its processes hold now, in bytes: `memory.current` less [`Self::cache_bytes`].
    pub used_bytes: u64,
    /// The cache of files in it that the kernel takes back when memory is short (`inactive_file`),
    /// in bytes: left out of [`Self::used_bytes`]. 0 where the group does not say (#1378).
    pub cache_bytes: u64,
    /// The least of its `memory.high` and `memory.max`, in bytes.
    pub limit_bytes: u64,
    /// How many times its processes were slowed down for being over `memory.high`, since it was
    /// made. Rising all the time, they are being held back now.
    pub slowed: Option<u64>,
    /// How much of the last ten seconds some of its processes waited for memory, from 0 to 100.
    pub pressure_pct: Option<f64>,
}

impl GroupMemory {
    /// The memory left in it, in bytes.
    pub fn free_bytes(&self) -> u64 {
        self.limit_bytes.saturating_sub(self.used_bytes)
    }
}

/// The group that leaves this program the least memory, of its own and all above it. `None` when
/// none has a limit, and on a system without control groups of version 2.
pub fn group_memory() -> Option<GroupMemory> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let own = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let own = own.lines().find_map(|line| line.strip_prefix("0::"))?;
    group_memory_in(Path::new(CGROUPS), own)
}

/// As [`group_memory`], for the group `own` (`/user.slice/app`) of the tree in `root`.
pub fn group_memory_in(root: &Path, own: &str) -> Option<GroupMemory> {
    let own = root.join(own.trim().trim_start_matches('/'));
    own.ancestors()
        .take_while(|folder| folder.starts_with(root))
        .filter_map(read)
        .min_by_key(GroupMemory::free_bytes)
}

fn read(folder: &Path) -> Option<GroupMemory> {
    let text = |file: &str| std::fs::read_to_string(folder.join(file)).ok();
    // `max` is no number: there is no limit there.
    let bytes = |file: &str| text(file)?.trim().parse::<u64>().ok();
    let limit_bytes = bytes("memory.high").into_iter().chain(bytes("memory.max")).min()?;
    let events = text("memory.events").unwrap_or_default();
    let current = bytes("memory.current")?;
    let cache_bytes = text("memory.stat")
        .and_then(|stat| {
            stat.lines().find_map(|line| line.strip_prefix("inactive_file ")?.trim().parse().ok())
        })
        .unwrap_or(0_u64)
        .min(current);
    Some(GroupMemory {
        name: folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned(),
        folder: folder.to_path_buf(),
        used_bytes: current - cache_bytes,
        cache_bytes,
        limit_bytes,
        slowed: events.lines().find_map(|line| line.strip_prefix("high ")?.trim().parse().ok()),
        pressure_pct: text("memory.pressure").as_deref().and_then(parse_pressure),
    })
}

/// How much of the last ten seconds some program of the machine waited for memory, from 0 to 100.
/// `None` where the system does not tell.
pub fn memory_pressure_pct() -> Option<f64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    parse_pressure(&std::fs::read_to_string("/proc/pressure/memory").ok()?)
}

/// The ten seconds of the line `some` of a file of pressure:
/// `some avg10=1.53 avg60=0.87 avg300=0.29 total=6472890`.
fn parse_pressure(text: &str) -> Option<f64> {
    let some = text.lines().find_map(|line| line.strip_prefix("some "))?;
    some.split_whitespace().find_map(|word| word.strip_prefix("avg10=")?.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(folder: &Path, files: &[(&str, &str)]) {
        std::fs::create_dir_all(folder).unwrap();
        for (file, text) in files {
            std::fs::write(folder.join(file), text).unwrap();
        }
    }

    #[test]
    fn the_least_room_is_of_whichever_group_above_has_it() {
        let root = std::env::temp_dir().join(format!("ravenrs-metrics-grupos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let slice = root.join("user.slice/user-1000.slice");
        group(&root, &[]);
        group(
            &slice,
            &[
                ("memory.current", "9200\n"),
                ("memory.high", "9000\n"),
                ("memory.max", "10000\n"),
                ("memory.events", "low 0\nhigh 8900000\nmax 0\noom 0\n"),
                ("memory.pressure", "some avg10=41.50 avg60=30.00 avg300=9.00 total=1\nfull avg10=2.00\n"),
            ],
        );
        let own = slice.join("app.slice/rpw-agent.service");
        group(&own, &[("memory.current", "100\n"), ("memory.high", "max\n"), ("memory.max", "5000\n")]);
        let tight =
            group_memory_in(&root, "/user.slice/user-1000.slice/app.slice/rpw-agent.service\n").unwrap();
        assert_eq!(
            (tight.name.as_str(), tight.used_bytes, tight.limit_bytes),
            ("user-1000.slice", 9200, 9000)
        );
        assert_eq!((tight.free_bytes(), tight.slowed, tight.pressure_pct), (0, Some(8_900_000), Some(41.5)));
        assert_eq!(tight.cache_bytes, 0, "no memory.stat, no cache left out");

        // The cache of files the kernel takes back is room, not use (#1378): the slice of the
        // macpro-i7 on 17/12/2026 was "full" with 5.7 GB of it.
        std::fs::write(
            slice.join("memory.stat"),
            "anon 1500
file 6600
active_file 130
inactive_file 6000
shmem 800
",
        )
        .unwrap();
        let roomy =
            group_memory_in(&root, "/user.slice/user-1000.slice/app.slice/rpw-agent.service").unwrap();
        assert_eq!(
            (roomy.name.as_str(), roomy.used_bytes, roomy.cache_bytes, roomy.free_bytes()),
            ("rpw-agent.service", 100, 0, 4900),
            "the slice has 5800 now, more than the service's own 4900"
        );
        let slice_alone = group_memory_in(&root, "/user.slice/user-1000.slice").unwrap();
        assert_eq!(
            (slice_alone.used_bytes, slice_alone.cache_bytes, slice_alone.free_bytes()),
            (3200, 6000, 5800)
        );
        std::fs::remove_file(slice.join("memory.stat")).unwrap();

        // The group of the program itself, when it has the least.
        std::fs::write(slice.join("memory.current"), "1000\n").unwrap();
        std::fs::write(own.join("memory.current"), "4000\n").unwrap();
        let tight = group_memory_in(&root, "user.slice/user-1000.slice/app.slice/rpw-agent.service").unwrap();
        assert_eq!((tight.name.as_str(), tight.free_bytes()), ("rpw-agent.service", 1000));

        // No limit anywhere, and no groups at all: only the memory of the machine counts.
        for folder in [&slice, &own] {
            for file in ["memory.high", "memory.max"] {
                std::fs::write(folder.join(file), "max\n").unwrap();
            }
        }
        assert_eq!(group_memory_in(&root, "/user.slice/user-1000.slice"), None);
        assert_eq!(group_memory_in(&root.join("nada"), "/"), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
