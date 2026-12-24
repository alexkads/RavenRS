//! `rpw servir` and `rpw usuario criar`: the server that runs builds by itself, and the
//! people who may reach it.
//!
//! `servir` opens the core with every plugin, watches the triggers the jobs name, starts the
//! executors and answers HTTP with `rpw_core::api` until it is told to stop (Ctrl+C, or
//! `SIGTERM` from a service manager), then lets the triggers go and waits for the builds running.

use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ravenrs_app_server::ApiOptions;
use ravenrs_app_server::LiveChannels;
use rpw_core::agents;
use rpw_core::config::{ApplyError, ServerConfig};
use rpw_core::placement::Mode;
use rpw_core::{Ci, Executors, api, panel};
use rpw_plugin_api::{CiError, ROLE_RUN};

use crate::update::Updating;

/// Where it listens unless told: this machine only.
pub const DEFAULT_ADDRESS: &str = "127.0.0.1:8080";
/// How many threads answer HTTP at once.
const HTTP_WORKERS: usize = 2;
/// How often an idle executor looks at the queue.
const POLL: Duration = Duration::from_millis(500);
/// How long a server told to stop waits for its builds before it interrupts them (#1153): under
/// the 20 s launchd gives by default (`ExitTimeOut`) and the 30 s `TimeoutStopSec` of the unit,
/// with room to stop the steps, so they are stopped by the server and never left behind when the
/// service manager kills it (#1172).
const STOP_GRACE: Duration = Duration::from_secs(15);
/// How often the server writes the report of its drain for `rpw drenar --local`.
const REPORT_EVERY: Duration = Duration::from_secs(1);
/// How often the live channel looks at what changed.
const LIVE_EVERY: Duration = Duration::from_millis(300);

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(e.to_string())
}

/// The value after `flag` in `args`, if it is there.
fn flag<'a>(args: &[&'a str], flag: &str) -> Result<Option<&'a str>, CiError> {
    match args.iter().position(|a| *a == flag) {
        Some(at) => {
            args.get(at + 1).copied().map(Some).ok_or_else(|| CiError::settings(flag, "precisa de um valor"))
        }
        None => Ok(None),
    }
}

/// The days of `--manter-dias`.
pub(crate) fn keep_days(text: &str) -> Result<u32, CiError> {
    text.parse().ok().filter(|days| *days <= 365).ok_or_else(|| {
        CiError::settings("--manter-dias", "é um número de dias, de 0 (não mantém ninguém) a 365")
    })
}

/// What stops the server: Ctrl+C or, on Linux and macOS, `SIGTERM`. Made before the server says
/// where it listens, so a signal sent as soon as it starts is not lost; it has to be made inside
/// the runtime.
fn stopping() -> Result<impl std::future::Future<Output = ()>, CiError> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).map_err(failed)?;
        let mut interrupt = signal(SignalKind::interrupt()).map_err(failed)?;
        Ok(async move {
            tokio::select! {
                _ = term.recv() => {}
                _ = interrupt.recv() => {}
            }
        })
    }
    #[cfg(not(unix))]
    {
        Ok(async {
            let _ = tokio::signal::ctrl_c().await;
        })
    }
}

/// `rpw servir [--endereco HOST:PORTA] [--executores N] [--config ARQUIVO] [--painel PASTA]
/// [--tolerancia-agente SEGUNDOS] [--url-agentes URL] [--prazo-parada 15s]
/// [--redistribute off|suggest|act] [--sem-atualizacao] [--prazo-atualizacao 1h] [--manter-dias 30]
/// [--capacidade cpu=8,memoria=12G] [--pressao-maxima 85%] [--espera-maxima 10m] [--sem-anuncio]
/// [--endereco-rede HOST:PORTA]`.
/// Listening where the network reaches it, it says itself on the local network by mDNS
/// ([`crate::rede`], #1370) unless `--sem-anuncio`. `--endereco-rede` is a second port for the
/// local network, served by the same core beside `--endereco` (#1380): the Mac keeps `127.0.0.1:8090`
/// for the `tailscale serve` that holds the 8090 of its address on the tailnet, and is found on the
/// network at `0.0.0.0:8091`. With it, that is the port said by mDNS. With `--executores 0` the server runs no build itself: agents
/// do. With `--painel`, the panel for the browser (`cargo xtask web rpw`) is served at `/painel/`.
/// `--redistribute` says what is done with the machine a waiting build would end soonest on
/// (#1216): nothing, only saying it, which is what is done unless said, or taking the build there. The
/// mode chosen on the panel is kept, and counts over it.
/// `--capacidade` says how much of the machine its builds may take together (#1162), each by what its
/// pipeline declares; without `--executores` there are as many as its cores. `--pressao-maxima` is over
/// what nothing new starts, and `--espera-maxima` how long a build that does not fit lets smaller ones
/// go first. What an administrator changed while the server ran counts over the three.
/// `--manter-dias` is for how many days without use someone stays signed in on a device (#1175), 0 for nobody.
/// With nobody in it yet, the server writes the code of the first access to its log (#1173).
/// It looks for new versions of itself ([`update`](crate::update), #1168) unless `--sem-atualizacao`, and
/// ends with [`RESTART_CODE`](crate::update::RESTART_CODE) to come back as one.
pub fn serve(ci: Ci, data: &Path, args: &[&str], out: &mut dyn Write) -> Result<i32, CiError> {
    // One server per folder of data, and no restore under it (#917): held until this returns.
    let _lock = rpw_core::backup::ServerLock::take(data)?;
    let address = flag(args, "--endereco")?.unwrap_or(DEFAULT_ADDRESS).to_owned();
    let network_address = flag(args, "--endereco-rede")?.map(str::to_owned);
    let rules = match ci.kept_rules() {
        Some(kept) => kept,
        None => ci.rules_with(
            flag(args, "--capacidade")?,
            flag(args, "--pressao-maxima")?,
            flag(args, "--espera-maxima")?,
        )?,
    };
    ci.set_rules(rules);
    // With a capacity, what limits the builds is what they weigh: one that says nothing weighs a core.
    let executors: usize = match flag(args, "--executores")? {
        Some(n) => n.parse().map_err(|_| CiError::settings("--executores", "tem que ser um número"))?,
        None => rules.capacity.map_or(1, |capacity| capacity.cpu as usize),
    };
    if let Some(seconds) = flag(args, "--tolerancia-agente")? {
        let seconds: u64 = seconds
            .parse()
            .map_err(|_| CiError::settings("--tolerancia-agente", "tem que ser um número de segundos"))?;
        ci.set_agent_grace(Duration::from_secs(seconds));
    }
    // What an administrator chose on the panel counts over the argument of the service, which nobody
    // would remember to change too.
    let kept = ci.kept_redistribute();
    let asked = flag(args, "--redistribute")?.map(Mode::parse).transpose()?;
    if let Some(mode) = kept.or(asked) {
        ci.set_redistribute(mode);
    }
    let agents_url = flag(args, "--url-agentes")?.map(str::to_owned);
    let stop_grace = match flag(args, "--prazo-parada")? {
        Some(text) => crate::drenar::limit(text)
            .ok_or_else(|| CiError::settings("--prazo-parada", "é um prazo: 15s, 5m"))?,
        None => STOP_GRACE,
    };
    let update_limit = match flag(args, "--prazo-atualizacao")? {
        Some(text) => crate::drenar::limit(text)
            .ok_or_else(|| CiError::settings("--prazo-atualizacao", "é um prazo: 30m, 2h"))?,
        None => crate::update::DRAIN_LIMIT,
    };
    let keep_days = flag(args, "--manter-dias")?.map(keep_days).transpose()?;
    // A drain belongs to the server that was asked: a new start runs the queue again (#1153). The
    // `%pre` of an upgrade drains the old server, and the new one starts with the queue moving.
    if ci.draining() {
        ci.set_draining(false)?;
        eprintln!("a marca de drenagem de antes ficou: o servidor novo volta a pegar builds");
    }
    // The log of the server to its output, which systemd keeps: what went wrong with an agent or a
    // plugin is read with `journalctl -u rpw`, with no panel.
    ci.log().echo(true);
    // One live channel for everything: the topics of the agents, opened here, and the panel's.
    let channels = LiveChannels::new();
    ci.set_agent_live(channels.clone());
    let panel_files = flag(args, "--painel")?.map(std::path::PathBuf::from);
    let ci = Arc::new(ci);
    // The routes of the plugins read what the builds left through the core.
    ci.share();
    // The configuration as code (#898), applied before the triggers are watched.
    if let Some(file) = flag(args, "--config")? {
        match ci.apply_config(&ServerConfig::read(Path::new(file))?, false) {
            // To stderr: whoever starts it reads where it listens on the first line of stdout.
            Ok(changes) => changes.iter().for_each(|change| eprintln!("config: {change}")),
            // A pipeline with an error does not keep the server from starting (an update may refuse
            // what the version before took): it comes up with the jobs it had, and its log says why.
            Err(refused @ ApplyError::Pipelines(_)) => {
                refused.to_string().lines().for_each(|line| ci.log().write(&format!("config: {line}")));
            }
            Err(ApplyError::Core(e)) => return Err(e),
        }
    }
    // The address first: a build already waiting for an agent when the server starts makes the
    // first watch of the agents bring one up, and it has to connect to where this one listens
    // (in 0.1.3 the watch came first, and the agent went to the default 127.0.0.1:8080).
    let bound = std::net::TcpListener::bind(&address).map_err(|e| failed(format!("{address}: {e}")))?;
    bound.set_nonblocking(true).map_err(failed)?;
    let at = bound.local_addr().map_err(failed)?;
    // The second port, for the local network (#1380): refused at once when it cannot be had.
    let network = match &network_address {
        Some(given) => {
            let listener = std::net::TcpListener::bind(given)
                .map_err(|e| CiError::settings("--endereco-rede", format!("{given}: {e}")))?;
            listener.set_nonblocking(true).map_err(failed)?;
            Some(listener)
        }
        None => None,
    };
    let network_at = match &network {
        Some(listener) => Some(listener.local_addr().map_err(failed)?),
        None => None,
    };
    // Said on the local network by mDNS while it serves, when the network reaches it (#1370):
    // at the port for the network, when there is one (#1380).
    let said_at = network_at.unwrap_or(at);
    let _announced = if args.contains(&"--sem-anuncio") {
        None
    } else {
        match crate::rede::announce(&said_at.to_string(), crate::versao::VERSION) {
            Ok(said) => {
                if said.is_some() {
                    ci.log().write(&format!("anunciado na rede local como {}", crate::rede::SERVICE));
                }
                said
            }
            Err(why) => {
                ci.log().write(&format!("não deu para anunciar na rede local: {why}"));
                None
            }
        }
    };
    // Agents brought up on this machine reach it at its own address.
    let reach = if at.ip().is_unspecified() {
        format!("http://127.0.0.1:{}", at.port())
    } else {
        format!("http://{at}")
    };
    ci.set_agent_server(agents_url.as_deref().unwrap_or(&reach));
    let shown_at = panel_files.as_ref().map(|_| format!("{reach}{}/", panel::PANEL_PATH));
    if let Some(waiting) = rpw_core::first_access::prepare(data, shown_at.as_deref())? {
        ci.log().write(&waiting.line());
    }
    let watching = ci.watch_agents(Duration::from_secs(1));
    for problem in ci.watch_triggers() {
        writeln!(out, "aviso: {problem}").map_err(failed)?;
    }
    let running = Executors::start(ci.clone(), executors, POLL);
    let reporting = DrainReports::start(ci.clone(), data);
    // Told to come back as the version just installed (#1168).
    let restarting = Arc::new(tokio::sync::Notify::new());
    let updating = (!args.contains(&"--sem-atualizacao")).then(|| {
        let restarting = restarting.clone();
        Updating::start(ci.clone(), executors, update_limit, Box::new(move || restarting.notify_one()))
    });
    let runtime =
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(failed)?;
    let users = api::users_file(data);
    let served: Result<bool, CiError> = runtime.block_on(async {
        let stop = stopping()?;
        let listener = tokio::net::TcpListener::from_std(bound).map_err(failed)?;
        writeln!(out, "Raven Pennyworth em http://{at}, com {executors} executor(es)").map_err(failed)?;
        if let Some(network_at) = network_at {
            writeln!(out, "e na rede local em http://{network_at}").map_err(failed)?;
            ci.log().write(&format!("também em http://{network_at}, para a rede local"));
        }
        let mut listeners = vec![listener];
        if let Some(network) = network {
            listeners.push(tokio::net::TcpListener::from_std(network).map_err(failed)?);
        }
        out.flush().map_err(failed)?;
        // The panel's topic on the same channel: what changed, from a watch of the core.
        channels.open(panel::LIVE_TOPIC);
        let publishing = channels.clone();
        let _watch = panel::LiveWatch::start(ci.clone(), LIVE_EVERY, move |kind, data| {
            publishing.publish(panel::LIVE_TOPIC, kind, data);
        });
        let options = ApiOptions::new()
            .workers(HTTP_WORKERS)
            .live(channels)
            .open(panel::PANEL_PATH)
            .open(api::OPEN_PREFIX)
            .pass_header("x-")
            .pass_header("content-type")
            .open(agents::JOIN_PATH);
        let shown = panel::PanelOptions {
            executors,
            files: panel_files.clone(),
            version: crate::versao::VERSION.to_owned(),
            users_file: Some(users.clone()),
            keep_days,
        };
        let made = ci.clone();
        let make = move || api::service_with(made.clone(), &users, shown.clone());
        // One service on every port, with one memory of who signed in (#1380).
        tokio::select! {
            result = ravenrs_app_server::serve_many(listeners, options, make) => {
                result.map(|()| false).map_err(failed)
            }
            () = stop => Ok(false),
            () = restarting.notified() => Ok(true),
        }
    });
    // Told to stop (#1153, #1172): no build starts from here, the ones running get `stop_grace` to
    // end, and past it they are interrupted, their steps stopped with what they started, before
    // the server goes: nothing of a build outlives the server.
    let _ = ci.set_draining(true);
    if let Some(updating) = updating {
        updating.stop();
    }
    ci.unwatch_triggers();
    watching.stop();
    let interrupted = running.stop_within(&ci, stop_grace);
    if interrupted > 0 {
        ci.log().write(&format!(
            "{interrupted} build(s) interrompido(s): o servidor parou antes de terminarem ({} s de prazo)",
            stop_grace.as_secs()
        ));
    }
    ci.stop_launched_agents();
    reporting.stop();
    // The mark of this stop goes with it; a drain someone asked for stays only while it runs.
    let _ = ci.set_draining(false);
    runtime.shutdown_timeout(Duration::from_secs(5));
    if served? {
        let _ = writeln!(out, "Raven Pennyworth volta na versão nova");
        return Ok(crate::update::RESTART_CODE);
    }
    // Whoever started it may have stopped reading; stopping well does not depend on this line.
    let _ = writeln!(out, "Raven Pennyworth parou");
    Ok(0)
}

/// The thread that writes `<dados>/drenando.json` every second while the server drains, for
/// `rpw drenar --local`, and removes it when it stops draining.
struct DrainReports {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DrainReports {
    fn start(ci: Arc<Ci>, data: &Path) -> Self {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let file = data.join(crate::drenar::REPORT_FILE);
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("drenagem".to_owned())
            .spawn(move || {
                while !stopping.load(std::sync::atomic::Ordering::SeqCst) {
                    if ci.draining() {
                        if let Ok(report) = ci.drain_report()
                            && let Ok(text) = serde_json::to_vec(&report)
                        {
                            // Written beside and renamed, so a reader never sees half of it.
                            let partial = file.with_extension("json.parcial");
                            if std::fs::write(&partial, text).is_ok() {
                                let _ = std::fs::rename(&partial, &file);
                            }
                        }
                    } else if file.exists() {
                        let _ = std::fs::remove_file(&file);
                    }
                    std::thread::sleep(REPORT_EVERY);
                }
                let _ = std::fs::remove_file(&file);
            })
            .ok();
        Self { stop, thread }
    }

    fn stop(mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The password on the first line of `input`, or none: a terminal has none, as there is nobody to pipe it.
pub(crate) fn password_of(input: Option<&mut dyn BufRead>) -> std::io::Result<Option<String>> {
    let Some(input) = input else { return Ok(None) };
    let mut password = String::new();
    input.read_line(&mut password)?;
    let password = password.trim_end_matches(['\r', '\n']);
    Ok((!password.is_empty()).then(|| password.to_owned()))
}

/// Says how somebody enters with a password the server made.
pub(crate) fn provisional_words(name: &str, password: &str) -> String {
    format!(
        "senha provisória de {name}: {password}\nEntregue agora: ela não aparece de novo, e {name} escolhe outra ao entrar."
    )
}

/// `rpw usuario criar NOME [--papel PAPEL] [--senha-definitiva]`, with the password on the first line of
/// `input`; with none there, the server makes a provisional one.
pub fn create_user(
    data: &Path,
    name: &str,
    args: &[&str],
    input: Option<&mut dyn BufRead>,
    out: &mut dyn Write,
) -> Result<i32, CiError> {
    let role = flag(args, "--papel")?.unwrap_or(ROLE_RUN);
    let typed = password_of(input).map_err(failed)?;
    let password = match (&typed, args.contains(&"--senha-definitiva")) {
        (Some(typed), true) => api::GivenPassword::Definitive(typed),
        (Some(typed), false) => api::GivenPassword::ToChange(typed),
        (None, false) => api::GivenPassword::Provisional,
        (None, true) => {
            writeln!(
                out,
                "a senha que fica vem na primeira linha da entrada: echo SENHA | rpw usuario criar {name} --senha-definitiva"
            )
            .map_err(failed)?;
            return Ok(2);
        }
    };
    std::fs::create_dir_all(data).map_err(failed)?;
    match api::create_person(&api::users_file(data), name, password, role) {
        Ok(made) => {
            // Somebody is there now, so the first access is over (#1173).
            rpw_core::first_access::over(data);
            writeln!(out, "{name}: criado, com o papel {}", made.role).map_err(failed)?;
            if let Some(password) = made.provisional {
                writeln!(out, "{}", provisional_words(name, &password)).map_err(failed)?;
            }
            Ok(0)
        }
        Err(why) => {
            writeln!(out, "{why}").map_err(failed)?;
            Ok(2)
        }
    }
}

/// Who the audit says did what a command does on the folder of data: who is signed in on this machine.
fn by_hand() -> String {
    std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "terminal".to_owned())
}

/// `rpw usuario chave NOME [--nome TEXTO] [--dias N]`: a key of a program for NOME, made on the
/// folder of data (#1370). It shows only here.
pub fn user_key(
    ci: &Ci,
    data: &Path,
    name: &str,
    args: &[&str],
    out: &mut dyn Write,
) -> Result<i32, CiError> {
    let file = api::users_file(data);
    if !file.is_file() {
        writeln!(out, "não há usuários em {}", data.display()).map_err(failed)?;
        return Ok(2);
    }
    let label = flag(args, "--nome")?.unwrap_or("programa");
    let days = match flag(args, "--dias")? {
        Some(days) => Some(days.parse().map_err(|_| CiError::settings("--dias", "tem que ser um número"))?),
        None => None,
    };
    match api::issue_user_key(ci, &file, name, label, days, &by_hand()) {
        Ok(key) => {
            writeln!(out, "{key}").map_err(failed)?;
            Ok(0)
        }
        Err(why) => {
            writeln!(out, "{why}").map_err(failed)?;
            Ok(2)
        }
    }
}

/// `rpw usuario chaves NOME`: the keys of NOME, without their values (#1382).
pub fn user_keys(data: &Path, name: &str, json: bool, out: &mut dyn Write) -> Result<i32, CiError> {
    let file = api::users_file(data);
    let keys = if file.is_file() {
        api::user_keys(&file, name)
    } else {
        Err(CiError::unavailable(format!("não há usuários em {}", data.display())))
    };
    match keys {
        Ok(keys) => {
            let keys = serde_json::to_value(keys).map_err(failed)?;
            let said = if json { format!("{keys:#}") } else { keys_words(name, &keys) };
            writeln!(out, "{said}").map_err(failed)?;
            Ok(0)
        }
        Err(why) => {
            writeln!(out, "{why}").map_err(failed)?;
            Ok(2)
        }
    }
}

/// `rpw usuario revogar-chave NOME CHAVE`: one key of NOME stops working (#1382).
pub fn revoke_user_key(
    ci: &Ci,
    data: &Path,
    name: &str,
    key: &str,
    json: bool,
    out: &mut dyn Write,
) -> Result<i32, CiError> {
    let file = api::users_file(data);
    let ended = if file.is_file() {
        api::revoke_user_key(ci, &file, name, key, &by_hand())
    } else {
        Err(CiError::unavailable(format!("não há usuários em {}", data.display())))
    };
    match ended {
        Ok(key) => {
            let answer = serde_json::json!({ "name": name, "revoked": key });
            let said = if json { format!("{answer:#}") } else { revoked_words(&answer) };
            writeln!(out, "{said}").map_err(failed)?;
            Ok(0)
        }
        Err(why) => {
            writeln!(out, "{why}").map_err(failed)?;
            Ok(2)
        }
    }
}

/// The keys of `name`, as `GET /api/ci/users/keys` answers them, one a line under what each column is.
pub(crate) fn keys_words(name: &str, keys: &serde_json::Value) -> String {
    let keys = keys.as_array().map(Vec::as_slice).unwrap_or_default();
    if keys.is_empty() {
        return format!("{name} não tem chaves; crie uma na máquina do servidor: rpw usuario chave {name}");
    }
    let mut rows = vec![["ID", "CRIADA", "ÚLTIMO USO", "VENCE", "NOME"].map(str::to_owned)];
    rows.extend(keys.iter().map(|key| {
        let text = |field: &str| key[field].as_str().unwrap_or_default().to_owned();
        let when =
            |field: &str, none: &str| key[field].as_str().map_or_else(|| none.to_owned(), day_and_time);
        let ends = if key["works"] == false { "vencida".to_owned() } else { when("expires", "nunca") };
        // One from before the server kept it says neither.
        let unknown = if key["created"].is_null() { "não se sabe" } else { "nunca" };
        [text("short"), when("created", "não se sabe"), when("used", unknown), ends, text("name")]
    }));
    let lines: Vec<String> = rows
        .iter()
        .map(|[id, created, used, ends, name]| format!("{id:<10}{created:<18}{used:<18}{ends:<18}{name}"))
        .collect();
    lines.join("\n")
}

/// `2026-12-22T21:35:00` as `22/12/2026 21:35`.
fn day_and_time(moment: &str) -> String {
    let parts = moment.split_once('T').and_then(|(day, time)| {
        let mut day = day.split('-');
        Some((day.next()?, day.next()?, day.next()?, time.get(..5)?))
    });
    parts.map_or_else(|| moment.to_owned(), |(year, month, day, time)| format!("{day}/{month}/{year} {time}"))
}

/// What `DELETE /api/ci/users/keys` answered, in words.
pub(crate) fn revoked_words(answer: &serde_json::Value) -> String {
    let text = |field: &str| answer.pointer(field).and_then(serde_json::Value::as_str).unwrap_or_default();
    format!(
        "{} ({}): revogada; as outras chaves de {} seguem valendo",
        text("/revoked/name"),
        text("/revoked/short"),
        text("/name")
    )
}

/// `rpw usuario senha NOME`: a provisional password for who forgot theirs.
pub fn reset_password(data: &Path, name: &str, out: &mut dyn Write) -> Result<i32, CiError> {
    let file = api::users_file(data);
    let made = if file.is_file() {
        api::reset_password(&file, name)
    } else {
        Err(CiError::settings("nome", format!("não há o usuário {name}")))
    };
    match made {
        Ok(password) => {
            writeln!(out, "{}", provisional_words(name, &password)).map_err(failed)?;
            Ok(0)
        }
        Err(why) => {
            writeln!(out, "{why}").map_err(failed)?;
            Ok(2)
        }
    }
}
