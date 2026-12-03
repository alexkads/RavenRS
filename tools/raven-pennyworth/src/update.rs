//! The server of this machine looking for new versions, and updating itself (#1168).
//!
//! # Its role
//!
//! The core knows what an update is in the queue ([`rpw_core::update`]). This module is who does it: it
//! reads the news and runs the installer with `ravenrs-app-update`, the same way Raven Finanças and the
//! other tools do, and restarts the service. `rpw atualizar`, which asks for it, is in
//! [`remote`](crate::remote), as the others that speak to a server.
//!
//! # How it works
//!
//! - A thread looks when the server starts and every six hours. `--sem-atualizacao` starts no thread, and
//!   then this server never asks the network for a version.
//! - **The restart** is the server ending with [`RESTART_CODE`]: the service manager that looks after it
//!   (systemd with `Restart=on-failure`, launchd with `KeepAlive`) brings it back, now with the program
//!   the installer swapped. The file of the service is not touched, so `--painel`, `--config` and
//!   whatever else it says stay. A server started by hand has nobody to bring it back: it stays up and
//!   says the new version waits for a restart.
//! - **A copy of the RPM** is updated by the `dnf`, and says so. It is told by where the program is.
//! - `RPW_NEWS_URL` and `RPW_INSTALLER_URL` point to a mirror of the house, instead of GitHub.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ravenrs_app_update::{Decision, InstallKind, InstalledApp, News};
use rpw_core::Ci;
use rpw_core::update::{InstalledBy, Release, UpgradeFailure, Upgrader};

use crate::versao::APP;

/// How a server that comes back with a new version ends: not well, so the service manager starts it
/// again, and with a number of its own, so whoever reads the log of the system tells it from a failure.
pub const RESTART_CODE: i32 = 75;
/// How long the builds that run get to end before the queue goes on, unless told.
pub const DRAIN_LIMIT: Duration = Duration::from_secs(60 * 60);

const LOOK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const TEND_EVERY: Duration = Duration::from_secs(1);
/// The least room on the disk to begin to compile.
const LEAST_FREE: u64 = 4_000_000_000;
/// The most versions whose news are told at once.
const HISTORY: usize = 8;
/// The lines of the installer's log that tell why it failed.
const LOG_LINES: usize = 40;

/// The app to update: the house's, or the one a mirror has.
fn app() -> InstalledApp {
    let said = |name: &str| std::env::var(name).ok().filter(|url| !url.is_empty());
    let mut app = APP;
    // For as long as the process lives: the addresses of an app are part of the program.
    if let Some(url) = said("RPW_NEWS_URL") {
        let url: &'static str = Box::leak(url.into_boxed_str());
        app.news_urls = Box::leak(Box::new([url]));
        // The history stands beside the news.
        app.history_urls = match url.strip_suffix("novidades.json") {
            Some(folder) => {
                let history: &'static str =
                    Box::leak(format!("{folder}historico-de-novidades.json").into_boxed_str());
                Box::leak(Box::new([history]))
            }
            None => &[],
        };
        app.installed = true;
    }
    if let Some(url) = said("RPW_INSTALLER_URL") {
        app.installer_url = Box::leak(url.into_boxed_str());
    }
    app
}

/// Whether the program at `path` is of a package of the system: where no one's own installer writes.
fn is_of_a_package(path: &Path) -> bool {
    ["/usr/bin", "/usr/sbin", "/usr/lib", "/usr/lib64", "/usr/libexec"]
        .iter()
        .any(|folder| path.starts_with(folder))
}

fn release_of(news: News) -> Release {
    Release {
        version: news.versao,
        title: news.titulo,
        important: news.importante,
        news: news.novidades,
        why: news.por_que_atualizar,
        issues: news.issues,
        date: news.data,
    }
}

fn news_of(release: &Release) -> News {
    News {
        versao: release.version.clone(),
        data: release.date.clone(),
        titulo: release.title.clone(),
        importante: release.important,
        novidades: release.news.clone(),
        por_que_atualizar: release.why.clone(),
        issues: release.issues.clone(),
        contribuidores: Vec::new(),
    }
}

struct Installer {
    app: InstalledApp,
    installed_by: InstalledBy,
    /// What looks after this process, when something does.
    service: Option<String>,
    restart: Box<dyn Fn() + Send + Sync>,
}

impl Upgrader for Installer {
    fn version(&self) -> String {
        self.app.version.to_owned()
    }

    fn installed_by(&self) -> InstalledBy {
        self.installed_by.clone()
    }

    fn look(&self) -> Result<Option<Release>, String> {
        match ravenrs_app_update::check_now(&self.app)? {
            (_, Decision::Announce { news, .. }) => Ok(Some(release_of(news))),
            (_, Decision::Nothing) => Ok(None),
        }
    }

    fn history(&self) -> Vec<Release> {
        let all = ravenrs_app_update::history_now(&self.app);
        // Until the one before the one running.
        let running = all.iter().position(|news| news.versao == self.app.version);
        let until = running.map_or(HISTORY, |at| at + 2).min(HISTORY);
        all.into_iter().take(until).map(release_of).collect()
    }

    fn install(
        &self,
        release: &Release,
        on_stage: &dyn Fn(String),
        go_on: &dyn Fn() -> bool,
    ) -> Result<(), UpgradeFailure> {
        let home = self.app.home();
        if let Some(free) = ravenrs_metrics::free_disk_bytes(&home)
            && free < LEAST_FREE
        {
            let missing = (LEAST_FREE - free) as f64 / 1e9;
            let why = format!(
                "faltam {} GB livres em {} para compilar a {}",
                format!("{missing:.1}").replace('.', ","),
                home.display(),
                release.version
            );
            return Err(UpgradeFailure { why, log: None });
        }
        ravenrs_app_update::install_while(&self.app, &news_of(release), on_stage, go_on)
            .map_err(|why| UpgradeFailure { why, log: self.app.installer_log_tail(LOG_LINES) })
    }

    fn restarts(&self) -> bool {
        self.service.is_some()
    }

    fn restart(&self) {
        (self.restart)();
    }
}

/// The thread that looks for versions and takes an update on.
pub struct Updating {
    stop: Arc<AtomicBool>,
}

impl Updating {
    /// Makes `ci` look for versions and update itself. `executors` is how many the server has, `limit`
    /// how long the builds that run get before the restart, and `restart` stops the server to come back.
    pub fn start(
        ci: Arc<Ci>,
        executors: usize,
        limit: Duration,
        restart: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        let app = app();
        let installed_by = match std::env::current_exe() {
            Ok(path) if is_of_a_package(&path) => {
                InstalledBy::Package("rpw drenar --prazo 30m && sudo dnf upgrade rpw".to_owned())
            }
            _ if app.install_kind() == InstallKind::Installed => InstalledBy::Installer,
            _ => InstalledBy::Hand,
        };
        let service = ravenrs_app_update::service_of_this_process();
        ci.start_updates(Arc::new(Installer { app, installed_by, service, restart }));
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let looking = ci.clone();
        let started = std::thread::Builder::new().name("atualizacao".to_owned()).spawn(move || {
            let mut looked: Option<Instant> = None;
            while !stopping.load(Ordering::SeqCst) {
                let ci = &looking;
                if looked.is_none_or(|looked| looked.elapsed() >= LOOK_EVERY) {
                    ci.look_for_update();
                    looked = Some(Instant::now());
                }
                // With no executors, nobody else takes the build that updates the server.
                if executors == 0
                    && let Err(e) = ci.work_update("atualizador")
                {
                    ci.log().write(&format!("a atualização: {e}"));
                }
                if let Err(e) = ci.tend_update(limit) {
                    ci.log().write(&format!("a atualização: {e}"));
                }
                std::thread::sleep(TEND_EVERY);
            }
        });
        if let Err(e) = started {
            ci.log().write(&format!("a procura por versões não começou: {e}"));
        }
        Self { stop }
    }

    /// Stops looking. It does not wait for the thread, which may be waiting for the network: the server goes
    /// anyway. An installer that runs is of its build, which the server stops as any other.
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_of_the_system_is_updated_by_its_package() {
        assert!(is_of_a_package(Path::new("/usr/bin/rpw")));
        assert!(!is_of_a_package(Path::new("/usr/local/bin/rpw")));
        assert!(!is_of_a_package(Path::new("/home/ana/.local/bin/rpw")));
        assert!(!is_of_a_package(Path::new("/Applications/Raven Pennyworth.app/Contents/MacOS/rpw")));
    }

    #[test]
    fn without_a_mirror_the_news_come_from_the_repository() {
        assert_eq!(app().news_urls, APP.news_urls);
        assert_eq!(app().installer_url, APP.installer_url);
    }
}
