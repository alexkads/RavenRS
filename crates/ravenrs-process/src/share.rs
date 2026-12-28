//! Giving the processes of a piece of work less of the CPU for a while, and giving it back.
//!
//! A long piece of work that runs beside a short, urgent one is neither stopped nor paused: it gets a
//! smaller share while the other runs ([`Kin::lower`]) and its share back after ([`Kin::raise`]). How
//! depends on what the system lets a program that is not root undo:
//!
//! - **The weight of the cgroup** (Linux): `cpu.weight` and `io.weight` of the cgroup the work runs
//!   in ([`Kin::in_cgroup`]), when the cgroup has them. It has them once
//!   [`Cgroup::enable_weights`](crate::Cgroup::enable_weights) worked. Whatever the work starts later
//!   is in the cgroup, so nothing has to be done again.
//! - **Background** (macOS): each process goes to the background band of the system
//!   (`taskpolicy -b -p`) and comes back (`taskpolicy -B -p`). `renice` is not used there: only root
//!   lowers a nice value again.
//! - **Nice** (other Unix): `renice`, only where this user may bring the value back (root, or a
//!   `RLIMIT_NICE` of 20 or more: `LimitNICE=20` in a unit of systemd). Where it may not, nothing is
//!   lowered and the error says so: a share taken and never given back is worse than none taken.
//!
//! The last two reach the processes there are now: [`Kin::lower_again`], called now and then, takes
//! the ones started since.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::{Kin, ProcessError};

/// The weight a lowered cgroup gets: a tenth of the one the system gives when nobody says.
pub const LOW_WEIGHT: u32 = 10;
/// The nice value a lowered process gets where `renice` is the way.
pub const LOW_NICE: i32 = 10;

/// What [`Kin::lower`] did, to undo it with [`Kin::raise`].
#[derive(Debug)]
pub struct Lowered {
    how: How,
}

#[derive(Debug)]
enum How {
    /// The files of the cgroup, each with what it had.
    Weight { folder: PathBuf, cpu: String, io: Option<String> },
    /// The processes sent to the background.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Background(BTreeSet<u32>),
    /// The processes with their nice value of before.
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
    Nice(BTreeMap<u32, i32>),
}

impl Lowered {
    /// How it was done, for a log: `cpu.weight 100 → 10`.
    pub fn words(&self) -> String {
        match &self.how {
            How::Weight { cpu, .. } => format!("cpu.weight {} → {LOW_WEIGHT}", cpu.trim()),
            How::Background(_) => "processos em segundo plano (taskpolicy -b)".to_owned(),
            How::Nice(_) => format!("processos com nice {LOW_NICE}"),
        }
    }

    /// Whether the processes started since are already lowered, with nothing more to do.
    pub fn holds_by_itself(&self) -> bool {
        matches!(self.how, How::Weight { .. })
    }
}

/// Lowers the weights of the cgroup of `folder`, when it has them.
fn lower_weight(folder: &Path) -> Option<How> {
    let file = folder.join("cpu.weight");
    let cpu = std::fs::read_to_string(&file).ok()?;
    std::fs::write(&file, LOW_WEIGHT.to_string()).ok()?;
    // `default 100`, and a line for each device somebody set: only the first is ours to change.
    let file = folder.join("io.weight");
    let io = std::fs::read_to_string(&file).ok().and_then(|text| {
        let before = text.lines().next()?.trim().to_owned();
        before.starts_with("default ").then_some(())?;
        std::fs::write(&file, format!("default {LOW_WEIGHT}")).ok()?;
        Some(before)
    });
    Some(How::Weight { folder: folder.to_path_buf(), cpu, io })
}

impl Kin {
    /// Gives its processes less of the CPU, until [`raise`](Self::raise). It stops and pauses nobody.
    pub fn lower(&self) -> Result<Lowered, ProcessError> {
        if let Some(how) = self.cgroup_folder().and_then(lower_weight) {
            return Ok(Lowered { how });
        }
        let mut lowered = Lowered { how: by_process()? };
        self.lower_again(&mut lowered);
        Ok(lowered)
    }

    /// Lowers the processes started since [`lower`](Self::lower), where each has to be told.
    pub fn lower_again(&self, lowered: &mut Lowered) {
        match &mut lowered.how {
            How::Weight { .. } => {}
            How::Background(known) => {
                for pid in self.pids() {
                    if known.insert(pid) {
                        background(pid, true);
                    }
                }
            }
            How::Nice(before) => {
                let new: Vec<u32> = self.pids().into_iter().filter(|pid| !before.contains_key(pid)).collect();
                for (pid, nice) in nice_of(&new) {
                    before.insert(pid, nice);
                    if nice < LOW_NICE {
                        renice(pid, LOW_NICE);
                    }
                }
            }
        }
    }

    /// Gives back what [`lower`](Self::lower) took.
    pub fn raise(&self, lowered: Lowered) {
        match lowered.how {
            How::Weight { folder, cpu, io } => {
                let _ = std::fs::write(folder.join("cpu.weight"), cpu.trim());
                if let Some(io) = io {
                    let _ = std::fs::write(folder.join("io.weight"), io);
                }
            }
            How::Background(mut known) => {
                known.extend(self.pids());
                for pid in known {
                    background(pid, false);
                }
            }
            How::Nice(before) => {
                // One started while its parent was lowered was born with the low value: it goes back
                // to the gentlest value its build had, so a `nice` somebody asked for is never undone.
                let base = before.values().copied().filter(|nice| *nice < LOW_NICE).max().unwrap_or(0);
                let now = self.pids();
                for (pid, nice) in nice_of(&now) {
                    let was = before.get(&pid).copied().unwrap_or(base);
                    if nice == LOW_NICE && was < LOW_NICE {
                        renice(pid, was);
                    }
                }
            }
        }
    }
}

/// The way that tells each process, when this system and this user have one that can be undone.
#[cfg(target_os = "macos")]
fn by_process() -> Result<How, ProcessError> {
    Ok(How::Background(BTreeSet::new()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn by_process() -> Result<How, ProcessError> {
    if may_raise() {
        return Ok(How::Nice(BTreeMap::new()));
    }
    Err(ProcessError::Unsupported(
        "lower the share of a build and give it back: its cgroup has no cpu.weight, and this user may not \
         bring a nice value back (LimitNICE=20 in the unit lets it)"
            .to_owned(),
    ))
}

#[cfg(not(unix))]
fn by_process() -> Result<How, ProcessError> {
    Err(ProcessError::Unsupported(
        "lower the share of a build: on this system it waits for Job Objects".to_owned(),
    ))
}

/// Whether this user brings a nice value back to what it was.
#[cfg(all(unix, not(target_os = "macos")))]
fn may_raise() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let root = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|ids| ids.split_whitespace().nth(1).map(|id| id == "0"));
    match root {
        Some(true) => true,
        Some(false) => {
            let limits = std::fs::read_to_string("/proc/self/limits").unwrap_or_default();
            nice_limit(&limits).is_some_and(|limit| limit >= 20)
        }
        // No `/proc`: ask who this is.
        None => crate::kin::said("id", &["-u"]).trim() == "0",
    }
}

/// The soft `RLIMIT_NICE` in the text of `/proc/<pid>/limits`.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn nice_limit(limits: &str) -> Option<u32> {
    let line = limits.lines().find_map(|line| line.strip_prefix("Max nice priority"))?;
    line.split_whitespace().next()?.parse().ok()
}

/// Sends `pid` to the background band of macOS, or brings it back.
#[cfg(target_os = "macos")]
fn background(pid: u32, on: bool) {
    let flag = if on { "-b" } else { "-B" };
    let _ = std::process::Command::new("taskpolicy")
        .args([flag, "-p", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(target_os = "macos"))]
fn background(_: u32, _: bool) {}

/// The nice value of each of `pids` that is still there.
#[cfg(unix)]
fn nice_of(pids: &[u32]) -> BTreeMap<u32, i32> {
    if pids.is_empty() {
        return BTreeMap::new();
    }
    let list = pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    crate::kin::said("ps", &["-o", "pid=,nice=", "-p", &list])
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect()
}

#[cfg(not(unix))]
fn nice_of(_: &[u32]) -> BTreeMap<u32, i32> {
    BTreeMap::new()
}

#[cfg(unix)]
fn renice(pid: u32, nice: i32) {
    let _ = std::process::Command::new("renice")
        .args([&nice.to_string(), "-p", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(unix))]
fn renice(_: u32, _: i32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weights_of_a_cgroup_go_down_and_come_back_as_they_were() {
        let folder = std::env::temp_dir().join(format!("ravenrs-share-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("cpu.weight"), "250\n").unwrap();
        std::fs::write(folder.join("io.weight"), "default 100\n8:0 300\n").unwrap();
        let kin = Kin::marked("RAVENRS_SHARE_TEST", "ninguém").in_cgroup(&folder);
        let lowered = kin.lower().unwrap();
        assert!(lowered.holds_by_itself());
        assert_eq!(lowered.words(), "cpu.weight 250 → 10");
        assert_eq!(std::fs::read_to_string(folder.join("cpu.weight")).unwrap(), "10");
        assert_eq!(std::fs::read_to_string(folder.join("io.weight")).unwrap(), "default 10");
        kin.raise(lowered);
        assert_eq!(std::fs::read_to_string(folder.join("cpu.weight")).unwrap(), "250");
        assert_eq!(std::fs::read_to_string(folder.join("io.weight")).unwrap(), "default 100");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_limit_of_nice_is_read_from_the_table_of_limits() {
        let limits = "Limit                     Soft Limit           Hard Limit           Units\n\
                      Max nice priority         20                   20                   \n";
        assert_eq!(nice_limit(limits), Some(20));
        assert_eq!(nice_limit("Max open files  1024 4096 files\n"), None);
    }
}
