//! `rpw-agent servico instalar|ver|remover` (#1217): the agent as a service of its user, up with the
//! machine, through the same services of `ravenrs-app-update` the server uses.
//!
//! # How it works
//!
//! - `instalar` takes the words the agent runs with. With a token it gets in first, so the key is in the
//!   agent's folder and **no token goes in the file of the service**; without one, the key of a life
//!   before has to be there. The service is `rpw-agente-<nome>`, and the folder is
//!   `~/rpw-agente/<nome>` unless `--pasta` says another.
//! - **The `PATH`** of whoever installs goes in the service (#1266), so an agent of launchd or of
//!   `systemctl --user`, born with the system's minimal one, still finds `cargo`, `node` and the
//!   rest, and says so to the server. Only folders that exist, by absolute path; `--path LISTA`
//!   says another. No other variable goes in the file: no token, no secret.
//! - `ver` says whether it is installed and runs, the `PATH` kept and the tools found in it. `remover` stops it and removes its file; the folder
//!   stays, with the key.

use std::io::Write;
use std::path::PathBuf;

use ravenrs_app_update::{ServiceManager, ServiceSpec};

use crate::{Config, KEY_FILE};

const USAGE: &str = "rpw-agent servico instalar --servidor URL --nome NOME [--token T] [--rotulos a,b] [--pasta DIR] \
                     [--path LISTA] [as outras opções do agente]\nrpw-agent servico ver|remover --nome NOME";

fn home() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    home.map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2).find(|pair| pair[0] == flag).map(|pair| pair[1].as_str())
}

/// The `PATH` the service keeps: `given` (`--path`) or else `current`, the one of whoever installs,
/// with only the folders that exist, by absolute path, once each. `None` when there is none to keep;
/// a `--path` with none is refused.
fn service_path(given: Option<&str>, current: Option<&str>) -> Result<Option<String>, String> {
    let mut kept: Vec<PathBuf> = Vec::new();
    for folder in std::env::split_paths(given.or(current).unwrap_or_default()) {
        if folder.is_absolute() && folder.is_dir() && !kept.contains(&folder) {
            kept.push(folder);
        }
    }
    if kept.is_empty() {
        return match given {
            Some(list) => Err(format!(
                "--path {list:?} não tem nenhuma pasta que exista, por caminho absoluto: o agente não acharia nada"
            )),
            None => Ok(None),
        };
    }
    let joined = std::env::join_paths(&kept).map_err(|e| format!("--path: {e}"))?;
    Ok(Some(joined.to_string_lossy().into_owned()))
}

/// The `PATH` written in the file of a service: the plist of launchd or the unit of systemd.
fn kept_path(file: &str) -> Option<String> {
    if let Some(at) = file.find("<key>PATH</key><string>") {
        let rest = &file[at + "<key>PATH</key><string>".len()..];
        let value = &rest[..rest.find("</string>")?];
        return Some(
            value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&"),
        );
    }
    let value = file
        .lines()
        .filter_map(|line| line.strip_prefix("Environment="))
        .find_map(|line| line.trim_matches('"').strip_prefix("PATH="))?;
    Some(value.replace("\\\"", "\"").replace("\\\\", "\\"))
}

/// The tools of the agent found in the folders of `path`.
fn tools_in(path: &str) -> Vec<&'static str> {
    let folders: Vec<PathBuf> = std::env::split_paths(path).collect();
    rpw_core::capabilities::tool_names()
        .filter(|tool| {
            folders.iter().any(|folder| {
                let file = folder.join(tool);
                file.is_file() || (cfg!(windows) && folder.join(format!("{tool}.exe")).is_file())
            })
        })
        .collect()
}

/// The service of the agent of `args`: its words but the token and `--path`, with its folder whole
/// and the `PATH` of [`service_path`] (`current` is the one of whoever installs).
fn spec(args: &[String], current: Option<&str>) -> Result<ServiceSpec, String> {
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
            "--token" | "--pasta" | "--path" => {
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
    let mut spec = spec.args(words).logs(folder.join("logs")).delegate(true);
    let given = value(args, "--path").filter(|list| !list.starts_with("--"));
    if given.is_none() && args.iter().any(|arg| arg == "--path") {
        return Err("--path precisa de uma lista de pastas, separadas como no PATH".to_owned());
    }
    if let Some(path) = service_path(given, current)? {
        spec = spec.env("PATH", path);
    }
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
    let spec = match spec(args, env("PATH").as_deref()) {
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
            let kept = std::fs::read_to_string(&status.file).ok().and_then(|text| kept_path(&text));
            match kept {
                Some(path) => {
                    say(format!("PATH: {path}"));
                    say(format!("ferramentas no PATH: {}", tools_in(&path).join(", ")));
                }
                None if status.installed => say("PATH: nenhum guardado, vale o do sistema".to_owned()),
                None => {}
            }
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
        let made =
            spec(&words("--servidor http://casa:8090 --nome mesa --token rva_segredo --rotulos gpu"), None)
                .unwrap();
        assert_eq!(
            (made.name.as_str(), made.label.as_str()),
            ("rpw-agente-mesa", "dev.ravenrs.rpw-agente-mesa")
        );
        assert!(!made.args.iter().any(|arg| arg.contains("rva_")), "{:?}", made.args);
        let folder = value(&made.args, "--pasta").unwrap();
        assert!(PathBuf::from(folder).is_absolute() && folder.ends_with("mesa"), "{folder}");
        assert!(spec(&words("--servidor http://casa:8090"), None).is_err());
        assert!(spec(&words("--servidor http://casa:8090 --nome a/b"), None).is_err());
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

    #[test]
    fn the_path_kept_has_only_folders_that_exist_by_absolute_path() {
        let here = std::env::temp_dir().join(format!("rpw-agente-path-{}", std::process::id()));
        let bin = here.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("cargo"), "").unwrap();
        let current = std::env::join_paths([
            bin.clone(),
            here.join("nao-existe"),
            PathBuf::from("relativa"),
            bin.clone(),
        ])
        .unwrap()
        .into_string()
        .unwrap();
        assert_eq!(service_path(None, Some(&current)).unwrap(), Some(bin.display().to_string()));
        assert_eq!(service_path(None, Some("relativa")).unwrap(), None, "nothing to keep is no PATH");
        assert!(service_path(Some(""), Some(&current)).unwrap_err().contains("--path"));
        assert_eq!(tools_in(&bin.display().to_string()), ["cargo"]);

        let made =
            spec(&words("--servidor http://casa:8090 --nome mesa --token rva_x"), Some(&current)).unwrap();
        assert_eq!(made.env, [("PATH".to_owned(), bin.display().to_string())], "only the PATH, no token");
        assert!(!made.args.iter().any(|arg| arg == "--path"));
        let unit = made.systemd_unit();
        assert!(!unit.contains("rva_x"), "{unit}");
        assert_eq!(kept_path(&unit), Some(bin.display().to_string()), "{unit}");
        let plist = made.launchd_plist();
        assert_eq!(kept_path(&plist), Some(bin.display().to_string()), "{plist}");
        let given = format!("--servidor http://casa:8090 --nome mesa --path {}", here.display());
        let other = spec(&words(&given), Some(&current)).unwrap();
        assert_eq!(other.env, [("PATH".to_owned(), here.display().to_string())], "--path wins");
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn an_empty_path_is_refused_with_2_and_installing_again_writes_the_new_one() {
        let folder = std::env::temp_dir().join(format!("rpw-agente-novo-path-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (first, second) = (folder.join("p1"), folder.join("p2"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let manager = ServiceManager::new(ServiceSystem::Systemd).dry_run(folder.join("units"));
        let asked = format!(
            "instalar --servidor http://casa:8090 --nome mesa --pasta {}",
            folder.join("a").display()
        );
        let enter = |config: Config| {
            std::fs::create_dir_all(&config.dir).map_err(|e| e.to_string())?;
            std::fs::write(config.dir.join(KEY_FILE), "rvk").map_err(|e| e.to_string())
        };
        let install = |more: &str, path: &PathBuf| {
            let mut out = Vec::new();
            let path = path.display().to_string();
            let env = |name: &str| (name == "PATH").then(|| path.clone());
            let code = run_with(&manager, &words(&format!("{asked} {more}")), env, enter, &mut out);
            (code, String::from_utf8(out).unwrap())
        };
        let (code, said) = install("--token rva_x --path", &first);
        assert_eq!(code, 2, "{said}");
        let (code, said) = install("--token rva_x --path /nao/existe", &first);
        assert!(code == 2 && said.contains("--path"), "{said}");
        let unit = folder.join("units/rpw-agente-mesa.service");
        assert_eq!(install("--token rva_x", &first).0, 0);
        assert_eq!(kept_path(&std::fs::read_to_string(&unit).unwrap()), Some(first.display().to_string()));
        assert_eq!(install("", &second).0, 0);
        assert_eq!(kept_path(&std::fs::read_to_string(&unit).unwrap()), Some(second.display().to_string()));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
