//! The agent that changes a video project from a prompt: [`Agent::prompt`] takes what the person
//! asked and the project, calls the engine's tools turn by turn until it is done, and says each
//! step as it goes. A [`Cancel`] stops it between turns and leaves the project as it was before
//! the request.
//!
//! The brain is chosen, never assumed: a local model of `ravenrs-ai` ([`Brain::Local`], the
//! default, which needs no network), the Claude CLI ([`Brain::Claude`], by explicit choice, which
//! uses the person's own login and reaches only the engine's tools through
//! `ravenrs-effects-video-cli mcp`), or a [`Model`] of the app's own, as the tests' recorded one.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ravenrs_agent_cli::{Agent as AgentKind, AgentError as CliError, AgentEvent, Cli, Policy, Probe};
use ravenrs_ai::{Tool, ToolCall, read_tool_call, tool_rules};
use serde::Serialize;
use serde_json::{Value, json};

use crate::engine::{self, Engine, NotFound, Session};
use crate::projector::{self, Style};
use crate::templates::{self, Entry, TitleCard};

/// A model that answers with the next tool to call, as JSON `{"tool": …, "args": {…}}`.
pub trait Model {
    /// Its name, for the steps shown.
    fn name(&self) -> String;
    /// The next answer, given the rules (`system`) and the request with the steps so far.
    fn next(&mut self, system: &str, conversation: &str) -> Result<String, String>;
}

/// A model that says, in order, the answers it was given: for tests and demonstrations.
#[derive(Clone, Debug, Default)]
pub struct Recorded {
    answers: std::collections::VecDeque<String>,
}

impl Recorded {
    /// A model that will answer these, one per turn.
    pub fn new<S: Into<String>>(answers: impl IntoIterator<Item = S>) -> Self {
        Self { answers: answers.into_iter().map(Into::into).collect() }
    }
}

impl Model for Recorded {
    fn name(&self) -> String {
        "gravado".into()
    }

    fn next(&mut self, _system: &str, _conversation: &str) -> Result<String, String> {
        self.answers.pop_front().ok_or_else(|| "o modelo gravado não tem mais respostas".into())
    }
}

/// What thinks.
pub enum Brain {
    /// A local model of `ravenrs-ai`: `model` names it (`qwen3-1.7b-q4`), or the first installed
    /// of the ones that choose tools best.
    Local {
        /// The model's id in the catalog.
        model: Option<String>,
    },
    /// The Claude CLI of the computer, with the person's own login.
    Claude {
        /// The program, `claude` in `PATH` by default.
        program: Option<PathBuf>,
        /// The model (`sonnet`, `haiku`…); the CLI's own when `None`.
        model: Option<String>,
        /// How many dollars it may spend.
        budget_usd: Option<f64>,
        /// Variables for the CLI (their values are kept out of the events when their names say
        /// they are secrets).
        env: Vec<(String, String)>,
    },
    /// A model of the app's own.
    Model(Box<dyn Model + Send>),
}

impl std::fmt::Debug for Brain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local { model } => f.debug_struct("Local").field("model", model).finish(),
            Self::Claude { model, budget_usd, .. } => {
                f.debug_struct("Claude").field("model", model).field("budget_usd", budget_usd).finish()
            }
            Self::Model(model) => write!(f, "Model({})", model.name()),
        }
    }
}

/// A video project: the folder the engine may read and write, and the project file in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// The working folder.
    pub workdir: PathBuf,
    /// The `.ecproj`, inside the folder.
    pub file: PathBuf,
}

impl Project {
    /// The project `file`, inside `workdir`.
    pub fn new(workdir: impl Into<PathBuf>, file: impl Into<PathBuf>) -> Self {
        Self { workdir: workdir.into(), file: file.into() }
    }
}

/// Stops a request between turns. Cloned, it is the same switch.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A switch that is off.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the request to stop.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether it was asked to stop.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// One tool the agent called.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Step {
    /// Its turn, from 1.
    pub turn: u32,
    /// The tool.
    pub tool: String,
    /// Its arguments, as the model wrote them.
    pub detail: String,
    /// Whether it worked; `None` when the brain runs elsewhere and does not say.
    pub ok: Option<bool>,
    /// What the engine answered, shortened.
    pub answer: String,
}

/// What happens along a request, as it happens.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Progress {
    /// It began, with this brain.
    Started {
        /// The brain's name.
        brain: String,
    },
    /// A tool was called.
    Step(Step),
    /// The brain said something.
    Said {
        /// What.
        text: String,
    },
    /// It ended, with what it cost when known.
    Finished {
        /// Dollars; `None` when unknown (a local model costs nothing: `Some(0.0)`).
        cost_usd: Option<f64>,
    },
}

/// What a request did.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Outcome {
    /// The tools called, in order.
    pub steps: Vec<Step>,
    /// The brain's last words.
    pub message: String,
    /// Dollars spent; `None` when unknown.
    pub cost_usd: Option<f64>,
}

/// Why a request did not finish.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentError {
    /// The engine is not on this computer.
    EngineMissing(NotFound),
    /// The Claude CLI is not installed.
    ClaudeMissing,
    /// The Claude CLI is installed but not logged in.
    ClaudeNotLoggedIn,
    /// No local model is installed.
    NoLocalModel {
        /// Where models were looked for.
        folder: PathBuf,
    },
    /// The engine failed.
    Engine(String),
    /// It passed the turns it had, stopping at this step.
    TooManyTurns {
        /// How many it had.
        turns: u32,
        /// The last step it took.
        last: Option<Step>,
    },
    /// It passed its budget.
    OverBudget(String),
    /// It was cancelled; the project is as it was before.
    Cancelled,
    /// The brain failed.
    Failed(String),
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EngineMissing(missing) => write!(f, "{missing}"),
            Self::ClaudeMissing => write!(
                f,
                "o claude não está instalado: instale o Claude Code e entre na conta (claude auth login), ou use --engine local"
            ),
            Self::ClaudeNotLoggedIn => {
                write!(
                    f,
                    "o claude não está logado: rode claude auth login, ou use --engine local; nada foi gasto"
                )
            }
            Self::NoLocalModel { folder } => write!(
                f,
                "nenhum modelo local em {}: baixe um (qwen3-1.7b-q4 ou lfm3-1.7b-q4) pelo gerenciador de modelos do RavenRS e aponte RAVENRS_AI_MODELS para a pasta, ou use --engine claude",
                folder.display()
            ),
            Self::Engine(why) => write!(f, "o motor falhou: {why}"),
            Self::TooManyTurns { turns, last } => match last {
                Some(step) => write!(
                    f,
                    "passou de {turns} turnos; parou no turno {} ({} {})",
                    step.turn, step.tool, step.detail
                ),
                None => write!(f, "passou de {turns} turnos sem passo nenhum"),
            },
            Self::OverBudget(why) => write!(f, "passou do orçamento e parou: {why}"),
            Self::Cancelled => write!(f, "cancelado; o projeto ficou como estava antes do pedido"),
            Self::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for AgentError {}

impl From<engine::EngineError> for AgentError {
    fn from(error: engine::EngineError) -> Self {
        Self::Engine(error.to_string())
    }
}

/// The name of the MCP server the Claude brain is given, so its tools are
/// `mcp__ravenrs-effects__…`.
pub const SERVER_NAME: &str = "ravenrs-effects";

/// The built-in tools of the Claude CLI that a video request never needs: the run reaches only
/// the engine.
const CLAUDE_BUILT_INS: &[&str] = &[
    "Bash",
    "Edit",
    "Write",
    "MultiEdit",
    "NotebookEdit",
    "Read",
    "Glob",
    "Grep",
    "WebFetch",
    "WebSearch",
    "Task",
    "TodoWrite",
];

const ESTILO: Tool = Tool {
    name: "estilo",
    description: "muda a cor da galeria do projetor; args: estilo = quente, desbotado ou prata",
};
const QUEIMAR: Tool = Tool {
    name: "queimar",
    description: "faz um slide emperrar e queimar no fim; args: slide = número do slide ou ultimo",
};
const TITULO: Tool = Tool {
    name: "titulo",
    description: "cria o vídeo de título inteiro: fundo, título entrando e efeito; args: texto, fundo (cor), entrada (esquerda, direita, baixo ou fade), efeito (ex. Glow), subtitulo",
};

/// Every tool a local model may be offered; each turn offers the ones that fit the project.
pub const LOCAL_TOOLS: &[Tool] = &[
    ESTILO,
    QUEIMAR,
    TITULO,
    Tool {
        name: "comando",
        description: "roda um comando do motor; args: id (ex. layer.newText) e params (o JSON do comando)",
    },
    Tool {
        name: "efeito",
        description: "aplica um efeito numa camada; args: camada, efeito (ex. Glow) e valores (JSON)",
    },
    Tool {
        name: "propriedade",
        description: "muda uma propriedade; args: camada, caminho (ex. transform/opacity) e valor (JSON)",
    },
    Tool {
        name: "conferir",
        description: "renderiza a imagem de um instante para conferir; args: tempo em segundos",
    },
    Tool { name: "pronto", description: "o pedido está feito; args: resumo" },
];

/// The tools offered on a turn: on an empty project only what creates a composition; the
/// projector's on a gallery; the title's on anything else. Fewer choices, better choices for a
/// small model.
fn tools_for(gallery: bool, has_comp: bool) -> Vec<Tool> {
    LOCAL_TOOLS
        .iter()
        .filter(|t| match t.name {
            "estilo" | "queimar" => gallery,
            "titulo" => !gallery && !has_comp,
            "efeito" | "propriedade" | "conferir" => has_comp,
            _ => true,
        })
        .copied()
        .collect()
}

/// The agent.
#[derive(Debug)]
pub struct Agent {
    brain: Brain,
    engine: Option<Engine>,
    server: Option<PathBuf>,
    max_turns: u32,
    canvas: (u32, u32, u32, f64),
    window: bool,
}

/// What a step's answer keeps, at most.
const ANSWER_CHARS: usize = 400;

fn short(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(ANSWER_CHARS) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

impl Agent {
    /// An agent with this brain, 40 turns at most.
    pub fn new(brain: Brain) -> Self {
        Self { brain, engine: None, server: None, max_turns: 40, canvas: (1280, 720, 30, 5.0), window: false }
    }

    /// [`Self::canvas`] on an agent already made.
    pub fn canvas_for(&mut self, width: u32, height: u32, fps: u32, seconds: f64) -> &mut Self {
        self.canvas = (width, height, fps, seconds);
        self
    }

    /// The width, height, frames per second and seconds of a composition the agent creates.
    pub fn canvas(mut self, width: u32, height: u32, fps: u32, seconds: f64) -> Self {
        self.canvas = (width, height, fps, seconds);
        self
    }

    /// Uses this engine instead of the one [`engine::engine`] picks (the embedded one, unless
    /// [`engine::ENGINE_VAR`] names a program).
    pub fn engine(mut self, engine: Engine) -> Self {
        self.engine = Some(engine);
        self
    }

    /// Uses this `ravenrs-effects-video-cli` as the MCP server of the Claude brain, instead of
    /// the running program (when it is that CLI) or the one in `PATH`.
    pub fn server(mut self, program: impl Into<PathBuf>) -> Self {
        self.server = Some(program.into());
        self
    }

    /// Works in the open EffectCraft window, so the person sees each change as it is made
    /// ([`engine::Start::window`]).
    pub fn window(mut self, window: bool) -> Self {
        self.window = window;
        self
    }

    /// At most `turns` tool calls.
    pub fn max_turns(mut self, turns: u32) -> Self {
        self.max_turns = turns.max(1);
        self
    }

    fn engine_choice(&self) -> Result<Engine, AgentError> {
        match &self.engine {
            Some(engine) => Ok(engine.clone()),
            None => engine::engine().map_err(AgentError::EngineMissing),
        }
    }

    /// Asks for `text` on `project`, with no one watching and no way to cancel.
    pub fn prompt(&mut self, text: &str, project: &Project) -> Result<Outcome, AgentError> {
        self.prompt_watching(text, project, &Cancel::new(), &mut |_| {})
    }

    /// Asks for `text` on `project`, giving each [`Progress`] to `watch` as it happens; `cancel`
    /// stops it between turns and leaves the project file as it was before.
    pub fn prompt_watching(
        &mut self,
        text: &str,
        project: &Project,
        cancel: &Cancel,
        watch: &mut dyn FnMut(&Progress),
    ) -> Result<Outcome, AgentError> {
        let before = std::fs::read(&project.file).ok();
        let result = match &mut self.brain {
            Brain::Claude { program, model, budget_usd, env } => {
                let (program, model, budget, env) =
                    (program.clone(), model.clone(), *budget_usd, env.clone());
                self.claude(program, model, budget, env, text, project, cancel, watch)
            }
            _ => self.loop_locally(text, project, cancel, watch),
        };
        if result.is_err() {
            // Nothing of a request that did not finish stays in the project.
            match &before {
                Some(bytes) => {
                    let _ = std::fs::write(&project.file, bytes);
                }
                None => {
                    let _ = std::fs::remove_file(&project.file);
                }
            }
        }
        result
    }

    /// The loop of a local or recorded model, in this process.
    fn loop_locally(
        &mut self,
        text: &str,
        project: &Project,
        cancel: &Cancel,
        watch: &mut dyn FnMut(&Progress),
    ) -> Result<Outcome, AgentError> {
        let engine = self.engine_choice()?;
        let mut local;
        let model: &mut dyn Model = match &mut self.brain {
            Brain::Model(model) => model.as_mut(),
            Brain::Local { model } => {
                local = LocalBrain::load(model.as_deref())?;
                &mut local
            }
            Brain::Claude { .. } => return Err(AgentError::Failed("o Claude não roda neste laço".into())),
        };
        let mut session = Session::start_with(
            &engine,
            &project.workdir,
            engine::Start { window: self.window, ..Default::default() },
        )?;
        if project.file.exists() {
            session.open(&project.file)?;
        }
        let start = session.history_point()?;
        watch(&Progress::Started { brain: model.name() });
        let intro = "Você edita um projeto de vídeo do EffectCraft escolhendo uma ferramenta por vez. Não repita uma ferramenta que falhou do mesmo jeito. Quando o pedido estiver feito, escolha pronto.";
        let canvas = self.canvas;
        let mut steps: Vec<Step> = Vec::new();
        let mut done = String::new();
        let mut finished = false;
        for turn in 1..=self.max_turns {
            if cancel.is_cancelled() {
                let _ = session.go_back_to(&start);
                return Err(AgentError::Cancelled);
            }
            let gallery = projector::current_style(&mut session).ok().flatten().is_some();
            let (conversation, has_comp) = conversation(text, &mut session, &steps);
            let tools = tools_for(gallery, has_comp);
            let system = tool_rules(intro, &tools);
            let answer = model.next(&system, &conversation).map_err(AgentError::Failed)?;
            if cancel.is_cancelled() {
                let _ = session.go_back_to(&start);
                return Err(AgentError::Cancelled);
            }
            let step = match read_tool_call(&answer, &tools) {
                Some(call) => {
                    let detail = describe(&call);
                    if call.name == "pronto" {
                        done = call.argument("resumo").unwrap_or("pronto").to_owned();
                        let step =
                            Step { turn, tool: call.name, detail, ok: Some(true), answer: String::new() };
                        watch(&Progress::Step(step.clone()));
                        steps.push(step);
                        finished = true;
                        break;
                    }
                    let (ok, answer) = match run_local_tool(&mut session, &call, canvas) {
                        Ok(answer) => (true, answer),
                        Err(why) => (false, why),
                    };
                    Step { turn, tool: call.name, detail, ok: Some(ok), answer: short(&answer) }
                }
                None => Step {
                    turn,
                    tool: "?".into(),
                    detail: short(&answer),
                    ok: Some(false),
                    answer: "a resposta não escolheu uma ferramenta conhecida".into(),
                },
            };
            watch(&Progress::Step(step.clone()));
            steps.push(step);
        }
        if !finished {
            let _ = session.go_back_to(&start);
            return Err(AgentError::TooManyTurns { turns: self.max_turns, last: steps.last().cloned() });
        }
        session.save(&project.file)?;
        watch(&Progress::Finished { cost_usd: Some(0.0) });
        Ok(Outcome { steps, message: done, cost_usd: Some(0.0) })
    }

    /// The Claude CLI, reaching only the engine's tools through this crate's MCP server.
    #[allow(clippy::too_many_arguments, reason = "the brain's parts and the request's")]
    fn claude(
        &self,
        program: Option<PathBuf>,
        model: Option<String>,
        budget_usd: Option<f64>,
        env: Vec<(String, String)>,
        text: &str,
        project: &Project,
        cancel: &Cancel,
        watch: &mut dyn FnMut(&Progress),
    ) -> Result<Outcome, AgentError> {
        let mut cli = match &program {
            Some(program) => Cli::new(AgentKind::Claude).program(program.clone()),
            None => Cli::new(AgentKind::Claude),
        };
        for (name, value) in &env {
            cli = cli.env(name.clone(), value.clone());
        }
        // Refused before anything runs, spending nothing.
        let caps = match cli.probe() {
            Probe::Missing => return Err(AgentError::ClaudeMissing),
            Probe::Incompatible { version } => {
                return Err(AgentError::Failed(format!(
                    "este claude ({version}) não escreve eventos em JSON: atualize-o"
                )));
            }
            Probe::Ready { caps, .. } => caps,
        };
        if !claude_logged_in(program.as_deref().unwrap_or(Path::new("claude")), &env) {
            return Err(AgentError::ClaudeNotLoggedIn);
        }
        let engine = self.engine_choice()?;
        let server = match &self.server {
            Some(server) => server.clone(),
            None => this_cli().ok_or_else(|| {
                AgentError::Failed("não achei o ravenrs-effects-video-cli para servir o MCP ao claude".into())
            })?,
        };
        let config_dir = project.workdir.join(".ravenrs-effects");
        std::fs::create_dir_all(&config_dir).map_err(|e| AgentError::Failed(e.to_string()))?;
        let config = config_dir.join("mcp.json");
        let mut args = vec![
            json!("mcp"),
            json!("--workdir"),
            json!(project.workdir),
            json!("--project"),
            json!(project.file),
        ];
        if self.window {
            args.push(json!("--window"));
        }
        let servers = json!({ "mcpServers": { SERVER_NAME: {
            "command": server,
            "args": args,
            // The server runs the same engine: a program is named to it, the embedded one needs nothing.
            "env": match &engine {
                Engine::Program(program) => json!({ engine::ENGINE_VAR: program }),
                Engine::Embedded => json!({}),
            },
        } } });
        std::fs::write(&config, servers.to_string()).map_err(|e| AgentError::Failed(e.to_string()))?;
        let policy = Policy {
            read_only: false,
            dir: Some(project.workdir.clone()),
            allowed_tools: vec![format!("mcp__{SERVER_NAME}__*")],
            denied_tools: CLAUDE_BUILT_INS.iter().map(|t| (*t).to_owned()).collect(),
            timeout: Duration::from_secs(60 * 60),
            // A CLI that does not say it keeps a number of turns would refuse it: the budget limits
            // the run instead, and the person is told.
            max_turns: caps.turns.then_some(self.max_turns),
            budget_usd,
            model,
            mcp_config: Some(config),
        };
        watch(&Progress::Started { brain: "claude".into() });
        if !caps.turns {
            watch(&Progress::Said {
                text: format!(
                    "este claude não anuncia --max-turns: o limite é o orçamento (US$ {})",
                    budget_usd.map_or("sem limite".into(), |b| b.to_string())
                ),
            });
        }
        let mut steps = Vec::new();
        let prefix = format!("mcp__{SERVER_NAME}__");
        let answer = cli
            .run_watching(
                &claude_request(text, project),
                &policy,
                None,
                &|| cancel.is_cancelled(),
                &mut |event| {
                    let progress = match event {
                        AgentEvent::Tool { name, detail } => {
                            let step = Step {
                                turn: steps.len() as u32 + 1,
                                tool: name.strip_prefix(&prefix).unwrap_or(name).to_owned(),
                                detail: short(detail),
                                ok: None,
                                answer: String::new(),
                            };
                            steps.push(step.clone());
                            Progress::Step(step)
                        }
                        AgentEvent::Message { text } => Progress::Said { text: text.clone() },
                        AgentEvent::Finished { cost_usd } => Progress::Finished { cost_usd: *cost_usd },
                        _ => return,
                    };
                    watch(&progress);
                },
            )
            .map_err(|e| match e {
                CliError::Missing(_) => AgentError::ClaudeMissing,
                CliError::Stopped if cancel.is_cancelled() => AgentError::Cancelled,
                other => AgentError::Failed(other.to_string()),
            })?;
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if !answer.success {
            let why = answer
                .events
                .iter()
                .rev()
                .find_map(|e| match e {
                    AgentEvent::Error { text } => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            if why.to_lowercase().contains("budget") {
                return Err(AgentError::OverBudget(why));
            }
            if why.to_lowercase().contains("turn") {
                return Err(AgentError::TooManyTurns { turns: self.max_turns, last: steps.last().cloned() });
            }
            return Err(AgentError::Failed(why));
        }
        if !project.file.exists() {
            return Err(AgentError::Failed("o claude terminou sem gravar o projeto".into()));
        }
        Ok(Outcome { steps, message: answer.final_message.unwrap_or_default(), cost_usd: answer.cost_usd })
    }
}

/// What the Claude brain is asked: the request, where the project is and how to end.
fn claude_request(text: &str, project: &Project) -> String {
    format!(
        "Você controla o motor de vídeo EffectCraft só pelas ferramentas MCP do servidor {SERVER_NAME}.\n\
         Pedido: {text}\n\
         Projeto: {file} (já aberto, se existir; se não, crie a composição com command_run comp.new).\n\
         Regras: leia o recurso ravenrs-effects://receitas se tiver dúvida; nomeie as camadas; confira com \
         render_preview (use times para ver vários instantes de uma vez); não renderize o vídeo final, o CLI \
         faz isso e confere com check_video. Ao terminar, grave com save_project {{\"path\": \"{file}\"}} e \
         responda com um resumo de uma linha.",
        file = project.file.display()
    )
}

/// The request and the steps so far, as the local model reads them each turn.
fn conversation(text: &str, session: &mut Session, steps: &[Step]) -> (String, bool) {
    let style = projector::current_style(session)
        .ok()
        .flatten()
        .map(|(_, style)| style.map_or("?", Style::name).to_owned())
        .unwrap_or_else(|| "nenhum (não é uma galeria do projetor)".into());
    let comps = session
        .call("get_project", json!({}))
        .ok()
        .map(|r| r.json())
        .and_then(|p| p["items"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter(|i| i["type"] == "Composition")
        .filter_map(|i| i["name"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    let has_comp = !comps.is_empty();
    let comps = if has_comp { comps.join(", ") } else { "nenhuma (o projeto está vazio)".to_owned() };
    let mut said =
        format!("Pedido: {text}\nComposições: {comps}\nEstilo atual da galeria: {style}\nPassos feitos:\n");
    if steps.is_empty() {
        said.push_str("(nenhum)\n");
    }
    for step in steps {
        let mark = if step.ok == Some(false) { "falhou" } else { "ok" };
        said.push_str(&format!("{}. {} {} → {mark}: {}\n", step.turn, step.tool, step.detail, step.answer));
    }
    let repeated = steps.len() >= 2 && {
        let (a, b) = (&steps[steps.len() - 2], &steps[steps.len() - 1]);
        a.tool == b.tool && a.detail == b.detail
    };
    if repeated {
        said.push_str("O último passo repetiu o anterior: o que ele fazia já está feito. Se o pedido está atendido, escolha pronto.\n");
    }
    said.push_str("Qual a próxima ferramenta?");
    (said, has_comp)
}

fn describe(call: &ToolCall) -> String {
    let mut args: Vec<_> = call.arguments.iter().collect();
    args.sort();
    serde_json::to_string(&args.into_iter().collect::<std::collections::BTreeMap<_, _>>()).unwrap_or_default()
}

/// A JSON argument: the text read as JSON, or as a string when it is not JSON.
fn json_arg(call: &ToolCall, name: &str) -> Value {
    call.argument(name)
        .map(|text| serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned())))
        .unwrap_or(Value::Null)
}

/// The arguments each of [`LOCAL_TOOLS`] reads (`pronto` aside).
fn arguments_of(tool: &str) -> &'static [&'static str] {
    match tool {
        "estilo" => &["estilo"],
        "queimar" => &["slide"],
        "titulo" => &["texto", "subtitulo", "fundo", "entrada", "efeito"],
        "comando" => &["id", "params"],
        "efeito" => &["camada", "efeito", "valores"],
        "propriedade" => &["camada", "caminho", "valor"],
        "conferir" => &["tempo"],
        _ => &[],
    }
}

/// How many letters a misspelt argument must share with the one it means.
const SAME_START: usize = 4;

/// The call with a misspelt argument (`fundoo`, `fundocor`) read as the one it starts like, so a
/// small model's slip does not drop the background for the default; an argument that starts like
/// none, or like two, is refused with the right names.
fn fix_arguments(call: &ToolCall) -> Result<ToolCall, String> {
    let known = arguments_of(&call.name);
    if known.is_empty() {
        return Ok(call.clone());
    }
    let mut fixed = ToolCall { name: call.name.clone(), arguments: Default::default() };
    let mut names: Vec<&String> = call.arguments.keys().collect();
    names.sort_unstable();
    for name in names {
        let value = call.arguments[name].clone();
        if known.contains(&name.as_str()) {
            fixed.arguments.insert(name.clone(), value);
            continue;
        }
        let start: String = name.chars().take(SAME_START).collect();
        let like: Vec<&&str> =
            known.iter().filter(|k| start.chars().count() == SAME_START && k.starts_with(&start)).collect();
        match like.as_slice() {
            [one] if !call.arguments.contains_key(**one) => {
                fixed.arguments.insert((**one).to_owned(), value);
            }
            _ => {
                return Err(format!(
                    "argumento desconhecido: {name}; os de {} são: {}",
                    call.name,
                    known.join(", ")
                ));
            }
        }
    }
    Ok(fixed)
}

/// Runs one of [`LOCAL_TOOLS`] (not `pronto`) and says what the engine answered.
fn run_local_tool(
    session: &mut Session,
    call: &ToolCall,
    canvas: (u32, u32, u32, f64),
) -> Result<String, String> {
    let call = &fix_arguments(call)?;
    let need = |name: &str| call.argument(name).ok_or_else(|| format!("falta o argumento {name}"));
    let err = |e: engine::EngineError| e.to_string();
    match call.name.as_str() {
        "estilo" => {
            let name = need("estilo")?;
            let style = Style::parse(name).ok_or_else(|| format!("estilo desconhecido: {name}"))?;
            projector::set_style(session, style).map_err(err)?;
            Ok(format!("estilo {}", style.name()))
        }
        "queimar" => {
            let which = call.argument("slide").unwrap_or("ultimo");
            let count = projector::slide_layers(session).map_err(err)?.len();
            let number = match which.to_lowercase().as_str() {
                "ultimo" | "último" | "last" => count,
                n => n.parse().map_err(|_| format!("slide inválido: {n}"))?,
            };
            projector::burn(session, number).map_err(err)?;
            Ok(format!("o slide {number} queima no fim"))
        }
        "titulo" => {
            let card = TitleCard {
                title: need("texto")?.to_owned(),
                subtitle: call.argument("subtitulo").map(str::to_owned),
                background: call.argument("fundo").unwrap_or("azul").to_owned(),
                entry: Entry::parse(call.argument("entrada").unwrap_or("esquerda")),
                effect: call.argument("efeito").map(str::to_owned),
                comp: canvas,
            };
            templates::title_card(session, &card).map(|v| v.to_string()).map_err(err)
        }
        "comando" => {
            let params = match json_arg(call, "params") {
                Value::Null => json!({}),
                other => other,
            };
            session.command(need("id")?, params).map(|v| v.to_string()).map_err(err)
        }
        "efeito" => {
            let mut args = json!({ "layer": json_arg(call, "camada"), "effect": need("efeito")? });
            if let Value::Object(values) = json_arg(call, "valores") {
                args["values"] = Value::Object(values);
            }
            session.call("add_effect", args).map_err(err)?.ok().map(|r| r.text()).map_err(err)
        }
        "propriedade" => session
            .call(
                "set_property",
                json!({ "layer": json_arg(call, "camada"), "path": need("caminho")?, "value": json_arg(call, "valor") }),
            )
            .map_err(err)?
            .ok()
            .map(|r| r.text())
            .map_err(err),
        "conferir" => {
            let time: f64 = need("tempo")?.parse().map_err(|_| "tempo inválido".to_owned())?;
            session.frame_png(time, 320).map(|png| format!("quadro de {time} s renderizado ({} bytes)", png.len())).map_err(err)
        }
        other => Err(format!("ferramenta desconhecida: {other}")),
    }
}

/// Whether the Claude CLI at `program` says it is logged in (`claude auth status`).
pub fn claude_logged_in(program: &Path, env: &[(String, String)]) -> bool {
    std::process::Command::new(program)
        .args(["auth", "status"])
        .envs(env.iter().map(|(n, v)| (n, v)))
        .output()
        .ok()
        .and_then(|out| serde_json::from_slice::<Value>(&out.stdout).ok())
        .is_some_and(|status| status["loggedIn"] == true)
}

/// This CLI's own program: the running one when it is the CLI, else the one in `PATH`.
pub fn this_cli() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ravenrs-effects-video-cli.exe" } else { "ravenrs-effects-video-cli" };
    std::env::current_exe()
        .ok()
        .filter(|exe| exe.file_name().is_some_and(|n| n == name))
        .or_else(|| ravenrs_process::resolve(name))
}

/// Where local models are looked for, in order: `RAVENRS_AI_MODELS`, `FF_AI_MODELS`, this CLI's
/// own folder (`~/.ravenrs-effects-video-cli/modelos`) and the one of Raven Finanças
/// (`~/.raven-financas/modelos`), so a model already downloaded is not downloaded again.
pub fn models_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = ["RAVENRS_AI_MODELS", "FF_AI_MODELS"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    if let Some(home) = engine::home() {
        folders.push(home.join(".ravenrs-effects-video-cli").join("modelos"));
        folders.push(home.join(".raven-financas").join("modelos"));
    }
    folders
}

fn installed_in(folder: &Path) -> Vec<ravenrs_ai::LocalModel> {
    let models = ravenrs_ai::ModelFolder::new(folder);
    ravenrs_ai::CATALOG
        .iter()
        .filter(|m| models.state(m) == ravenrs_ai::ModelState::Installed)
        .cloned()
        .collect()
}

/// The folder of local models: the first of [`models_folders`] that holds one, or the first.
pub fn models_folder() -> PathBuf {
    let folders = models_folders();
    folders.iter().find(|f| !installed_in(f).is_empty()).or(folders.first()).cloned().unwrap_or_default()
}

/// The models that choose tools best, in the order they are tried.
const PREFERRED: &[&str] = &["qwen3-1.7b-q4", "lfm3-1.7b-q4", "qwen3-4b-q4", "qwen3-0.6b-q4"];

/// The local models installed in [`models_folder`], the preferred first.
pub fn installed_local_models() -> Vec<ravenrs_ai::LocalModel> {
    let mut models = installed_in(&models_folder());
    models.sort_by_key(|m| PREFERRED.iter().position(|p| *p == m.id).unwrap_or(usize::MAX));
    models
}

/// A local model, loaded once for the whole request.
struct LocalBrain {
    id: String,
    engine: ravenrs_ai::LocalEngine,
}

impl LocalBrain {
    fn load(wanted: Option<&str>) -> Result<Self, AgentError> {
        let folder = models_folder();
        let installed = installed_local_models();
        let model = match wanted {
            Some(id) => installed.into_iter().find(|m| m.id == id),
            None => installed.into_iter().next(),
        }
        .ok_or(AgentError::NoLocalModel { folder: folder.clone() })?;
        let engine = ravenrs_ai::LocalEngine::load(&ravenrs_ai::ModelFolder::new(folder), &model)
            .map_err(|e| AgentError::Failed(format!("o modelo {} não carregou: {e}", model.id)))?;
        Ok(Self { id: model.id.to_owned(), engine })
    }
}

impl Model for LocalBrain {
    fn name(&self) -> String {
        format!("local ({})", self.id)
    }

    fn next(&mut self, system: &str, conversation: &str) -> Result<String, String> {
        let mut text = String::new();
        self.engine
            .generate(system, conversation, 400, &mut |piece| {
                text.push_str(piece);
                // One whole JSON object is the answer: no need to wait for more.
                let opened = text.matches('{').count();
                opened == 0 || opened > text.matches('}').count()
            })
            .map_err(|e| e.to_string())?;
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: &[(&str, &str)]) -> ToolCall {
        ToolCall {
            name: name.into(),
            arguments: args.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect(),
        }
    }

    #[test]
    fn a_misspelt_argument_is_read_as_the_one_it_starts_like() {
        for slip in ["fundoo", "fundocor", "fundido"] {
            let fixed = fix_arguments(&call("titulo", &[("texto", "Olá"), (slip, "#0000FF")])).unwrap();
            assert_eq!(fixed.argument("fundo"), Some("#0000FF"), "{slip}");
            assert_eq!(fixed.arguments.len(), 2);
        }
        assert_eq!(
            fix_arguments(&call("titulo", &[("texto", "Olá"), ("cor", "azul")])).map(|c| c.arguments.len()),
            Err("argumento desconhecido: cor; os de titulo são: texto, subtitulo, fundo, entrada, efeito"
                .into())
        );
        let both =
            fix_arguments(&call("titulo", &[("texto", "Olá"), ("fundo", "azul"), ("fundoo", "verde")]));
        assert!(both.is_err(), "the right one already came: the slip is refused, not swapped in");
        assert!(fix_arguments(&call("pronto", &[("qualquer", "coisa")])).is_ok());
    }

    #[test]
    fn every_local_tool_but_pronto_lists_its_arguments() {
        for tool in LOCAL_TOOLS.iter().filter(|t| t.name != "pronto") {
            for argument in arguments_of(tool.name) {
                assert!(tool.description.contains(argument), "{} does not mention {argument}", tool.name);
            }
        }
    }
}
