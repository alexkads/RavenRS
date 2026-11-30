//! What a group of processes is doing now, and which files a folder had written lately: what a CI
//! shows of a step that has run a long time without a line, to tell a build that works from one
//! that hangs.

use std::collections::BTreeMap;
use std::path::Path;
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

/// The processes of the process group `group`, the one whose leader has that id: what a step
/// started and everything that started in turn, unless it left the group. On Linux it reads
/// `/proc`; on macOS and the other Unix systems `ps` says it. `None` on Windows, which has no
/// groups as these, and when the list cannot be read. A group that ended is an empty list.
pub fn group_processes(group: u32) -> Option<Vec<GroupProcess>> {
    if cfg!(windows) {
        return None;
    }
    if Path::new("/proc/self/stat").exists() {
        return Some(from_proc(group));
    }
    from_ps(group)
}

fn from_proc(group: u32) -> Vec<GroupProcess> {
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let Some((command, cpu, pgrp)) = parse_stat(&stat) else { continue };
        if pgrp != group {
            continue;
        }
        let rss_bytes = std::fs::read_to_string(format!("/proc/{pid}/status"))
            .ok()
            .and_then(|status| crate::rss_from_status(&status))
            .unwrap_or(0);
        found.push(GroupProcess { pid, command, cpu, rss_bytes });
    }
    found
}

/// The name, the CPU time and the process group of a `/proc/<pid>/stat` line. The name sits in
/// parentheses and may hold spaces and parentheses itself, so the fields count from the last `)`.
fn parse_stat(stat: &str) -> Option<(String, Duration, u32)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let command = stat.get(open + 1..close)?.to_owned();
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    // After the name: state (0), ppid (1), pgrp (2), …, utime (11), stime (12), in clock ticks.
    let pgrp = fields.get(2)?.parse().ok()?;
    let ticks: u64 = fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
    // Linux gives 100 ticks a second to every program that reads /proc (USER_HZ).
    Some((command, Duration::from_millis(ticks.saturating_mul(10)), pgrp))
}

fn from_ps(group: u32) -> Option<Vec<GroupProcess>> {
    let out = std::process::Command::new("ps")
        .args(["-A", "-o", "pgid=,pid=,time=,rss=,comm="])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.lines().filter_map(|line| parse_ps_line(line, group)).collect())
}

/// One line of `ps -o pgid=,pid=,time=,rss=,comm=`, when it is of the group.
fn parse_ps_line(line: &str, group: u32) -> Option<GroupProcess> {
    let mut rest = line.trim_start();
    let mut next = || {
        let (field, after) = rest.split_once(char::is_whitespace)?;
        rest = after.trim_start();
        Some(field)
    };
    let pgid: u32 = next()?.parse().ok()?;
    if pgid != group {
        return None;
    }
    let pid = next()?.parse().ok()?;
    let cpu = parse_cpu_time(next()?)?;
    let kilobytes: u64 = next()?.parse().ok()?;
    let path = rest.trim();
    let command = Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path).to_owned();
    Some(GroupProcess { pid, command, cpu, rss_bytes: kilobytes.saturating_mul(1024) })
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
        assert_eq!(parse_stat(line), Some(("my (odd) prog".into(), Duration::from_secs(3), 777)));
    }

    #[test]
    fn a_ps_line_of_the_group_is_read_and_one_of_another_is_not() {
        let line = "  777  4243   1:02.50   2048 /usr/bin/swift-frontend";
        let process = parse_ps_line(line, 777).expect("of the group");
        assert_eq!(process.command, "swift-frontend");
        assert_eq!(process.cpu, Duration::from_millis(62_500));
        assert_eq!(process.rss_bytes, 2048 * 1024);
        assert_eq!(parse_ps_line(line, 778), None);
        assert_eq!(parse_cpu_time("1-02:00:00"), Some(Duration::from_secs(86_400 + 7_200)));
    }
}
