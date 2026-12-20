//! The video engine, driven over its MCP server (JSON-RPC by lines), confined to one working
//! folder. By default it is the engine embedded in this program ([`ravenrs_effects`]), served on
//! a thread of its own; the open EffectCraft window (`--window`), or a program named by
//! [`ENGINE_VAR`], is the `effectcraft-cli` of the fork (alexkads/effectcraft), started as a
//! child process.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use serde_json::{Value, json};

pub use crate::gpu::GpuState;

/// The variable that names an `effectcraft-cli` to use instead of the embedded engine.
pub const ENGINE_VAR: &str = "RAVENRS_EFFECTCRAFT_CLI";

/// Which engine a [`Session`] runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Engine {
    /// The engine embedded in this program ([`ravenrs_effects`]), on a thread: nothing to install.
    Embedded,
    /// An `effectcraft-cli` program, started for each session.
    Program(PathBuf),
}

impl std::fmt::Display for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Embedded => f.write_str("motor embutido"),
            Self::Program(program) => write!(f, "{}", program.display()),
        }
    }
}

/// The engine to use: the program [`ENGINE_VAR`] names, when it is set, else the embedded one.
pub fn engine() -> Result<Engine, NotFound> {
    engine_from(std::env::var_os(ENGINE_VAR))
}

/// [`engine`] for the value of [`ENGINE_VAR`].
pub fn engine_from(var: Option<OsString>) -> Result<Engine, NotFound> {
    match var.filter(|v| !v.is_empty()) {
        Some(program) => {
            let program = PathBuf::from(program);
            if program.is_file() {
                Ok(Engine::Program(program))
            } else {
                Err(NotFound { searched: vec![program] })
            }
        }
        None => Ok(Engine::Embedded),
    }
}

/// The program's name.
const PROGRAM: &str = if cfg!(windows) { "effectcraft-cli.exe" } else { "effectcraft-cli" };

/// Where an `effectcraft-cli` program is looked for, for the open window (`--window`), in order:
/// the variable [`ENGINE_VAR`], each folder of `PATH`, the build of the fork in
/// `~/Projects/effectcraft` and the installed app.
pub fn candidates(var: Option<OsString>, path: Option<OsString>, home: Option<PathBuf>) -> Vec<PathBuf> {
    let mut places = Vec::new();
    if let Some(var) = var.filter(|v| !v.is_empty()) {
        places.push(PathBuf::from(var));
    }
    if let Some(path) = path {
        places.extend(std::env::split_paths(&path).map(|dir| dir.join(PROGRAM)));
    }
    if let Some(home) = home {
        places.push(home.join("Projects/effectcraft/target/release").join(PROGRAM));
    }
    if cfg!(target_os = "macos") {
        places.push(PathBuf::from("/Applications/EffectCraft.app/Contents/MacOS").join(PROGRAM));
    }
    places
}

/// The `effectcraft-cli` program was not found: where it was looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotFound {
    /// Every place tried, in order.
    pub searched: Vec<PathBuf>,
}

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "o effectcraft-cli não foi encontrado. Procurei em:")?;
        for place in &self.searched {
            writeln!(f, "  {}", place.display())?;
        }
        write!(
            f,
            "Só a janela aberta (--window) precisa dele: instale o EffectCraft, ou git clone \
             https://github.com/alexkads/effectcraft ~/Projects/effectcraft && cargo build --release -p \
             effectcraft-cli --manifest-path ~/Projects/effectcraft/Cargo.toml, ou aponte {ENGINE_VAR} para o \
             binário. Sem --window o motor embutido basta."
        )
    }
}

impl std::error::Error for NotFound {}

/// The person's home folder.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// The `effectcraft-cli` program of this computer, from [`candidates`].
pub fn locate() -> Result<PathBuf, NotFound> {
    let searched = candidates(std::env::var_os(ENGINE_VAR), std::env::var_os("PATH"), home());
    searched.iter().find(|place| place.is_file()).cloned().ok_or(NotFound { searched })
}

/// What the engine says of itself: its version and how many commands and effects it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineInfo {
    /// The version, as `0.26.0`.
    pub version: String,
    /// How many engine commands.
    pub commands: u64,
    /// How many effects.
    pub effects: u64,
}

/// Asks the engine who it is.
pub fn info(engine: &Engine) -> Result<EngineInfo, EngineError> {
    let program = match engine {
        Engine::Embedded => {
            return Ok(EngineInfo {
                version: ravenrs_effects::VERSION.to_owned(),
                commands: ravenrs_effects::engine::command_specs().len() as u64,
                effects: ravenrs_effects::effects::registry().len() as u64,
            });
        }
        Engine::Program(program) => program,
    };
    let out = Command::new(program)
        .args(["info", "--empty", "--json"])
        .output()
        .map_err(|e| EngineError::Start(e.to_string()))?;
    let value: Value =
        serde_json::from_slice(&out.stdout).map_err(|e| EngineError::Protocol(format!("info: {e}")))?;
    Ok(EngineInfo {
        version: value["version"].as_str().unwrap_or_default().to_owned(),
        commands: value["commands"].as_u64().unwrap_or_default(),
        effects: value["effects"].as_u64().unwrap_or_default(),
    })
}

/// Why a call to the engine failed.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineError {
    /// The engine could not start.
    Start(String),
    /// It answered something that is not JSON-RPC, or stopped answering.
    Protocol(String),
    /// It answered with a JSON-RPC error.
    Rpc {
        /// The JSON-RPC code.
        code: i64,
        /// What it said.
        message: String,
    },
    /// A tool ran and failed (`isError`), with what it said.
    Tool(String),
    /// The request was cancelled before it ended (the engine removed any half-written file).
    Cancelled,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Start(why) => write!(f, "o motor não abriu: {why}"),
            Self::Protocol(why) => write!(f, "o motor respondeu fora do protocolo: {why}"),
            Self::Rpc { code, message } => write!(f, "o motor recusou ({code}): {message}"),
            Self::Tool(why) => write!(f, "{why}"),
            Self::Cancelled => write!(f, "cancelado; o motor apagou o arquivo pela metade"),
        }
    }
}

impl std::error::Error for EngineError {}

/// What a tool answered: its MCP content (text and images) and whether it failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    /// The MCP `content` array.
    pub content: Vec<Value>,
    /// Whether the tool said it failed.
    pub is_error: bool,
}

impl Reply {
    /// All the text parts, joined.
    pub fn text(&self) -> String {
        self.content.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n")
    }

    /// The first text part read as JSON, or `Null`.
    pub fn json(&self) -> Value {
        self.content
            .iter()
            .find_map(|c| c["text"].as_str().and_then(|t| serde_json::from_str(t).ok()))
            .unwrap_or(Value::Null)
    }

    /// The first image, as its base64 data and MIME type.
    pub fn image(&self) -> Option<(String, String)> {
        self.content.iter().find(|c| c["type"] == "image").map(|c| {
            (
                c["data"].as_str().unwrap_or_default().to_owned(),
                c["mimeType"].as_str().unwrap_or("image/png").to_owned(),
            )
        })
    }

    /// `Ok(self)` when it did not fail, else its text as the error.
    pub fn ok(self) -> Result<Self, EngineError> {
        if self.is_error { Err(EngineError::Tool(self.text())) } else { Ok(self) }
    }

    /// The reply as the JSON-RPC result of `tools/call`.
    pub fn to_result(&self) -> Value {
        json!({ "content": self.content, "isError": self.is_error })
    }

    /// A reply of ours, of one text.
    pub fn text_reply(text: impl Into<String>, is_error: bool) -> Self {
        Self { content: vec![json!({ "type": "text", "text": text.into() })], is_error }
    }
}

/// How long one request may take: a render of a long gallery takes minutes.
const REQUEST_LIMIT: Duration = Duration::from_secs(60 * 60);

/// How often a watched request looks at its cancel switch.
const POLL: Duration = Duration::from_millis(100);

/// How far a long request has gone, from the engine's `notifications/progress`.
#[derive(Clone, Debug, PartialEq)]
pub struct Advance {
    /// Done so far, growing: queue items, with the frames of the current one as a fraction.
    pub progress: f64,
    /// The whole, when the engine says it (the queue items).
    pub total: Option<f64>,
    /// What the engine says it is doing, as "Rendering item 1 of 1: frame 30 of 240".
    pub message: String,
}

impl Advance {
    /// Read from the `params` of a `notifications/progress`.
    pub fn from_params(params: &Value) -> Self {
        Self {
            progress: params["progress"].as_f64().unwrap_or_default(),
            total: params["total"].as_f64(),
            message: params["message"].as_str().unwrap_or_default().to_owned(),
        }
    }

    /// From 0 to 1, when the whole is known.
    pub fn fraction(&self) -> Option<f64> {
        self.total.filter(|t| *t > 0.0).map(|t| (self.progress / t).clamp(0.0, 1.0))
    }
}

/// What watches a long request: `cancelled` is asked every tenth of a second and, once it says
/// yes, the request is cancelled; `advance` hears each progress of the engine.
pub struct Watch<'a> {
    /// Whether to stop now.
    pub cancelled: &'a mut dyn FnMut() -> bool,
    /// Each progress, as it comes.
    pub advance: &'a mut dyn FnMut(&Advance),
}

impl std::fmt::Debug for Watch<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watch")
    }
}

/// How a [`Session`] starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// Auto-save the engine's work, so a dropped session loses nothing.
    pub autosave: bool,
    /// Let `run_script` run, held to the folder like every other command: each command the
    /// script runs is checked, and its files are read and written only inside the folder.
    pub allow_scripts: bool,
    /// Render on the GPU: the embedded engine attaches its own compositor (wgpu: Metal on a Mac,
    /// Vulkan or Direct3D 12 elsewhere) and falls back to the CPU, saying why, when no adapter
    /// answers ([`Session::gpu`]); a program gets `--gpu`.
    pub gpu: bool,
    /// Drive the open EffectCraft window (plain `mcp`, through the ArtCraft Launcher's agents
    /// channel) instead of a session without one: the changes show in the window as they are
    /// made, and the engine's `screenshot` and `ui_*` tools work. The window's agent folders
    /// confine it, so the working folder has to be inside its write folder.
    pub window: bool,
}

/// What the engine answers a `screenshot` in a session that has no window.
const HEADLESS_SCREENSHOT: &str = "needs the open EffectCraft window";

/// What `--window` says when the engine has no window to drive, before the engine's own words.
pub const NO_WINDOW: &str = "--window precisa do EffectCraft aberto aceitando agentes";

/// A session of the engine, confined to one folder: it reads and writes only there.
pub struct Session {
    /// The `effectcraft-cli` child, when the engine is a program; `None` for the embedded one.
    child: Option<Child>,
    stdin: Box<dyn Write + Send>,
    lines: Receiver<String>,
    next_id: u64,
    workdir: PathBuf,
    instructions: String,
    gpu: GpuState,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("embedded", &self.child.is_none())
            .field("workdir", &self.workdir)
            .finish_non_exhaustive()
    }
}

/// The embedded engine's stack: rendering a composition recurses through layers, precomps and
/// effects, deeper than the 2 MiB of a thread by default.
const EMBEDDED_STACK: usize = 64 << 20;

/// What the embedded server writes, cut into the lines a child would have printed.
struct LineSender {
    pending: Vec<u8>,
    send: std::sync::mpsc::Sender<String>,
}

impl Write for LineSender {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.pending.extend_from_slice(bytes);
        while let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let text = String::from_utf8_lossy(&line[..end]).into_owned();
            self.send.send(text).map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The embedded engine's MCP server, as `effectcraft-cli mcp --headless --empty` sets it up:
/// a session with no window and no project, reading and writing only in `workdir` (and, with
/// auto-save, reading its checkpoints), rendering on the GPU with `start.gpu` when an adapter
/// answers and on the CPU otherwise.
fn embedded_server(
    workdir: &Path,
    start: Start,
) -> Result<(ravenrs_effects::automation::McpServer, GpuState), EngineError> {
    use ravenrs_effects::automation::{self, Backend, McpServer, confine::Confinement};
    use ravenrs_effects::engine::config::ConfigStore as _;
    let failed = |e: automation::Error| EngineError::Start(e.to_string());
    let mut session = ravenrs_effects::host::headless_session();
    let gpu = if start.gpu {
        crate::gpu::attach(&mut session)
    } else {
        let state = GpuState::cpu("motor embutido: renderiza na CPU (sem --gpu)");
        session.accel_note = state.note.clone();
        state
    };
    let config = if start.autosave {
        let dir = ravenrs_effects::host::config_dir().ok_or_else(|| {
            EngineError::Start("--autosave: sem pasta de configuração; defina EFFECTCRAFT_CONFIG_DIR".into())
        })?;
        // Only the auto-save settings, as the engine's own CLI reads them.
        let store = ravenrs_effects::engine::config::DirConfig::new(dir.clone());
        if let Some(text) = store.read(ravenrs_effects::engine::prefs::PREFS_FILE) {
            session.prefs.auto_save = ravenrs_effects::engine::prefs::Prefs::from_json(&text).auto_save;
        }
        session.prefs.normalize();
        Some(dir)
    } else {
        None
    };
    let mut backend = Backend::headless(session);
    let mut read = vec![workdir.to_path_buf()];
    if let (Some(root), Some(session)) = (&config, backend.session()) {
        let folder = automation::autosave_folder(root, &session.prefs);
        std::fs::create_dir_all(&folder)
            .map_err(|e| EngineError::Start(format!("{}: {e}", folder.display())))?;
        read.push(folder);
    }
    let confinement = Confinement::new(&read, &[workdir.to_path_buf()]).map_err(failed)?;
    backend.confine(if start.allow_scripts { confinement.allowing_scripts() } else { confinement });
    let server = McpServer::new(backend);
    let server = match &config {
        Some(root) => server.with_autosave(root).map_err(failed)?,
        None => server,
    };
    Ok((server, gpu))
}

/// The engine's two ends: where requests are written, and the lines it answers.
type Pipes = (Box<dyn Write + Send>, Receiver<String>);

/// Starts the embedded engine on a thread of its own: what is written to the returned writer
/// is its stdin, and its answers come by lines. Ending the writer ends the thread.
fn start_embedded(workdir: &Path, start: Start) -> Result<(Pipes, GpuState), EngineError> {
    let (input, stdin) = std::io::pipe().map_err(|e| EngineError::Start(e.to_string()))?;
    let (send, lines) = channel();
    let (ready, started) = channel();
    let workdir = workdir.to_path_buf();
    std::thread::Builder::new()
        .name("ravenrs-effects".into())
        .stack_size(EMBEDDED_STACK)
        .spawn(move || {
            let mut server = match embedded_server(&workdir, start) {
                Ok((server, gpu)) => {
                    let _ = ready.send(Ok(gpu));
                    server
                }
                Err(why) => {
                    let _ = ready.send(Err(why));
                    return;
                }
            };
            let input: Box<dyn Read + Send> = Box::new(input);
            // It ends when the session drops its end of the pipe.
            let _ = server.serve(BufReader::new(input), LineSender { pending: Vec::new(), send });
        })
        .map_err(|e| EngineError::Start(e.to_string()))?;
    let gpu = started.recv().map_err(|_| EngineError::Start("o motor embutido parou ao abrir".into()))??;
    Ok(((Box::new(stdin), lines), gpu))
}

impl Session {
    /// Starts the engine's MCP server with no window, confined to `workdir` (created when it is
    /// not there), with auto-save when `autosave`.
    pub fn start(engine: &Engine, workdir: &Path, autosave: bool) -> Result<Self, EngineError> {
        Self::start_with(engine, workdir, Start { autosave, ..Start::default() })
    }

    /// [`Session::start`] with every choice of [`Start`]. The open window (`start.window`) is
    /// the EffectCraft app's: it needs an `effectcraft-cli` program, the one `engine` names or
    /// else the one [`locate`] finds.
    pub fn start_with(engine: &Engine, workdir: &Path, start: Start) -> Result<Self, EngineError> {
        std::fs::create_dir_all(workdir).map_err(|e| EngineError::Start(e.to_string()))?;
        let workdir = workdir.canonicalize().map_err(|e| EngineError::Start(e.to_string()))?;
        if start.window && (start.allow_scripts || start.autosave) {
            return Err(EngineError::Start(
                "--window não combina com --allow-scripts nem --autosave: o motor só os aceita sem janela"
                    .into(),
            ));
        }
        let program = match (engine, start.window) {
            (Engine::Program(program), _) => Some(program.clone()),
            (Engine::Embedded, true) => {
                Some(locate().map_err(|missing| EngineError::Start(format!("{NO_WINDOW}: {missing}")))?)
            }
            (Engine::Embedded, false) => None,
        };
        let (child, stdin, lines, gpu) = match program {
            None => {
                let ((stdin, lines), gpu) = start_embedded(&workdir, start)?;
                (None, stdin, lines, gpu)
            }
            Some(program) => {
                let (child, (stdin, lines)) = start_program(&program, &workdir, start)?;
                (Some(child), stdin, lines, GpuState::default())
            }
        };
        let mut session = Self { child, stdin, lines, next_id: 0, workdir, instructions: String::new(), gpu };
        let hello = session.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "ravenrs-effects-video-cli", "version": env!("CARGO_PKG_VERSION") } }),
        )?;
        session.instructions = hello["instructions"].as_str().unwrap_or_default().to_owned();
        session.notify("notifications/initialized", json!({}))?;
        if start.window {
            session.check_window()?;
        }
        Ok(session)
    }

    /// Whether the engine runs in this process.
    pub fn is_embedded(&self) -> bool {
        self.child.is_none()
    }

    /// Where the embedded engine renders: the GPU adapter, or why it is on the CPU, and how many
    /// frames the GPU rendered. A program engine reports neither (ask it `render.backend`).
    pub fn gpu(&self) -> &GpuState {
        &self.gpu
    }

    /// That the session reaches the open window (a `screenshot` answers) and that the working
    /// folder is inside the window's agent write folder, where the engine may read and save.
    fn check_window(&mut self) -> Result<(), EngineError> {
        // Only the engine's own "this session has none" means no window: a window behind others,
        // minimized or on a sleeping display still takes the edits, it just shows no picture.
        let shot = self.call("screenshot", json!({}))?;
        if shot.is_error && shot.text().contains(HEADLESS_SCREENSHOT) {
            return Err(EngineError::Start(format!("{NO_WINDOW}: {}", shot.text())));
        }
        let folders = self.call("agent_folders", json!({}))?.ok()?.json();
        let Some(write) = folders["write_folder"].as_str().map(PathBuf::from) else {
            return Err(EngineError::Start(format!(
                "{NO_WINDOW}: a janela não tem pasta de agentes para gravar ({folders})"
            )));
        };
        let write = write.canonicalize().unwrap_or(write);
        if !inside(&write, &self.workdir) {
            return Err(EngineError::Start(format!(
                "com --window a pasta de trabalho fica dentro da pasta de agentes do EffectCraft: use --workdir {}",
                write.display()
            )));
        }
        Ok(())
    }

    /// The folder it is confined to, as the engine sees it (symbolic links resolved).
    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// What the engine tells a model about itself when it starts.
    pub fn instructions(&self) -> &str {
        &self.instructions
    }

    fn write(&mut self, message: &Value) -> Result<(), EngineError> {
        writeln!(self.stdin, "{message}")
            .and_then(|()| self.stdin.flush())
            .map_err(|e| EngineError::Protocol(e.to_string()))
    }

    /// Sends a notification, which has no answer.
    pub fn notify(&mut self, method: &str, params: Value) -> Result<(), EngineError> {
        self.write(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    /// Sends a request and waits for its result.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, EngineError> {
        self.request_watching(method, params, None)
    }

    /// Sends a request and waits for its result; with `watch`, the request asks for progress
    /// (`_meta.progressToken`), passes each `notifications/progress` on, and is cancelled
    /// (`notifications/cancelled`) when `watch` says so: the engine stops at the next batch of
    /// frames, removes the files it was writing and sends no answer.
    pub fn request_watching(
        &mut self,
        method: &str,
        mut params: Value,
        mut watch: Option<&mut Watch<'_>>,
    ) -> Result<Value, EngineError> {
        self.next_id += 1;
        let id = self.next_id;
        let token = format!("ravenrs-{id}");
        if watch.is_some()
            && let Some(object) = params.as_object_mut()
        {
            object.insert("_meta".into(), json!({ "progressToken": token }));
        }
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let started = std::time::Instant::now();
        loop {
            if let Some(watch) = watch.as_deref_mut()
                && (watch.cancelled)()
            {
                self.notify(
                    "notifications/cancelled",
                    json!({ "requestId": id, "reason": "cancelado por quem pediu" }),
                )?;
                self.wait_until_still()?;
                return Err(EngineError::Cancelled);
            }
            if started.elapsed() > REQUEST_LIMIT {
                return Err(EngineError::Protocol(format!("{method}: sem resposta")));
            }
            let line = match self.lines.recv_timeout(if watch.is_some() { POLL } else { REQUEST_LIMIT }) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(EngineError::Protocol(format!("{method}: o motor fechou")));
                }
            };
            let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
            if value["method"] == "notifications/progress" && value["params"]["progressToken"] == json!(token)
            {
                if let Some(watch) = watch.as_deref_mut() {
                    (watch.advance)(&Advance::from_params(&value["params"]));
                }
                continue;
            }
            // Other notifications and answers to other ids (one cancelled before) are not this answer.
            if value.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = value.get("error") {
                return Err(EngineError::Rpc {
                    code: error["code"].as_i64().unwrap_or_default(),
                    message: error["message"].as_str().unwrap_or_default().to_owned(),
                });
            }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Waits until no render runs: a cancelled one stops at its next batch of frames and only
    /// then removes its files, so the caller finds no half file and can render again.
    fn wait_until_still(&mut self) -> Result<(), EngineError> {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(60) {
            let state = self.command("renderQueue.progress", json!({}))?;
            if state["rendering"] != json!(true) {
                return Ok(());
            }
            std::thread::sleep(POLL);
        }
        Err(EngineError::Protocol("o render cancelado não parou em 60 s".into()))
    }

    /// Calls a tool of the engine.
    pub fn call(&mut self, tool: &str, arguments: Value) -> Result<Reply, EngineError> {
        self.call_watching(tool, arguments, None)
    }

    /// Calls a tool of the engine, watched as [`Self::request_watching`] says (only a blocking
    /// `renderQueue.render` reports progress and can be cancelled; other tools just answer).
    pub fn call_watching(
        &mut self,
        tool: &str,
        arguments: Value,
        watch: Option<&mut Watch<'_>>,
    ) -> Result<Reply, EngineError> {
        let result =
            self.request_watching("tools/call", json!({ "name": tool, "arguments": arguments }), watch)?;
        Ok(Reply {
            content: result["content"].as_array().cloned().unwrap_or_default(),
            is_error: result["isError"].as_bool().unwrap_or(false),
        })
    }

    /// Runs one engine command and gives its JSON answer; a failure is an error.
    pub fn command(&mut self, id: &str, params: Value) -> Result<Value, EngineError> {
        Ok(self.call("command_run", json!({ "id": id, "params": params }))?.ok()?.json())
    }

    /// The engine's tools, as `tools/list` gives them.
    pub fn tools(&mut self) -> Result<Vec<Value>, EngineError> {
        Ok(self.request("tools/list", json!({}))?["tools"].as_array().cloned().unwrap_or_default())
    }

    /// Opens a project file of the folder.
    pub fn open(&mut self, project: &Path) -> Result<(), EngineError> {
        self.call("open_project", json!({ "path": project }))?.ok().map(drop)
    }

    /// Saves the open project to `project`.
    pub fn save(&mut self, project: &Path) -> Result<(), EngineError> {
        self.call("save_project", json!({ "path": project }))?.ok().map(drop)
    }

    /// Where the history stands, to come back to it ([`Self::go_back_to`]).
    pub fn history_point(&mut self) -> Result<Value, EngineError> {
        Ok(self.call("history", json!({}))?.ok()?.json()["current"].clone())
    }

    /// Goes back to a point of the history, undoing everything after it.
    pub fn go_back_to(&mut self, point: &Value) -> Result<(), EngineError> {
        self.call("history", json!({ "goto": point }))?.ok().map(drop)
    }

    /// Renders the active composition (`comp` names another) to `out` as H.264 with sound, and
    /// waits for it. The project must be saved first, the engine's own rule.
    pub fn render_mp4(&mut self, comp: Option<&str>, out: &Path) -> Result<Value, EngineError> {
        self.render_mp4_watching(comp, out, None)
    }

    /// [`Self::render_mp4`] with progress and cancelling: a cancelled render leaves no `out`
    /// behind (the engine removes it) and gives [`EngineError::Cancelled`].
    pub fn render_mp4_watching(
        &mut self,
        comp: Option<&str>,
        out: &Path,
        watch: Option<&mut Watch<'_>>,
    ) -> Result<Value, EngineError> {
        let mut add = json!({ "format": "h264", "output": out, "audio": "auto", "bitrate": 8000 });
        if let Some(comp) = comp {
            add["comp"] = json!(comp);
        }
        self.render_watching(add, watch)
    }

    /// Adds one item to the render queue with the engine's `renderQueue.add` parameters `add`
    /// and renders it, watched as [`Self::render_mp4_watching`] says.
    pub fn render_watching(
        &mut self,
        add: Value,
        watch: Option<&mut Watch<'_>>,
    ) -> Result<Value, EngineError> {
        self.command("renderQueue.add", add)?;
        let rendered = self
            .call_watching("command_run", json!({ "id": "renderQueue.render", "params": {} }), watch)?
            .ok()?
            .json();
        if rendered["failed"].as_u64().unwrap_or_default() > 0 {
            return Err(EngineError::Tool(format!("o render falhou: {rendered}")));
        }
        Ok(rendered)
    }

    /// A contact sheet of the active composition at `times`, written to `out` (PNG).
    pub fn contact_sheet(&mut self, times: &[f64], out: &Path, max_side: u32) -> Result<Value, EngineError> {
        let reply = self.call("render_frame", json!({ "times": times, "max_side": max_side }))?.ok()?;
        let (data, _) =
            reply.image().ok_or_else(|| EngineError::Tool("o motor não devolveu imagem".into()))?;
        let bytes =
            decode_base64(&data).ok_or_else(|| EngineError::Protocol("imagem em base64 inválido".into()))?;
        std::fs::write(out, bytes).map_err(|e| EngineError::Tool(e.to_string()))?;
        Ok(reply.json())
    }

    /// One frame of the active composition at `time`, as PNG bytes.
    pub fn frame_png(&mut self, time: f64, max_side: u32) -> Result<Vec<u8>, EngineError> {
        let reply = self.call("render_frame", json!({ "time": time, "max_side": max_side }))?.ok()?;
        let (data, _) =
            reply.image().ok_or_else(|| EngineError::Tool("o motor não devolveu imagem".into()))?;
        decode_base64(&data).ok_or_else(|| EngineError::Protocol("imagem em base64 inválido".into()))
    }
}

/// Starts `program`'s MCP server as a child: with no window, confined to `workdir`, or, with
/// `start.window`, driving the open window, confined by its agent folders.
fn start_program(program: &Path, workdir: &Path, start: Start) -> Result<(Child, Pipes), EngineError> {
    let root = workdir.to_string_lossy().into_owned();
    let mut command = Command::new(program);
    if start.window {
        // No roots of our own: with them the engine refuses the tools that drive the window;
        // its agent folders confine the session instead ([`Session::check_window`]).
        command.args(["mcp", "--when-closed", "launch"]);
    } else {
        command.args([
            "mcp",
            "--headless",
            "--empty",
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ]);
    }
    if start.autosave {
        command.arg("--autosave");
    }
    if start.allow_scripts {
        command.arg("--automation-allow-scripts");
    }
    if start.gpu && !start.window {
        command.arg("--gpu");
    }
    let mut child = command
        .current_dir(workdir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| EngineError::Start(format!("{}: {e}", program.display())))?;
    let stdin = child.stdin.take().ok_or_else(|| EngineError::Start("sem stdin".into()))?;
    let stdout = child.stdout.take().ok_or_else(|| EngineError::Start("sem stdout".into()))?;
    let (send, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                return;
            }
        }
    });
    Ok((child, (Box::new(stdin), lines)))
}

impl Drop for Session {
    fn drop(&mut self) {
        // The embedded engine ends when its stdin closes, after the request it is on.
        self.stdin = Box::new(std::io::sink());
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Bytes of standard base64 (with or without padding); `None` when it is not base64.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let clean: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            n |= value(*c)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len().max(1)]);
    }
    Some(out)
}

/// Standard base64 with padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Whether `path` is inside `root` once both are made absolute (a path that does not exist yet
/// is judged by its folder). The engine checks again; this says it before calling it.
pub fn inside(root: &Path, path: &Path) -> bool {
    let Ok(root) = root.canonicalize() else { return false };
    let absolute = if path.is_absolute() { path.to_path_buf() } else { root.join(path) };
    let resolved = absolute.canonicalize().ok().or_else(|| {
        let parent = absolute.parent()?.canonicalize().ok()?;
        Some(parent.join(absolute.file_name()?))
    });
    resolved.is_some_and(|p| {
        p.starts_with(&root) && !p.components().any(|c| c == std::path::Component::ParentDir)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_goes_and_comes_back() {
        for text in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0, 255, 7, 128, 64]] {
            assert_eq!(decode_base64(&encode_base64(text)).as_deref(), Some(text));
        }
        assert_eq!(encode_base64(b"Man"), "TWFu");
        assert_eq!(decode_base64("@@"), None);
    }

    #[test]
    fn the_variable_comes_first_then_path_then_the_fork_build() {
        let places = candidates(
            Some("/opt/ec".into()),
            std::env::join_paths(["/usr/bin", "/bin"]).ok(),
            Some(PathBuf::from("/home/x")),
        );
        assert_eq!(places[0], PathBuf::from("/opt/ec"));
        assert_eq!(places[1], PathBuf::from("/usr/bin").join(PROGRAM));
        assert_eq!(places[3], PathBuf::from("/home/x/Projects/effectcraft/target/release").join(PROGRAM));
    }
}
