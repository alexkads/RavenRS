//! An agent put to stay on a machine of the tailnet (#1217): which ones were marked for it, and how it is
//! installed there through `ssh`.
//!
//! The plugin's settings say the tag (`tag:rpw` unless said) and how the machines are reached: `user`,
//! `key` (a credential `ssh-key`), and where the programs are when they are not in the `PATH` (`program` is
//! the agent on the machines). A machine
//! with no tag is never here.
//!
//! The installation looks for `rpw-agent` on the machine, copies this server's when there is none and
//! the system is the same, and runs `rpw-agent servico instalar` there with the token on its input.

use std::time::Duration;

use ravenrs_process::{End, ProcessError, Spec};
use rpw_plugin_api::{CiError, Host, LaunchRequest, NewHost};
use serde_json::{Map, Value, json};

use crate::hosts::{Peer, peers, tailnet};
use crate::ssh::{System, destination, key_file, quoted};

/// The tag of a machine that may become one of the server.
const TAG: &str = "tag:rpw";
/// How long each step of an installation has.
const STEP: Duration = Duration::from_secs(120);
/// Where the agent goes on a machine that has none, from the home of its user.
const THERE: &str = ".local/bin/rpw-agent";

fn text<'v>(settings: &'v Value, key: &str) -> Option<&'v str> {
    settings[key].as_str().map(str::trim).filter(|text| !text.is_empty())
}

fn marked(settings: &Value) -> Result<Vec<Peer>, CiError> {
    let tag = text(settings, "tag").unwrap_or(TAG);
    if !tag.starts_with("tag:") || tag.len() == "tag:".len() {
        return Err(CiError::settings("tag", format!("{tag:?} não é uma tag da Tailscale: use tag:rpw")));
    }
    let status = tailnet(text(settings, "tailscale").unwrap_or("tailscale")).map_err(CiError::unavailable)?;
    peers(&status, tag).map_err(CiError::unavailable)
}

/// The machines of the tailnet with the tag.
pub(crate) fn finds(settings: &Value) -> Result<Vec<NewHost>, CiError> {
    let new =
        |peer: Peer| NewHost { name: peer.name().to_owned(), system: peer.os.clone(), online: peer.online };
    Ok(marked(settings)?.into_iter().map(new).collect())
}

/// Installs the agent on the machine `name`, one of [`finds`].
pub(crate) fn install(
    host: &dyn Host,
    settings: &Value,
    name: &str,
    request: &LaunchRequest,
    say: &dyn Fn(String),
) -> Result<(), CiError> {
    let peer = marked(settings)?.into_iter().find(|peer| peer.name() == name);
    let peer = peer.ok_or_else(|| CiError::unavailable(format!("{name} não tem a tag")))?;
    if peer.system != "posix" {
        return Err(CiError::failed(
            "no Windows, entre pelo token: o comando da aba \"Com um token\" instala o serviço lá",
        ));
    }
    let mut reach = Map::new();
    reach.insert("host".to_owned(), json!(peer.address));
    for (key, as_template) in [("user", "usuario"), ("ssh", "ssh"), ("program", "programa")] {
        reach.extend(text(settings, key).map(|value| (as_template.to_owned(), json!(value))));
    }
    let key = match text(settings, "key") {
        Some(credential) => Some(key_file(host, credential, &format!("instala-{name}"))?),
        None => None,
    };
    let there =
        There { settings: Value::Object(reach), key: key.as_ref().map(|key| key.display().to_string()) };
    let done = there.install(name, request, say);
    if let Some(key) = key {
        let _ = std::fs::remove_file(key);
    }
    done
}

/// A machine being installed, and how it is reached.
struct There {
    settings: Value,
    key: Option<String>,
}

impl There {
    /// What `command` wrote there, with `line` on its input.
    fn run(&self, command: &str, line: Option<&str>) -> Result<Vec<String>, CiError> {
        let args = destination(&self.settings, self.key.as_deref())?;
        let ssh = text(&self.settings, "ssh").unwrap_or("ssh");
        ended(Spec::new(ssh).args(args).arg(command), ssh, line)
    }

    fn install(&self, name: &str, request: &LaunchRequest, say: &dyn Fn(String)) -> Result<(), CiError> {
        let seen = self.run("sh -c 'uname -sm; command -v rpw-agent || ls \"$HOME/.local/bin/rpw-agent\" 2>/dev/null || true'", None)?;
        let system = seen.first().map(|line| line.trim().to_owned()).unwrap_or_default();
        say(format!("ssh {name}: {system}"));
        let found = seen.get(1).map(|line| line.trim()).filter(|line| !line.is_empty());
        let program = match text(&self.settings, "programa").or(found) {
            Some(program) => {
                say(format!("o rpw-agent já está lá: {program}"));
                program.to_owned()
            }
            None => self.copy(&system, say)?,
        };
        say("instalando o serviço rpw-agent…".to_owned());
        let words = [
            program.as_str(),
            "servico",
            "instalar",
            "--servidor",
            request.server.as_str(),
            "--nome",
            name,
            "--token",
            "-",
        ];
        let line: Vec<String> = words.iter().map(|word| System::Posix.quote(word)).collect();
        for said in self.run(&line.join(" "), Some(&request.token))? {
            say(said);
        }
        Ok(())
    }

    /// Copies this server's agent there, when its system is the same; where it is now.
    fn copy(&self, system: &str, say: &dyn Fn(String)) -> Result<String, CiError> {
        let ours = ended(Spec::new("uname").arg("-sm"), "uname", None).unwrap_or_default();
        let ours = ours.first().map(|line| line.trim().to_owned()).unwrap_or_default();
        if ours != system {
            return Err(CiError::failed(format!(
                "lá não há rpw-agent, e o deste servidor ({ours}) não roda em {system}: instale o rpw lá, ou \
                 entre pelo token"
            )));
        }
        let mine = std::env::current_exe().ok().and_then(|at| Some(at.parent()?.join("rpw-agent")));
        let mine = mine.filter(|at| at.is_file()).or_else(|| ravenrs_process::resolve("rpw-agent"));
        let mine =
            mine.ok_or_else(|| CiError::unavailable("este servidor não tem o rpw-agent para copiar"))?;
        let size = std::fs::metadata(&mine).map(|data| data.len()).unwrap_or(0) as f64 / 1_048_576.0;
        say(format!("copiando o rpw-agent ({size:.1} MB)").replace('.', ","));
        self.run("mkdir -p .local/bin", None)?;
        let mut args = destination(&self.settings, self.key.as_deref())?;
        // As `ssh`, but for `-T` and the port, and with the file before the machine.
        args.retain(|arg| arg != "-T" && arg != "--");
        let to = args.pop().unwrap_or_default();
        let args = args.into_iter().map(|arg| if arg == "-p" { "-P".to_owned() } else { arg });
        let file = mine.display().to_string();
        ended(Spec::new("scp").args(args).args([file, format!("{to}:{THERE}.novo")]), "scp", None)?;
        let place = format!("chmod 755 {THERE}.novo && mv {THERE}.novo {THERE} && echo \"$HOME/{THERE}\"");
        let said = self.run(&format!("sh -c {}", quoted(&place)), None)?;
        said.last()
            .map(|at| at.trim().to_owned())
            .ok_or_else(|| CiError::failed("a cópia não disse onde ficou"))
    }
}

/// What `spec` wrote, once it ended well; the error is its last line.
fn ended(spec: Spec, program: &str, line: Option<&str>) -> Result<Vec<String>, CiError> {
    let spec = if line.is_some() { spec.stdin() } else { spec };
    let running = spec.timeout(STEP).spawn().map_err(|e| match e {
        ProcessError::NotFound(_) => {
            CiError::unavailable(format!("{program} não está no PATH deste servidor"))
        }
        other => CiError::failed(format!("o {program} não rodou: {other}")),
    })?;
    if let Some(line) = line {
        let control = running.control();
        control.send(line);
        control.close();
    }
    let output = running.wait();
    if output.end == End::Code(0) {
        return Ok(output.stdout);
    }
    let last =
        output.stderr.iter().chain(&output.stdout).map(|line| line.trim()).rfind(|line| !line.is_empty());
    Err(CiError::failed(match (output.end, last) {
        (End::TimedOut, _) => format!("não respondeu em {} s", STEP.as_secs()),
        (_, Some(line)) => line.to_owned(),
        _ => format!("o {program} parou sem dizer por quê"),
    }))
}
