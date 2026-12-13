//! `rpw-agent servico instalar|ver|remover` (#1217): the agent as a service of its user, up with the
//! machine, through the same services of `ravenrs-app-update` the server uses.
//!
//! # How it works
//!
//! - `instalar` takes the words the agent runs with. With a token it gets in first, so the key is in the
//!   agent's folder and **no token goes in the file of the service**; without one, the key of a life
//!   before has to be there. The service is `rpw-agente-<nome>`, and the folder is
//!   `~/rpw-agente/<nome>` unless `--pasta` says another.
//! - `ver` says whether it is installed and runs. `remover` stops it and removes its file; the folder
//!   stays, with the key.

use std::io::Write;
use std::path::PathBuf;

use ravenrs_app_update::{ServiceManager, ServiceSpec};

use crate::{Config, KEY_FILE};

const USAGE: &str = "rpw-agent servico instalar --servidor URL --nome NOME [--token T] [--rotulos a,b] [--pasta DIR] \
                     [as outras opções do agente]\nrpw-agent servico ver|remover --nome NOME";

fn home() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    home.map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2).find(|pair| pair[0] == flag).map(|pair| pair[1].as_str())
}

/// The service of the agent of `args`: its words but the token, with its folder whole.
fn spec(args: &[String]) -> Result<ServiceSpec, String> {
    let name = value(args, "--nome").filter(|name| !name.starts_with("--")).ok_or("falta --nome NOME")?;
    let serves = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if !serves {
        return Err(format!("{name:?} não serve de nome: use letras, números, - _ e ."));
    }
    let folder = match value(args, "--pasta") {
        Some(folder) => std::path::absolute(folder).map_err(|e| format!("{folder}: {e}"))?,
        None => home().join("rpw-agente").join(name),
    };
    let mut words = Vec::new();
    let mut given = args.iter();
    while let Some(word) = given.next() {
        match word.as_str() {
            "--token" | "--pasta" => {
                given.next();
            }
            _ => words.push(word.clone()),
        }
    }
    words.extend(["--pasta".to_owned(), folder.display().to_string()]);
    let program = std::env::current_exe().map_err(|e| format!("o programa do agente: {e}"))?;
    let service = format!("rpw-agente-{name}");
    let spec = ServiceSpec::new(
        &service,
        format!("dev.ravenrs.{service}"),
        format!("Agente {name} do Raven Pennyworth"),
        program,
    );
    // Each build gets a cgroup of its own under the service's (#964).
    let spec = spec.args(words).logs(folder.join("logs")).delegate(true);
    spec.check()?;
    Ok(spec)
}

/// Runs the words after `servico`, writing to `out`; the code of the end.
pub fn run(args: &[String], env: impl Fn(&str) -> Option<String>, out: &mut dyn Write) -> i32 {
    let Some(manager) = ServiceManager::current() else {
        let _ = writeln!(out, "este sistema não tem gerenciador de serviços que o rpw-agent conheça");
        return 2;
    };
    run_with(&manager, args, env, crate::enter, out)
}

/// [`run`] with the `manager` of services and the way to get in given.
fn run_with(
    manager: &ServiceManager,
    args: &[String],
    env: impl Fn(&str) -> Option<String>,
    enter: impl Fn(Config) -> Result<(), String>,
    out: &mut dyn Write,
) -> i32 {
    let mut say = |text: String| {
        let _ = writeln!(out, "{text}");
    };
    let (verb, args) = args.split_first().map_or(("", &[][..]), |(verb, args)| (verb.as_str(), args));
    if !matches!(verb, "instalar" | "ver" | "remover") {
        say(USAGE.to_owned());
        return 2;
    }
    let spec = match spec(args) {
        Ok(spec) => spec,
        Err(why) => {
            say(format!("rpw-agent: {why}\n{USAGE}"));
            return 2;
        }
    };
    let done = match verb {
        "instalar" => install(manager, &spec, args, env, enter, &mut say),
        "remover" => {
            manager.uninstall(&spec).map(|_| say(format!("serviço {} removido", spec.name))).map(|()| 0)
        }
        _ => manager.status(&spec).map(|status| {
            let state = match (status.installed, status.running) {
                (true, true) => "instalado e rodando",
                (true, false) => "instalado, parado",
                (false, true) => "rodando, mas o arquivo sumiu",
                (false, false) => "não instalado",
            };
            say(format!("serviço {} ({}): {state}", spec.name, manager.system().words()));
            say(format!("arquivo: {}", status.file.display()));
            say(format!("agente: {} {}", spec.program.display(), crate::VERSION));
            if status.running { 0 } else { 3 }
        }),
    };
    done.unwrap_or_else(|why| {
        say(format!("rpw-agent: {why}"));
        1
    })
}

fn install(
    manager: &ServiceManager,
    spec: &ServiceSpec,
    args: &[String],
    env: impl Fn(&str) -> Option<String>,
    enter: impl Fn(Config) -> Result<(), String>,
    say: &mut dyn FnMut(String),
) -> Result<i32, String> {
    // The folder of the service, with the token of this call only.
    let mut words = spec.args.clone();
    if let Some(token) = value(args, "--token") {
        words.extend(["--token".to_owned(), token.to_owned()]);
    }
    let config = Config::from_args(&words, env)?;
    let key = config.dir.join(KEY_FILE);
    if config.token.is_some() {
        let name = config.name.clone();
        // A new token is for a new key.
        let _ = std::fs::remove_file(&key);
        enter(config)?;
        say(format!("{name} entrou no servidor"));
    } else if !key.is_file() {
        return Err(format!(
            "sem token e sem a chave em {}: peça um token em Máquinas, no painel",
            key.display()
        ));
    }
    let done = manager.install(spec)?;
    say(format!("serviço {} instalado: {}", spec.name, done.file.display()));
    for note in done.notes {
        say(format!("aviso: {note}"));
    }
    Ok(0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use ravenrs_app_update::ServiceSystem;

    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_service_is_the_agents_words_with_no_token_and_a_whole_folder() {
        let made = spec(&words("--servidor http://casa:8090 --nome mesa --token rva_segredo --rotulos gpu"))
            .unwrap();
        assert_eq!(
            (made.name.as_str(), made.label.as_str()),
            ("rpw-agente-mesa", "dev.ravenrs.rpw-agente-mesa")
        );
        assert!(!made.args.iter().any(|arg| arg.contains("rva_")), "{:?}", made.args);
        let folder = value(&made.args, "--pasta").unwrap();
        assert!(PathBuf::from(folder).is_absolute() && folder.ends_with("mesa"), "{folder}");
        assert!(spec(&words("--servidor http://casa:8090")).is_err());
        assert!(spec(&words("--servidor http://casa:8090 --nome a/b")).is_err());
    }

    #[test]
    fn installing_gets_in_first_and_needs_a_token_or_the_key_of_before() {
        let folder = std::env::temp_dir().join(format!("rpw-agente-servico-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let manager = ServiceManager::new(ServiceSystem::Systemd).dry_run(folder.join("units"));
        let asked = format!(
            "instalar --servidor http://casa:8090 --nome mesa --pasta {}",
            folder.join("a").display()
        );
        let install = |more: &str, enter: &dyn Fn(Config) -> Result<(), String>| {
            let mut out = Vec::new();
            let args = words(&format!("{asked} {more}"));
            let code = run_with(&manager, &args, |_| None, enter, &mut out);
            (code, String::from_utf8(out).unwrap())
        };
        let (code, said) = install("", &|_| Ok(()));
        assert!(code == 1 && said.contains("sem token"), "{said}");
        let (code, said) = install("--token rva_x", &|_| Err("o token venceu".to_owned()));
        assert!(code == 1 && said.contains("venceu"), "{said}");
        assert!(!folder.join("units").exists(), "nothing is installed for one that did not get in");
        let (code, said) = install("--token rva_x", &|config| {
            assert_eq!(config.token.as_deref(), Some("rva_x"));
            std::fs::create_dir_all(&config.dir).map_err(|e| e.to_string())?;
            std::fs::write(config.dir.join(KEY_FILE), "rvk").map_err(|e| e.to_string())
        });
        assert_eq!(code, 0, "{said}");
        let unit = std::fs::read_to_string(folder.join("units/rpw-agente-mesa.service")).unwrap();
        assert!(unit.contains("\"--nome\" \"mesa\"") && !unit.contains("rva_x"), "{unit}");
        assert!(unit.contains("Delegate=yes\n"), "{unit}");
        // With its key there, it is installed again with no token.
        assert_eq!(install("", &|_| Err("não era para entrar".to_owned())).0, 0);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
