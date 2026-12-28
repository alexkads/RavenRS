//! Finding and stopping every process a piece of work started, even the ones that left its process
//! group on purpose.
//!
//! [`stop_group`](crate::stop_group) reaches what stayed in the group of a child. A daemon does
//! not: it calls `setsid`, its parent ends, and nothing ties it to the child any more (the daemon
//! of Gradle, the server of `adb`). [`Kin`] ties it back in three ways, added together:
//!
//! - **The cgroup** ([`Cgroup`], Linux): a child started with [`Spec::cgroup`](crate::Spec::cgroup)
//!   is in it before it runs, and so is all it starts, whatever it does. Nothing escapes.
//! - **The mark**: a variable of the environment with a value only this work has. A process passes
//!   its environment on, so the mark is found with no note of any pid. A process that cleaned its
//!   environment lost it, and macOS does not show the environment of Apple's own programs (`sh`,
//!   `sleep`).
//! - **The descendants**: [`look`](Kin::look), called now and then while the work runs, notes who
//!   descends from its groups. One that detached between two looks is not seen.
//!
//! A process is never chosen by its name, and this process and the ones above it never are.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::process::{Command, Stdio};

use crate::{GroupNote, ProcessError};

/// The end of the name of a note ([`Spec::note_group`](crate::Spec::note_group)) whose group is
/// meant to go on: [`Kin`] leaves it, and what descends from it, alone.
pub const KEPT_NOTE: &str = ".fica";

/// A process [`Kin`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relative {
    /// Its id.
    pub pid: u32,
    /// The name of its program, with no folder: `java`.
    pub name: String,
    /// The memory it held, in bytes.
    pub rss_bytes: u64,
    /// How long it had been running.
    pub alive: Duration,
    /// Whether the polite stop was not enough.
    pub forced: bool,
}

/// One line of the table of processes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    pid: u32,
    parent: u32,
    group: u32,
    rss_bytes: u64,
    alive: Duration,
    /// When it started, as the system says it: with the pid, which process it is.
    started: String,
    name: String,
}

/// The processes of one piece of work, even the ones that left its process group on purpose. They are
/// found by the [`Cgroup`] they run in, by a mark in their environment and by who descends from whom
/// ([`Kin::look`]), never by name.
#[derive(Debug)]
pub struct Kin {
    mark: (String, String),
    cgroup: Option<PathBuf>,
    notes: Option<PathBuf>,
    /// The ones seen by [`look`](Self::look), by pid, with when each started.
    seen: Mutex<BTreeMap<u32, String>>,
}

impl Kin {
    /// The processes with the variable `name` worth exactly `value` in their environment.
    pub fn marked(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { mark: (name.into(), value.into()), cgroup: None, notes: None, seen: Mutex::default() }
    }

    /// And the ones in the cgroup of `path`, or in one under it.
    pub fn in_cgroup(mut self, path: impl Into<PathBuf>) -> Self {
        self.cgroup = Some(path.into());
        self
    }

    /// And the ones that descend, at each [`look`](Self::look), from the groups noted in `folder`
    /// by [`Spec::note_group`](crate::Spec::note_group), but for the notes ending in [`KEPT_NOTE`].
    pub fn noted_in(mut self, folder: impl Into<PathBuf>) -> Self {
        self.notes = Some(folder.into());
        self
    }

    /// The groups noted now, the kept ones left out.
    pub fn groups(&self) -> BTreeSet<u32> {
        let Some(entries) = self.notes.as_ref().and_then(|folder| std::fs::read_dir(folder).ok()) else {
            return BTreeSet::new();
        };
        entries
            .flatten()
            .filter(|entry| !entry.file_name().to_string_lossy().ends_with(KEPT_NOTE))
            .filter_map(|entry| GroupNote::read(&entry.path()))
            .map(|note| note.group)
            .collect()
    }

    /// Notes who descends now from the groups of the work, and from who was already noted.
    pub fn look(&self) {
        let groups = self.groups();
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if groups.is_empty() && seen.is_empty() {
            return;
        }
        let table = table();
        let still =
            |pid: &u32, started: &String| table.iter().any(|r| r.pid == *pid && r.started == *started);
        seen.retain(|pid, started| still(pid, started));
        let mut found: BTreeSet<u32> = seen.keys().copied().collect();
        found.extend(table.iter().filter(|row| groups.contains(&row.group)).map(|row| row.pid));
        with_descendants(&table, &mut found);
        for row in table.iter().filter(|row| found.contains(&row.pid)) {
            seen.insert(row.pid, row.started.clone());
        }
    }

    /// The ids of the ones running now.
    pub(crate) fn pids(&self) -> Vec<u32> {
        self.rows().into_iter().map(|row| row.pid).collect()
    }

    /// The cgroup they run in, when one was said.
    pub(crate) fn cgroup_folder(&self) -> Option<&Path> {
        self.cgroup.as_deref()
    }

    /// The ones running now, the oldest first.
    pub fn find(&self) -> Vec<Relative> {
        self.rows()
            .into_iter()
            .map(|row| Relative {
                pid: row.pid,
                name: row.name,
                rss_bytes: row.rss_bytes,
                alive: row.alive,
                forced: false,
            })
            .collect()
    }

    fn rows(&self) -> Vec<Row> {
        self.look();
        let mut found: BTreeSet<u32> =
            self.seen.lock().unwrap_or_else(PoisonError::into_inner).keys().copied().collect();
        if let Some(cgroup) = &self.cgroup {
            members(cgroup, &mut found);
        }
        found.extend(with_mark(&self.mark.0, &self.mark.1));
        if found.is_empty() {
            return Vec::new();
        }
        let table = table();
        with_descendants(&table, &mut found);
        for pid in ancestry(&table, std::process::id()) {
            found.remove(&pid);
        }
        let mut rows: Vec<Row> = table.into_iter().filter(|row| found.contains(&row.pid)).collect();
        rows.sort_by(|a, b| b.alive.cmp(&a.alive).then(a.pid.cmp(&b.pid)));
        rows
    }

    /// Stops the ones running: a polite stop (`TERM`), and, for who is still there after `grace`,
    /// a forced one (`KILL`). It gives who it found, as each was before it was stopped, and says
    /// in [`Relative::forced`] which needed the force. What one of them starts while stopping is
    /// stopped too.
    pub fn stop(&self, grace: Duration) -> Vec<Relative> {
        let mut stopped: BTreeMap<u32, (String, Relative)> = BTreeMap::new();
        let mut note = |rows: &[Row], forced: bool| {
            for row in rows {
                let relative = Relative {
                    pid: row.pid,
                    name: row.name.clone(),
                    rss_bytes: row.rss_bytes,
                    alive: row.alive,
                    forced,
                };
                let entry = stopped.entry(row.pid).or_insert_with(|| (row.started.clone(), relative));
                entry.1.forced |= forced;
            }
        };
        let first = self.rows();
        if first.is_empty() {
            return Vec::new();
        }
        note(&first, false);
        signal("-TERM", &first);
        let until = Instant::now() + grace;
        let mut left = first;
        while !left.is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
            let table = table();
            left.retain(|row| table.iter().any(|now| now.pid == row.pid && now.started == row.started));
        }
        // Whoever is there now, the ones of before and the ones started since. A few rounds: one
        // may start another between the list and the signal.
        for _ in 0..5 {
            let rows = self.rows();
            if rows.is_empty() {
                break;
            }
            note(&rows, true);
            if let Some(cgroup) = &self.cgroup {
                let _ = std::fs::write(cgroup.join("cgroup.kill"), "1");
            }
            signal("-KILL", &rows);
            std::thread::sleep(Duration::from_millis(100));
        }
        let mut relatives: Vec<Relative> = stopped.into_values().map(|(_, relative)| relative).collect();
        relatives.sort_by(|a, b| b.alive.cmp(&a.alive).then(a.pid.cmp(&b.pid)));
        relatives
    }
}

/// Adds to `found` everyone in `table` below one of them.
fn with_descendants(table: &[Row], found: &mut BTreeSet<u32>) {
    loop {
        let before = found.len();
        for row in table {
            if found.contains(&row.parent) {
                found.insert(row.pid);
            }
        }
        if found.len() == before {
            return;
        }
    }
}

/// `pid` and everyone above it.
fn ancestry(table: &[Row], pid: u32) -> Vec<u32> {
    let mut line = vec![pid];
    let mut at = pid;
    while let Some(row) = table.iter().find(|row| row.pid == at) {
        if row.parent == 0 || line.contains(&row.parent) {
            break;
        }
        line.push(row.parent);
        at = row.parent;
    }
    line
}

#[cfg(unix)]
fn signal(name: &str, rows: &[Row]) {
    // One `kill` for each: a pid that just ended does not stop the others from being told.
    for row in rows {
        let _ = Command::new("kill")
            .args([name, &row.pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(not(unix))]
fn signal(_: &str, _: &[Row]) {}

/// What `program` writes with `args`, in no language.
#[cfg(unix)]
pub(crate) fn said(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stderr(Stdio::null())
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default()
}

/// The processes of the machine, the ones that ended and wait to be buried left out.
#[cfg(unix)]
fn table() -> Vec<Row> {
    let text = said("ps", &["-A", "-o", "pid=,ppid=,pgid=,stat=,rss=,etime=,lstart=,comm="]);
    text.lines().filter_map(row_of).map(exact).collect()
}

#[cfg(not(unix))]
fn table() -> Vec<Row> {
    Vec::new()
}

/// A row with the start Linux keeps in ticks: the date `ps` works out may move by a second between
/// two calls.
#[cfg(target_os = "linux")]
fn exact(mut row: Row) -> Row {
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", row.pid)).unwrap_or_default();
    // The name, in parentheses, may have spaces: the fields are counted after it.
    if let Some(ticks) = stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(19)) {
        row.started = ticks.to_owned();
    }
    row
}

#[cfg(all(unix, not(target_os = "linux")))]
fn exact(row: Row) -> Row {
    row
}

/// A line of `ps`, as [`table`] asks it.
#[cfg_attr(not(unix), allow(dead_code))]
fn row_of(line: &str) -> Option<Row> {
    let mut words = line.split_whitespace();
    let pid = words.next()?.parse().ok()?;
    let parent = words.next()?.parse().ok()?;
    let group = words.next()?.parse().ok()?;
    if words.next()?.starts_with('Z') {
        return None;
    }
    let rss: u64 = words.next()?.parse().ok()?;
    let alive = elapsed(words.next()?)?;
    let started = words.by_ref().take(5).collect::<Vec<_>>().join(" ");
    let program = words.collect::<Vec<_>>().join(" ");
    let name = program.rsplit('/').next().unwrap_or_default().to_owned();
    Some(Row { pid, parent, group, rss_bytes: rss * 1024, alive, started, name })
}

/// `[[days-]hours:]minutes:seconds`, as `ps` says how long a process has been running.
#[cfg_attr(not(unix), allow(dead_code))]
fn elapsed(text: &str) -> Option<Duration> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<u64>().ok()?, clock),
        None => (0, text),
    };
    let mut seconds = 0;
    for part in clock.split(':') {
        seconds = seconds * 60 + part.parse::<u64>().ok()?;
    }
    Some(Duration::from_secs(days * 86_400 + seconds))
}

/// The processes whose environment has `name` worth exactly `value`, of the ones this user may read.
#[cfg(target_os = "linux")]
fn with_mark(name: &str, value: &str) -> BTreeSet<u32> {
    let mark = format!("{name}={value}");
    let Ok(entries) = std::fs::read_dir("/proc") else { return BTreeSet::new() };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|environment| environment.split(|b| *b == 0).any(|one| one == mark.as_bytes()))
        })
        .collect()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn with_mark(name: &str, value: &str) -> BTreeSet<u32> {
    let mark = format!("{name}={value}");
    // `-E` writes the environment after the command, with spaces between.
    said("ps", &["-A", "-E", "-ww", "-o", "pid=,command="])
        .lines()
        .filter(|line| line.split(' ').any(|word| word == mark))
        .filter_map(|line| line.split_whitespace().next()?.parse().ok())
        .collect()
}

#[cfg(not(unix))]
fn with_mark(_: &str, _: &str) -> BTreeSet<u32> {
    BTreeSet::new()
}

/// Adds to `found` the processes in the cgroup of `folder` and in the ones under it.
fn members(folder: &Path, found: &mut BTreeSet<u32>) {
    let procs = std::fs::read_to_string(folder.join("cgroup.procs")).unwrap_or_default();
    found.extend(procs.lines().filter_map(|pid| pid.trim().parse::<u32>().ok()));
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
        members(&entry.path(), found);
    }
}

/// A cgroup of this process' own making, under the one it is in, to hold the processes of one piece
/// of work: see [`Spec::cgroup`](crate::Spec::cgroup). It has no limit of its own and takes no
/// controller, so this process may stay where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cgroup {
    path: PathBuf,
}

impl Cgroup {
    /// Makes the cgroup `name`, or takes the one already there.
    ///
    /// It needs the cgroup this process is in to be writable by its user: a service of systemd
    /// with `Delegate=yes`, or root. Without that it fails, saying which file it could not write,
    /// and so it does where there is no cgroup v2.
    pub fn make(name: &str) -> Result<Self, ProcessError> {
        let own = own_cgroup()?;
        let failed = |what: &Path, e: std::io::Error| ProcessError::Start(format!("{}: {e}", what.display()));
        // Moving a process out of a cgroup asks for writing to the one above both.
        let procs = own.join("cgroup.procs");
        std::fs::OpenOptions::new().write(true).open(&procs).map_err(|e| failed(&procs, e))?;
        let path = own.join(name);
        std::fs::create_dir_all(&path).map_err(|e| failed(&path, e))?;
        Ok(Self { path })
    }

    /// Lets the cgroups [`make`](Self::make) makes from here on have a weight of CPU and of I/O
    /// (`cpu.weight`, `io.weight`), which [`Kin::lower`] changes. The system gives a cgroup those
    /// files only when the one above it has no process of its own, so this process moves to a cgroup
    /// under the one it is in ([`OWN_CGROUP`]) and the others are still made beside it. Call it once,
    /// as the program starts and before it starts anything else. It fails, changing nothing, where
    /// there is no cgroup v2, where the cgroup is not this user's, or where another process is in it.
    pub fn enable_weights() -> Result<(), ProcessError> {
        enable_weights_in(&own_cgroup()?, std::process::id())
    }

    /// The ones under the cgroup of this process whose name begins with `prefix`: what another life
    /// of this program left.
    pub fn left(prefix: &str) -> Vec<Self> {
        let Some(entries) = own_cgroup().ok().and_then(|own| std::fs::read_dir(own).ok()) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
            .map(|entry| Self { path: entry.path() })
            .collect()
    }

    /// Its folder, under `/sys/fs/cgroup`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its name.
    pub fn name(&self) -> String {
        self.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Takes it away, with the ones under it; false when a process is still in one of them.
    pub fn remove(&self) -> bool {
        // A process that was just stopped leaves its cgroup a moment later.
        for _ in 0..20 {
            remove(&self.path);
            if !self.path.exists() {
                return true;
            }
            let mut held = BTreeSet::new();
            members(&self.path, &mut held);
            if !held.is_empty() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

/// The cgroup a process moves itself to in [`Cgroup::enable_weights`].
pub const OWN_CGROUP: &str = "ravenrs-own";

/// [`Cgroup::enable_weights`] for the process `pid`, in the cgroup of `home`.
fn enable_weights_in(home: &Path, pid: u32) -> Result<(), ProcessError> {
    let control = home.join("cgroup.subtree_control");
    let failed = |what: &Path, e: std::io::Error| ProcessError::Start(format!("{}: {e}", what.display()));
    let enabled = |name: &str| {
        std::fs::read_to_string(&control).is_ok_and(|on| on.split_whitespace().any(|one| one == name))
    };
    if !enabled("cpu") {
        let own = home.join(OWN_CGROUP);
        std::fs::create_dir_all(&own).map_err(|e| failed(&own, e))?;
        let procs = own.join("cgroup.procs");
        std::fs::write(&procs, pid.to_string()).map_err(|e| failed(&procs, e))?;
        if let Err(e) = std::fs::write(&control, "+cpu") {
            // As it was: back to where it came from, with nothing left behind.
            let _ = std::fs::write(home.join("cgroup.procs"), pid.to_string());
            let _ = std::fs::remove_dir(&own);
            return Err(failed(&control, e));
        }
    }
    // The weight of the disk is a gain, not a need: a system without it still shares the CPU.
    if !enabled("io") {
        let _ = std::fs::write(&control, "+io");
    }
    Ok(())
}

/// Only empty folders go: the files of a cgroup are the system's, and go with it.
fn remove(folder: &Path) {
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
            remove(&entry.path());
        }
    }
    let _ = std::fs::remove_dir(folder);
}

/// The folder of the cgroup this process is in.
#[cfg(target_os = "linux")]
fn own_cgroup() -> Result<PathBuf, ProcessError> {
    let own = std::fs::read_to_string("/proc/self/cgroup").map_err(|e| ProcessError::Start(e.to_string()))?;
    let relative = own
        .lines()
        .find_map(|line| line.strip_prefix("0::"))
        .ok_or_else(|| ProcessError::Unsupported("find a cgroup v2 (this system has only v1)".to_owned()))?;
    let own = Path::new("/sys/fs/cgroup").join(relative.trim_start_matches('/'));
    // After `enable_weights` this process is one level down: the others are made beside it.
    Ok(match own.parent() {
        Some(home) if own.file_name().is_some_and(|name| name == OWN_CGROUP) => home.to_path_buf(),
        _ => own,
    })
}

#[cfg(not(target_os = "linux"))]
fn own_cgroup() -> Result<PathBuf, ProcessError> {
    Err(ProcessError::Unsupported("hold processes in a cgroup, which only Linux has".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabling_the_weights_moves_the_process_one_level_down_and_asks_for_the_controllers() {
        let home = std::env::temp_dir().join(format!("ravenrs-cgroup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("cgroup.subtree_control"), "").unwrap();
        enable_weights_in(&home, 4321).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(OWN_CGROUP).join("cgroup.procs")).unwrap(), "4321");
        // A plain file keeps the last thing written: the system adds each one asked.
        assert_eq!(std::fs::read_to_string(home.join("cgroup.subtree_control")).unwrap(), "+io");
        // Already on: nobody moves.
        let _ = std::fs::remove_dir_all(home.join(OWN_CGROUP));
        std::fs::write(home.join("cgroup.subtree_control"), "cpu io memory\n").unwrap();
        enable_weights_in(&home, 4321).unwrap();
        assert!(!home.join(OWN_CGROUP).exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_line_of_ps_gives_the_process_and_one_that_ended_gives_none() {
        let row = row_of(
            "  412     1   412 Ss    3565158  1:02:05 Sun Dec 13 16:31:07 2026     /opt/jdk 21/bin/java",
        )
        .expect("a row");
        assert_eq!((row.pid, row.parent, row.group), (412, 1, 412));
        assert_eq!(row.rss_bytes, 3_565_158 * 1024);
        assert_eq!(row.alive, Duration::from_secs(3725));
        assert_eq!(row.started, "Sun Dec 13 16:31:07 2026");
        assert_eq!(row.name, "java");
        assert_eq!(row_of("412 1 412 Z 0 00:01 Sun Dec 13 16:31:07 2026 sh"), None);
        assert_eq!(elapsed("2-01:00:00"), Some(Duration::from_secs(2 * 86_400 + 3600)));
    }

    #[test]
    fn the_descendants_come_whatever_the_order_and_the_line_above_is_known() {
        let row = |pid, parent| Row {
            pid,
            parent,
            group: pid,
            rss_bytes: 0,
            alive: Duration::ZERO,
            started: String::new(),
            name: String::new(),
        };
        let table = [row(40, 30), row(30, 20), row(20, 10), row(10, 1), row(50, 10)];
        let mut found = BTreeSet::from([20]);
        with_descendants(&table, &mut found);
        assert_eq!(found, BTreeSet::from([20, 30, 40]));
        assert_eq!(ancestry(&table, 30), vec![30, 20, 10, 1]);
    }
}
