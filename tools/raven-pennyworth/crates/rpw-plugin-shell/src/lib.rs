//! The plugin `shell` of Raven Pennyworth: the step `sh`.
//!
//! # Its role
//!
//! Most of what a pipeline does is a command: build, test, pack. The core runs no program; this
//! plugin brings the kind of step that does, so a pipeline with no `shell` switched on is refused
//! with "falta o plugin shell".
//!
//! # How it works
//!
//! A step `sh` runs its `script` through `ravenrs-process`:
//!
//! - with `sh -e -c` on Linux and macOS (it stops at the first command that fails) and `cmd /C`
//!   on Windows, never through a shell the step did not ask for;
//! - in the folder of the build, with the variables of the build ([`BuildScope::environment`])
//!   and the few basic ones of `ravenrs-process` (`PATH`, `HOME`…): nothing else of the server's
//!   environment reaches it;
//! - each line it writes, on its output or its errors, goes to the build's log as it comes, with
//!   the secrets hidden by the log;
//! - with `nice`, it runs under `nice -n N` on Linux and macOS; on Windows the setting is said in
//!   the log and left;
//! - with `credentials` (#922), each variable gets a credential of the vault, read through the
//!   host when the step starts, as Jenkins's `withCredentials` does: `{ "TOKEN": "nome" }` puts the
//!   value the credential gives plugins, `{ "USUARIO": "nome:user" }` one field of it, and
//!   `{ "KUBECONFIG": { "file": "nome", "name": "config" } }` writes it to a file only its owner
//!   reads, in [`BuildContext::secrets_dir`](rpw_plugin_api::BuildContext::secrets_dir), and
//!   puts the file's path. The value goes only into the environment of this command, never into
//!   its words; the log hides it and every value the credential hides; the file goes when the
//!   step ends, failed or cancelled too. On an agent the value comes from the server (`segredo`),
//!   which audits it;
//! - when the build is cancelled or the step's time limit (`timeout_ms` of its node) passes, the
//!   program is stopped with every program it started;
//! - when it ends on its own, what it left running in the background (`sleep 600 &`, a server of
//!   `sccache` started by the build) is stopped too, at once, and the log names it (#931): nothing
//!   of a build outlives it, nor keeps the mount namespace or the `/tmp` of a server that was
//!   restarted since. With `keep_daemons = true` it stays, after the build too, and the log says so.
//!   A daemon that leaves the process group itself (`setsid`) is stopped at the end of the build (#964).
//!
//! It ends well when the program ends with code 0, and fails with "o comando terminou com o
//! código N" otherwise: a failure worth trying again when its node has a `retry`, so the run
//! tries it again. It passes on the items it got, so the next step finds its build.
//!
//! # How to use it
//!
//! A format makes a node of kind [`SH`] with the parameters `script` and, when it wants, `nice`.
//! The plugin needs the permission `ci.process`.
//!
//! While the program runs, a sample of its process group is taken every 5 s (#1208): how many
//! processes and which programs, the CPU and memory they use, how long since the last line and
//! how many files the workspace had written in the last minute (or the folder of the parameter
//! `activity_dir`, inside the workspace or the temporary folder; another is refused with the
//! reason, without reading it). Only the last sample is kept, in the build's
//! [`BuildScope::activities`], and it goes when the step ends; on Windows there is none.
//!
//! A line `::metrica build_s=203 s` on its output is a metric (#1157): it is kept, for the publisher
//! `metricas`, and the log says it in the line's place. `$RPW_METRICAS` is the path of a JSON file for the same.
//!
//! A step of another plugin that runs a program (`container` of `docker`, `kubectl` of
//! `kubernetes`) watches it with [`watch`], the same loop `sh` uses: each line to the log, the
//! program stopped when the build is cancelled or runs out of time, and the last lines of its
//! errors kept for the message of a failure.

mod activity;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ravenrs_app::{Module, ModuleManifest};
use ravenrs_flows::{Catalog, Item, NodeContext, NodeError, NodeKind, NodeSpec, Ports, Reconciled};
use ravenrs_process::{End, Event, KEPT_NOTE, Spec};
use rpw_plugin_api::{BuildScope, COOKIE, CiError, CiPlugin, Host, Permission};
use serde_json::{Value, json};

/// The kind of the step.
pub const SH: &str = "sh";

/// How often a running step looks at whether it was cancelled or ran out of time.
const LOOK_EVERY: Duration = Duration::from_millis(50);

type Shared = Arc<Mutex<Option<Arc<dyn Host>>>>;

/// The plugin `shell`.
#[derive(Default)]
pub struct ShellPlugin {
    host: Shared,
}

impl std::fmt::Debug for ShellPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellPlugin").finish_non_exhaustive()
    }
}

impl ShellPlugin {
    /// The plugin, switched off until the core starts it.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Module for ShellPlugin {
    fn name(&self) -> &str {
        "shell"
    }

    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::new()
            .version(env!("CARGO_PKG_VERSION"))
            .unwrap_or_default()
            .capability(Permission::Process.capability())
            .capability(Permission::Secrets.capability())
    }
}

impl CiPlugin for ShellPlugin {
    fn summary(&self) -> String {
        "O passo sh: roda comandos na pasta do build, com o log linha a linha.".to_owned()
    }

    fn start(&self, host: Arc<dyn Host>) -> Result<(), CiError> {
        host.require(Permission::Process, "rodar os comandos dos passos sh")?;
        *self.host.lock().unwrap_or_else(PoisonError::into_inner) = Some(host);
        Ok(())
    }

    fn stop(&self) {
        self.host.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    fn steps(&self, catalog: &mut Catalog) {
        catalog.add(Sh { host: self.host.clone() });
    }
}

/// How many of the last lines of its errors [`watch`] keeps.
pub const KEPT_ERRORS: usize = 20;

/// What [`watch`] saw of a program that ended on its own or was stopped by its own time limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watched {
    /// How it ended.
    pub end: End,
    /// The last lines of its errors, up to [`KEPT_ERRORS`], in order: what a failure says.
    pub errors: Vec<String>,
    /// What it left running in the background and was stopped when it ended, by name; nothing when
    /// the step says `keep_daemons`.
    pub leftovers: Vec<String>,
}

impl Watched {
    /// The last line of its errors that says something, or an empty text.
    pub fn last_error(&self) -> &str {
        self.errors.iter().rev().map(|line| line.trim()).find(|line| !line.is_empty()).unwrap_or_default()
    }
}

/// Runs `spec` for the node of `cx`, giving each line it writes to `log` as it comes, and
/// watching the build: when it is cancelled or the node passes its time limit, `on_stop` runs
/// first (what stops what the program started elsewhere: `docker rm -f` of its container) and
/// then the program is stopped with every program it started, and the reason is the error.
///
/// It fails when the program does not start; otherwise it gives how it ended, with the last lines
/// of its errors.
pub fn watch(
    cx: &NodeContext<'_>,
    spec: Spec,
    log: &dyn Fn(&str),
    on_stop: &dyn Fn(),
) -> Result<Watched, NodeError> {
    // The group is noted while it runs (#1172): a server that dies here leaves the note, and the
    // one that resumes the build stops what is left before running the step again.
    let build = BuildScope::of(cx).ok();
    let keep = cx.parameter("keep_daemons").and_then(Value::as_bool) == Some(true);
    let spec = match &build {
        // What it leaves goes on after the build, so it is not marked as the build's (#964).
        Some(build) if keep => {
            let note = format!("{}{KEPT_NOTE}", note_name(&cx.node().id));
            spec.note_group(build.context().groups_dir().join(note)).env(COOKIE, "")
        }
        Some(build) => {
            let spec = spec.note_group(build.context().groups_dir().join(note_name(&cx.node().id)));
            match build.cgroup() {
                Some(cgroup) => spec.cgroup(cgroup),
                None => spec,
            }
        }
        None => spec,
    };
    // What the program leaves in the background goes with it (#931), whatever step runs it.
    let spec = if keep { spec } else { spec.stop_leftovers() };
    // The folder of `$RPW_METRICAS`, where the program may write what it measured (#1157).
    if let Some(build) = &build {
        rpw_plugin_api::prepare_metrics(&build.context().workspace);
    }
    let running = spec.spawn().map_err(|e| NodeError::new(format!("{NOT_STARTED}: {e}")))?;
    let control = running.control();
    // What the step is doing, while it runs (#1208); dropped when this returns, which forgets it.
    let sampler = build.map(|build| {
        let asked = cx.parameter("activity_dir").and_then(Value::as_str);
        let folder = activity::activity_folder(&build.context().workspace, asked);
        let device = cx.parameter("waits_device").and_then(Value::as_bool);
        activity::Sampler::start(build, cx.node().id.clone(), control.pid(), folder, device)
    });
    let heard = || {
        if let Some(sampler) = &sampler {
            sampler.line();
        }
    };
    let mut errors: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    let mut stopped: Option<NodeError> = None;
    let end = loop {
        match running.next_within(LOOK_EVERY) {
            Some(Event::Out(line)) => {
                heard();
                log(&line);
            }
            Some(Event::Err(line)) => {
                heard();
                log(&line);
                if errors.len() == KEPT_ERRORS {
                    errors.pop_front();
                }
                errors.push_back(line);
            }
            Some(Event::Ended(end)) => break end,
            None => {}
        }
        if stopped.is_none()
            && let Err(why) = cx.check()
        {
            log(&format!("parando o comando: {}", why.message));
            on_stop();
            control.stop();
            stopped = Some(why);
        }
    };
    match stopped {
        Some(why) => Err(why),
        None => {
            let leftovers = control.leftovers();
            if !leftovers.is_empty() {
                log(&format!(
                    "o comando deixou {} processo(s) rodando ({}); parados, como todo passo faz (keep_daemons = true os deixa)",
                    leftovers.len(),
                    leftovers.join(", ")
                ));
            }
            Ok(Watched { end, errors: errors.into(), leftovers })
        }
    }
}

pub use activity::SAMPLE_EVERY;

/// The name of the note of the step `id`: its letters, with anything that is not a letter, a
/// digit, `-` or `_` as `_`, so a step's name never leaves the folder of the notes.
fn note_name(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// How `end` reads as the end of a step: code 0 is fine; any other code fails with "o comando
/// terminou com o código N", worth trying again when `retry` (the node has a `retry`, as in a
/// `retry` of a Jenkinsfile); a time limit and a stop fail as such.
pub fn ended(end: End, retry: bool) -> Result<(), NodeError> {
    match end {
        End::Code(0) => Ok(()),
        End::Code(code) if retry => {
            Err(NodeError::retryable(format!("o comando terminou com o código {code}")))
        }
        End::Code(code) => Err(NodeError::new(format!("o comando terminou com o código {code}"))),
        End::Signal(signal) => Err(NodeError::new(format!("o comando foi morto pelo sinal {signal}"))),
        End::TimedOut => Err(NodeError::timed_out("o comando passou do prazo e foi parado")),
        End::Stopped => Err(NodeError::cancelled("o comando foi parado")),
    }
}

/// The step `sh`. See the [crate](crate). Made with [`Default`], outside the plugin (a test of
/// its own), it reads no credential.
#[derive(Clone, Default)]
pub struct Sh {
    host: Shared,
}

impl std::fmt::Debug for Sh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sh").finish_non_exhaustive()
    }
}

/// The secret files of one step, removed when it ends, however it ends.
struct SecretFiles(Option<PathBuf>);

impl Drop for SecretFiles {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            let _ = std::fs::remove_dir_all(dir);
            // The folder of the build's secrets, when no other step has one there now.
            if let Some(above) = dir.parent() {
                let _ = std::fs::remove_dir(above);
            }
        }
    }
}

/// A name of a variable: letters, digits and `_`, not starting with a digit.
fn variable(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Writes `content` to `path`, readable by its owner only, in the place of one a step that died
/// left there.
fn write_private(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(content.as_bytes())
}

impl SecretFiles {
    /// The folder of the step's own files, made when the first one is asked.
    fn folder(&mut self, build: &BuildScope, step: &str) -> Result<PathBuf, NodeError> {
        if let Some(dir) = &self.0 {
            return Ok(dir.clone());
        }
        let dir = build.context().secrets_dir().join(step);
        std::fs::create_dir_all(&dir)
            .map_err(|e| NodeError::new(format!("a pasta dos segredos {}: {e}", dir.display())))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        self.0 = Some(dir.clone());
        Ok(dir)
    }
}

impl Sh {
    /// The variables the step's `credentials` ask, read through the host, and the secret files
    /// written for it; every value is hidden by the log from here on.
    fn credentials(
        &self,
        asked: &Value,
        build: &BuildScope,
        step: &str,
    ) -> Result<(Vec<(String, String)>, SecretFiles), NodeError> {
        let Some(asked) = asked.as_object().filter(|asked| !asked.is_empty()) else {
            return Ok((Vec::new(), SecretFiles(None)));
        };
        let host = self
            .host
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| NodeError::new("o passo sh só lê credenciais com o plugin shell ligado"))?;
        let mut variables = Vec::new();
        let mut files = SecretFiles(None);
        for (name, wanted) in asked {
            if !variable(name) {
                return Err(NodeError::new(format!(
                    "credentials: {name:?} não é nome de variável (letras, números e _)"
                )));
            }
            let (credential, file) = match wanted {
                Value::String(credential) => (credential.as_str(), None),
                Value::Object(table) => match table.get("file").and_then(Value::as_str) {
                    Some(credential) => {
                        let file_name = table.get("name").and_then(Value::as_str).unwrap_or(name.as_str());
                        (credential, Some(file_name))
                    }
                    None => {
                        return Err(NodeError::new(format!(
                            "credentials.{name}: diga a credencial (\"nome\") ou o arquivo ({{ file = \"nome\" }})"
                        )));
                    }
                },
                _ => return Err(NodeError::new(format!("credentials.{name}: diga o nome da credencial"))),
            };
            let value =
                host.secret(credential).map_err(|e| NodeError::new(format!("credentials.{name}: {e}")))?;
            let value = match file {
                None => value,
                Some(file_name) => {
                    if file_name.is_empty() || file_name.contains(['/', '\\']) || file_name.starts_with("..")
                    {
                        return Err(NodeError::new(format!(
                            "credentials.{name}: o nome do arquivo {file_name:?} não serve"
                        )));
                    }
                    let path = files.folder(build, step)?.join(file_name);
                    write_private(&path, &value).map_err(|e| {
                        NodeError::new(format!("credentials.{name}: o arquivo {}: {e}", path.display()))
                    })?;
                    build.log(step, &format!("credencial {credential} no arquivo {}", path.display()));
                    path.display().to_string()
                }
            };
            variables.push((name.clone(), value));
        }
        Ok((variables, files))
    }
}

/// The program and its words that run `script`, with `nice` when asked and possible.
fn command(script: &str, nice: Option<i64>, log: &dyn Fn(&str)) -> Spec {
    if cfg!(windows) {
        if nice.is_some() {
            log("nice não existe no Windows: o comando roda na prioridade normal");
        }
        return Spec::new("cmd").args(["/C", script]);
    }
    match nice {
        Some(level) => Spec::new("nice").args(["-n", &level.to_string(), "sh", "-e", "-c", script]),
        None => Spec::new("sh").args(["-e", "-c", script]),
    }
}

/// Who reads the script of a step: its `shell` (#1250).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interpreter {
    Sh,
    Bash,
    Pwsh,
    PowerShell,
    Cmd,
}

impl Interpreter {
    /// The one `name` says: `sh`, `bash`, `pwsh`, `powershell` or `cmd`.
    fn named(name: &str) -> Result<Self, NodeError> {
        match name {
            "sh" => Ok(Self::Sh),
            "bash" => Ok(Self::Bash),
            "pwsh" => Ok(Self::Pwsh),
            "powershell" => Ok(Self::PowerShell),
            "cmd" if cfg!(windows) => Ok(Self::Cmd),
            "cmd" => Err(NodeError::new("shell = \"cmd\" só existe no Windows")),
            other => Err(NodeError::new(format!("shell {other:?} não existe: use {}", SHELLS.join(", ")))),
        }
    }

    /// The end of the name of its files.
    fn extension(self) -> &'static str {
        match self {
            Self::Sh | Self::Bash => "sh",
            Self::Pwsh | Self::PowerShell => "ps1",
            Self::Cmd => "cmd",
        }
    }

    /// `script` as its file has it. A PowerShell script stops at the first error and ends with
    /// the code of the last program it ran, as a step of Azure Pipelines does.
    fn file_text(self, script: &str) -> String {
        match self {
            Self::Sh | Self::Bash => script.to_owned(),
            // The mark at the start makes Windows PowerShell read the file as UTF-8.
            Self::Pwsh | Self::PowerShell => format!(
                "\u{feff}$ErrorActionPreference = 'stop'\n{script}\nif ((Test-Path -LiteralPath variable:\\LASTEXITCODE)) {{ exit $LASTEXITCODE }}\n"
            ),
            Self::Cmd => format!("@echo off\r\n{}\r\n", script.lines().collect::<Vec<_>>().join("\r\n")),
        }
    }

    /// The program and its words that run `file`.
    fn words(self, file: &Path) -> Vec<String> {
        let file = file.display().to_string();
        let start: &[&str] = match self {
            Self::Sh => &["sh", "-e"],
            Self::Bash => &["bash", "--noprofile", "--norc", "-e"],
            Self::Pwsh => &["pwsh", "-NoLogo", "-NoProfile", "-NonInteractive", "-File"],
            Self::PowerShell => &[
                "powershell",
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Unrestricted",
                "-File",
            ],
            Self::Cmd => &["cmd", "/D", "/E:ON", "/V:OFF", "/C"],
        };
        start.iter().map(|word| (*word).to_owned()).chain([file]).collect()
    }
}

/// The shells a step may ask for: `shell = "bash"`.
pub const SHELLS: &[&str] = &["sh", "bash", "pwsh", "powershell", "cmd"];

/// The command that runs `script` from a file of its own, read by `interpreter`: its variables may
/// be filled with secrets, which must not be in the words of a command anyone on the machine sees.
fn file_command(
    interpreter: Interpreter,
    script: &str,
    folder: &Path,
    nice: Option<i64>,
    log: &dyn Fn(&str),
) -> Result<Spec, NodeError> {
    let path = folder.join(format!("passo.{}", interpreter.extension()));
    write_private(&path, &interpreter.file_text(script))
        .map_err(|e| NodeError::new(format!("o arquivo do script {}: {e}", path.display())))?;
    let mut words = interpreter.words(&path);
    match nice {
        Some(_) if cfg!(windows) => log("nice não existe no Windows: o comando roda na prioridade normal"),
        Some(level) => {
            words.splice(0..0, ["nice".to_owned(), "-n".to_owned(), level.to_string()]);
        }
        None => {}
    }
    let program = words.remove(0);
    Ok(Spec::new(program).args(words))
}

impl NodeKind for Sh {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new(SH, 1).title("Comando").input("main").output("main").output(UNSTABLE).requires("script")
    }

    /// A command whose worker died in the middle (an agent that fell) runs again: the build's
    /// folder kept what it wrote, and a build command is made to be run again.
    fn reconcile(&self, _: &NodeContext<'_>) -> Reconciled {
        Reconciled::NotDone
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let build = BuildScope::of(cx)?;
        let step = cx.node().id.clone();
        let script = cx
            .parameter("script")
            .and_then(Value::as_str)
            .ok_or_else(|| NodeError::new("o passo sh precisa do script, em texto"))?;
        let nice = cx.parameter("nice").and_then(Value::as_i64);
        let log = |line: &str| build.log(&step, line);
        let asked = cx.parameter("credentials").cloned().unwrap_or(Value::Null);
        // The files stay until this function returns: after the program, however it ended.
        let (variables, mut files) =
            self.credentials(&asked, &build, &step).inspect_err(|why| log(&why.message))?;
        let scope = build.step(cx, &variables);
        let folder = scope.folder(cx, &build.context().workspace)?;
        let shell = cx.parameter("shell").and_then(Value::as_str);
        let mut spec = if shell.is_none() && !scope.expands() {
            command(script, nice, &log)
        } else {
            let interpreter = match shell {
                Some(name) => Interpreter::named(name)?,
                None if cfg!(windows) => Interpreter::Cmd,
                None => Interpreter::Sh,
            };
            file_command(interpreter, &scope.text(script), &files.folder(&build, &step)?, nice, &log)?
        }
        .dir(&folder);
        for (name, value) in scope.environment() {
            spec = spec.env(name, value);
        }
        if let Some(ms) = cx.node().timeout_ms {
            // A second guard: the run stops waiting at its deadline, and this stops the program.
            spec = spec.timeout(Duration::from_millis(ms));
        }
        let watched =
            watch(cx, spec, &|line| build.program_line(cx, line), &|| {}).map_err(|why| {
                match shell.filter(|_| why.message.starts_with(NOT_STARTED)) {
                    Some(shell) => {
                        NodeError::new(format!("{}; o {shell} está instalado nesta máquina?", why.message))
                    }
                    None => why,
                }
            })?;
        if cx.parameter("keep_daemons").and_then(Value::as_bool) == Some(true) {
            log("keep_daemons: o que o comando deixou rodando fica vivo depois do passo");
        }
        if let End::Code(code) = watched.end
            && code != 0
            && leaves_unstable(cx, i64::from(code))
        {
            let reason = format!("o comando terminou com o código {code}");
            log(&format!("{reason}: o build fica instável e segue (unstable)"));
            let mut ports = BuildScope::pass_on(cx);
            ports.insert(UNSTABLE.to_owned(), vec![Item::new(json!({ "reason": reason }))]);
            return Ok(ports);
        }
        ended(watched.end, cx.node().retry.is_some()).map(|()| BuildScope::pass_on(cx))
    }
}

/// The output of a step whose end is a warning (#947): the core makes the build unstable.
pub const UNSTABLE: &str = "unstable";

/// Whether the exit code `code` leaves the build unstable and goes on: `unstable = [3]` on the
/// step or its stage says which ones, and `unstable = true` is any.
pub fn leaves_unstable(cx: &NodeContext<'_>, code: i64) -> bool {
    match cx.parameter("unstable") {
        Some(Value::Bool(any)) => *any,
        Some(Value::Array(codes)) => codes.iter().any(|each| each.as_i64() == Some(code)),
        _ => false,
    }
}

/// How the error of a program that did not start begins.
const NOT_STARTED: &str = "o comando não começou";
