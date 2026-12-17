//! `rpw` opened as an app (#1176): from the Launchpad, the Dock, the menu Iniciar or the menu of
//! applications, with no command and no terminal.
//!
//! # Its role
//!
//! The installer makes `Raven Pennyworth.app` (and the shortcut of Windows, the `.desktop` of
//! Linux) with `rpw` as the program. Opened by a click, `rpw` gets no words and has no terminal to
//! say "falta o comando": before this, nothing appeared. Now it opens the panel of this computer's
//! server, which stays beside the clock (#1163).
//!
//! # How it works
//!
//! - **When:** no words, and neither the input nor the output is a terminal. Run from a terminal
//!   with no words, `rpw` still says what it takes, as before.
//! - **The server of this computer:** `RPW_SERVIDOR` when set; else the address of the service
//!   installed here (`rpw servico instalar --endereco`), read back from its file
//!   ([`installed_server`]); else the default, `http://127.0.0.1:8080`. An address that listens
//!   on every interface (`0.0.0.0`) is reached at `127.0.0.1`.
//!   Neither, the first server that answers on the local network by mDNS ([`crate::rede`]).
//! - **Signed in already:** the key this computer keeps (`RPW_TOKEN`, or the one
//!   `rpw ia instalar` saved in `~/.rpw/chave-do-servidor`) goes to the panel as `RPW_TOKEN`, in
//!   its environment and never in its words, and the panel opens with no sign-in screen.
//! - **The desktop panel:** `rpw-painel` beside this binary, in `~/.rpw/bin` (where the job
//!   `rpw/atualizar` puts it) or on the `PATH`, started with `--servidor` and left running on its
//!   own. A panel already open brings its window back, as its icon does with a single copy.
//! - **No desktop panel here:** the panel for the browser that the server serves (`/painel/`),
//!   opened in the default browser.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use ravenrs_app_update::{ServiceManager, ServiceSpec};

use crate::versao::APP;

use crate::cliente::DEFAULT_SERVER;
/// The program of the desktop panel.
const PANEL: &str = "rpw-painel";

/// Whether this run is the app opened by a click: no words, and no terminal on either side.
pub fn opened_as_app(args: &[String]) -> bool {
    args.is_empty() && !std::io::stdin().is_terminal() && !std::io::stdout().is_terminal()
}

/// The URL of the server of the installed service of `manager`, from the `--endereco` its file
/// says: the service of this user first, then the one of the whole system.
pub fn installed_server(manager: &ServiceManager) -> Option<String> {
    let spec = ServiceSpec::for_app(&APP, PathBuf::new());
    let address = manager
        .installed_arg(&spec, "--endereco")
        .or_else(|| manager.installed_arg(&spec.clone().system(true), "--endereco"))?;
    Some(url_of(&address))
}

/// `0.0.0.0:8090` → `http://127.0.0.1:8090`: an address that listens on every interface is
/// reached on this one.
fn url_of(address: &str) -> String {
    let (host, port) = address.rsplit_once(':').unwrap_or((address, "8080"));
    let host = match host {
        "" | "0.0.0.0" | "[::]" | "::" => "127.0.0.1",
        host => host,
    };
    format!("http://{host}:{port}")
}

/// The server of this computer: `RPW_SERVIDOR`, the installed service, a server on the local
/// network ([`crate::rede`], #1370), or the default. The network is asked once in a process.
pub fn local_server() -> String {
    static ON_NETWORK: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    rpw_plugin_api::legado::var("RPW_SERVIDOR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| ServiceManager::current().as_ref().and_then(installed_server))
        .or_else(|| ON_NETWORK.get_or_init(crate::rede::first_on_network).clone())
        .unwrap_or_else(|| DEFAULT_SERVER.to_owned())
}

/// Where the desktop panel is: beside this binary, in `~/.rpw/bin`, or on the `PATH`.
fn panel_program() -> Option<PathBuf> {
    let name = if cfg!(windows) { format!("{PANEL}.exe") } else { PANEL.to_owned() };
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(&name)));
    let home = APP.home().join("bin").join(&name);
    [beside, Some(home)]
        .into_iter()
        .flatten()
        .find(|path| path.is_file())
        .or_else(|| ravenrs_process::resolve(PANEL))
}

/// Opens the panel of this computer's server; the exit code.
pub fn open() -> i32 {
    let server = local_server();
    if let Some(panel) = panel_program() {
        // The key this computer keeps (`RPW_TOKEN`, or the one `rpw ia instalar` saved) goes to
        // the panel in its environment, never in its words: it opens signed in.
        let key = rpw_plugin_api::legado::var("RPW_TOKEN")
            .ok()
            .filter(|key| !key.trim().is_empty())
            .or_else(crate::chave::saved_key);
        match start(&panel, &["--servidor", &server], key.as_deref()) {
            Ok(()) => return 0,
            Err(why) => eprintln!("o painel {} não abriu: {why}", panel.display()),
        }
    }
    let page = format!("{server}/painel/");
    match open_in_browser(&page) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("não deu para abrir {page}: {why}");
            1
        }
    }
}

/// Starts `program` with `args` on its own, with `key` as `RPW_TOKEN` when there is one: it
/// outlives this process.
fn start(program: &Path, args: &[&str], key: Option<&str>) -> std::io::Result<()> {
    let mut command = std::process::Command::new(program);
    if let Some(key) = key {
        command.env("RPW_TOKEN", key);
    }
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
}

/// Opens `url` in the default browser.
fn open_in_browser(url: &str) -> std::io::Result<()> {
    if cfg!(target_os = "macos") {
        start(Path::new("open"), &[url], None)
    } else if cfg!(windows) {
        start(Path::new("cmd"), &["/C", "start", "", url], None)
    } else {
        start(Path::new("xdg-open"), &[url], None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_on_every_interface_is_reached_on_this_one() {
        assert_eq!(url_of("0.0.0.0:8090"), "http://127.0.0.1:8090");
        assert_eq!(url_of("127.0.0.1:8090"), "http://127.0.0.1:8090");
        assert_eq!(url_of("[::]:9000"), "http://127.0.0.1:9000");
        assert_eq!(url_of("ci.casa:8080"), "http://ci.casa:8080");
    }

    #[test]
    fn the_server_of_the_installed_service_is_found() {
        let folder = std::env::temp_dir().join(format!("rpw-app-servico-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let system = ravenrs_app_update::ServiceSystem::current()
            .unwrap_or(ravenrs_app_update::ServiceSystem::Systemd);
        let manager = ServiceManager::new(system).dry_run(folder.clone());
        assert_eq!(installed_server(&manager), None, "no service yet");
        let spec = ServiceSpec::for_app(&APP, PathBuf::from("/opt/rpw"))
            .args(["--dados", "/srv/rpw", "servir", "--endereco", "0.0.0.0:8090"])
            .logs(folder.join("logs"));
        manager.install(&spec).expect("written");
        assert_eq!(installed_server(&manager).as_deref(), Some("http://127.0.0.1:8090"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_run_with_words_is_never_the_app() {
        assert!(!opened_as_app(&["resumo".to_owned()]));
    }
}
