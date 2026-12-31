//! `ravenrs-effects-video-cli`: videos from a prompt with the EffectCraft engine, an MCP server
//! for any assistant, and the vintage slide projector. See the README.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ravenrs_effects_video_cli::agent::{self, Agent, AgentError, Brain, Cancel, Progress};
use ravenrs_effects_video_cli::engine::{self, Advance, Engine, Session, Start, Watch};
use ravenrs_effects_video_cli::pipeline::{self, VideoRequest};
use ravenrs_effects_video_cli::projector::{self, Format, Options, Order, Style, Wall};
use ravenrs_effects_video_cli::quality::{Limits, Quality};
use ravenrs_effects_video_cli::server::{Server, ServerOptions};
use ravenrs_effects_video_cli::{storyboard, video};

mod versao;

const USAGE: &str = "uso: ravenrs-effects-video-cli <comando>
  prompt \"<texto>\" --out video.mp4 [--size 1280x720] [--fps 30] [--duration 5] [--lottie]
         [--engine local|claude] [--model M] [--max-turns 40] [--budget-usd 1] [--workdir DIR]
         [--window]
  mcp [--workdir DIR] [--project P.ecproj] [--autosave] [--allow-scripts] [--window] [--gpu]
  projector <pasta> --out galeria.mp4 [--style quente|desbotado|prata] [--seconds 5]
         [--order nome|data|aleatória] [--format 16:9|9:16|4:5|1:1] [--burn-last] [--music trilha.mp3]
         [--captions legendas.csv] [--lens] [--dust] [--no-grain] [--wall escuro|parede|tela|sala-3d] [--gpu]
         [--window] [--workdir DIR]
  projector --template modelo.ecproj [--style …] [--seconds 5] [--format …] [--burn-last] [--lens] [--dust] [--no-grain] [--wall …]
  storyboard <cenas.json> --out video.mp4 [--workdir DIR] [--window]
  render <projeto.ecproj> --out x.mp4 [--gpu]
  frames <projeto.ecproj> --times 0,1,2 --out folha.png
  check <video.mp4> [--flashes 3] [--lufs -15..-13] [--peak -1] [--still 1.5] [--sub-bass 45] [--silent] [--json]
  doctor
  --versao | --self-test";

/// The arguments after the command: the words, and `--name value` or `--flag`.
struct Args {
    words: Vec<String>,
    named: Vec<(String, Option<String>)>,
}

/// The flags that take no value.
const FLAGS: &[&str] = &[
    "--lottie",
    "--burn-last",
    "--autosave",
    "--allow-scripts",
    "--json",
    "--lens",
    "--dust",
    "--no-grain",
    "--gpu",
    "--window",
    "--silent",
];

impl Args {
    fn parse(list: &[String]) -> Self {
        let (mut words, mut named) = (Vec::new(), Vec::new());
        let mut i = 0;
        while i < list.len() {
            let arg = &list[i];
            if arg.starts_with("--") {
                if FLAGS.contains(&arg.as_str()) {
                    named.push((arg.clone(), None));
                } else {
                    named.push((arg.clone(), list.get(i + 1).cloned()));
                    i += 1;
                }
            } else {
                words.push(arg.clone());
            }
            i += 1;
        }
        Self { words, named }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.named.iter().rev().find(|(n, _)| n == name).and_then(|(_, v)| v.as_deref())
    }

    fn has(&self, name: &str) -> bool {
        self.named.iter().any(|(n, _)| n == name)
    }

    fn number<T: std::str::FromStr>(&self, name: &str, default: T) -> Result<T, String> {
        match self.get(name) {
            Some(text) => {
                text.replace(',', ".").parse().map_err(|_| format!("{name}: número inválido ({text})"))
            }
            None => Ok(default),
        }
    }
}

/// How a command ended: 0 fine, 1 failed, 2 refused before running (something missing).
enum Failure {
    Failed(String),
    Refused(String),
}

fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    }
}

fn engine_program() -> Result<Engine, Failure> {
    engine::engine().map_err(|missing| Failure::Refused(missing.to_string()))
}

/// Where the embedded engine renders with `--gpu`: the adapter, or why it fell back to the CPU.
fn say_gpu(session: &Session, asked: bool) {
    if !asked || !session.is_embedded() {
        return;
    }
    match (&session.gpu().adapter, &session.gpu().note) {
        (Some(adapter), _) => eprintln!("▶ GPU: {adapter}"),
        (None, Some(why)) => eprintln!("aviso: {why}"),
        (None, None) => {}
    }
}

/// How many frames the GPU rendered, after a render with `--gpu` on the embedded engine.
fn say_gpu_frames(session: &Session, asked: bool) {
    if asked && session.is_embedded() && session.gpu().adapter.is_some() {
        eprintln!("  {} quadros renderizados na GPU", session.gpu().frames());
    }
}

/// The working folder: `--workdir`, or the folder of `out`.
fn workdir(args: &Args, out: &Path) -> PathBuf {
    args.get("--workdir")
        .map_or_else(|| out.parent().map(Path::to_path_buf).unwrap_or_default(), |d| absolute(Path::new(d)))
}

/// What the default ruler would refuse in a video a command has just made, as warnings: a piece
/// may be silent or still on purpose, and `check` is where the ruler refuses.
fn warn_quality(quality: &Quality) {
    for verdict in quality.failed() {
        eprintln!("aviso: {}", verdict.said);
    }
}

/// [`warn_quality`] of the video file `out`, measured now.
fn warn_quality_of(dir: &Path, out: &Path) {
    match pipeline::judge_video(dir, out, &Limits::default()) {
        Ok(quality) => warn_quality(&quality),
        Err(why) => eprintln!("aviso: o vídeo não foi medido: {why}"),
    }
}

fn print_progress(progress: &Progress) {
    match progress {
        Progress::Started { brain } => println!("▶ motor: {brain}"),
        Progress::Step(step) => {
            let mark = match step.ok {
                Some(true) => "✓",
                Some(false) => "✗",
                None => "·",
            };
            println!("  turno {:>2} {mark} {} {}", step.turn, step.tool, step.detail);
            if step.ok == Some(false) {
                println!("           {}", step.answer);
            }
        }
        Progress::Said { text } => {
            if !text.trim().is_empty() {
                println!("  » {}", text.trim());
            }
        }
        Progress::Finished { cost_usd } => match cost_usd {
            Some(cost) => println!("■ custo: US$ {cost:.4}"),
            None => println!("■ custo: desconhecido"),
        },
    }
}

fn prompt(args: &Args) -> Result<(), Failure> {
    let brief = args
        .words
        .first()
        .ok_or_else(|| Failure::Failed(format!("falta o texto do pedido\n{USAGE}")))?
        .clone();
    let out = absolute(Path::new(args.get("--out").unwrap_or("video.mp4")));
    let (width, height) = match args.get("--size") {
        Some(size) => {
            let (w, h) = size
                .split_once('x')
                .ok_or_else(|| Failure::Failed(format!("--size: LARGURAxALTURA ({size})")))?;
            (
                w.parse().map_err(|_| Failure::Failed("--size".into()))?,
                h.parse().map_err(|_| Failure::Failed("--size".into()))?,
            )
        }
        None => (1280, 720),
    };
    let request = VideoRequest {
        brief: brief.clone(),
        out: out.clone(),
        size: (width, height),
        fps: args.number("--fps", 30).map_err(Failure::Failed)?,
        // `--duration` wins; otherwise the length the brief asks for, else 5 s.
        seconds: match args.get("--duration") {
            Some(_) => args.number("--duration", 5.0).map_err(Failure::Failed)?,
            None => pipeline::seconds_in(&brief).unwrap_or(5.0),
        },
        lottie: args.has("--lottie"),
    };
    let engine = engine_program()?;
    let brain = match args.get("--engine").unwrap_or("local") {
        "local" => Brain::Local { model: args.get("--model").map(str::to_owned) },
        "claude" => Brain::Claude {
            program: None,
            model: Some(args.get("--model").unwrap_or("sonnet").to_owned()),
            budget_usd: Some(args.number("--budget-usd", 1.0).map_err(Failure::Failed)?),
            env: Vec::new(),
        },
        other => return Err(Failure::Failed(format!("--engine: local ou claude ({other})"))),
    };
    let dir = workdir(args, &out);
    let mut agent = Agent::new(brain)
        .engine(engine.clone())
        .window(args.has("--window"))
        .max_turns(args.number("--max-turns", 40).map_err(Failure::Failed)?);
    let made = pipeline::make_video(&mut agent, &engine, &dir, &request, &Cancel::new(), &mut print_progress)
        .map_err(|e| match e {
            AgentError::EngineMissing(_)
            | AgentError::ClaudeMissing
            | AgentError::ClaudeNotLoggedIn
            | AgentError::NoLocalModel { .. } => Failure::Refused(e.to_string()),
            other => Failure::Failed(other.to_string()),
        })?;
    println!(
        "✓ conferido: {:.2} s, {}x{}, {:.2} fps, {} quadros, som: {}",
        made.facts.seconds,
        made.facts.width,
        made.facts.height,
        made.facts.fps,
        made.facts.frames,
        if made.facts.audio { "sim" } else { "não" }
    );
    warn_quality(&made.quality);
    println!(
        "gravados:\n  {}\n  {}\n  {}",
        made.video.display(),
        made.project.display(),
        made.sheet.display()
    );
    if let Some(lottie) = &made.lottie {
        println!("  {}", lottie.display());
        for warning in &made.lottie_warnings {
            println!("  aviso do Lottie: {warning}");
        }
    }
    Ok(())
}

fn mcp(args: &Args) -> Result<(), Failure> {
    let dir = absolute(Path::new(args.get("--workdir").unwrap_or(".")));
    let options = ServerOptions {
        engine: engine_program()?,
        workdir: dir,
        project: args.get("--project").map(|p| absolute(Path::new(p))),
        autosave: args.has("--autosave"),
        allow_scripts: args.has("--allow-scripts"),
        window: args.has("--window"),
        gpu: args.has("--gpu"),
    };
    let mut server = Server::start(options).map_err(|e| Failure::Failed(e.to_string()))?;
    server
        .serve(std::io::BufReader::new(std::io::stdin()), std::io::stdout())
        .map_err(|e| Failure::Failed(e.to_string()))
}

fn projector_cmd(args: &Args) -> Result<(), Failure> {
    if let Some(template) = args.get("--template") {
        return projector_template(args, &absolute(Path::new(template)));
    }
    let folder = absolute(Path::new(
        args.words.first().ok_or_else(|| Failure::Failed(format!("falta a pasta de fotos\n{USAGE}")))?,
    ));
    let out = absolute(Path::new(args.get("--out").unwrap_or("galeria.mp4")));
    let mut options = Options::new(&folder);
    let bad = |what: &str| Failure::Failed(what.to_owned());
    if let Some(style) = args.get("--style") {
        options.style = Style::parse(style).ok_or_else(|| bad("--style: quente, desbotado ou prata"))?;
    }
    if let Some(order) = args.get("--order") {
        options.order = Order::parse(order).ok_or_else(|| bad("--order: nome, data ou aleatória"))?;
    }
    if let Some(format) = args.get("--format") {
        options.format = Format::parse(format).ok_or_else(|| bad("--format: 16:9, 9:16, 4:5 ou 1:1"))?;
    }
    options.seconds = args.number("--seconds", 5.0).map_err(Failure::Failed)?;
    options.burn_last = args.has("--burn-last");
    options.music = args.get("--music").map(|m| absolute(Path::new(m)));
    options.captions = args.get("--captions").map(|c| absolute(Path::new(c)));
    options.lens = args.has("--lens");
    options.dust = args.has("--dust");
    options.grain = !args.has("--no-grain");
    if let Some(wall) = args.get("--wall") {
        options.wall = Wall::parse(wall).ok_or_else(|| bad("--wall: escuro, parede, tela ou sala-3d"))?;
    }
    // The engine reads the photos and writes the video: the folder holds both.
    let dir = args.get("--workdir").map_or_else(|| common_folder(&folder, &out), |d| absolute(Path::new(d)));
    let engine = engine_program()?;
    let start = Start { gpu: args.has("--gpu"), window: args.has("--window"), ..Start::default() };
    let mut session =
        Session::start_with(&engine, &dir, start).map_err(|e| Failure::Failed(e.to_string()))?;
    say_gpu(&session, start.gpu);
    let started = std::time::Instant::now();
    let (mut never, mut show) = (|| false, show_advance);
    let watch = &mut Watch { cancelled: &mut never, advance: &mut show };
    let gallery =
        projector::make_watching(&mut session, &options, &out, Some(watch)).map_err(Failure::Failed)?;
    eprintln!();
    say_gpu_frames(&session, start.gpu);
    drop(session);
    let facts = video::probe(&out).map_err(Failure::Failed)?;
    let (_, sheet, _) = pipeline::files_of(&out);
    let sheet_note = match pipeline::check_video(&engine, &dir, &out, &sheet) {
        Ok(_) => sheet.display().to_string(),
        Err(why) => format!("(sem folha de contato: {why})"),
    };
    println!(
        "✓ {} slides, {:.2} s, {}x{}, {:.0} fps, som: {}, em {:.1} s\n  {}\n  {}\n  {}",
        gallery.slides.len(),
        facts.seconds,
        facts.width,
        facts.height,
        facts.fps,
        if facts.audio { "sim" } else { "não" },
        started.elapsed().as_secs_f64(),
        out.display(),
        out.with_extension("ecproj").display(),
        sheet_note
    );
    warn_quality_of(&dir, &out);
    Ok(())
}

/// `projector --template modelo.ecproj`: the gallery with placeholders instead of photos, to open
/// in EffectCraft and replace ([`projector::save_template`]).
fn projector_template(args: &Args, out: &Path) -> Result<(), Failure> {
    let mut options = Options::new(PathBuf::new());
    if let Some(style) = args.get("--style") {
        options.style = Style::parse(style)
            .ok_or_else(|| Failure::Failed("--style: quente, desbotado ou prata".into()))?;
    }
    if let Some(format) = args.get("--format") {
        options.format = Format::parse(format)
            .ok_or_else(|| Failure::Failed("--format: 16:9, 9:16, 4:5 ou 1:1".into()))?;
    }
    options.seconds = args.number("--seconds", 5.0).map_err(Failure::Failed)?;
    options.burn_last = args.has("--burn-last");
    options.lens = args.has("--lens");
    options.dust = args.has("--dust");
    options.grain = !args.has("--no-grain");
    if let Some(wall) = args.get("--wall") {
        options.wall = Wall::parse(wall)
            .ok_or_else(|| Failure::Failed("--wall: escuro, parede, tela ou sala-3d".into()))?;
    }
    let dir = args
        .get("--workdir")
        .map_or_else(|| out.parent().map(Path::to_path_buf).unwrap_or_default(), |d| absolute(Path::new(d)));
    let mut session = Session::start_with(
        &engine_program()?,
        &dir,
        Start { window: args.has("--window"), ..Start::default() },
    )
    .map_err(|e| Failure::Failed(e.to_string()))?;
    projector::save_template(&mut session, &options, out).map_err(Failure::Failed)?;
    println!("✓ modelo com {} slides para trocar: {}", projector::TEMPLATE_SLIDES, out.display());
    Ok(())
}

/// Shows the render's progress on one line of stderr (Ctrl-C ends the program, and the engine
/// with it).
fn show_advance(advance: &Advance) {
    let percent = advance.fraction().map_or(String::new(), |f| format!("{:3.0}% ", f * 100.0));
    eprint!("\r  {percent}{}\x1b[K", advance.message);
}

/// The deepest folder that holds both paths.
fn common_folder(a: &Path, b: &Path) -> PathBuf {
    let b = b.parent().unwrap_or(b);
    let mut common = PathBuf::new();
    for (x, y) in a.components().zip(b.components()) {
        if x != y {
            break;
        }
        common.push(x);
    }
    common
}

fn render(args: &Args) -> Result<(), Failure> {
    let project = absolute(Path::new(args.words.first().ok_or_else(|| Failure::Failed(USAGE.into()))?));
    let out = absolute(Path::new(args.get("--out").ok_or_else(|| Failure::Failed("falta --out".into()))?));
    let dir = args.get("--workdir").map_or_else(|| common_folder(&project, &out), |d| absolute(Path::new(d)));
    let engine = engine_program()?;
    let start = Start { gpu: args.has("--gpu"), ..Start::default() };
    let mut session =
        Session::start_with(&engine, &dir, start).map_err(|e| Failure::Failed(e.to_string()))?;
    say_gpu(&session, start.gpu);
    session.open(&project).map_err(|e| Failure::Failed(e.to_string()))?;
    let (mut never, mut show) = (|| false, show_advance);
    let watch = &mut Watch { cancelled: &mut never, advance: &mut show };
    session.render_mp4_watching(None, &out, Some(watch)).map_err(|e| Failure::Failed(e.to_string()))?;
    eprintln!();
    say_gpu_frames(&session, start.gpu);
    let facts = video::probe(&out).map_err(Failure::Failed)?;
    println!(
        "✓ {}: {:.2} s, {}x{}, {:.2} fps",
        out.display(),
        facts.seconds,
        facts.width,
        facts.height,
        facts.fps
    );
    Ok(())
}

/// `storyboard cenas.json --out video.mp4`: the scenes of the file ([`storyboard::from_json`],
/// photos relative to the file's folder), built, saved next to the video, rendered and checked.
fn storyboard_cmd(args: &Args) -> Result<(), Failure> {
    let file = absolute(Path::new(
        args.words.first().ok_or_else(|| Failure::Failed(format!("falta o arquivo das cenas\n{USAGE}")))?,
    ));
    let out = absolute(Path::new(args.get("--out").unwrap_or("storyboard.mp4")));
    let text =
        std::fs::read_to_string(&file).map_err(|e| Failure::Failed(format!("{}: {e}", file.display())))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| Failure::Failed(format!("{}: {e}", file.display())))?;
    let base = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let board = storyboard::from_json(&value, &|p| Ok(base.join(p))).map_err(Failure::Failed)?;
    let dir = args.get("--workdir").map_or_else(|| common_folder(&base, &out), |d| absolute(Path::new(d)));
    let engine = engine_program()?;
    let start = Start { window: args.has("--window"), ..Start::default() };
    let mut session =
        Session::start_with(&engine, &dir, start).map_err(|e| Failure::Failed(e.to_string()))?;
    let failed = |e: engine::EngineError| Failure::Failed(e.to_string());
    let made = storyboard::build(&mut session, &board).map_err(failed)?;
    if let Some(folder) = out.parent() {
        std::fs::create_dir_all(folder).map_err(|e| Failure::Failed(e.to_string()))?;
    }
    session.save(&out.with_extension("ecproj")).map_err(failed)?;
    let (mut never, mut show) = (|| false, show_advance);
    let watch = &mut Watch { cancelled: &mut never, advance: &mut show };
    session.render_mp4_watching(Some(storyboard::COMP), &out, Some(watch)).map_err(failed)?;
    eprintln!();
    drop(session);
    let (_, sheet, _) = pipeline::files_of(&out);
    let (facts, _) = pipeline::check_video(&engine, &dir, &out, &sheet).map_err(Failure::Failed)?;
    println!(
        "✓ {} cenas, {:.2} s, {}x{}, {:.0} fps\n  {}\n  {}\n  {}",
        made["scenes"],
        facts.seconds,
        facts.width,
        facts.height,
        facts.fps,
        out.display(),
        out.with_extension("ecproj").display(),
        sheet.display()
    );
    warn_quality_of(&dir, &out);
    Ok(())
}

fn frames(args: &Args) -> Result<(), Failure> {
    let project = absolute(Path::new(args.words.first().ok_or_else(|| Failure::Failed(USAGE.into()))?));
    let out = absolute(Path::new(args.get("--out").ok_or_else(|| Failure::Failed("falta --out".into()))?));
    let times: Vec<f64> = args
        .get("--times")
        .unwrap_or("0")
        .split(',')
        .map(|t| t.trim().parse().map_err(|_| Failure::Failed(format!("--times: {t}"))))
        .collect::<Result<_, _>>()?;
    let dir = args.get("--workdir").map_or_else(|| common_folder(&project, &out), |d| absolute(Path::new(d)));
    let mut session =
        Session::start(&engine_program()?, &dir, false).map_err(|e| Failure::Failed(e.to_string()))?;
    session.open(&project).map_err(|e| Failure::Failed(e.to_string()))?;
    session.contact_sheet(&times, &out, 480).map_err(|e| Failure::Failed(e.to_string()))?;
    println!("✓ {}", out.display());
    Ok(())
}

/// `check`: the facts of the file, its contact sheet and each measure against the ruler; the
/// command fails when one is refused.
fn check(args: &Args) -> Result<(), Failure> {
    let path = absolute(Path::new(args.words.first().ok_or_else(|| Failure::Failed(USAGE.into()))?));
    let limits =
        Limits::read(&|name| args.get(&format!("--{name}")).map(str::to_owned), args.has("--silent"))
            .map_err(Failure::Failed)?;
    let (_, sheet, _) = pipeline::files_of(&path);
    let dir = args
        .get("--workdir")
        .map_or_else(|| path.parent().map(Path::to_path_buf).unwrap_or_default(), |d| absolute(Path::new(d)));
    let (facts, _) =
        pipeline::check_video(&engine_program()?, &dir, &path, &sheet).map_err(Failure::Failed)?;
    let quality = pipeline::judge_video(&dir, &path, &limits).map_err(Failure::Failed)?;
    if args.has("--json") {
        let all = serde_json::json!({ "facts": facts, "quality": quality, "sheet": sheet });
        println!("{}", serde_json::to_string_pretty(&all).unwrap_or_default());
    } else {
        println!("{}", serde_json::to_string_pretty(&facts).unwrap_or_default());
        for line in quality.lines() {
            println!("{line}");
        }
        println!("  {}", sheet.display());
    }
    if quality.ok {
        return Ok(());
    }
    let names: Vec<&str> = quality.failed().iter().map(|v| v.name).collect();
    Err(Failure::Failed(format!("o vídeo reprovou em: {}", names.join(", "))))
}

fn doctor() -> Result<(), Failure> {
    let mut missing = None;
    match engine::engine() {
        Ok(engine) => match engine::info(&engine) {
            Ok(info) if engine == Engine::Embedded => println!(
                "✓ motor embutido, ravenrs-effects {} (EffectCraft {}): {} comandos, {} efeitos",
                info.version,
                ravenrs_effects::UPSTREAM_VERSION,
                info.commands,
                info.effects
            ),
            Ok(info) => println!(
                "✓ effectcraft-cli {} ({} comandos, {} efeitos): {engine}",
                info.version, info.commands, info.effects
            ),
            Err(why) => println!("✗ {engine} não respondeu: {why}"),
        },
        Err(not_found) => {
            println!(
                "✗ {ENGINE_VAR_NAME} aponta para um programa que não existe:\n{not_found}",
                ENGINE_VAR_NAME = engine::ENGINE_VAR
            );
            missing = Some(format!("o programa de {} não foi encontrado", engine::ENGINE_VAR));
        }
    }
    // The open window (--window) is the EffectCraft app's, through its effectcraft-cli.
    match engine::locate() {
        Ok(program) => println!("✓ janela aberta (--window): {}", program.display()),
        Err(_) => {
            println!("· janela aberta (--window): effectcraft-cli não instalado; o resto não precisa dele")
        }
    }
    let claude = Path::new("claude");
    match ravenrs_process::resolve("claude") {
        Some(path) if agent::claude_logged_in(claude, &[]) => {
            println!("✓ claude logado: {} (--engine claude)", path.display())
        }
        Some(path) => println!("· claude instalado mas não logado: {} (claude auth login)", path.display()),
        None => println!("· claude não instalado (só para --engine claude)"),
    }
    let models = agent::installed_local_models();
    if models.is_empty() {
        println!(
            "· nenhum modelo local em {} (o --engine local, padrão, precisa de um)",
            agent::models_folder().display()
        );
    } else {
        let ids: Vec<&str> = models.iter().map(|m| m.id).collect();
        println!("✓ modelos locais em {}: {}", agent::models_folder().display(), ids.join(", "));
    }
    match missing {
        Some(why) => Err(Failure::Refused(why)),
        None => Ok(()),
    }
}

/// Checks, with no window and no network, that the pieces that need no engine work.
fn self_test() -> Result<String, String> {
    let clacks = [0.0, 1.25];
    let sound = ravenrs_effects_video_cli::sound::projector_sound(2.5, &clacks, true);
    for at in clacks {
        let peak = ravenrs_effects_video_cli::sound::loudest_between(
            &sound,
            ravenrs_effects_video_cli::sound::RATE,
            at,
            at + 0.2,
        );
        if (peak - at).abs() > 0.01 {
            return Err(format!("o clack de {at} s ficou em {peak} s"));
        }
    }
    let rules = ravenrs_ai::tool_rules("teste", agent::LOCAL_TOOLS);
    if !rules.contains("estilo") {
        return Err("as ferramentas do modelo local sumiram".into());
    }
    let engine = match engine::engine() {
        Ok(engine) => engine.to_string(),
        Err(not_found) => format!("motor não encontrado: {not_found}"),
    };
    Ok(format!("Autoteste: som do projetor e ferramentas do modelo local ok; {engine}"))
}

fn main() -> ExitCode {
    let list: Vec<String> = std::env::args().skip(1).collect();
    if list.iter().any(|a| a == "--versao") {
        println!("{}", versao::VERSION);
        return ExitCode::SUCCESS;
    }
    if list.iter().any(|a| a == "--self-test") {
        return match self_test() {
            Ok(said) => {
                println!("{said}");
                ExitCode::SUCCESS
            }
            Err(why) => {
                eprintln!("o autoteste falhou: {why}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(command) = list.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(1);
    };
    let args = Args::parse(&list[1..]);
    let result = match command.as_str() {
        "prompt" => prompt(&args),
        "mcp" => mcp(&args),
        "projector" => projector_cmd(&args),
        "render" => render(&args),
        "storyboard" => storyboard_cmd(&args),
        "frames" => frames(&args),
        "check" => check(&args),
        "doctor" => doctor(),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(Failure::Failed(format!("comando desconhecido: {other}\n{USAGE}"))),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Failed(why)) => {
            eprintln!("✗ {why}");
            ExitCode::from(1)
        }
        Err(Failure::Refused(why)) => {
            eprintln!("✗ {why}");
            ExitCode::from(2)
        }
    }
}
