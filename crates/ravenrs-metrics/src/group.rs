//! What a group of processes is doing now, and which files a folder had written lately: what a CI
//! shows of a step that has run a long time without a line, to tell a build that works from one
//! that hangs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// One process of a group, as [`group_processes`] reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupProcess {
    /// Its id.
    pub pid: u32,
    /// The name of its program, without the folder: `clang`, `sleep`.
    pub command: String,
    /// The CPU time it has used since it began, user and system.
    pub cpu: Duration,
    /// The memory it holds now (its resident set), in bytes.
    pub rss_bytes: u64,
}

/// The processes of the process group `group`, the one whose leader has that id, and their
/// descendants that left it: what a step started and everything that started in turn. A program
/// that puts its children in a group of their own still counts with them, as `xcodebuild`, whose
/// `SWBBuildService` runs the compilers in another group. On Linux it reads `/proc`; on macOS and
/// the other Unix systems `ps` says it. `None` on Windows, which has no groups as these, and when
/// the list cannot be read. A group that ended is an empty list.
pub fn group_processes(group: u32) -> Option<Vec<GroupProcess>> {
    if cfg!(windows) {
        return None;
    }
    let all = if Path::new("/proc/self/stat").exists() { from_proc() } else { from_ps()? };
    Some(of_group(all, group))
}

/// A process as the list of all of them has it: its parent and group beside what it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    process: GroupProcess,
    parent: u32,
    group: u32,
}

/// The processes of `group` and, from them, every descendant, in whatever group it is.
fn of_group(all: Vec<Listed>, group: u32) -> Vec<GroupProcess> {
    let mut chosen: BTreeSet<u32> =
        all.iter().filter(|listed| listed.group == group).map(|listed| listed.process.pid).collect();
    // A parent may come after its child in the list, so it goes again until nothing is added.
    loop {
        let before = chosen.len();
        for listed in &all {
            if chosen.contains(&listed.parent) {
                chosen.insert(listed.process.pid);
            }
        }
        if chosen.len() == before {
            break;
        }
    }
    all.into_iter()
        .filter(|listed| chosen.contains(&listed.process.pid))
        .map(|listed| listed.process)
        .collect()
}

fn from_proc() -> Vec<Listed> {
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let Some((command, cpu, parent, group)) = parse_stat(&stat) else { continue };
        let rss_bytes = std::fs::read_to_string(format!("/proc/{pid}/status"))
            .ok()
            .and_then(|status| crate::rss_from_status(&status))
            .unwrap_or(0);
        found.push(Listed { process: GroupProcess { pid, command, cpu, rss_bytes }, parent, group });
    }
    found
}

/// The name, the CPU time, the parent and the process group of a `/proc/<pid>/stat` line. The
/// name sits in parentheses and may hold spaces and parentheses itself, so the fields count from
/// the last `)`.
fn parse_stat(stat: &str) -> Option<(String, Duration, u32, u32)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let command = stat.get(open + 1..close)?.to_owned();
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    // After the name: state (0), ppid (1), pgrp (2), …, utime (11), stime (12), in clock ticks.
    let parent = fields.get(1)?.parse().ok()?;
    let pgrp = fields.get(2)?.parse().ok()?;
    let ticks: u64 = fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
    // Linux gives 100 ticks a second to every program that reads /proc (USER_HZ).
    Some((command, Duration::from_millis(ticks.saturating_mul(10)), parent, pgrp))
}

fn from_ps() -> Option<Vec<Listed>> {
    let out = std::process::Command::new("ps")
        .args(["-A", "-o", "pgid=,pid=,ppid=,time=,rss=,comm="])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.lines().filter_map(parse_ps_line).collect())
}

/// One line of `ps -o pgid=,pid=,ppid=,time=,rss=,comm=`.
fn parse_ps_line(line: &str) -> Option<Listed> {
    let mut rest = line.trim_start();
    let mut next = || {
        let (field, after) = rest.split_once(char::is_whitespace)?;
        rest = after.trim_start();
        Some(field)
    };
    let group = next()?.parse().ok()?;
    let pid = next()?.parse().ok()?;
    let parent = next()?.parse().ok()?;
    let cpu = parse_cpu_time(next()?)?;
    let kilobytes: u64 = next()?.parse().ok()?;
    let path = rest.trim();
    let command = Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path).to_owned();
    Some(Listed {
        process: GroupProcess { pid, command, cpu, rss_bytes: kilobytes.saturating_mul(1024) },
        parent,
        group,
    })
}

/// The files the processes `pids` hold open for writing that were written within `within`, the
/// last written first: where a step that sends its output to a file (`> build.log`) is writing,
/// with no line in its own log. On Linux it reads `/proc/<pid>/fd`; on macOS and the other Unix
/// systems `lsof` says it. `None` on Windows and when they cannot be read.
pub fn written_files(pids: &[u32], within: Duration) -> Option<Vec<PathBuf>> {
    if cfg!(windows) {
        return None;
    }
    if pids.is_empty() {
        return Some(Vec::new());
    }
    let open = if Path::new("/proc/self/fd").exists() { open_in_proc(pids) } else { open_in_lsof(pids)? };
    let since = SystemTime::now().checked_sub(within).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut written: Vec<(SystemTime, PathBuf)> = open
        .into_iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            let at = meta.modified().ok()?;
            (meta.is_file() && at >= since).then_some((at, path))
        })
        .collect();
    written.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    written.dedup_by(|a, b| a.1 == b.1);
    Some(written.into_iter().map(|(_, path)| path).collect())
}

fn open_in_proc(pids: &[u32]) -> BTreeSet<PathBuf> {
    let mut open = BTreeSet::new();
    for pid in pids {
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
        for fd in fds.flatten() {
            let flags =
                std::fs::read_to_string(format!("/proc/{pid}/fdinfo/{}", fd.file_name().to_string_lossy()))
                    .ok()
                    .and_then(|info| fd_flags(&info));
            // O_WRONLY is 1 and O_RDWR 2: the low two bits say it writes.
            if flags.is_some_and(|flags| flags & 3 != 0)
                && let Ok(target) = std::fs::read_link(fd.path())
                && target.is_absolute()
            {
                open.insert(target);
            }
        }
    }
    open
}

/// The `flags:` of a `/proc/<pid>/fdinfo/<fd>`, written in octal.
fn fd_flags(info: &str) -> Option<u32> {
    let line = info.lines().find_map(|line| line.strip_prefix("flags:"))?;
    u32::from_str_radix(line.trim(), 8).ok()
}

fn open_in_lsof(pids: &[u32]) -> Option<BTreeSet<PathBuf>> {
    let list: Vec<String> = pids.iter().map(u32::to_string).collect();
    let out = std::process::Command::new("lsof")
        .args(["-w", "-n", "-P", "-a", "-p", &list.join(","), "-Fan"])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    // lsof ends with 1 when one of the processes went in between, and still lists the others.
    if out.stdout.is_empty() && !out.status.success() {
        return if out.stderr.is_empty() { Some(BTreeSet::new()) } else { None };
    }
    Some(parse_lsof(&String::from_utf8_lossy(&out.stdout)))
}

/// The files `lsof -Fan` lists open for writing: an `a` line with `w` or `u`, then its `n` line.
fn parse_lsof(text: &str) -> BTreeSet<PathBuf> {
    let mut open = BTreeSet::new();
    let mut writes = false;
    for line in text.lines() {
        if let Some(access) = line.strip_prefix('a') {
            writes = access.contains('w') || access.contains('u');
        } else if let Some(name) = line.strip_prefix('n') {
            if writes && name.starts_with('/') {
                open.insert(PathBuf::from(name));
            }
            writes = false;
        } else if line.starts_with('f') || line.starts_with('p') {
            writes = false;
        }
    }
    open
}

/// A CPU time as `ps` writes it: `[dd-][hh:]mm:ss[.ss]`.
fn parse_cpu_time(text: &str) -> Option<Duration> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<f64>().ok()?, clock),
        None => (0.0, text),
    };
    let mut seconds = 0.0;
    let mut scale = 1.0;
    for part in clock.rsplit(':') {
        seconds += part.parse::<f64>().ok()? * scale;
        scale *= 60.0;
    }
    Some(Duration::from_secs_f64(seconds + days * 86_400.0))
}

/// What a group of processes was doing at one moment, as [`GroupSampler::sample`] gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupSample {
    /// How many processes the group has.
    pub processes: usize,
    /// The three programs with the most processes, and how many each has; most first, then by
    /// name.
    pub top: Vec<(String, usize)>,
    /// The CPU the group used since the sample before, in percent of one core: 780 is almost
    /// eight cores busy.
    pub cpu_percent: f64,
    /// The memory the group holds now (the sum of the resident sets), in bytes.
    pub rss_bytes: u64,
    /// The ids of its processes, as [`written_files`] takes them.
    pub pids: Vec<u32>,
}

/// Takes samples of one process group, each with the CPU it used since the one before.
#[derive(Debug)]
pub struct GroupSampler {
    group: u32,
    last: Option<(Instant, BTreeMap<u32, Duration>)>,
}

impl GroupSampler {
    /// Starts watching the group `group`; the CPU of the first sample counts from now.
    pub fn new(group: u32) -> Self {
        let mut sampler = Self { group, last: None };
        if let Some(processes) = group_processes(group) {
            sampler.last = Some((Instant::now(), processes.iter().map(|p| (p.pid, p.cpu)).collect()));
        }
        sampler
    }

    /// What the group is doing now. `None` where [`group_processes`] is `None`, as on Windows.
    pub fn sample(&mut self) -> Option<GroupSample> {
        let processes = group_processes(self.group)?;
        let now = Instant::now();
        let used: BTreeMap<u32, Duration> = processes.iter().map(|p| (p.pid, p.cpu)).collect();
        let cpu_percent = match &self.last {
            Some((then, before)) => {
                let elapsed = now.duration_since(*then).as_secs_f64();
                // A process that began after the sample before used all its time since then; one
                // that ended takes its time with it, which a sample a few seconds long can bear.
                let spent: f64 = used
                    .iter()
                    .map(|(pid, cpu)| cpu.saturating_sub(before.get(pid).copied().unwrap_or_default()))
                    .map(|cpu| cpu.as_secs_f64())
                    .sum();
                if elapsed > 0.0 { spent / elapsed * 100.0 } else { 0.0 }
            }
            None => 0.0,
        };
        self.last = Some((now, used));
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for process in &processes {
            *counts.entry(process.command.as_str()).or_default() += 1;
        }
        let mut top: Vec<(String, usize)> =
            counts.into_iter().map(|(name, n)| (name.to_owned(), n)).collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top.truncate(3);
        Some(GroupSample {
            processes: processes.len(),
            top,
            cpu_percent,
            rss_bytes: processes.iter().map(|p| p.rss_bytes).sum(),
            pids: processes.iter().map(|p| p.pid).collect(),
        })
    }
}

/// The files a folder had written lately, as [`recent_files`] counts them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentFiles {
    /// How many files were written within the time asked.
    pub count: u64,
    /// The folder, relative to the one read, that holds the most of them, cut to its first two
    /// parts (`build/rpw-dd`); `.` for the folder itself. `None` when none was written.
    pub busiest: Option<String>,
    /// Whether every entry was read: `false` when the folder had more than the limit given.
    pub complete: bool,
}

/// How many files under `root` were written within `within`, and where most of them are. It
/// does not follow links nor go into `.git`, and reads at most `most_entries` entries, so a huge
/// folder costs a bounded time.
pub fn recent_files(root: &Path, within: Duration, most_entries: usize) -> RecentFiles {
    let since = SystemTime::now().checked_sub(within).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut count = 0;
    let mut places: BTreeMap<String, u64> = BTreeMap::new();
    let mut read = 0;
    let mut complete = true;
    let mut pending = vec![root.to_path_buf()];
    'walk: while let Some(folder) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            read += 1;
            if read > most_entries {
                complete = false;
                break 'walk;
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if entry.file_name() != ".git" {
                    pending.push(entry.path());
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let written = entry.metadata().and_then(|meta| meta.modified());
            if written.is_ok_and(|at| at >= since) {
                count += 1;
                *places.entry(place_of(root, &folder)).or_default() += 1;
            }
        }
    }
    let busiest =
        places.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0))).map(|(place, _)| place);
    RecentFiles { count, busiest, complete }
}

/// The first two parts of `folder` under `root`, with `/` between them.
fn place_of(root: &Path, folder: &Path) -> String {
    let parts: Vec<String> = folder
        .strip_prefix(root)
        .map(|relative| {
            relative.components().take(2).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect()
        })
        .unwrap_or_default();
    if parts.is_empty() { ".".to_owned() } else { parts.join("/") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_line_with_parentheses_in_the_name_still_gives_the_group() {
        let line = "4242 (my (odd) prog) S 1 777 777 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 1 0";
        assert_eq!(parse_stat(line), Some(("my (odd) prog".into(), Duration::from_secs(3), 1, 777)));
    }

    #[test]
    fn a_ps_line_is_read_with_its_group_and_parent() {
        let line = "  777  4243   777   1:02.50   2048 /usr/bin/swift-frontend";
        let listed = parse_ps_line(line).expect("a process");
        assert_eq!((listed.group, listed.parent), (777, 777));
        assert_eq!(listed.process.command, "swift-frontend");
        assert_eq!(listed.process.cpu, Duration::from_millis(62_500));
        assert_eq!(listed.process.rss_bytes, 2048 * 1024);
        assert_eq!(parse_cpu_time("1-02:00:00"), Some(Duration::from_secs(86_400 + 7_200)));
    }

    fn listed(pid: u32, parent: u32, group: u32, command: &str) -> Listed {
        Listed {
            process: GroupProcess { pid, command: command.into(), cpu: Duration::ZERO, rss_bytes: 0 },
            parent,
            group,
        }
    }

    #[test]
    fn a_build_service_in_a_group_of_its_own_counts_with_the_step_and_strangers_do_not() {
        // xcodebuild (11) starts SWBBuildService (12) in group 12, which starts clang (13); the
        // child comes before its parent in the list. 20 is another program of group 12's number.
        let all = vec![
            listed(13, 12, 12, "clang"),
            listed(10, 1, 10, "sh"),
            listed(11, 10, 10, "xcodebuild"),
            listed(12, 11, 12, "SWBBuildService"),
            listed(20, 1, 20, "Finder"),
        ];
        let names: Vec<String> = of_group(all, 10).into_iter().map(|p| p.command).collect();
        assert_eq!(names, ["clang", "sh", "xcodebuild", "SWBBuildService"]);
    }

    #[test]
    fn lsof_lists_only_what_is_open_for_writing() {
        let text = "p42\nf0\nar\nn/dev/null\nf1\naw\nn/tmp/out.log\nf3\nau\nn/tmp/db\nf4\nar\nn/tmp/in\nfcwd\nn/tmp\n";
        let open: Vec<String> = parse_lsof(text).into_iter().map(|p| p.display().to_string()).collect();
        assert_eq!(open, ["/tmp/db", "/tmp/out.log"]);
        assert_eq!(fd_flags("pos:\t0\nflags:\t0100001\nmnt_id:\t1\n"), Some(0o100_001));
    }
}
