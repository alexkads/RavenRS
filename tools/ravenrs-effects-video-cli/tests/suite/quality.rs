//! The ruler of a finished video (#1441), on files the engine itself renders: `check` passes the
//! one inside it with exit code 0, names each measure outside it and fails with 1, and the MCP
//! tool `check_video` answers with an error and still shows the contact sheet.

use std::path::{Path, PathBuf};
use std::process::Command;

use ravenrs_effects_video_cli::engine::{Engine, Session};
use ravenrs_effects_video_cli::quality;
use ravenrs_effects_video_cli::server::{Server, ServerOptions};
use ravenrs_effects_video_cli::sound;
use serde_json::{Value, json};

use super::{CLI, engine_or_skip, folder, rpc};

/// What the picture of a test clip does.
#[derive(Clone, Copy)]
enum Picture {
    /// A white bar crosses the black frame, the whole length.
    Moving,
    /// Black and white, frame by frame.
    Flashing,
    /// A grey frame that never changes.
    Still,
}

const SIZE: (u32, u32) = (640, 360);
const SECONDS: f64 = 3.0;

/// Renders a clip of three seconds into `dir`: `picture`, and a tone of 1 kHz peaking at `tone`
/// dB of full scale, or no sound track at all.
fn clip(program: &Engine, dir: &Path, name: &str, picture: Picture, tone: Option<f64>) -> PathBuf {
    let mut session = Session::start(program, dir, false).unwrap();
    let (width, height) = SIZE;
    session
        .command(
            "comp.new",
            json!({ "name": "Teste", "width": width, "height": height, "frameRate": 30, "duration": SECONDS, "background": "#000000" }),
        )
        .unwrap();
    let colour = if matches!(picture, Picture::Still) { "#808080" } else { "#ffffff" };
    let layer =
        session.command("layer.newSolid", json!({ "name": "Quadro", "color": colour })).unwrap()["layer"]
            .clone();
    let mut key = |path: &str, keys: Value, interpolation: &str| {
        session
            .call(
                "add_keyframe",
                json!({ "layer": layer, "timeBase": "comp", "path": path, "keys": keys, "interpolation": interpolation }),
            )
            .unwrap()
            .ok()
            .unwrap();
    };
    match picture {
        Picture::Moving => {
            key("transform/scale", json!([{ "time": 0, "value": [20, 100] }]), "linear");
            key(
                "transform/position",
                json!([{ "time": 0, "value": [0, height / 2] }, { "time": SECONDS, "value": [width, height / 2] }]),
                "linear",
            );
        }
        Picture::Flashing => {
            let keys: Vec<Value> = (0..(SECONDS * 30.0) as u32)
                .map(|frame| json!({ "time": f64::from(frame) / 30.0, "value": (frame % 2) * 100 }))
                .collect();
            key("transform/opacity", json!(keys), "hold");
        }
        Picture::Still => {}
    }
    if let Some(db) = tone {
        let level = 10f64.powf(db / 20.0);
        let samples: Vec<f32> = (0..(SECONDS * f64::from(sound::RATE)) as usize)
            .map(|n| {
                (level * (std::f64::consts::TAU * 1000.0 * n as f64 / f64::from(sound::RATE)).sin()) as f32
            })
            .collect();
        let wav = dir.join(format!("{name}.wav"));
        sound::write_wav(&wav, &samples).unwrap();
        let imported = session.command("file.import", json!({ "paths": [wav] })).unwrap();
        session
            .command("layer.addItem", json!({ "item": imported["items"][0], "time": 0, "index": 999 }))
            .unwrap();
    }
    let out = dir.join(format!("{name}.mp4"));
    session.render_mp4(Some("Teste"), &out).unwrap();
    out
}

/// Runs `check` on `video` with `options`: the exit code, what it printed and what it complained.
fn check(video: &Path, options: &[&str]) -> (Option<i32>, String, String) {
    let ran = Command::new(CLI).arg("check").arg(video).args(options).output().unwrap();
    (
        ran.status.code(),
        String::from_utf8_lossy(&ran.stdout).into_owned(),
        String::from_utf8_lossy(&ran.stderr).into_owned(),
    )
}

#[test]
fn check_passes_a_video_inside_the_ruler_and_fails_naming_each_measure_outside_it() {
    let Some(program) = engine_or_skip("check com a régua") else { return };
    let dir = folder("regua");

    // A bar that moves and a tone at -14 dB, which is -14 LUFS in both channels: inside.
    let good = clip(&program, &dir, "bom", Picture::Moving, Some(-14.0));
    let measured = quality::measure(&good).unwrap();
    let heard = measured.sound.unwrap();
    assert!((heard.loudness.unwrap() + 14.0).abs() < 0.5, "{heard:?}");
    assert!((heard.peak.unwrap() + 14.0).abs() < 1.0, "{heard:?}");
    assert!(heard.sub_bass < 1.0, "{heard:?}");
    assert!(measured.flashes <= 1.0 && measured.still < 0.2, "{measured:?}");
    assert!((measured.seconds - SECONDS).abs() < 0.1, "{measured:?}");
    let (code, said, complained) = check(&good, &[]);
    assert_eq!(code, Some(0), "{said}\n{complained}");
    for measure in
        ["ok  clarões", "ok  volume: -1", "ok  pico", "ok  parado", "·   subgrave", "·   dura 3.0 s"]
    {
        assert!(said.contains(measure), "{measure}: {said}");
    }
    assert!(!said.contains("NÃO"), "{said}");
    assert!(dir.join("bom.frames.png").exists(), "the contact sheet is still drawn");

    // Black and white frame by frame: fifteen flashes a second.
    let flashing = clip(&program, &dir, "pisca", Picture::Flashing, Some(-14.0));
    let (code, said, complained) = check(&flashing, &[]);
    assert_eq!(code, Some(1), "{said}\n{complained}");
    assert!(said.contains("NÃO clarões: 15.0 por segundo"), "{said}");
    assert!(complained.contains("o vídeo reprovou em: clarões"), "{complained}");
    assert_eq!(check(&flashing, &["--flashes", "15"]).0, Some(0), "the ruler is the caller's to move");

    // A picture that never changes, with the tone too quiet: two measures, both named.
    let dull = clip(&program, &dir, "parado", Picture::Still, Some(-30.0));
    let (code, said, complained) = check(&dull, &[]);
    assert_eq!(code, Some(1), "{said}\n{complained}");
    assert!(said.contains("NÃO volume: -30.") || said.contains("NÃO volume: -29."), "{said}");
    assert!(said.contains("NÃO parado por 3.0 s, a partir de 0.0 s"), "{said}");
    assert!(complained.contains("o vídeo reprovou em: volume, parado"), "{complained}");
    let (code, said, _) = check(&dull, &["--lufs", "-31..-29", "--still", "0", "--json"]);
    assert_eq!(code, Some(0), "{said}");
    let answer: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(answer["quality"]["ok"], true, "{answer}");
    assert_eq!(answer["quality"]["limits"]["still"], Value::Null);
    assert_eq!(answer["quality"]["measured"]["still"], 2.97, "89 frames the same as the one before");
    assert_eq!(answer["facts"]["audio"], true);
    assert!(check(&dull, &["--sub-bass", "45"]).1.contains("ok  subgrave: 0%"));

    // No sound track: refused, unless it is on purpose.
    let mute = clip(&program, &dir, "mudo", Picture::Moving, None);
    let (code, said, complained) = check(&mute, &[]);
    assert_eq!(code, Some(1), "{said}\n{complained}");
    assert!(said.contains("NÃO som: o vídeo não tem trilha de som"), "{said}");
    assert_eq!(check(&mute, &["--silent"]).0, Some(0));

    // A limit that is not a number is refused before anything is measured.
    let (code, _, complained) = check(&good, &["--peak", "alto"]);
    assert_eq!(code, Some(1));
    assert!(complained.contains("peak: número inválido"), "{complained}");
}

#[test]
fn check_video_over_mcp_answers_with_an_error_and_the_sheet_when_the_video_is_refused() {
    let Some(program) = engine_or_skip("check_video com a régua") else { return };
    let dir = folder("regua-mcp");
    clip(&program, &dir, "parado", Picture::Still, None);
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
    let refused = rpc(
        &mut server,
        1,
        "tools/call",
        json!({ "name": "check_video", "arguments": { "path": "parado.mp4" } }),
    );
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    let content = &refused["result"]["content"];
    let answer: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(answer["quality"]["ok"], false, "{answer}");
    let failed: Vec<&str> = answer["failed"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert!(failed[0].starts_with("som: o vídeo não tem trilha de som"), "{failed:?}");
    assert!(failed[1].starts_with("parado por 3.0 s"), "{failed:?}");
    assert_eq!(answer["facts"]["width"], 640);
    assert_eq!(content[1]["type"], "image", "the contact sheet comes with the refusal");

    // The same file as a piece that is silent and still on purpose.
    let piece = rpc(
        &mut server,
        2,
        "tools/call",
        json!({ "name": "check_video", "arguments": { "path": "parado.mp4", "silent": true, "still": 0 } }),
    );
    assert_eq!(piece["result"]["isError"], false, "{piece}");
    let bad = rpc(
        &mut server,
        3,
        "tools/call",
        json!({ "name": "check_video", "arguments": { "path": "parado.mp4", "lufs": "alto" } }),
    );
    assert_eq!(bad["result"]["isError"], true);
    assert!(bad.to_string().contains("lufs: número inválido"), "{bad}");
}
