//! `rpw servico instalar|remover|estado` (#883): the server as a service of the system, with
//! the services of `ravenrs-app-update` (systemd with `MemoryMax`, launchd, the Task Scheduler).
//!
//! What runs is `rpw --dados PASTA servir --endereco … --executores …`, with `--painel` and `--config`
//! when they are given (their paths made absolute, and refused when there is nothing there), and the binary the
//! installer put in place (`APP.installed_binary()`) when there is one, else this one. Installing
//! again restarts it, so a new version is the one that runs. The installer does it at the end with
//! `RCI_SERVICO=1 sh install.cmd`.

use std::io::Write;
use std::path::{Path, PathBuf};

use ravenrs_app_update::{ServiceManager, ServiceSpec};
use rpw_core::first_access::{self, Waiting};
use rpw_plugin_api::CiError;
use serde_json::json;

use crate::versao::APP;

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(e.to_string())
}

/// Whether `text` says a capacity, on a machine of any size.
fn check_capacity(text: &str) -> Result<(), String> {
    rpw_core::capacity::Capacity::parse(text, &rpw_core::machines::Machine::default()).map(drop)
}

/// The value after `flag` in `args`.
fn flag<'a>(args: &[&'a str], flag: &str) -> Result<Option<&'a str>, String> {
    match args.iter().position(|a| *a == flag) {
        Some(at) => args.get(at + 1).copied().map(Some).ok_or_else(|| format!("{flag} precisa de um valor")),
        None => Ok(None),
    }
}

/// The binary the service runs: the installed one, else this one.
fn program() -> Result<PathBuf, CiError> {
    match APP.installed_binary().filter(|path| path.exists()) {
        Some(path) => Ok(path),
        None => std::env::current_exe().map_err(failed),
    }
}

/// The service, from the words after `servico <verbo>`.
fn spec(data: &Path, args: &[&str]) -> Result<ServiceSpec, String> {
    let address = flag(args, "--endereco")?.unwrap_or(crate::server::DEFAULT_ADDRESS);
    let executors = flag(args, "--executores")?;
    if executors.is_some_and(|executors| executors.parse::<usize>().is_err()) {
        return Err("--executores tem que ser um número".to_owned());
    }
    let program = program().map_err(|e| e.to_string())?;
    let mut words = vec![
        "--dados".to_owned(),
        data.display().to_string(),
        "servir".to_owned(),
        "--endereco".to_owned(),
        address.to_owned(),
    ];
    // With a capacity and no number, there are as many as its cores: the server says (#1162).
    if executors.is_some() || flag(args, "--capacidade")?.is_none() {
        words.extend(["--executores".to_owned(), executors.unwrap_or("1").to_owned()]);
    }
    for name in ["--painel", "--config"] {
        if let Some(given) = flag(args, name)? {
            // The service does not start in the folder of whoever installs it.
            let path = std::path::absolute(given).map_err(|e| format!("{name} {given}: {e}"))?;
            let there = if name == "--painel" { path.is_dir() } else { path.is_file() };
            if !there {
                return Err(format!("{name}: não existe {}", path.display()));
            }
            words.extend([name.to_owned(), path.display().to_string()]);
        }
    }
    // The second port, for the local network (#1380).
    if let Some(network) = flag(args, "--endereco-rede")? {
        if network.parse::<std::net::SocketAddr>().is_err() {
            return Err(format!("--endereco-rede {network}: use IP:PORTA, como 0.0.0.0:8091"));
        }
        words.extend(["--endereco-rede".to_owned(), network.to_owned()]);
    }
    if let Some(days) = flag(args, "--manter-dias")? {
        crate::server::keep_days(days).map_err(|why| why.to_string())?;
        words.extend(["--manter-dias".to_owned(), days.to_owned()]);
    }
    // As they are, for the server to read: it knows the cores and the memory of where it starts (#1162).
    for (name, check) in [
        ("--capacidade", check_capacity as fn(&str) -> Result<(), String>),
        ("--pressao-maxima", |text| rpw_core::capacity::Pressure::parse(text).map(drop)),
        ("--espera-maxima", |text| {
            crate::drenar::limit(text).map(drop).ok_or(format!("{text} não é um prazo"))
        }),
    ] {
        if let Some(text) = flag(args, name)? {
            check(text).map_err(|why| format!("{name}: {why}"))?;
            words.extend([name.to_owned(), text.to_owned()]);
        }
    }
    let mut spec = ServiceSpec::for_app(&APP, program)
        .args(words)
        .logs(data.join("logs"))
        .system(args.contains(&"--sistema"));
    if let Some(name) = flag(args, "--nome")? {
        spec.label = format!("{}.{name}", APP.bundle_id);
        spec.name = name.to_owned();
    }
    if let Some(limit) = flag(args, "--memoria")? {
        spec = spec.memory_max(limit);
    }
    spec.check()?;
    Ok(spec)
}

/// How long installing waits for the server just started to leave the code of its first access.
const FIRST_ACCESS_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The first access of the server just installed, once it wrote it; nothing when somebody is there. `fresh` says
/// the folder had no people before.
fn first_access_of_new(data: &Path, fresh: bool) -> Option<Waiting> {
    let until = std::time::Instant::now() + FIRST_ACCESS_WAIT;
    loop {
        let waiting = first_access::waiting(data);
        if waiting.is_some() || !fresh || std::time::Instant::now() >= until {
            return waiting;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

fn first_access_json(waiting: Option<&Waiting>) -> serde_json::Value {
    waiting.map_or(serde_json::Value::Null, |first| json!({ "code": first.code, "panel": first.panel }))
}

/// `rpw servico instalar|remover|estado [--memoria 1G] [--endereco HOST:PORTA] [--endereco-rede IP:PORTA]
/// [--executores N] [--sistema] [--nome NOME] [--painel PASTA] [--config ARQUIVO] [--manter-dias N]`. Installing and asking how it
/// is also say the address and the code of the first access, while nobody did it (#1173).
pub fn run(data: &Path, words: &[&str], json: bool, out: &mut dyn Write) -> Result<i32, CiError> {
    let Some(manager) = ServiceManager::current() else {
        writeln!(out, "este sistema não tem gerenciador de serviços que o Raven Pennyworth conheça")
            .map_err(failed)?;
        return Ok(2);
    };
    let (verb, args) = match words {
        [verb, args @ ..] => (*verb, args),
        [] => ("", &[][..]),
    };
    let json_too = json || args.windows(2).any(|pair| pair == ["--format", "json"]);
    let spec = match spec(data, args) {
        Ok(spec) => spec,
        Err(why) => {
            writeln!(out, "{why}").map_err(failed)?;
            return Ok(2);
        }
    };
    let system = manager.system().words();
    let fresh = !rpw_core::api::users_file(data).exists();
    match verb {
        "instalar" => match manager.install(&spec) {
            Ok(done) => {
                let first = first_access_of_new(data, fresh);
                if json_too {
                    let value = json!({
                        "file": done.file,
                        "commands": done.commands,
                        "notes": done.notes,
                        "system": system,
                        "first_access": first_access_json(first.as_ref()),
                    });
                    writeln!(out, "{value:#}").map_err(failed)?;
                } else {
                    writeln!(
                        out,
                        "Raven Pennyworth instalado como serviço do {system}: {}",
                        done.file.display()
                    )
                    .map_err(failed)?;
                    writeln!(out, "roda: {} {}", spec.program.display(), spec.args.join(" "))
                        .map_err(failed)?;
                    for note in &done.notes {
                        writeln!(out, "aviso: {note}").map_err(failed)?;
                    }
                    if let Some(first) = first {
                        writeln!(out, "{}", first.line()).map_err(failed)?;
                    }
                }
                Ok(0)
            }
            Err(why) => {
                writeln!(out, "não instalei o serviço: {why}").map_err(failed)?;
                Ok(1)
            }
        },
        "remover" => match manager.uninstall(&spec) {
            Ok(_) => {
                writeln!(out, "serviço {} removido", spec.name).map_err(failed)?;
                Ok(0)
            }
            Err(why) => {
                writeln!(out, "não removi o serviço: {why}").map_err(failed)?;
                Ok(1)
            }
        },
        "estado" => match manager.status(&spec) {
            Ok(status) => {
                let first = first_access::waiting(data);
                if json_too {
                    let value = json!({
                        "installed": status.installed,
                        "running": status.running,
                        "file": status.file,
                        "system": system,
                        "first_access": first_access_json(first.as_ref()),
                    });
                    writeln!(out, "{value:#}").map_err(failed)?;
                } else {
                    let state = match (status.installed, status.running) {
                        (true, true) => "instalado e rodando",
                        (true, false) => "instalado, parado",
                        (false, true) => "rodando, mas o arquivo sumiu",
                        (false, false) => "não instalado",
                    };
                    writeln!(out, "serviço {} ({system}): {state}", spec.name).map_err(failed)?;
                    writeln!(out, "arquivo: {}", status.file.display()).map_err(failed)?;
                    if let Some(first) = first {
                        writeln!(out, "{}", first.line()).map_err(failed)?;
                    }
                }
                Ok(if status.running { 0 } else { 3 })
            }
            Err(why) => {
                writeln!(out, "{why}").map_err(failed)?;
                Ok(1)
            }
        },
        _ => {
            writeln!(out, "{}", crate::cli::USAGE).map_err(failed)?;
            Ok(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_runs_the_server_with_the_data_the_address_and_the_limit() {
        let made = spec(
            Path::new("/srv/ci"),
            &["--memoria", "1G", "--endereco", "0.0.0.0:9000", "--executores", "2", "--nome", "ci-teste"],
        )
        .expect("a spec");
        assert_eq!(
            made.args,
            ["--dados", "/srv/ci", "servir", "--endereco", "0.0.0.0:9000", "--executores", "2"]
        );
        assert_eq!(made.memory_max.as_deref(), Some("1G"));
        assert_eq!((made.name.as_str(), made.label.as_str()), ("ci-teste", "dev.ravenrs.rpw.ci-teste"));
        assert!(made.systemd_unit().contains("MemoryMax=1G"));
        assert!(spec(Path::new("/d"), &["--executores", "muitos"]).is_err());
        // The port for the local network goes to the server as it is (#1380).
        let both =
            spec(Path::new("/d"), &["--endereco", "127.0.0.1:8090", "--endereco-rede", "0.0.0.0:8091"])
                .expect("a spec");
        assert!(both.args.windows(2).any(|w| w == ["--endereco-rede", "0.0.0.0:8091"]), "{:?}", both.args);
        assert!(spec(Path::new("/d"), &["--endereco-rede", "a-rede"]).is_err());
        assert!(spec(Path::new("/d"), &["--memoria", "um-tanto"]).is_err());
    }

    #[test]
    fn the_panel_and_the_configuration_go_to_the_service_with_whole_paths() {
        let dir = std::env::temp_dir().join(format!("rpw-servico-{}", std::process::id()));
        let (panel, config) = (dir.join("painel"), dir.join("rpw.toml"));
        std::fs::create_dir_all(&panel).expect("a folder");
        std::fs::write(&config, "").expect("a file");
        let (panel, config) = (panel.display().to_string(), config.display().to_string());
        let made = spec(Path::new("/srv/ci"), &["--painel", &panel, "--config", &config]).expect("a spec");
        assert!(made.args.ends_with(&["--painel".into(), panel.clone(), "--config".into(), config.clone()]));
        for text in [made.systemd_unit(), made.launchd_plist(), made.windows_task_xml()] {
            assert!(text.contains(&panel) && text.contains(&config), "{text}");
        }
        let refused = spec(Path::new("/srv/ci"), &["--painel", "/nao/existe"]).expect_err("nothing there");
        assert_eq!(refused, "--painel: não existe /nao/existe");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
