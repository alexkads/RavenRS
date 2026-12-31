//! What `ravenrs-effects-video-cli` promises (#1277), proved with no network and no cost: the
//! projector (the same video twice, the clack on each change, the dark between slides, the focus,
//! the light, a photo standing up), the agent of the library (steps in order, cancelling and
//! too many turns leave the project as it was), the MCP server (every command of the engine,
//! the prompts, the resources, a path outside the folder refused) and the Claude brain through a
//! fake CLI that calls the real server. They run on the engine embedded in the crate (#1283);
//! the ones that compare it with the `effectcraft-cli` of the fork, or drive the open window,
//! say so and pass when that program is not on the computer; the one with the real Claude runs
//! only when asked (`RAVENRS_EFFECTS_CLAUDE=1`) and logged in.
//! The ruler of the finished video (#1441) is in `quality.rs`.
#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests fail loudly")]

use std::path::{Path, PathBuf};
use std::process::Command;

use image::{GrayImage, Rgb, RgbImage};
use ravenrs_effects_video_cli::agent::{
    Agent, AgentError, Brain, Cancel, Model, Progress, Project, Recorded,
};
use ravenrs_effects_video_cli::engine::{self, Engine, Session, Start};
use ravenrs_effects_video_cli::pipeline::{self, VideoRequest};
use ravenrs_effects_video_cli::projector::{self, DARK, Options, Style};
use ravenrs_effects_video_cli::server::{SCRIPTS_OFF, Server, ServerOptions};
use ravenrs_effects_video_cli::{sound, video};
use serde_json::{Value, json};

mod quality;

const CLI: &str = env!("CARGO_BIN_EXE_ravenrs-effects-video-cli");
const FAKE_CLAUDE: &str = env!("CARGO_BIN_EXE_ravenrs-effects-fake-claude");

/// The engine: the embedded one, or the program `RAVENRS_EFFECTCRAFT_CLI` names. `None`, with
/// the reason printed, only when that variable names a program that is not there.
fn engine_or_skip(test: &str) -> Option<Engine> {
    match engine::engine() {
        Ok(engine) => Some(engine),
        Err(missing) => {
            eprintln!(
                "{test}: pulado, {} aponta para um programa que não existe ({missing})",
                engine::ENGINE_VAR
            );
            None
        }
    }
}

/// A new empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ravenrs-effects-tests-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// A photo with detail everywhere (so focus can be measured), of `seed`'s colours.
fn photo(width: u32, height: u32, seed: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        let check = ((x / 12) + (y / 12)) % 2 == 0;
        let base = [
            (seed * 70 + x / 4) % 200 + 40,
            (seed * 40 + y / 3) % 200 + 40,
            (seed * 90 + (x + y) / 6) % 200 + 40,
        ];
        let v = |c: u32| if check { c as u8 } else { (c / 3) as u8 };
        Rgb([v(base[0]), v(base[1]), v(base[2])])
    })
}

/// A JPEG whose EXIF says to turn it 90° clockwise (orientation 6), as a phone held upright
/// writes it.
fn jpeg_turned(path: &Path, stored: &RgbImage) {
    let mut bytes = Vec::new();
    stored.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Jpeg).unwrap();
    let tiff: [u8; 26] =
        [b'I', b'I', 0x2A, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0];
    let mut app1 = vec![0xFF, 0xE1, 0, 34];
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&tiff);
    bytes.splice(2..2, app1);
    std::fs::write(path, bytes).unwrap();
}

/// The folder of photos of the projector's tests: four, the second standing up by its EXIF.
fn photos(dir: &Path) -> PathBuf {
    let photos = dir.join("fotos");
    std::fs::create_dir_all(&photos).unwrap();
    photo(900, 600, 1).save(photos.join("01.jpg")).unwrap();
    jpeg_turned(&photos.join("02.jpg"), &photo(900, 600, 2));
    photo(900, 600, 3).save(photos.join("03.png")).unwrap();
    photo(600, 900, 4).save(photos.join("04.jpg")).unwrap();
    photos
}

/// The mean brightness of a frame, from 0 to 1.
fn brightness(gray: &GrayImage) -> f64 {
    gray.pixels().map(|p| f64::from(p.0[0])).sum::<f64>() / (gray.len() as f64 * 255.0)
}

/// How sharp a frame is: the variance of its Laplacian, over the part that is not black.
fn sharpness(gray: &GrayImage) -> f64 {
    let (w, h) = gray.dimensions();
    let at = |x: u32, y: u32| f64::from(gray.get_pixel(x, y).0[0]);
    let mut values = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            if at(x, y) < 20.0 {
                continue;
            }
            values.push(at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1) - 4.0 * at(x, y));
        }
    }
    let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
    values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len().max(1) as f64
}

/// The box of what is lit in a frame: left, top, right, bottom.
fn lit_box(gray: &GrayImage) -> (u32, u32, u32, u32) {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in gray.enumerate_pixels() {
        if p.0[0] > 40 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
    }
    (left, top, right, bottom)
}

fn frame(session: &mut Session, time: f64) -> GrayImage {
    let png = session.frame_png(time, 640).unwrap();
    image::load_from_memory(&png).unwrap().to_luma8()
}

/// A gallery of the four photos, 1 s a slide, built and saved in `dir` without rendering.
fn built(program: &Engine, dir: &Path) -> (projector::Gallery, Project) {
    let mut options = Options::new(photos(dir));
    options.seconds = 1.0;
    let mut session = Session::start(program, dir, false).unwrap();
    let gallery = projector::plan(&options, session.workdir()).unwrap();
    projector::build(&mut session, &gallery, &options).unwrap();
    let project = Project::new(session.workdir(), session.workdir().join("galeria.ecproj"));
    session.save(&project.file).unwrap();
    (gallery, project)
}

#[test]
fn the_projector_gives_one_slide_and_one_change_per_photo_and_the_same_video_twice() {
    let Some(program) = engine_or_skip("projector") else { return };
    let mut videos = Vec::new();
    for name in ["galeria", "de-novo"] {
        let dir = folder(name);
        let mut options = Options::new(photos(&dir));
        options.seconds = 1.0;
        let mut session = Session::start(&program, &dir, false).unwrap();
        let video = dir.join("saida").join("galeria.mp4");
        let gallery = projector::make(&mut session, &options, &video).unwrap();
        assert_eq!(gallery.slides.len(), 4);
        assert_eq!(projector::slide_layers(&mut session).unwrap().len(), 4, "one slide per photo");
        videos.push(video);
    }
    let facts = video::probe(&videos[0]).unwrap();
    let expected = 4.0 * (1.0 + DARK);
    assert_eq!((facts.width, facts.height), (1920, 1080));
    assert!((facts.seconds - expected).abs() <= 1.0 / 24.0, "{} s, expected {expected}", facts.seconds);
    assert_eq!(facts.frames, (expected * 24.0).round() as u64);
    assert!(facts.audio, "the clack and the fan are in it");
    // The same photos in another folder: the same video, byte for byte.
    assert!(
        std::fs::read(&videos[0]).unwrap() == std::fs::read(&videos[1]).unwrap(),
        "same input, same frames"
    );
}

#[test]
fn each_change_has_its_clack_and_dark_each_slide_focuses_flickers_and_stands_as_shot() {
    let Some(program) = engine_or_skip("galeria") else { return };
    let dir = folder("olhar");
    let (gallery, project) = built(&program, &dir);
    let mut session = opened_at(&program, &project);

    // The clack within a frame of each change; between two slides the empty gate lit by the lamp
    // (#1387): bright, warm and flat, with no photo in it.
    let (samples, rate) = sound::read_wav(&gallery.sound).unwrap();
    for slide in &gallery.slides {
        let peak = sound::loudest_between(&samples, rate, (slide.change - 0.2).max(0.0), slide.change + 0.2);
        assert!(
            (peak - slide.change).abs() < 1.0 / 24.0,
            "the clack of {} s peaks at {peak} s",
            slide.change
        );
        let lit = frame(&mut session, slide.enters + 0.6);
        assert!(brightness(&lit) > 0.04, "lit {} on the slide", brightness(&lit));
        if slide.change < 0.01 {
            continue;
        }
        let png = session.frame_png(slide.change + DARK / 2.0, 640).unwrap();
        let gate = image::load_from_memory(&png).unwrap();
        let (gray, rgb) = (gate.to_luma8(), gate.to_rgb8());
        let centre = rgb.get_pixel(rgb.width() / 2, rgb.height() / 2).0;
        assert!(
            brightness(&gray) > brightness(&lit) && centre[0] > centre[2],
            "the lamp between slides at {} s: {} (centre {centre:?}), the slide {}",
            slide.change,
            brightness(&gray),
            brightness(&lit)
        );
        assert!(sharpness(&gray) < sharpness(&lit), "no photo in the empty gate");
    }
    let comp = session.call("get_comp", json!({ "comp": projector::COMP })).unwrap().json();
    let sound_layer =
        comp["layers"].as_array().unwrap().iter().find(|l| l["name"] == "projetor.wav").unwrap();
    assert_eq!(sound_layer["in"].as_f64(), Some(0.0), "the sound starts with the video");

    // Out of focus as it comes in, sharp once settled.
    for slide in &gallery.slides {
        let soft = sharpness(&frame(&mut session, slide.enters + 0.05));
        let sharp = sharpness(&frame(&mut session, slide.enters + 0.6));
        assert!(soft < sharp, "{}: {soft} at 0.05 s, {sharp} at 0.6 s", slide.photo.display());
    }

    // The lamp flickers, within ±8%.
    let slide = &gallery.slides[0];
    let levels: Vec<f64> =
        (0..12).map(|i| brightness(&frame(&mut session, slide.enters + 0.4 + f64::from(i) / 24.0))).collect();
    let mean = levels.iter().sum::<f64>() / levels.len() as f64;
    let spread = levels.iter().map(|l| (l - mean).abs() / mean).fold(0.0, f64::max);
    assert!(spread > 0.002, "the lamp flickers: {levels:?}");
    assert!(spread <= 0.08, "within ±8%: {spread} ({levels:?})");

    // A photo held upright (EXIF 6) is projected upright, whole and unstretched.
    let upright = &gallery.slides[1];
    assert_eq!(upright.size.0 * 3, upright.size.1 * 2, "the proxy follows the EXIF: {:?}", upright.size);
    let picture = frame(&mut session, upright.enters + 0.6);
    let (left, top, right, bottom) = lit_box(&picture);
    let (w, h) = (f64::from(right - left + 1), f64::from(bottom - top + 1));
    assert!((w / h - 2.0 / 3.0).abs() < 0.04, "standing, 2:3: {w}x{h}");
    assert!(
        top > 0 && bottom < picture.height() - 1,
        "whole, not cut: {top}..{bottom} of {}",
        picture.height()
    );
}

#[test]
fn the_agent_makes_it_faded_and_burns_only_the_last_slide_without_redoing_the_rest() {
    let Some(program) = engine_or_skip("agente") else { return };
    let dir = folder("agente");
    let (_, project) = built(&program, &dir);
    let mut before = opened_at(&program, &project);
    let ids_before: Vec<Value> =
        projector::slide_layers(&mut before).unwrap().iter().map(|l| l["id"].clone()).collect();
    drop(before);

    let model = Recorded::new([
        r#"{"tool":"estilo","args":{"estilo":"desbotado"}}"#,
        r#"{"tool":"queimar","args":{"slide":"ultimo"}}"#,
        r#"{"tool":"pronto","args":{"resumo":"desbotado, e o último queima"}}"#,
    ]);
    let mut seen = Vec::new();
    let outcome = Agent::new(Brain::Model(Box::new(model)))
        .engine(program.clone())
        .prompt_watching("deixa desbotado e o último slide queima", &project, &Cancel::new(), &mut |p| {
            seen.push(p.clone())
        })
        .unwrap();
    let tools: Vec<&str> = outcome.steps.iter().map(|s| s.tool.as_str()).collect();
    assert_eq!(tools, ["estilo", "queimar", "pronto"], "the steps in order");
    assert!(outcome.steps.iter().all(|s| s.ok == Some(true)), "{:?}", outcome.steps);
    assert!(
        matches!(seen.first(), Some(Progress::Started { .. }))
            && matches!(seen.last(), Some(Progress::Finished { .. }))
    );

    let mut after = opened_at(&program, &project);
    assert_eq!(projector::current_style(&mut after).unwrap().unwrap().1, Some(Style::Desbotado));
    let layers = projector::slide_layers(&mut after).unwrap();
    let ids_after: Vec<Value> = layers.iter().map(|l| l["id"].clone()).collect();
    assert_eq!(ids_after, ids_before, "the slides are the same layers: nothing redone");
    for (i, layer) in layers.iter().enumerate() {
        let text = after.call("get_layer", json!({ "layer": layer["id"], "depth": 3 })).unwrap().text();
        assert_eq!(
            text.contains("Film Burn"),
            i == layers.len() - 1,
            "Film Burn only on the last slide ({i})"
        );
    }
}

/// A model that cancels the request while it answers its second turn.
struct CancelsOnSecondTurn {
    cancel: Cancel,
    turns: u32,
}

impl Model for CancelsOnSecondTurn {
    fn name(&self) -> String {
        "cancela".into()
    }

    fn next(&mut self, _system: &str, _conversation: &str) -> Result<String, String> {
        self.turns += 1;
        if self.turns == 2 {
            self.cancel.cancel();
        }
        Ok(r#"{"tool":"estilo","args":{"estilo":"prata"}}"#.into())
    }
}

#[test]
fn cancelling_or_running_out_of_turns_leaves_the_project_as_it_was() {
    let Some(program) = engine_or_skip("cancelar") else { return };
    let dir = folder("cancelar");
    let (_, project) = built(&program, &dir);
    let before = std::fs::read(&project.file).unwrap();

    let cancel = Cancel::new();
    let model = CancelsOnSecondTurn { cancel: cancel.clone(), turns: 0 };
    let result = Agent::new(Brain::Model(Box::new(model))).engine(program.clone()).prompt_watching(
        "deixa prata",
        &project,
        &cancel,
        &mut |_| {},
    );
    assert_eq!(result.err(), Some(AgentError::Cancelled));
    assert!(std::fs::read(&project.file).unwrap() == before, "cancelled: the project as it was");

    let endless = Recorded::new(std::iter::repeat_n(r#"{"tool":"estilo","args":{"estilo":"prata"}}"#, 5));
    let result = Agent::new(Brain::Model(Box::new(endless)))
        .engine(program.clone())
        .max_turns(2)
        .prompt("deixa prata", &project);
    match result {
        Err(AgentError::TooManyTurns { turns: 2, last: Some(step) }) => {
            assert_eq!(step.turn, 2, "it says where it stopped")
        }
        other => panic!("too many turns: {other:?}"),
    }
    assert!(std::fs::read(&project.file).unwrap() == before, "out of turns: the project as it was");
}

fn opened_at(program: &Engine, project: &Project) -> Session {
    let mut session = Session::start(program, &project.workdir, false).unwrap();
    session.open(&project.file).unwrap();
    session
}

fn rpc(server: &mut Server, id: u64, method: &str, params: Value) -> Value {
    let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
    server.handle_line(&line).unwrap()
}

#[test]
fn the_mcp_server_has_every_command_of_the_engine_its_prompts_and_resources_and_refuses_outside() {
    let Some(program) = engine_or_skip("mcp") else { return };
    let dir = folder("mcp");
    let options = ServerOptions {
        engine: program.clone(),
        workdir: dir.clone(),
        project: None,
        autosave: false,
        allow_scripts: false,
        window: false,
        gpu: false,
    };
    let mut server = Server::start(options).unwrap();
    let hello = rpc(&mut server, 1, "initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert!(
        hello["result"]["capabilities"]["prompts"].is_object()
            && hello["result"]["capabilities"]["resources"].is_object()
    );

    // Every command the engine has, through this server.
    let ours = rpc(
        &mut server,
        2,
        "tools/call",
        json!({ "name": "command_list", "arguments": { "compact": true } }),
    );
    let ids = |text: &str| -> Vec<String> {
        let list: Value = serde_json::from_str(text).unwrap();
        let mut ids: Vec<String> =
            list.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_owned()).collect();
        ids.sort();
        ids
    };
    let ours = ids(ours["result"]["content"][0]["text"].as_str().unwrap());
    let mut engine_session = Session::start(&program, &dir, false).unwrap();
    let theirs = ids(&engine_session.call("command_list", json!({ "compact": true })).unwrap().text());
    let info = engine::info(&program).unwrap();
    assert_eq!(ours, theirs, "the same commands as the engine");
    assert_eq!(ours.len() as u64, info.commands, "all {} of this version", info.commands);
    // The 768 of EffectCraft 0.26.0, the revision ravenrs-effects is converted from (#1283).
    assert_eq!(info.commands, 768, "the commands of EffectCraft 0.26.0");

    let tools = rpc(&mut server, 3, "tools/list", json!({}));
    let names: Vec<&str> =
        tools["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    // Every tool of the engine's MCP server (its 28), and ours besides.
    let engine_tools = engine_session.tools().unwrap();
    assert_eq!(engine_tools.len(), 28, "the engine's tools");
    for tool in &engine_tools {
        let name = tool["name"].as_str().unwrap();
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    for name in [
        "command_run",
        "command_batch",
        "batch",
        "render_frame",
        "undo",
        "projector_gallery",
        "check_video",
        "make_video",
    ] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }

    let prompts = rpc(&mut server, 4, "prompts/list", json!({}));
    let vintage = prompts["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "projetor_vintage")
        .unwrap();
    let args: Vec<&str> =
        vintage["arguments"].as_array().unwrap().iter().filter_map(|a| a["name"].as_str()).collect();
    assert_eq!(args, ["pasta", "estilo", "segundos"]);
    let used = rpc(
        &mut server,
        5,
        "prompts/get",
        json!({ "name": "projetor_vintage", "arguments": { "pasta": "fotos", "estilo": "prata" } }),
    );
    let text = used["result"]["messages"][0]["content"]["text"].as_str().unwrap();
    assert!(
        text.contains("projector_gallery") && text.contains("prata") && text.contains("check_video"),
        "{text}"
    );

    let recipes = rpc(&mut server, 6, "resources/read", json!({ "uri": "ravenrs-effects://receitas" }));
    assert!(recipes["result"]["contents"][0]["text"].as_str().unwrap().contains("timeBase"));
    let project = rpc(&mut server, 7, "resources/read", json!({ "uri": "ravenrs-effects://projeto" }));
    assert!(project["result"]["contents"][0]["text"].as_str().is_some());

    // Outside the folder: the engine refuses and says why; this server does not try elsewhere.
    let outside = std::env::temp_dir().join("ravenrs-effects-fora.ecproj");
    let refused = rpc(
        &mut server,
        8,
        "tools/call",
        json!({ "name": "save_project", "arguments": { "path": outside } }),
    );
    assert_eq!(refused["result"]["isError"], json!(true));
    assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("outside"), "{refused}");
    assert!(!outside.exists());
    let refused = rpc(
        &mut server,
        9,
        "tools/call",
        json!({ "name": "check_video", "arguments": { "path": "/etc/hosts" } }),
    );
    assert_eq!(refused["result"]["isError"], json!(true));
    assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("fora da pasta"));
}

fn fake_claude(calls: Value, extra: &[(&str, &str)]) -> Brain {
    let mut env = vec![("FAKE_CLAUDE_CALLS".to_owned(), calls.to_string())];
    env.extend(extra.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())));
    Brain::Claude {
        program: Some(FAKE_CLAUDE.into()),
        model: Some("sonnet".into()),
        budget_usd: Some(1.0),
        env,
    }
}

#[test]
fn claude_through_the_mcp_server_makes_the_gallery_and_the_video_is_checked() {
    let Some(program) = engine_or_skip("claude falso") else { return };
    let dir = folder("claude");
    photos(&dir);
    let out = dir.join("galeria.mp4");
    let calls = json!([
        { "name": "projector_gallery", "arguments": { "folder": "fotos", "seconds": 1, "style": "prata" } },
        { "name": "render_preview", "arguments": { "times": [0.5, 1.0] } },
        { "name": "save_project", "arguments": { "path": out.with_extension("ecproj") } },
    ]);
    let mut agent = Agent::new(fake_claude(calls, &[])).engine(program.clone()).server(CLI);
    let request = VideoRequest {
        brief: "galeria das fotos, prata".into(),
        out: out.clone(),
        size: (1280, 720),
        fps: 24,
        seconds: 5.0,
        lottie: false,
    };
    let mut steps = Vec::new();
    let made = pipeline::make_video(&mut agent, &program, &dir, &request, &Cancel::new(), &mut |p| {
        if let Progress::Step(step) = p {
            steps.push(step.tool.clone());
        }
    })
    .unwrap();
    assert_eq!(steps, ["projector_gallery", "render_preview", "save_project"], "each tool, as it ran");
    assert_eq!(made.outcome.cost_usd, Some(0.01));
    // The gallery is always rendered in 1080 (#1387: the networks' formats), whatever size the
    // request asks for.
    assert_eq!((made.facts.width, made.facts.height), (1920, 1080));
    assert!((made.facts.seconds - 5.0).abs() < 0.05, "{}", made.facts.seconds);
    assert!(made.sheet.exists() && made.project.exists());
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(".ravenrs-effects/mcp.json")).unwrap())
            .unwrap();
    assert_eq!(config["mcpServers"]["ravenrs-effects"]["args"][0], "mcp", "only this server is given");
}

#[test]
fn claude_is_refused_before_running_when_logged_out_and_stops_past_its_budget_without_a_video() {
    let Some(program) = engine_or_skip("claude recusado") else { return };
    let dir = folder("claude-recusa");
    let out = dir.join("x.mp4");
    let request = VideoRequest {
        brief: "vinheta".into(),
        out: out.clone(),
        size: (1280, 720),
        fps: 30,
        seconds: 5.0,
        lottie: false,
    };
    let mut logged_out = Agent::new(fake_claude(json!([]), &[("FAKE_CLAUDE_LOGGED_OUT", "1")]))
        .engine(program.clone())
        .server(CLI);
    let result = pipeline::make_video(&mut logged_out, &program, &dir, &request, &Cancel::new(), &mut |_| {});
    assert_eq!(result.err(), Some(AgentError::ClaudeNotLoggedIn));
    assert!(!dir.join(".ravenrs-effects").exists(), "refused before anything was set up");

    let mut missing = Agent::new(Brain::Claude {
        program: Some("/nowhere/claude".into()),
        model: None,
        budget_usd: None,
        env: Vec::new(),
    })
    .engine(program.clone());
    assert_eq!(
        pipeline::make_video(&mut missing, &program, &dir, &request, &Cancel::new(), &mut |_| {}).err(),
        Some(AgentError::ClaudeMissing)
    );

    let calls = json!([{ "name": "command_run", "arguments": { "id": "comp.new", "params": { "width": 1280, "height": 720 } } }]);
    let mut costly =
        Agent::new(fake_claude(calls, &[("FAKE_CLAUDE_COST", "2.5")])).engine(program.clone()).server(CLI);
    let result = pipeline::make_video(&mut costly, &program, &dir, &request, &Cancel::new(), &mut |_| {});
    assert!(matches!(result, Err(AgentError::OverBudget(_))), "{result:?}");
    assert!(!out.exists(), "past the budget: no video");
}

#[test]
fn a_variable_naming_a_program_that_is_not_there_is_refused_with_2() {
    let empty = folder("sem-motor");
    for args in [&["doctor"][..], &["prompt", "vinheta", "--out", "x.mp4"]] {
        let out = Command::new(CLI)
            .args(args)
            .env("RAVENRS_EFFECTCRAFT_CLI", "/nowhere/effectcraft-cli")
            .env("PATH", "")
            .env("HOME", &empty)
            .current_dir(&empty)
            .output()
            .unwrap();
        let said =
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.status.code(), Some(2), "{args:?}: {said}");
        assert!(
            said.contains("/nowhere/effectcraft-cli") && said.contains("cargo build --release"),
            "{said}"
        );
    }
}

#[test]
fn versao_prints_the_version_of_the_news_and_it_tests_itself() {
    let out = Command::new(CLI).arg("--versao").output().unwrap();
    let news = ravenrs_app_update::parse_news(include_str!("../../novidades.json")).unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), news.versao);
    let out = Command::new(CLI).arg("--self-test").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn the_real_claude_makes_the_greeting_when_asked_and_logged_in() {
    if std::env::var("RAVENRS_EFFECTS_CLAUDE").is_err() {
        eprintln!("claude real: pulado; RAVENRS_EFFECTS_CLAUDE=1 roda (gasta a conta de quem roda)");
        return;
    }
    let Some(program) = engine_or_skip("claude real") else { return };
    if !ravenrs_effects_video_cli::agent::claude_logged_in(Path::new("claude"), &[]) {
        eprintln!("claude real: pulado, o claude não está logado");
        return;
    }
    let dir = folder("ola");
    let out = dir.join("ola.mp4");
    let brain =
        Brain::Claude { program: None, model: Some("sonnet".into()), budget_usd: Some(1.0), env: Vec::new() };
    let mut agent = Agent::new(brain).engine(program.clone()).server(CLI);
    let request = VideoRequest {
        brief: "vinheta de 5 s, fundo azul, título 'Olá' entrando pela esquerda com glow".into(),
        out,
        size: (1280, 720),
        fps: 30,
        seconds: 5.0,
        lottie: true,
    };
    let made = pipeline::make_video(&mut agent, &program, &dir, &request, &Cancel::new(), &mut |p| {
        eprintln!("{p:?}")
    })
    .unwrap();
    assert!((made.facts.seconds - 5.0).abs() < 0.1 && made.facts.width == 1280 && made.facts.height == 720);
    assert!(
        made.lottie
            .as_ref()
            .is_some_and(|l| ravenrs_lottie::Animation::from_json(&std::fs::read(l).unwrap()).is_ok())
    );
}

/// One JSON line from the server's stdout, waiting at most `limit`.
fn next_line(lines: &std::sync::mpsc::Receiver<String>, limit: std::time::Duration) -> Option<Value> {
    lines.recv_timeout(limit).ok().map(|line| serde_json::from_str(&line).unwrap())
}

#[test]
fn a_long_render_through_the_mcp_server_reports_progress_and_cancelling_leaves_no_half_file() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let Some(_) = engine_or_skip("progresso e cancelar") else { return };
    let dir = folder("progresso");
    photos(&dir);
    let mut child = Command::new(CLI)
        .args(["mcp", "--workdir"])
        .arg(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = send.send(line);
        }
    });
    let mut write = |message: Value| writeln!(stdin, "{message}").and_then(|()| stdin.flush()).unwrap();
    let minute = std::time::Duration::from_secs(60);
    let answer = |lines: &std::sync::mpsc::Receiver<String>, id: u64, notes: &mut Vec<Value>| loop {
        let value = next_line(lines, std::time::Duration::from_secs(300)).expect("an answer");
        if value["id"] == id {
            return value;
        }
        notes.push(value);
    };
    write(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    );
    answer(&lines, 1, &mut Vec::new());
    write(
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "projector_gallery",
        "arguments": { "folder": "fotos", "seconds": 3 } } }),
    );
    assert_eq!(answer(&lines, 2, &mut Vec::new())["result"]["isError"], false);

    // With a progress token: notifications, growing, then the answer and the video.
    write(json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "export",
        "arguments": { "out": "inteiro.mp4" }, "_meta": { "progressToken": "p3" } } }));
    let mut notes = Vec::new();
    let done = answer(&lines, 3, &mut notes);
    assert_eq!(done["result"]["isError"], false, "{done}");
    let progress: Vec<f64> = notes
        .iter()
        .filter(|n| n["method"] == "notifications/progress" && n["params"]["progressToken"] == "p3")
        .map(|n| n["params"]["progress"].as_f64().unwrap())
        .collect();
    assert!(progress.len() >= 2, "progress came: {notes:?}");
    assert!(progress.windows(2).all(|w| w[0] < w[1]), "growing: {progress:?}");
    assert!(dir.join("inteiro.mp4").is_file());

    // Cancelled after the first progress: no answer for it, no half file, and the server goes on.
    write(json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "export",
        "arguments": { "out": "metade.mp4" }, "_meta": { "progressToken": "p4" } } }));
    loop {
        let value = next_line(&lines, minute).expect("a progress before the end");
        assert_ne!(value["id"], 4, "the render ended before it could be cancelled");
        if value["method"] == "notifications/progress" && value["params"]["progress"].as_f64() > Some(0.0) {
            break;
        }
    }
    write(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 4 } }));
    write(json!({ "jsonrpc": "2.0", "id": 5, "method": "ping" }));
    let mut after = Vec::new();
    let pong = answer(&lines, 5, &mut after);
    assert_eq!(pong["result"], json!({}));
    assert!(after.iter().all(|v| v["id"] != 4), "a cancelled request gets no answer: {after:?}");
    assert!(!dir.join("metade.mp4").exists(), "the half file was removed");
    drop(write);
    drop(stdin);
    assert!(child.wait().unwrap().success(), "the server ends when its input closes");
}

#[test]
fn a_cancelled_render_of_the_library_says_so_and_leaves_no_file() {
    let Some(program) = engine_or_skip("cancelar pela biblioteca") else { return };
    let dir = folder("cancelar-biblioteca");
    let (_, project) = built(&program, &dir);
    let mut session = Session::start(&program, &dir, false).unwrap();
    session.open(&project.file).unwrap();
    let out = session.workdir().join("parado.mp4");
    let heard_count = std::cell::Cell::new(0);
    let mut stop = || heard_count.get() > 0;
    let mut count = |_: &engine::Advance| heard_count.set(heard_count.get() + 1);
    let mut watch = engine::Watch { cancelled: &mut stop, advance: &mut count };
    let result = session.render_mp4_watching(Some(projector::COMP), &out, Some(&mut watch));
    assert_eq!(result, Err(engine::EngineError::Cancelled));
    assert!(heard_count.get() > 0);
    assert!(!out.exists(), "no half file");
    // The session goes on: the next render ends.
    session.render_mp4(Some(projector::COMP), &out).unwrap();
    assert!(out.is_file());
}

#[test]
fn captions_come_from_a_csv_by_file_name_with_quotes_and_semicolons() {
    let dir = folder("legendas-csv");
    let csv = dir.join("legendas.csv");
    std::fs::write(&csv, "foto,legenda\n01.jpg,\"Gramado, 1974\"\n02,Vovó na varanda\n").unwrap();
    assert_eq!(
        projector::read_captions(&csv).unwrap(),
        vec![("01.jpg".into(), "Gramado, 1974".into()), ("02".into(), "Vovó na varanda".into())]
    );
    std::fs::write(&csv, "\u{feff}03.PNG;\"O \"\"fusca\"\" novo\"\n").unwrap();
    assert_eq!(projector::read_captions(&csv).unwrap(), vec![("03.PNG".into(), "O \"fusca\" novo".into())]);
    std::fs::write(&csv, "01.jpg,\n").unwrap();
    assert!(projector::read_captions(&csv).unwrap_err().contains("linha 1"));
}

#[test]
fn each_caption_is_written_under_its_slide_and_a_caption_without_photo_is_refused() {
    let Some(program) = engine_or_skip("legendas") else { return };
    let dir = folder("legendas");
    let photos = photos(&dir);
    std::fs::write(dir.join("legendas.csv"), "foto,legenda\n01.jpg,Gramado 1974\n03,Natal\n").unwrap();
    let mut options = Options::new(&photos);
    options.seconds = 1.0;
    options.captions = Some(dir.join("legendas.csv"));
    let mut session = Session::start(&program, &dir, false).unwrap();
    let gallery = projector::plan(&options, session.workdir()).unwrap();
    let captions: Vec<Option<&str>> = gallery.slides.iter().map(|s| s.caption.as_deref()).collect();
    assert_eq!(captions, [Some("Gramado 1974"), None, Some("Natal"), None]);
    projector::build(&mut session, &gallery, &options).unwrap();
    // The caption's layer holds its text, and the frame shows it under the slide, only on its slide.
    let layer = session
        .call("get_layer", json!({ "comp": projector::COMP, "layer": projector::caption_name(1) }))
        .unwrap()
        .ok()
        .unwrap()
        .json();
    assert!(layer.to_string().contains("Gramado 1974"), "{layer}");
    // What the caption adds to a frame: the same frame with its layer on and off, compared in
    // the band under the mount.
    let added = |session: &mut Session, time: f64| {
        let on = frame(session, time);
        let switch = |session: &mut Session, value: bool| {
            session
                .command(
                    "layer.setSwitch",
                    json!({ "layers": [projector::caption_name(1)], "switch": "video", "value": value }),
                )
                .unwrap()
        };
        switch(session, false);
        let off = frame(session, time);
        switch(session, true);
        let (w, h) = on.dimensions();
        let mut changed = 0;
        for y in h * 85 / 100..h {
            for x in 0..w {
                let (a, b) = (on.get_pixel(x, y).0[0], off.get_pixel(x, y).0[0]);
                changed += u32::from(a.abs_diff(b) > 40);
            }
        }
        changed
    };
    let with = added(&mut session, gallery.slides[0].leaves - 0.2);
    let without = added(&mut session, gallery.slides[1].leaves - 0.2);
    assert!(with > 100, "the letters of slide 1's caption show under it ({with} pixels)");
    assert_eq!(without, 0, "and not under slide 2");
    // A caption naming no photo is refused before anything is built.
    std::fs::write(dir.join("legendas.csv"), "09.jpg,Ninguém\n").unwrap();
    assert!(projector::plan(&options, session.workdir()).unwrap_err().contains("09.jpg"));
}

#[test]
fn the_music_ducks_under_each_clack_and_the_lens_goes_on_the_light() {
    let Some(program) = engine_or_skip("ducking") else { return };
    let dir = folder("ducking");
    let photos = photos(&dir);
    let music = dir.join("trilha.wav");
    let samples: Vec<f32> =
        (0..48_000 * 6).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.3).collect();
    sound::write_wav(&music, &samples).unwrap();
    let mut options = Options::new(&photos);
    options.seconds = 1.0;
    options.music = Some(music);
    options.lens = true;
    let mut session = Session::start(&program, &dir, false).unwrap();
    let gallery = projector::plan(&options, session.workdir()).unwrap();
    projector::build(&mut session, &gallery, &options).unwrap();
    let comp = session.call("get_comp", json!({ "comp": projector::COMP })).unwrap().ok().unwrap().json();
    let music = comp["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == "trilha.wav")
        .expect("the music layer");
    let mut level = |time: f64| {
        let value = session
            .call("get_property", json!({ "comp": projector::COMP, "layer": music["id"], "path": "audio/levels", "time": time }))
            .unwrap()
            .ok()
            .unwrap()
            .json();
        value["value"][0].as_f64().unwrap_or_else(|| panic!("{value}"))
    };
    let change = gallery.slides[1].change;
    assert!((level(change - 0.5) - projector::MUSIC_DB).abs() < 0.01, "at its level between clacks");
    assert!(
        (level(change + 0.1) - (projector::MUSIC_DB - projector::DUCK_DB)).abs() < 0.01,
        "down under the clack"
    );
    assert!(
        (level(gallery.slides[1].enters + 0.6) - projector::MUSIC_DB).abs() < 0.01,
        "back once the slide is in"
    );
    let light = comp["layers"].as_array().unwrap().iter().find(|l| l["name"] == "Luz").unwrap();
    let light = session
        .call("get_layer", json!({ "comp": projector::COMP, "layer": light["id"] }))
        .unwrap()
        .ok()
        .unwrap()
        .json();
    assert!(light.to_string().contains("Optics Compensation"), "the lens is on the light: {light}");
}

/// The text of a `tools/call` answer, failing the test when the tool failed.
fn called(server: &mut Server, id: u64, name: &str, arguments: Value) -> Value {
    let answer = rpc(server, id, "tools/call", json!({ "name": name, "arguments": arguments }));
    assert_eq!(answer["result"]["isError"], false, "{name}: {answer}");
    serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap_or(Value::Null)
}

#[test]
fn the_brand_colours_the_lower_third_over_a_photo_and_the_logo_picture_follows_the_reveal() {
    let Some(program) = engine_or_skip("peças") else { return };
    let dir = folder("pecas");
    photo(1280, 720, 5).save(dir.join("fundo.png")).unwrap();
    RgbImage::from_pixel(400, 200, Rgb([250, 250, 250])).save(dir.join("logo.png")).unwrap();
    let options = ServerOptions {
        engine: program,
        workdir: dir.clone(),
        project: None,
        autosave: false,
        allow_scripts: false,
        window: false,
        gpu: false,
    };
    let mut server = Server::start(options).unwrap();
    rpc(&mut server, 1, "initialize", json!({ "protocolVersion": "2025-06-18" }));

    // The brand is kept in the folder and given back.
    let refused =
        rpc(&mut server, 2, "tools/call", json!({ "name": "brand", "arguments": { "colors": ["laranja"] } }));
    assert_eq!(refused["result"]["isError"], true, "a colour that is not #rrggbb is refused");
    called(&mut server, 3, "brand", json!({ "colors": ["#d97757", "#141413"], "logo": "logo.png" }));
    let kept = called(&mut server, 4, "brand", json!({}));
    assert_eq!(kept["brand"]["colors"][0], "#d97757");
    assert!(dir.join("marca.json").is_file());

    // The lower third: the name and the line in their layers, the bar in the brand's colour,
    // over the photo, with the template's preview background gone.
    called(
        &mut server,
        5,
        "lower_third",
        json!({ "name": "Maria Souza", "title": "Fotógrafa", "over": "fundo.png" }),
    );
    let controls = server.session().command("essential.list", json!({})).unwrap();
    let value = |name: &str| {
        controls["controls"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["value"].clone()
    };
    assert_eq!(value("Name"), "Maria Souza");
    assert_eq!(value("Title"), "Fotógrafa");
    let bar = value("Bar Color");
    assert!((bar[0].as_f64().unwrap() - 0xd9 as f64 / 255.0).abs() < 0.01, "the brand's colour: {bar}");
    let comp = server.session().call("get_comp", json!({})).unwrap().json();
    let names: Vec<&str> =
        comp["layers"].as_array().unwrap().iter().filter_map(|l| l["name"].as_str()).collect();
    assert!(
        names.contains(&"fundo.png") && !names.iter().any(|n| n.starts_with("Preview Background")),
        "{names:?}"
    );

    // The logo reveal with the brand's picture: the picture shows at the end, the shape does not.
    called(&mut server, 6, "logo_reveal", json!({ "name": "Recordar" }));
    let comp = server.session().call("get_comp", json!({})).unwrap().json();
    let layers = comp["layers"].as_array().unwrap();
    let picture = layers.iter().find(|l| l["name"] == "logo.png").expect("the logo picture is in");
    let shape = layers.iter().find(|l| l["name"].as_str().is_some_and(|n| n.starts_with("Logo"))).unwrap();
    assert_eq!(picture["parent"], shape["id"], "it follows the shape's animation");
    assert_eq!(shape["switches"]["video"], false, "the shape is hidden");
    let end = comp["duration"].as_f64().unwrap() - 0.1;
    let png = server.session().frame_png(end, 640).unwrap();
    let gray = image::load_from_memory(&png).unwrap().to_luma8();
    // Above the name, where the shape was: the white picture.
    let (w, h) = gray.dimensions();
    let mut white = 0;
    for y in h / 4..h * 55 / 100 {
        for x in 0..w {
            white += usize::from(gray.get_pixel(x, y).0[0] > 240);
        }
    }
    assert!(white > 3000, "the white logo shows above the name at the end ({white} white pixels)");
    let kept: Value = serde_json::from_slice(&std::fs::read(dir.join("marca.json")).unwrap()).unwrap();
    assert_eq!(kept["logo"], "logo.png", "kept relative to the folder");
}

#[test]
fn export_writes_each_format_and_the_resources_list_every_effect_and_command() {
    let Some(program) = engine_or_skip("formatos") else { return };
    let dir = folder("formatos");
    let options = ServerOptions {
        engine: program.clone(),
        workdir: dir.clone(),
        project: None,
        autosave: false,
        allow_scripts: false,
        window: false,
        gpu: false,
    };
    let mut server = Server::start(options).unwrap();
    rpc(&mut server, 1, "initialize", json!({ "protocolVersion": "2025-06-18" }));
    called(&mut server, 2, "title", json!({ "text": "Olá", "seconds": 1, "width": 320, "height": 180 }));
    for (id, (format, out)) in [
        ("mp4", "v.mp4"),
        ("prores", "v.mov"),
        ("webm", "v.webm"),
        ("gif", "v.gif"),
        ("png", "quadros"),
        ("lottie", "v.json"),
    ]
    .into_iter()
    .enumerate()
    {
        called(&mut server, 10 + id as u64, "export", json!({ "out": out, "format": format }));
        let path = dir.join(out);
        if format == "png" {
            let frames = std::fs::read_dir(&path).unwrap().count();
            assert!(frames >= 30, "one PNG a frame: {frames}");
        } else {
            assert!(std::fs::metadata(&path).unwrap().len() > 100, "{format}: {}", path.display());
        }
    }
    let refused = rpc(
        &mut server,
        20,
        "tools/call",
        json!({ "name": "export", "arguments": { "out": "v.avi", "format": "avi" } }),
    );
    assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("prores"), "{refused}");

    let info = engine::info(&program).unwrap();
    let effects = rpc(&mut server, 21, "resources/read", json!({ "uri": "ravenrs-effects://efeitos" }));
    let effects: Value =
        serde_json::from_str(effects["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(effects.as_array().unwrap().len() as u64, info.effects, "all {} effects", info.effects);
    assert!(effects[0]["params"].is_array(), "with their parameters");
    let commands = rpc(&mut server, 22, "resources/read", json!({ "uri": "ravenrs-effects://comandos" }));
    let commands: Value =
        serde_json::from_str(commands["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(commands.as_array().unwrap().len() as u64, info.commands);

    let prompts = rpc(&mut server, 23, "prompts/list", json!({}));
    let names: Vec<&str> =
        prompts["result"]["prompts"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str()).collect();
    for name in ["terco_inferior", "abertura_de_canal", "slideshow"] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    let used = rpc(
        &mut server,
        24,
        "prompts/get",
        json!({ "name": "abertura_de_canal", "arguments": { "canal": "Recordar", "cor": "#d97757" } }),
    );
    let text = used["result"]["messages"][0]["content"]["text"].as_str().unwrap();
    assert!(
        text.contains("logo_reveal") && text.contains("#d97757") && text.contains("check_video"),
        "{text}"
    );
}

/// Whether the engine knows `option` (an older one does not): `None`, with the reason printed,
/// when it does not.
fn engine_with(test: &str, option: &str) -> Option<Engine> {
    let engine = engine_or_skip(test)?;
    // The embedded engine is the one this crate was built with: it knows every option.
    let Engine::Program(program) = &engine else { return Some(engine) };
    let help = Command::new(program).arg("help").output().ok()?;
    let text = String::from_utf8_lossy(&help.stdout).into_owned() + &String::from_utf8_lossy(&help.stderr);
    if text.contains(option) {
        return Some(engine);
    }
    eprintln!("{test}: pulado, o effectcraft-cli não tem {option} (atualize o fork alexkads/effectcraft)");
    None
}

#[test]
fn a_script_runs_only_with_allow_scripts_and_one_undo_takes_back_its_ten_layers() {
    let Some(program) = engine_with("scripts", "--automation-allow-scripts") else { return };
    let dir = folder("scripts");
    let loop_code = "app.beginUndoGroup('Laço'); var c = app.project.items.addComp('Laço', 320, 180, 1, 2, 30); \
                     for (var i = 0; i < 10; i++) c.layers.addSolid([1, 0, 0], 'S' + i, 320, 180, 1); \
                     app.endUndoGroup(); c.numLayers";

    // Off by default: refused, saying how to turn it on.
    let options = ServerOptions {
        engine: program.clone(),
        workdir: dir.clone(),
        project: None,
        autosave: false,
        allow_scripts: false,
        window: false,
        gpu: false,
    };
    let mut server = Server::start(options).unwrap();
    let refused = rpc(
        &mut server,
        1,
        "tools/call",
        json!({ "name": "run_script", "arguments": { "code": loop_code } }),
    );
    assert_eq!(refused["result"]["isError"], true);
    assert_eq!(refused["result"]["content"][0]["text"], SCRIPTS_OFF, "{refused}");
    drop(server);

    let options = ServerOptions {
        engine: program,
        workdir: dir.clone(),
        project: None,
        autosave: false,
        allow_scripts: true,
        window: false,
        gpu: false,
    };
    let mut server = Server::start(options).unwrap();
    let ran = called(&mut server, 2, "run_script", json!({ "code": loop_code }));
    assert_eq!(ran["result"], 10, "{ran}");
    let layers = |server: &mut Server| {
        let project = server.session().command("project.summary", json!({})).unwrap();
        project["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["name"] == "Laço")
            .map(|i| i["layers"].as_u64().unwrap_or(0))
            .sum::<u64>()
    };
    assert_eq!(layers(&mut server), 10);
    called(&mut server, 3, "undo", json!({}));
    assert_eq!(layers(&mut server), 0, "um undo desfaz o script inteiro");

    // Its files stay in the folder.
    let inside = dir.join("dentro.txt");
    let code = format!(
        "var f = new File({}); f.open('w'); f.write('ok'); f.close(); 1",
        serde_json::to_string(&inside).unwrap()
    );
    called(&mut server, 4, "run_script", json!({ "code": code }));
    assert_eq!(std::fs::read_to_string(&inside).unwrap(), "ok");
    let outside = dir.parent().unwrap().join(format!("fora-{}.txt", std::process::id()));
    let code = format!(
        "var f = new File({}); if (!f.open('w')) throw 'recusado'; f.write('x'); f.close(); 1",
        serde_json::to_string(&outside).unwrap()
    );
    let answer = called(&mut server, 5, "run_script", json!({ "code": code }));
    assert_eq!(answer["ok"], false, "{answer}");
    assert!(!outside.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_dust_on_a_slide_only_darkens_specks_of_it() {
    let Some(program) = engine_or_skip("poeira") else { return };
    let dir = folder("poeira");
    let photos = photos(&dir);
    let mut session = Session::start(&program, &dir, false).unwrap();
    let effects = session.call("list_effects", json!({})).unwrap().ok().unwrap().json();
    if !effects.to_string().contains("Film Dust") {
        eprintln!(
            "poeira: pulado, o effectcraft-cli não tem o efeito Film Dust (atualize o fork alexkads/effectcraft)"
        );
        return;
    }
    let mut options = Options::new(&photos);
    options.seconds = 1.0;
    options.dust = true;
    let gallery = projector::plan(&options, session.workdir()).unwrap();
    projector::build(&mut session, &gallery, &options).unwrap();
    // The same frame of the settled first slide with its dust on and off.
    let slide = projector::slide_layers(&mut session).unwrap()[0]["id"].clone();
    let time = gallery.slides[0].leaves - 0.3;
    let dusty = frame(&mut session, time);
    session.command("effect.toggle", json!({ "layer": slide, "effect": 1, "value": false })).unwrap();
    let clean = frame(&mut session, time);
    let (mut darker, mut lighter) = (0, 0);
    for (a, b) in clean.pixels().zip(dusty.pixels()) {
        let (a, b) = (a.0[0], b.0[0]);
        darker += u32::from(b.saturating_add(25) < a);
        lighter += u32::from(a.saturating_add(25) < b);
    }
    assert!(darker > 20, "the dust shows ({darker} darker pixels)");
    assert!(lighter * 4 < darker, "dark dirt only darkens ({lighter} lighter, {darker} darker)");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--window` (#1278): with the EffectCraft window open and taking agents, a composition made
/// through the session is the window's (its screenshot shows it, and `screenshot` and `ui_*` are
/// listed); with no window, the session does not run headless in silence but stops with the
/// engine's words on how to open it. On a computer with no window only the second half runs.
#[test]
fn the_window_mode_drives_the_open_window_or_says_how_to_open_it() {
    let Some(program) = engine_or_skip("window") else { return };
    let dir = folder("janela");
    let window = Start { window: true, ..Start::default() };
    let session = match Session::start_with(&program, &dir, window) {
        Ok(session) => Some(session),
        Err(why) => {
            let why = why.to_string();
            match why.split_once("use --workdir ") {
                // A window is there, with its own agent folder: work inside it.
                Some((_, agents)) => {
                    let dir = Path::new(agents.trim())
                        .join(format!("ravenrs-effects-teste-{}", std::process::id()));
                    Some(Session::start_with(&program, &dir, window).unwrap())
                }
                None => {
                    assert!(why.contains(engine::NO_WINDOW), "{why}");
                    assert!(why.contains("EffectCraft"), "diz como abrir: {why}");
                    eprintln!("window: sem janela aberta aceitando agentes, conferida só a recusa: {why}");
                    None
                }
            }
        }
    };
    if let Some(mut session) = session {
        let names: Vec<String> =
            session.tools().unwrap().iter().filter_map(|t| t["name"].as_str().map(str::to_owned)).collect();
        assert!(
            names.iter().any(|n| n == "screenshot") && names.iter().any(|n| n == "ui_click"),
            "{names:?}"
        );
        session
            .command("comp.new", json!({ "name": "Na janela", "width": 640, "height": 360, "duration": 2 }))
            .unwrap();
        let comps = session.command("project.summary", json!({})).unwrap();
        assert!(comps.to_string().contains("Na janela"), "{comps}");
        // A window behind others or on a sleeping display takes the edits and shows no picture;
        // one in view sends its picture.
        let shot = session.call("screenshot", json!({})).unwrap();
        if shot.is_error {
            let why = shot.text();
            assert!(why.contains("covered") || why.contains("no frame"), "{why}");
            eprintln!("window: a janela recebeu a composição, mas está coberta: {why}");
        } else {
            assert!(shot.image().is_some(), "a janela devolve a imagem dela");
        }
        session.call("undo", json!({})).unwrap().ok().unwrap();
    }
    // Scripts and auto-save need a session without a window: refused before anything starts.
    let both =
        Session::start_with(&program, &dir, Start { window: true, autosave: true, ..Start::default() });
    assert!(both.unwrap_err().to_string().contains("--window"));
}

/// The template in the crate (`modelos/projetor-vintage.ecproj`, #1278) names no file, so it
/// opens on any computer; it has the four slides to replace, each a grey solid with the mount,
/// movement and focus of the gallery, and the slide shows in the picture.
#[test]
fn the_template_in_the_crate_opens_anywhere_with_four_slides_to_replace() {
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("modelos/projetor-vintage.ecproj");
    let text = std::fs::read_to_string(&template).unwrap();
    let paths: Vec<&str> =
        text.split('"').filter(|s| s.starts_with('/') || s.get(1..3) == Some(":\\")).collect();
    assert!(paths.is_empty(), "o modelo não pode apontar para arquivos: {paths:?}");
    let Some(program) = engine_or_skip("template") else { return };
    let dir = folder("modelo");
    std::fs::copy(&template, dir.join("modelo.ecproj")).unwrap();
    let mut session = Session::start(&program, &dir, false).unwrap();
    session.open(&dir.join("modelo.ecproj")).unwrap();
    let summary = session.command("project.summary", json!({})).unwrap();
    let items = summary["items"].as_array().unwrap();
    for number in 1..=projector::TEMPLATE_SLIDES {
        let name = projector::template_slide_name(number);
        assert!(
            items.iter().any(|i| i["name"] == name.as_str() && i["type"] == "Solid"),
            "{name}: {summary}"
        );
    }
    assert!(items.iter().any(|i| i["name"] == projector::TEMPLATE_SOUND), "{summary}");
    assert!(
        items.iter().all(|i| i["missing"] != true || i["name"] == projector::TEMPLATE_SOUND),
        "{summary}"
    );
    // In the middle of the first slide, the grey of the slide is in the middle of the picture.
    let frame = frame(&mut session, 3.0);
    let (w, h) = frame.dimensions();
    assert!(frame.get_pixel(w / 2, h / 2)[0] > 80, "o slide aparece");
    assert!(frame.get_pixel(2, 2)[0] < 20, "a sala está escura");
}

/// `storyboard` (#1278): three scenes in one call, each a composition of its own, joined in order
/// in `Storyboard` with each dissolving in over the one before; the photo of a scene is under its
/// words in place of the colour, and a scene too short is refused saying which.
#[test]
fn a_storyboard_joins_its_scenes_in_order_with_a_dissolve_and_a_photo_under_one() {
    let Some(program) = engine_or_skip("storyboard") else { return };
    let dir = folder("storyboard");
    // Square: in a wide picture it must stay square, whole, with the scene's colour beside it.
    RgbImage::from_pixel(720, 720, Rgb([230, 120, 20])).save(dir.join("laranja.png")).unwrap();
    let options = ServerOptions {
        engine: program,
        workdir: dir.clone(),
        project: None,
        autosave: false,
        allow_scripts: false,
        window: false,
        gpu: false,
    };
    let mut server = Server::start(options).unwrap();
    let scenes = json!([
        { "text": "Um", "background": "#204080", "seconds": 3 },
        { "text": "Dois", "photo": "laranja.png", "background": "#20a040", "entry": "fade", "seconds": 3 },
        { "text": "Três", "background": "preto", "entry": "baixo", "seconds": 2 }
    ]);
    let made = called(
        &mut server,
        1,
        "storyboard",
        json!({ "scenes": scenes, "width": 640, "height": 360, "fps": 24 }),
    );
    assert_eq!(made["seconds"], 7.0, "{made}");
    assert_eq!(made["starts"], json!([0.0, 2.5, 5.0]));
    let comp = called(&mut server, 2, "get_comp", json!({ "comp": "Storyboard" }));
    let mut layers: Vec<(String, f64)> = comp["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["name"].as_str().unwrap().to_owned(), l["in"].as_f64().unwrap()))
        .collect();
    layers.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(layers, [("Cena 1".into(), 0.0), ("Cena 2".into(), 2.5), ("Cena 3".into(), 5.0)]);
    let session = server.session();
    // In scene 2, after its dissolve: the square orange photo whole in the middle, top to
    // bottom, not stretched to the sides, where the scene's green shows.
    let middle = image::load_from_memory(&session.frame_png(4.0, 320).unwrap()).unwrap().to_rgb8();
    let (w, h) = middle.dimensions();
    let orange = |p: &Rgb<u8>| p[0] > 180 && p[2] < 80;
    assert!(
        orange(middle.get_pixel(w / 2, 2)) && orange(middle.get_pixel(w / 2, h - 3)),
        "a foto de cima a baixo"
    );
    assert!(orange(middle.get_pixel(w / 2 - h / 2 + 4, h - 3)), "inteira na largura");
    let side = middle.get_pixel(4, h / 2);
    assert!(side[1] > 120 && side[0] < 80, "o verde da cena ao lado: {side:?}");
    // Halfway through the dissolve into scene 2: between the blue and the green.
    let half = image::load_from_memory(&session.frame_png(2.75, 320).unwrap()).unwrap().to_rgb8();
    let mixed = half.get_pixel(4, 4);
    assert!(mixed[1] > 60 && mixed[2] > 60, "metade de cada: {mixed:?}");
    let short = rpc(
        &mut server,
        3,
        "tools/call",
        json!({ "name": "storyboard", "arguments": { "scenes": [ { "text": "A", "seconds": 3 }, { "text": "B", "seconds": 0.5 } ] } }),
    );
    assert_eq!(short["result"]["isError"], true);
    assert!(short.to_string().contains("cena 2"), "{short}");
}

/// `--wall` (#1278): in the dark between two slides the room shows. Into the dark nothing is lit;
/// on the wall its plaster catches the lamp's spill; on the screen a grey screen stands in the
/// black room. In the 3D room the gallery is on the back wall in perspective (the slide's near
/// edge is taller than its far one), the room is what renders, and the style still changes the
/// gallery, not the room.
#[test]
fn each_wall_shows_in_the_dark_between_slides_and_the_room_puts_the_gallery_in_perspective() {
    let Some(program) = engine_or_skip("wall") else { return };
    let start = |name: &str| {
        let dir = folder(name);
        photos(&dir);
        let options = ServerOptions {
            engine: program.clone(),
            workdir: dir,
            project: None,
            autosave: false,
            allow_scripts: false,
            window: false,
            gpu: false,
        };
        Server::start(options).unwrap()
    };
    // The second change starts at 2.25 s; the dark lasts DARK.
    let dark = 2.25 + DARK / 2.0;
    let mut centre_in_dark = Vec::new();
    for wall in ["escuro", "parede", "tela"] {
        let mut server = start(&format!("parede-{wall}"));
        let made = called(
            &mut server,
            1,
            "projector_gallery",
            json!({ "folder": "fotos", "seconds": 2, "wall": wall }),
        );
        assert_eq!(made["comp"], "Projetor");
        let gray = frame(server.session(), dark);
        let (w, h) = gray.dimensions();
        // Beside the gate's window, which the lamp lights between slides (#1387): the wall itself.
        centre_in_dark.push((wall, gray.get_pixel(w / 10, h / 2)[0], gray.get_pixel(1, 1)[0]));
    }
    let [(_, dark_centre, _), (_, wall_centre, _), (_, screen_centre, screen_corner)] = centre_in_dark[..]
    else {
        unreachable!()
    };
    assert!(dark_centre < 12, "no escuro nada se acende: {centre_in_dark:?}");
    assert!(wall_centre > dark_centre + 20, "a luz na parede: {centre_in_dark:?}");
    assert!(
        screen_centre > dark_centre + 30 && screen_corner < 20,
        "a tela cinza na sala escura: {centre_in_dark:?}"
    );

    let mut server = start("parede-sala");
    let made = called(
        &mut server,
        1,
        "projector_gallery",
        json!({ "folder": "fotos", "seconds": 2, "wall": "sala-3d" }),
    );
    assert_eq!(made["comp"], projector::ROOM_COMP);
    let room = called(&mut server, 2, "get_comp", json!({ "comp": projector::ROOM_COMP }));
    let kinds: Vec<&str> =
        room["layers"].as_array().unwrap().iter().map(|l| l["type"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"Camera") && kinds.contains(&"Composition"), "{kinds:?}");
    let gray = frame(server.session(), 1.5);
    // The slide itself, brighter than the spill on the wall around it.
    let slide = |x: u32, y: u32| gray.get_pixel(x, y)[0] > 100;
    let (w, h) = gray.dimensions();
    let columns: Vec<u32> = (0..w).filter(|&x| (0..h).any(|y| slide(x, y))).collect();
    let (left, right) = (*columns.first().expect("a projeção aparece"), *columns.last().unwrap());
    let tall = |x: u32| (0..h).filter(|&y| slide(x, y)).count();
    let (near, far) = (tall(left + 4), tall(right - 4));
    assert!(near as f64 > far as f64 * 1.05, "em perspectiva: borda perto {near}, longe {far}");
    called(&mut server, 3, "projector_style", json!({ "style": "prata" }));
    let gallery = called(&mut server, 4, "get_comp", json!({ "comp": "Projetor" }));
    assert!(gallery.to_string().contains("Cor (prata)"), "o estilo muda a galeria");
    let room = called(&mut server, 5, "get_comp", json!({ "comp": projector::ROOM_COMP }));
    assert!(!room.to_string().contains("Cor ("), "e não a sala");
}

/// The CLI with no `effectcraft-cli` anywhere: no variable, a `PATH` of the system's folders only
/// and a home with no fork in it.
fn cli_without_program(args: &[&str], home: &Path) -> std::process::Output {
    Command::new(CLI)
        .args(args)
        .env_remove(engine::ENGINE_VAR)
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .output()
        .unwrap()
}

#[test]
fn with_no_effectcraft_cli_on_the_computer_the_doctor_and_the_projector_use_the_embedded_engine() {
    let dir = folder("sem-programa");
    let home = dir.join("casa");
    std::fs::create_dir_all(&home).unwrap();
    let doctor = cli_without_program(&["doctor"], &home);
    let said = String::from_utf8_lossy(&doctor.stdout);
    let info = engine::info(&Engine::Embedded).unwrap();
    assert!(said.contains("✓ motor embutido"), "{said}");
    assert!(said.contains(&format!("{} comandos, {} efeitos", info.commands, info.effects)), "{said}");
    assert!(info.commands >= 768 && info.effects >= 309, "{info:?}");

    let fotos = photos(&dir);
    let out = dir.join("galeria.mp4");
    let made = cli_without_program(
        &["projector", fotos.to_str().unwrap(), "--out", out.to_str().unwrap(), "--seconds", "1"],
        &home,
    );
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let facts = video::probe(&out).unwrap();
    assert!((facts.seconds - 4.0 * (1.0 + DARK)).abs() <= 1.0 / 24.0, "{} s", facts.seconds);
}

#[test]
fn gpu_with_the_embedded_engine_says_where_it_renders() {
    let dir = folder("gpu");
    let (_, project) = built(&Engine::Embedded, &dir);
    let out = dir.join("gpu.mp4");
    let home = dir.join("casa");
    std::fs::create_dir_all(&home).unwrap();
    let made = cli_without_program(
        &["render", project.file.to_str().unwrap(), "--out", out.to_str().unwrap(), "--gpu"],
        &home,
    );
    let err = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{err}");
    if cfg!(target_os = "macos") {
        assert!(err.contains("▶ GPU: ") && err.contains("(Metal)"), "{err}");
        assert!(err.contains("quadros renderizados na GPU") && !err.contains(" 0 quadros"), "{err}");
    } else {
        assert!(err.contains("▶ GPU: ") || err.contains("sem GPU utilizável"), "{err}");
    }
    assert!(video::probe(&out).unwrap().frames > 0);
}

/// A session of the embedded engine on the GPU, or `None` with the reason printed where this
/// computer has no adapter (a Linux runner without a GPU). A Mac always has one: Metal.
fn gpu_session_or_skip(test: &str, dir: &Path) -> Option<Session> {
    let session =
        Session::start_with(&Engine::Embedded, dir, Start { gpu: true, ..Start::default() }).unwrap();
    let state = session.gpu().clone();
    match &state.adapter {
        Some(adapter) => {
            if cfg!(target_os = "macos") {
                assert!(adapter.contains("(Metal)"), "{adapter}");
            }
            Some(session)
        }
        None => {
            let why = state.note.expect("a session without the GPU says why");
            assert!(why.contains("renderiza na CPU"), "{why}");
            if cfg!(target_os = "macos") {
                panic!("a Mac has Metal: {why}");
            }
            eprintln!("{test}: pulado, {why}");
            None
        }
    }
}

/// How far two frames are apart: the largest difference of a channel, and the share of pixels
/// with some channel more than one level apart.
fn apart(a: &image::RgbaImage, b: &image::RgbaImage) -> (u8, f64) {
    assert_eq!(a.dimensions(), b.dimensions());
    let (mut most, mut off) = (0u8, 0usize);
    for (p, q) in a.pixels().zip(b.pixels()) {
        let d = p.0.iter().zip(q.0).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0);
        most = most.max(d);
        off += usize::from(d > 1);
    }
    (most, off as f64 / f64::from(a.width() * a.height()))
}

#[test]
fn the_cli_with_gpu_exports_every_frame_on_the_gpu() {
    if !cfg!(target_os = "macos") {
        eprintln!("gpu-cli: só no Mac, onde o Metal sempre existe");
        return;
    }
    let dir = folder("gpu-cli");
    let (_, project) = built(&Engine::Embedded, &dir);
    let out = dir.join("gpu.mp4");
    let home = dir.join("casa");
    std::fs::create_dir_all(&home).unwrap();
    // The job's compositor fixed to the GPU, not measured against the CPU (the engine's own
    // variable), so the count does not hang on how busy the machine is.
    let made = Command::new(CLI)
        .args(["render", project.file.to_str().unwrap(), "--out", out.to_str().unwrap(), "--gpu"])
        .env_remove(engine::ENGINE_VAR)
        .env("EFFECTCRAFT_RQ_RENDERER", "gpu")
        .env("HOME", &home)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{err}");
    let frames = video::probe(&out).unwrap().frames;
    assert!(err.contains(&format!("  {frames} quadros renderizados na GPU")), "{frames} frames: {err}");
}

#[test]
fn the_embedded_engine_renders_a_frame_on_the_gpu_like_the_cpu() {
    let dir = folder("gpu-quadro");
    let (_, project) = built(&Engine::Embedded, &dir);
    let Some(mut gpu) = gpu_session_or_skip("gpu-quadro", &dir) else { return };
    let mut cpu = Session::start(&Engine::Embedded, &dir, false).unwrap();
    assert_eq!(cpu.gpu().adapter, None);
    assert!(cpu.gpu().note.as_deref().unwrap().contains("sem --gpu"));
    gpu.open(&project.file).unwrap();
    cpu.open(&project.file).unwrap();
    // The engine says so too: what renders and on which adapter.
    let status = gpu.command("render.backend", json!({})).unwrap();
    assert_eq!(status["active"], "gpu", "{status}");
    assert_eq!(status["adapter"].as_str(), gpu.gpu().adapter.as_deref(), "{status}");
    assert_eq!(cpu.command("render.backend", json!({})).unwrap()["active"], "cpu");

    let (mut on_gpu, mut on_cpu) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for time in [0.4, 1.3, 2.6, 4.1] {
        // The preview renders with the project's Auto renderer: it warms both compositors up,
        // alternating and CPU first, then keeps each comp on the faster one. The frame is asked
        // again until the GPU is the one that rendered it.
        let mut a = None;
        for _ in 0..4 {
            let before = gpu.gpu().frames();
            let started = std::time::Instant::now();
            let png = gpu.frame_png(time, 1280).unwrap();
            if gpu.gpu().frames() > before {
                on_gpu += started.elapsed();
                a = Some(png);
                break;
            }
        }
        let Some(a) = a else {
            let report = gpu.command("help.systemInfo", json!({})).unwrap();
            panic!("the GPU never rendered the frame at {time} s: {}", report["recentWarnings"]);
        };
        let started = std::time::Instant::now();
        let b = cpu.frame_png(time, 1280).unwrap();
        on_cpu += started.elapsed();
        let (a, b) = (
            image::load_from_memory(&a).unwrap().to_rgba8(),
            image::load_from_memory(&b).unwrap().to_rgba8(),
        );
        // The compositor's own tolerance (crate::gpu's tests): within one level, with a few
        // pixels near a rounding boundary up to four levels apart.
        let (most, off) = apart(&a, &b);
        assert!(
            most <= 4 && off <= 0.005,
            "at {time} s: {most} levels apart at most, {:.3} % of pixels off",
            off * 100.0
        );
    }
    assert_eq!(cpu.gpu().frames(), 0);
    eprintln!(
        "gpu-quadro: {} em {on_gpu:?} na GPU, {on_cpu:?} na CPU (4 quadros)",
        gpu.gpu().adapter.as_deref().unwrap_or_default()
    );
}

#[test]
fn the_embedded_engine_exports_on_the_gpu() {
    let dir = folder("gpu-mp4");
    let (_, project) = built(&Engine::Embedded, &dir);
    let Some(mut gpu) = gpu_session_or_skip("gpu-mp4", &dir) else { return };
    gpu.open(&project.file).unwrap();
    // The H.264 export asks the accelerator for each frame already in 4:2:0. Like the preview's
    // Auto, the job first times both compositors on its first frames and keeps the faster
    // (`last_timing.renderer` says which and why): on a machine busy with other tests the CPU can
    // win, and the video then renders there, as the engine means it to. When the GPU is chosen,
    // every frame goes through it; `the_cli_with_gpu_exports_every_frame_on_the_gpu` fixes the
    // choice to prove it whatever the load.
    let mut export = |name: &str| {
        let out = dir.join(name);
        let before = gpu.gpu().frames();
        let started = std::time::Instant::now();
        let rendered = gpu.render_mp4(None, &out).unwrap();
        let took = started.elapsed();
        let facts = video::probe(&out).unwrap();
        let on_gpu = gpu.gpu().frames() - before;
        let timing = &rendered["items"].as_array().unwrap().last().unwrap()["last_timing"];
        let chose = timing["renderer"].as_str().unwrap().to_owned();
        assert!(on_gpu > 0, "{name}: the GPU rendered no frame ({chose})");
        if chose.starts_with("GPU Acceleration") {
            let fell_back = timing["gpu_fallback_frames"].as_u64().unwrap_or(0);
            assert!(
                on_gpu + fell_back >= facts.frames,
                "{name}: {on_gpu} frames on the GPU, {} in the video ({chose})",
                facts.frames
            );
        } else {
            assert!(chose.contains("measured"), "{name}: the CPU only when it measured faster: {chose}");
            eprintln!("gpu-mp4: {name} na CPU, que mediu mais rápido nesta carga: {chose}");
        }
        (facts, on_gpu, took)
    };
    let (facts, first, cold) = export("gpu.mp4");
    // Again, with the compositor's pipelines built and the layers uploaded.
    let (_, second, on_gpu) = export("gpu-de-novo.mp4");

    let mut cpu = Session::start(&Engine::Embedded, &dir, false).unwrap();
    cpu.open(&project.file).unwrap();
    let reference = dir.join("cpu.mp4");
    let started = std::time::Instant::now();
    cpu.render_mp4(None, &reference).unwrap();
    let on_cpu = started.elapsed();
    let theirs = video::probe(&reference).unwrap();
    assert_eq!((facts.width, facts.height, facts.frames), (theirs.width, theirs.height, theirs.frames));
    assert!((facts.seconds - theirs.seconds).abs() < 1e-6);
    eprintln!(
        "gpu-mp4: {} quadros; {first} na GPU em {cold:?} (a frio), {second} na GPU em {on_gpu:?} (a quente); \
         {on_cpu:?} na CPU",
        facts.frames
    );
}

#[test]
fn a_session_on_the_embedded_engine_runs_in_this_process_and_refuses_a_path_outside() {
    let dir = folder("embutido");
    let mut session = Session::start(&Engine::Embedded, &dir, false).unwrap();
    assert!(session.is_embedded());
    let outside = std::env::temp_dir().join("ravenrs-effects-fora.ecproj");
    assert!(session.save(&outside).is_err(), "outside the folder is refused");
    assert!(!outside.exists());
}

/// The `effectcraft-cli` of the fork, when this computer has one: the embedded engine is checked
/// against it.
fn the_program(test: &str) -> Option<PathBuf> {
    match engine::locate() {
        Ok(program) => Some(program),
        Err(_) => {
            eprintln!("{test}: pulado, sem o effectcraft-cli para comparar");
            None
        }
    }
}

#[test]
fn the_embedded_engine_has_the_commands_of_the_program_and_makes_the_same_gallery() {
    let Some(program) = the_program("paridade") else { return };
    let program = Engine::Program(program);
    let list = |engine: &Engine, dir: &Path| -> Vec<String> {
        let mut session = Session::start(engine, dir, false).unwrap();
        let text = session.call("command_list", json!({ "compact": true })).unwrap().text();
        let list: Value = serde_json::from_str(&text).unwrap();
        let mut ids: Vec<String> =
            list.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_owned()).collect();
        ids.sort();
        ids
    };
    let dir = folder("paridade");
    assert_eq!(list(&Engine::Embedded, &dir), list(&program, &dir), "the same commands");

    let gallery = |engine: &Engine, name: &str| -> (video::VideoFacts, Vec<f64>) {
        let dir = folder(name);
        let mut options = Options::new(photos(&dir));
        options.seconds = 1.0;
        let mut session = Session::start(engine, &dir, false).unwrap();
        let out = dir.join("galeria.mp4");
        projector::make(&mut session, &options, &out).unwrap();
        let times: Vec<f64> = (0..8).map(|i| 0.3 + f64::from(i) * 0.6).collect();
        let light = times.iter().map(|t| brightness(&frame(&mut session, *t))).collect();
        (video::probe(&out).unwrap(), light)
    };
    let (ours, our_light) = gallery(&Engine::Embedded, "paridade-embutido");
    let (theirs, their_light) = gallery(&program, "paridade-programa");
    assert_eq!((ours.width, ours.height, ours.frames), (theirs.width, theirs.height, theirs.frames));
    assert!((ours.seconds - theirs.seconds).abs() < 1e-6);
    for (a, b) in our_light.iter().zip(&their_light) {
        assert!((a - b).abs() < 0.01, "mean light {a} and {b}");
    }
}
