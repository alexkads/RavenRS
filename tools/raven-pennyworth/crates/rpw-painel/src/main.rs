//! `cargo run --manifest-path tools/raven-pennyworth/Cargo.toml -p rpw-painel -- --servidor http://127.0.0.1:8080`: the panel on the desktop,
//! over a Raven Pennyworth that `rpw servir` answers.
//!
//! `--abrir build/<job>/<número>` opens on that page (#969); the whole address of the panel, as a
//! notice of a build links to it (`http://ci:8080/painel/#/build/apps%2Fsite/3`), also does, and
//! says the server when `--servidor` does not. The web build starts from `lib.rs`
//! (`#[wasm_bindgen(start)]`); this binary is not used there.
#![allow(clippy::print_stdout, clippy::print_stderr, reason = "a tool run from the terminal")]

/// Where the panel looks for the server unless told.
#[cfg(not(target_arch = "wasm32"))]
const DEFAULT_SERVER: &str = "http://127.0.0.1:8080";
/// Where the server serves the panel, in a pasted address.
#[cfg(not(target_arch = "wasm32"))]
const PANEL: &str = "/painel";

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), ravenrs::native::PlatformError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The installer proves a new binary opens with this, before any window.
    if args.first().map(String::as_str) == Some("--versao") {
        println!("{}", rpw_painel::VERSION);
        return Ok(());
    }
    // A test tool such as Raven Test Studio drives the panel with no window (`--e2e-serve`).
    if rpw_painel::e2e::serve_if_asked() {
        return Ok(());
    }
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|at| args.get(at + 1).cloned());
    // The whole address of the panel, pasted from a notice.
    let pasted = args.iter().find(|a| a.starts_with("http") && a.contains(PANEL));
    let server = after("--servidor")
        .or_else(|| pasted.and_then(|url| url.split_once(PANEL).map(|(server, _)| server.to_owned())))
        .or_else(|| rpw_plugin_api::legado::var("RPW_SERVIDOR").ok())
        .unwrap_or_else(|| DEFAULT_SERVER.to_owned());
    let asked = after("--abrir").or_else(|| pasted.cloned());
    let bandeja = bandeja();
    let tray = ravenrs::native::SystemTray::new("Raven Pennyworth")
        .open("Abrir o painel")
        .quit("Sair do painel")
        .always_visible()
        .menu(bandeja.menu().clone())
        .on_select({
            let escolher = bandeja.escolhedor();
            move |id| escolher(id)
        });
    // A key in RPW_TOKEN (what `rpw` opened as an app passes, the key it keeps for this computer)
    // signs in with no screen; without one, or refused, the sign-in screen asks.
    let key = rpw_plugin_api::legado::var("RPW_TOKEN").ok().filter(|key| !key.trim().is_empty());
    // Who asks to stay signed in is kept in the system's own store, one for each server (#1175).
    let kept = ravenrs_app_remote::SystemStore::new("dev.ravenrs.rpw", &server);
    let mut client = rpw_painel::RemoteClient::http(server)
        .keep_in(kept)
        .device_name(format!("Painel em {}", computer_name()));
    if let Some(key) = &key {
        client = client.with_token(key.trim());
    }
    // The arrangement of the panels of each page is kept in ~/.rpw/painel, between runs (#1225).
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default();
    let folder = rpw_plugin_api::legado::home_data(std::path::Path::new(&home)).join("painel");
    let storage = std::rc::Rc::new(ravenrs::core::FileStorage::new(folder));
    let mut painel = rpw_painel::Painel::new(client, true).guardando(storage).bandeja(bandeja);
    if key.is_some() {
        painel = painel.com_chave();
    }
    if let Some(code) = asked.as_deref().and_then(rpw_painel::endereco::first_access_code) {
        painel = painel.codigo(&code);
    } else if let Some(asked) = asked {
        match rpw_painel::Pagina::from_path(&asked) {
            Some(page) => painel = painel.abrir(page),
            None => eprintln!("{asked} não é uma página do painel; abrindo os jobs"),
        }
    }
    let options = ravenrs::native::WindowOptions::new("Raven Pennyworth").size(1440.0, 900.0);
    // Closing the window keeps the panel beside the clock (#1163), and its icon stays there with
    // the window open too: it says how the queue of tasks is.
    let identity = ravenrs::native::AppIdentity::new("rpw-painel")
        .labels(ravenrs::prelude::Labels::pt_br())
        .new_issue_url("https://github.com/alexkads/RavenRS/issues/new")
        .close_to_tray(tray);
    let identity = match rpw_painel::bandeja::icones::icone_do_app(256) {
        Some(icon) => identity.icon(icon),
        None => identity,
    };
    ravenrs::native::run_as(rpw_painel::app_of(painel), options, identity)
}

/// What this computer is called, for the list of devices somebody is signed in on.
#[cfg(not(target_arch = "wasm32"))]
fn computer_name() -> String {
    let said = std::process::Command::new("hostname").output().ok().map(|out| out.stdout);
    let name = said.and_then(|name| String::from_utf8(name).ok()).unwrap_or_default();
    let name = name.trim().trim_end_matches(".local");
    if name.is_empty() { "um computador".to_owned() } else { name.to_owned() }
}

/// The browser starts from `lib.rs`.
#[cfg(target_arch = "wasm32")]
fn main() {}

/// The link between the panel and the icon beside the clock, with the system's notices: a click
/// on one, or on its "Ver", opens the task; "Repetir" runs it again.
#[cfg(not(target_arch = "wasm32"))]
fn bandeja() -> rpw_painel::Bandeja {
    use rpw_painel::bandeja::{self as tray, Aviso};
    let link = rpw_painel::Bandeja::new(ravenrs::core::TrayMenu::default());
    let escolher = link.escolhedor();
    let notifier = ravenrs::native::SystemNotifier::new("Raven Pennyworth")
        .bundle_id("dev.ravenrs.rpw")
        .opens_window("rpw-painel")
        .on_action(move |choice| {
            let Some(task) = choice.payload else { return };
            let id = match choice.action.as_deref() {
                Some(tray::REPETIR) => format!("{}{task}", tray::ids::REPETIR),
                _ => format!("{}{task}", tray::ids::BUILD),
            };
            escolher(&id);
        });
    link.com_avisos(move |aviso: &Aviso| {
        let mut notice = ravenrs::native::SystemNotice::new(&aviso.titulo, &aviso.corpo)
            .id(&aviso.job)
            .payload(tray::chave(&aviso.job, aviso.numero));
        for (id, label) in &aviso.acoes {
            notice = notice.action(id, label);
        }
        let notifier = notifier.clone();
        // The system answers slowly: away from the thread of the interface.
        std::thread::spawn(move || {
            if let Err(why) = notifier.show(&notice) {
                eprintln!("a notificação não saiu: {why}");
            }
        });
    })
}
