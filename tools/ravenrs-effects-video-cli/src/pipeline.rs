//! From a request to a video that was looked at: the agent edits the project, the CLI renders
//! it, draws a contact sheet and checks the file (`check_video`). A video is said ready only
//! after that check, and a request that did not finish leaves no video behind.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use crate::agent::{Agent, AgentError, Cancel, Outcome, Progress, Project};
use crate::engine::{self, EngineError, Session};
use crate::video::{self, VideoFacts};

/// What a video request asks.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoRequest {
    /// What the person asked, in their words.
    pub brief: String,
    /// The MP4 to write; the project, the contact sheet and the Lottie go beside it.
    pub out: PathBuf,
    /// Width and height.
    pub size: (u32, u32),
    /// Frames per second.
    pub fps: u32,
    /// How long, in seconds.
    pub seconds: f64,
    /// Also export the composition as Lottie JSON.
    pub lottie: bool,
}

/// What a request made.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Made {
    /// The MP4.
    pub video: PathBuf,
    /// The project.
    pub project: PathBuf,
    /// The contact sheet of the video.
    pub sheet: PathBuf,
    /// The Lottie JSON, when asked.
    pub lottie: Option<PathBuf>,
    /// What the export to Lottie warned and what `ravenrs-lottie` does not draw.
    pub lottie_warnings: Vec<String>,
    /// What the video holds, read from the file.
    pub facts: VideoFacts,
    /// The agent's steps and cost.
    pub outcome: Outcome,
}

/// The files beside `out`: the project, the contact sheet and the Lottie.
pub fn files_of(out: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let stem = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "video".into());
    let folder = out.parent().unwrap_or(Path::new("."));
    (out.with_extension("ecproj"), folder.join(format!("{stem}.frames.png")), out.with_extension("json"))
}

/// The active composition of the open project, or its first.
fn active_comp(session: &mut Session) -> Result<Option<String>, EngineError> {
    let doc = session.call("doc_inspect", json!({}))?.ok()?.json();
    let named = |v: &Value| v["name"].as_str().map(str::to_owned).or_else(|| v.as_str().map(str::to_owned));
    if let Some(name) = doc.get("activeComp").and_then(named) {
        return Ok(Some(name));
    }
    let project = session.call("get_project", json!({}))?.ok()?.json();
    Ok(project["items"].as_array().into_iter().flatten().find(|i| i["type"] == "Composition").and_then(named))
}

/// Makes the video of `request` with `agent`: it edits the project, then this renders and checks.
pub fn make_video(
    agent: &mut Agent,
    engine_program: &Path,
    workdir: &Path,
    request: &VideoRequest,
    cancel: &Cancel,
    watch: &mut dyn FnMut(&Progress),
) -> Result<Made, AgentError> {
    let (project_file, sheet, lottie) = files_of(&request.out);
    let text = format!(
        "{}\nO vídeo é {}x{} a {} fps e dura {} s.",
        request.brief, request.size.0, request.size.1, request.fps, request.seconds
    );
    if let Some(folder) = request.out.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|e| AgentError::Failed(format!("{}: {e}", folder.display())))?;
    }
    let project = Project::new(workdir, &project_file);
    let (width, height) = request.size;
    let outcome = agent
        .canvas_for(width, height, request.fps, request.seconds)
        .prompt_watching(&text, &project, cancel, watch)?;
    let finish = || -> Result<Made, EngineError> {
        let mut session = Session::start(engine_program, workdir, false)?;
        session.open(&project_file)?;
        let comp = active_comp(&mut session)?;
        session.render_mp4(comp.as_deref(), &request.out)?;
        let mut lottie_warnings = Vec::new();
        let lottie = if request.lottie {
            let reply = session.command("file.exportLottie", json!({ "path": lottie, "comp": comp }))?;
            lottie_warnings.extend(
                reply["warnings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|w| w.as_str().map_or_else(|| w.to_string(), str::to_owned)),
            );
            let bytes = std::fs::read(&lottie).map_err(|e| EngineError::Tool(e.to_string()))?;
            match ravenrs_lottie::Animation::from_json(&bytes) {
                Ok(animation) => lottie_warnings
                    .extend(animation.unsupported().into_iter().map(|u| format!("ravenrs-lottie: {u}"))),
                Err(e) => lottie_warnings.push(format!("ravenrs-lottie não abriu o arquivo: {e}")),
            }
            Some(lottie)
        } else {
            None
        };
        drop(session);
        let facts = check_video(engine_program, workdir, &request.out, &sheet).map_err(EngineError::Tool)?.0;
        Ok(Made {
            video: request.out.clone(),
            project: project_file.clone(),
            sheet: sheet.clone(),
            lottie,
            lottie_warnings,
            facts,
            outcome: outcome.clone(),
        })
    };
    finish().map_err(|e| {
        // No half video stays behind.
        let _ = std::fs::remove_file(&request.out);
        AgentError::Engine(e.to_string())
    })
}

/// Looks at a video file: its facts read from the MP4 and a contact sheet of eight moments drawn
/// from the file itself (imported into a session of its own), written to `sheet`.
pub fn check_video(
    engine_program: &Path,
    workdir: &Path,
    path: &Path,
    sheet: &Path,
) -> Result<(VideoFacts, Value), String> {
    if !engine::inside(workdir, path) || !engine::inside(workdir, sheet) {
        return Err(format!("{} está fora da pasta de trabalho {}", path.display(), workdir.display()));
    }
    let facts = video::probe(path)?;
    let mut session = Session::start(engine_program, workdir, false).map_err(|e| e.to_string())?;
    let imported = session
        .command("file.import", json!({ "paths": [path], "newComp": true }))
        .map_err(|e| e.to_string())?;
    let layout = session
        .contact_sheet(&video::sheet_times(facts.seconds, 8), sheet, 320)
        .map_err(|e| format!("folha de contato: {e} ({imported})"))?;
    Ok((facts, layout))
}
