//! What a running step is doing (#1208): a thread beside [`watch`](crate::watch) takes a sample of
//! the step's process group every few seconds and keeps the last in the build's scope, where the
//! API, the panel, `rpw status` and the MCP read it. It goes when the step ends.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ravenrs_metrics::{GroupSampler, RecentFiles, recent_files, written_files};
use rpw_plugin_api::{Activity, BuildScope, TopCommand};

/// When the first sample is taken, after the step starts: soon enough to show a short step.
const FIRST_AFTER: Duration = Duration::from_secs(1);

/// How often a sample is taken.
pub const SAMPLE_EVERY: Duration = Duration::from_secs(5);

/// How often the files of the folder are counted again: reading a big folder costs more than
/// reading the processes, so the count of the sample before is kept in between.
const FILES_EVERY: Duration = Duration::from_secs(15);

/// The window of the files counted.
const FILES_WITHIN: Duration = Duration::from_secs(60);

/// The most entries of the folder read at each count.
const MOST_ENTRIES: usize = 100_000;

/// Takes the samples of one step while it is held; dropped, it stops and the step's activity goes.
pub(crate) struct Sampler {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    last_line: Arc<Mutex<Instant>>,
    build: Arc<BuildScope>,
    step: String,
}

impl Sampler {
    /// Starts taking samples of the group whose leader is `pid`, for the step `step` of `build`,
    /// counting the files written in `folder` (or saying why not).
    pub(crate) fn start(
        build: Arc<BuildScope>,
        step: String,
        pid: u32,
        folder: Result<PathBuf, String>,
    ) -> Self {
        let (stop, stopped) = mpsc::channel::<()>();
        let last_line = Arc::new(Mutex::new(Instant::now()));
        let thread = {
            let build = build.clone();
            let step = step.clone();
            let last_line = last_line.clone();
            std::thread::Builder::new()
                .name("rpw-atividade".into())
                .spawn(move || {
                    let mut group = GroupSampler::new(pid);
                    let mut files: Option<(Instant, RecentFiles)> = None;
                    let mut writing: Option<(Instant, Option<Option<String>>)> = None;
                    let mut wait = FIRST_AFTER;
                    // Until it is told to stop, or its sender goes.
                    while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(wait) {
                        wait = SAMPLE_EVERY;
                        // Where groups cannot be read (Windows), the step has no activity.
                        let Some(sample) = group.sample() else { break };
                        if let Ok(folder) = &folder
                            && files.as_ref().is_none_or(|(at, _)| at.elapsed() >= FILES_EVERY)
                        {
                            files = Some((Instant::now(), recent_files(folder, FILES_WITHIN, MOST_ENTRIES)));
                        }
                        if writing.as_ref().is_none_or(|(at, _)| at.elapsed() >= FILES_EVERY) {
                            let read = written_files(&sample.pids, FILES_WITHIN)
                                .map(|written| written.first().map(|path| shown(path, folder.as_ref().ok())));
                            writing = Some((Instant::now(), read));
                        }
                        let quiet = last_line.lock().unwrap_or_else(PoisonError::into_inner).elapsed();
                        let (count, busiest, note) = match (&folder, &files) {
                            (Err(why), _) => (None, None, Some(why.clone())),
                            (Ok(_), Some((_, found))) => (
                                Some(found.count),
                                found.busiest.clone(),
                                (!found.complete).then(|| {
                                    format!("contagem parcial: a pasta tem mais de {MOST_ENTRIES} entradas")
                                }),
                            ),
                            (Ok(_), None) => (None, None, None),
                        };
                        let activity = Activity::new(
                            u32::try_from(sample.processes).unwrap_or(u32::MAX),
                            sample
                                .top
                                .into_iter()
                                .map(|(cmd, n)| TopCommand { cmd, n: u32::try_from(n).unwrap_or(u32::MAX) })
                                .collect(),
                            percent(sample.cpu_percent),
                            sample.rss_bytes,
                            quiet.as_secs(),
                            count,
                            busiest,
                            note,
                            writing.as_ref().and_then(|(_, read)| read.clone()),
                        );
                        build.set_activity(&step, Some(activity));
                    }
                })
                .ok()
        };
        Self { stop: Some(stop), thread, last_line, build, step }
    }

    /// The step wrote a line now.
    pub(crate) fn line(&self) {
        *self.last_line.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.build.set_activity(&self.step, None);
    }
}

/// A file as the activity names it: relative to the folder counted when inside it, whole
/// otherwise.
fn shown(path: &Path, folder: Option<&PathBuf>) -> String {
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    folder
        .map(|folder| folder.canonicalize().unwrap_or_else(|_| folder.clone()))
        .and_then(|folder| real.strip_prefix(folder).ok().map(Path::to_path_buf))
        .map_or_else(|| real.display().to_string(), |inside| inside.display().to_string())
}

/// A percentage, rounded, as a whole number.
fn percent(value: f64) -> u32 {
    if value.is_finite() && value > 0.0 {
        // Bounded above, so the cast keeps it.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let whole = value.round().min(f64::from(u32::MAX)) as u32;
        whole
    } else {
        0
    }
}

/// The folder whose files the step's activity counts: `asked` (the step's `activity_dir`,
/// relative to the workspace when not absolute), or the workspace. Refused, with the reason and
/// without reading it, when it does not exist or is out of the workspace and of the temporary
/// folder, the folders a job reads.
pub(crate) fn activity_folder(workspace: &Path, asked: Option<&str>) -> Result<PathBuf, String> {
    let Some(asked) = asked.map(str::trim).filter(|asked| !asked.is_empty()) else {
        return Ok(workspace.to_path_buf());
    };
    let path = Path::new(asked);
    let path = if path.is_absolute() { path.to_path_buf() } else { workspace.join(path) };
    let Ok(real) = path.canonicalize() else { return Err(format!("{asked} não existe")) };
    let allowed = [workspace.to_path_buf(), std::env::temp_dir()];
    let inside =
        allowed.iter().filter_map(|root| root.canonicalize().ok()).any(|root| real.starts_with(root));
    if inside {
        Ok(real)
    } else {
        Err(format!("{asked} fica fora do workspace e das pastas que o job pode ler"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_the_workspace_or_inside_it_and_others_are_refused_with_why() {
        let workspace = std::env::temp_dir().join(format!("rpw-atividade-pasta-{}", std::process::id()));
        std::fs::create_dir_all(workspace.join("build")).unwrap_or_default();
        assert_eq!(activity_folder(&workspace, None), Ok(workspace.clone()));
        assert_eq!(
            activity_folder(&workspace, Some("build")),
            workspace.join("build").canonicalize().map_err(|e| e.to_string())
        );
        assert_eq!(activity_folder(&workspace, Some("nada")), Err("nada não existe".to_owned()));
        if cfg!(unix) {
            assert_eq!(
                activity_folder(&workspace, Some("/etc")),
                Err("/etc fica fora do workspace e das pastas que o job pode ler".to_owned())
            );
        }
        let _ = std::fs::remove_dir_all(&workspace);
    }
}
