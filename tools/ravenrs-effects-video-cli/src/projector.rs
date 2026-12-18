//! The vintage slide projector: a folder of photos becomes a session of slides on an old
//! carousel projector, in a dark room, built from a fixed model with no AI, so the same photos
//! give the same video, frame for frame, at no cost.
//!
//! Every piece is an effect of the engine: the slide comes in sideways, passes a little and
//! settles (keyframes of position and opacity), comes in out of focus and focuses in 0.4 s
//! (`Camera Lens Blur`), the lamp flickers (`Exposure` with `wiggle`), the corners fall off
//! (`Vignette`), the film has grain (`Add Grain`), the colour has a style (`Photo Filter`,
//! `Curves`, `Hue/Saturation`, `Black & White`) and the last slide may jam and burn
//! (`Film Burn`). The clack and the fan are a WAV this crate calculates ([`crate::sound`]).

use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageDecoder, ImageReader, imageops::FilterType};
use serde::Serialize;
use serde_json::{Value, json};

use crate::engine::{EngineError, Session};
use crate::sound;

/// The colour of the projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Warm and saturated, as new slide film.
    Quente,
    /// Faded: blacks lifted, pulling to magenta, as slide film after decades.
    Desbotado,
    /// Black and white, silver.
    Prata,
}

impl Style {
    /// The style named `name` (`quente`, `desbotado` or `prata`).
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "quente" | "warm" => Some(Self::Quente),
            "desbotado" | "faded" => Some(Self::Desbotado),
            "prata" | "silver" | "pb" => Some(Self::Prata),
            _ => None,
        }
    }

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Quente => "quente",
            Self::Desbotado => "desbotado",
            Self::Prata => "prata",
        }
    }

    /// The name of the adjustment layer that holds the style's effects.
    pub fn layer_name(self) -> String {
        format!("{COLOR_PREFIX}{})", self.name())
    }

    /// The engine commands that make the style's layer, for one `batch` (one undo step).
    fn steps(self) -> Vec<Value> {
        let mut steps =
            vec![json!({ "command": "layer.newAdjustment", "params": { "name": self.layer_name() } })];
        let mut effect = |name: &str, values: &[(&str, Value)]| {
            let index = steps.iter().filter(|s| s["command"] == "effect.apply").count() + 1;
            steps.push(
                json!({ "command": "effect.apply", "params": { "layer": "$1.layer", "effect": name } }),
            );
            for (path, value) in values {
                steps.push(json!({ "command": "prop.set", "params": { "layer": "$1.layer", "path": format!("effects/#{index}/{path}"), "value": value } }));
            }
        };
        match self {
            Self::Quente => {
                effect("Photo Filter", &[]);
                effect("Hue/Saturation", &[("saturation", json!(18))]);
                effect("Curves", &[("rgb", json!("0,0.02 0.5,0.52 1,0.98"))]);
            }
            Self::Desbotado => {
                effect("Curves", &[("rgb", json!("0,0.12 0.5,0.52 1,0.92"))]);
                effect("Hue/Saturation", &[("saturation", json!(-30))]);
                effect("Photo Filter", &[("filter", json!(13)), ("density", json!(12))]);
            }
            Self::Prata => {
                effect("Black & White", &[]);
                effect("Curves", &[("rgb", json!("0,0.05 0.25,0.2 0.75,0.8 1,0.95"))]);
            }
        }
        steps
    }
}

/// The start of the name of the style's layer: `Cor (desbotado)`.
pub const COLOR_PREFIX: &str = "Cor (";

/// In what order the photos are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// By file name.
    Name,
    /// By the date the file was last changed.
    Date,
    /// Shuffled, the same way for the same names.
    Shuffled,
}

impl Order {
    /// The order named `name` (`nome`, `data` or `aleatória`).
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "nome" | "name" => Some(Self::Name),
            "data" | "date" => Some(Self::Date),
            "aleatória" | "aleatoria" | "random" => Some(Self::Shuffled),
            _ => None,
        }
    }
}

/// The shape of the video: every shape TikTok, Instagram and YouTube publish, at the 1080 they
/// ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// 1920 × 1080: YouTube, a TV.
    Wide,
    /// 1080 × 1920: TikTok, Reels, Stories, Shorts.
    Tall,
    /// 1080 × 1350: the Instagram and Facebook feed (4:5).
    Portrait,
    /// 1080 × 1080.
    Square,
}

impl Format {
    /// Every format, by its name.
    pub const NAMES: [&'static str; 4] = ["16:9", "9:16", "4:5", "1:1"];

    /// The format named `name` (one of [`Format::NAMES`]).
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "16:9" => Some(Self::Wide),
            "9:16" => Some(Self::Tall),
            "4:5" => Some(Self::Portrait),
            "1:1" => Some(Self::Square),
            _ => None,
        }
    }

    /// Width and height in pixels.
    pub fn size(self) -> (u32, u32) {
        match self {
            Self::Wide => (1920, 1080),
            Self::Tall => (1080, 1920),
            Self::Portrait => (1080, 1350),
            Self::Square => (1080, 1080),
        }
    }
}

/// Where the slides are projected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wall {
    /// Into the dark: only the slide is lit.
    #[default]
    Escuro,
    /// On a plastered wall: its grain shows in the picture and the lamp's spill lights it
    /// around the slide.
    Parede,
    /// On a projection screen: a grey screen, a little bigger than the slide, catches the spill,
    /// with the beads of its cloth in the picture.
    Tela,
    /// In a room seen from the side, in 3D: the gallery on the back wall, the floor, the spill,
    /// a camera (composition [`ROOM_COMP`]).
    Sala3d,
}

impl Wall {
    /// The wall named `name` (`escuro`, `parede`, `tela` or `sala-3d`).
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "escuro" | "nenhuma" | "dark" | "none" => Some(Self::Escuro),
            "parede" | "wall" => Some(Self::Parede),
            "tela" | "screen" => Some(Self::Tela),
            "sala-3d" | "sala3d" | "sala" | "room" | "room-3d" => Some(Self::Sala3d),
            _ => None,
        }
    }

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Escuro => "escuro",
            Self::Parede => "parede",
            Self::Tela => "tela",
            Self::Sala3d => "sala-3d",
        }
    }

    /// Every name, for a schema.
    pub const NAMES: [&'static str; 4] = ["escuro", "parede", "tela", "sala-3d"];
}

/// The composition of [`Wall::Sala3d`]: the room, with the gallery ([`COMP`]) on its wall. It is
/// what is rendered then.
pub const ROOM_COMP: &str = "Sala";

/// How the gallery is made.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// The folder of photos.
    pub photos: PathBuf,
    /// The colour.
    pub style: Style,
    /// How long each slide stays, in seconds.
    pub seconds: f64,
    /// The order of the photos.
    pub order: Order,
    /// The shape of the video.
    pub format: Format,
    /// Frames per second.
    pub fps: u32,
    /// The last slide jams and burns.
    pub burn_last: bool,
    /// Music under the projector, a file inside the working folder; it ducks under each clack.
    pub music: Option<PathBuf>,
    /// A CSV of captions, one line per photo: `foto,legenda` ([`read_captions`]).
    pub captions: Option<PathBuf>,
    /// The projector's lens: the picture bulges a little toward the corners.
    pub lens: bool,
    /// Dust and a hair or two on each slide, moving with it (`Film Dust`, from the engine's fork).
    pub dust: bool,
    /// The film's grain over everything (`Add Grain`, Vintage 8mm): on by default; off leaves the
    /// picture clean, with the lamp, the vignette and the colour still there.
    pub grain: bool,
    /// Where the slides are projected.
    pub wall: Wall,
}

impl Options {
    /// The defaults for `photos`: warm, 5 s a slide, by name, 16:9, 24 fps.
    pub fn new(photos: impl Into<PathBuf>) -> Self {
        Self {
            photos: photos.into(),
            style: Style::Quente,
            seconds: 5.0,
            order: Order::Name,
            format: Format::Wide,
            fps: 24,
            burn_last: false,
            music: None,
            captions: None,
            lens: false,
            dust: false,
            grain: true,
            wall: Wall::Escuro,
        }
    }
}

/// The dark between two slides, in seconds: the carousel turning.
pub const DARK: f64 = 0.25;
/// How long the slide takes to focus after it comes in.
pub const FOCUS: f64 = 0.42;
/// How long the slide takes to come in and settle.
pub const SETTLE: f64 = 0.3;
/// How long the arm takes to lift a slide out of the gate, before the change.
pub const LIFT: f64 = 0.12;
/// The name of the lamp's layer: the empty gate, lit, between two slides.
pub const LAMP: &str = "Lâmpada";
/// The frame of the slide: the share of the picture the photo may take.
const FRAME_SHARE: f64 = 0.86;
/// The same with captions: the slide steps back to leave a band under it for the words.
const FRAME_SHARE_CAPTIONED: f64 = 0.78;

impl Gallery {
    /// The share of the picture a slide may take: smaller when there are captions.
    pub fn frame_share(&self) -> f64 {
        if self.slides.iter().any(|s| s.caption.is_some()) { FRAME_SHARE_CAPTIONED } else { FRAME_SHARE }
    }
}

/// The timing of one slide.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Slide {
    /// The photo.
    pub photo: PathBuf,
    /// Its proxy in the working folder: turned as its EXIF says and made small.
    pub proxy: PathBuf,
    /// The proxy's size.
    pub size: (u32, u32),
    /// When the change to it starts (the clack), in comp seconds.
    pub change: f64,
    /// When it comes in, after the dark.
    pub enters: f64,
    /// When it leaves.
    pub leaves: f64,
    /// Its caption, from the CSV of captions.
    pub caption: Option<String>,
}

/// A gallery planned: its slides, its length and its sound.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Gallery {
    /// The slides, in order.
    pub slides: Vec<Slide>,
    /// The whole length, in seconds: slides × (seconds + dark).
    pub length: f64,
    /// The projector's sound (clack and fan).
    pub sound: PathBuf,
    /// Width and height.
    pub size: (u32, u32),
    /// Frames per second.
    pub fps: u32,
}

/// The photos of a folder that the engine reads.
pub fn photos_in(folder: &Path, order: Order) -> Result<Vec<PathBuf>, String> {
    let read = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut photos: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_lowercase().as_str(), "jpg" | "jpeg" | "png"))
        })
        .collect();
    photos.sort();
    match order {
        Order::Name => {}
        Order::Date => photos.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()),
        Order::Shuffled => {
            let mut noise = sound::Noise::new(photos.iter().map(|p| p.to_string_lossy().len() as u64).sum());
            for i in (1..photos.len()).rev() {
                let j = ((noise.value() + 1.0) / 2.0 * (i + 1) as f32) as usize;
                photos.swap(i, j.min(i));
            }
        }
    }
    if photos.is_empty() {
        return Err(format!("nenhuma foto (jpg, jpeg ou png) em {}", folder.display()));
    }
    Ok(photos)
}

/// The photo at `path`, turned as its EXIF orientation says.
pub fn load_upright(path: &Path) -> Result<DynamicImage, String> {
    let why = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut decoder = ImageReader::open(path)
        .map_err(|e| why(&e))?
        .with_guessed_format()
        .map_err(|e| why(&e))?
        .into_decoder()
        .map_err(|e| why(&e))?;
    let orientation = decoder.orientation().map_err(|e| why(&e))?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|e| why(&e))?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

/// The fields of one CSV line, split at `separator`, with `"…"` holding separators and `""` a
/// quote.
fn csv_fields(line: &str, separator: char) -> Vec<String> {
    let (mut fields, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == separator && !quoted => fields.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    fields.push(field);
    fields.into_iter().map(|f| f.trim().to_owned()).collect()
}

/// The captions of a CSV: each line is a photo's file name (with or without its extension) and
/// its caption, split by `,` or, when the first line has `;` and no `,`, by `;` (as a
/// spreadsheet in Portuguese saves it). A first line `foto,legenda` (or `arquivo`, `file`) is a
/// header. Names are compared without case and extension.
pub fn read_captions(path: &Path) -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or_default();
    let separator = if first.contains(';') && !first.contains(',') { ';' } else { ',' };
    let mut captions = Vec::new();
    for (number, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields = csv_fields(line, separator);
        let name = fields[0].clone();
        if number == 0 && matches!(name.to_lowercase().as_str(), "foto" | "arquivo" | "file" | "photo") {
            continue;
        }
        let caption = fields[1..].join(&separator.to_string());
        if name.is_empty() || caption.is_empty() {
            return Err(format!("{}, linha {}: falta a foto ou a legenda", path.display(), number + 1));
        }
        captions.push((name, caption));
    }
    Ok(captions)
}

/// The key a photo is matched by: its file name without extension, lower case.
fn caption_key(name: &str) -> String {
    let name = Path::new(name).file_name().map_or(name.into(), |n| n.to_string_lossy().into_owned());
    let stem = Path::new(&name).file_stem().map_or(name.clone(), |s| s.to_string_lossy().into_owned());
    stem.to_lowercase()
}

/// Plans the gallery: the proxies (upright and no larger than the video) and the sound go to
/// `workdir/.projetor`, which the engine may read.
pub fn plan(options: &Options, workdir: &Path) -> Result<Gallery, String> {
    if options.seconds.is_nan() || options.seconds <= 0.5 {
        return Err("cada slide precisa de mais de 0,5 s".into());
    }
    let photos = photos_in(&options.photos, options.order)?;
    let mut captions = match &options.captions {
        Some(path) => read_captions(path)?,
        None => Vec::new(),
    };
    let folder = workdir.join(".projetor");
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let size = options.format.size();
    let cycle = options.seconds + DARK;
    let mut slides = Vec::with_capacity(photos.len());
    for (i, photo) in photos.into_iter().enumerate() {
        let picture = load_upright(&photo)?;
        let fit = |w: u32, h: u32| {
            (f64::from(size.0) / f64::from(w)).min(f64::from(size.1) / f64::from(h)).min(1.0)
        };
        let scale = fit(picture.width(), picture.height());
        let (w, h) = (
            ((f64::from(picture.width()) * scale).round() as u32).max(1),
            ((f64::from(picture.height()) * scale).round() as u32).max(1),
        );
        let proxy = folder.join(format!("{:03}.png", i + 1));
        picture
            .resize_exact(w, h, FilterType::Lanczos3)
            .to_rgb8()
            .save(&proxy)
            .map_err(|e| format!("{}: {e}", proxy.display()))?;
        let change = i as f64 * cycle;
        let key = caption_key(&photo.to_string_lossy());
        let caption =
            captions.iter().position(|(name, _)| caption_key(name) == key).map(|at| captions.remove(at).1);
        slides.push(Slide {
            photo,
            proxy,
            size: (w, h),
            change,
            enters: change + DARK,
            leaves: change + cycle,
            caption,
        });
    }
    if let Some((name, _)) = captions.first() {
        return Err(format!(
            "a legenda de {name} não tem foto em {} (são {} legendas sem foto)",
            options.photos.display(),
            captions.len()
        ));
    }
    let length = slides.len() as f64 * cycle;
    let clacks: Vec<f64> = slides.iter().map(|s| s.change).collect();
    let sound = folder.join("projetor.wav");
    sound::write_wav(&sound, &sound::projector_sound(length, &clacks, true))
        .map_err(|e| format!("{}: {e}", sound.display()))?;
    Ok(Gallery { slides, length, sound, size, fps: options.fps })
}

/// The name of the gallery's composition.
pub const COMP: &str = "Projetor";

fn layer_of(reply: &Value) -> Result<Value, EngineError> {
    reply
        .get("layer")
        .cloned()
        .ok_or_else(|| EngineError::Tool(format!("o motor não disse a camada: {reply}")))
}

/// Builds the gallery in the open session, in a new composition [`COMP`].
pub fn build(session: &mut Session, gallery: &Gallery, options: &Options) -> Result<(), EngineError> {
    let (width, height) = gallery.size;
    session.command(
        "comp.new",
        json!({ "name": COMP, "width": width, "height": height, "frameRate": gallery.fps, "duration": gallery.length, "background": "#000000" }),
    )?;
    let proxies: Vec<&Path> = gallery.slides.iter().map(|s| s.proxy.as_path()).collect();
    let imported = session.command("file.import", json!({ "paths": proxies }))?;
    let items = imported["items"].as_array().cloned().unwrap_or_default();
    if items.len() != gallery.slides.len() {
        return Err(EngineError::Tool(format!(
            "o motor importou {} de {} fotos: {imported}",
            items.len(),
            gallery.slides.len()
        )));
    }
    let share = gallery.frame_share();
    // With captions the slide sits a little higher, so the band under it holds the words.
    let (cx, cy) = (f64::from(width) / 2.0, f64::from(height) * if share < FRAME_SHARE { 0.47 } else { 0.5 });
    for (i, (slide, item)) in gallery.slides.iter().zip(items).enumerate() {
        let layer = layer_of(&session.command(
            "layer.addItem",
            json!({ "item": item, "time": slide.enters, "in": slide.enters, "out": slide.leaves }),
        )?)?;
        let (w, h) = (f64::from(slide.size.0), f64::from(slide.size.1));
        let scale = (f64::from(width) * share / w).min(f64::from(height) * share / h) * 100.0;
        let call = |session: &mut Session, tool: &str, args: Value| session.call(tool, args)?.ok().map(drop);
        call(
            session,
            "set_property",
            json!({ "layer": layer, "path": "transform/scale", "value": [scale, scale] }),
        )?;
        // As the carousel does it: the slide drops into the gate from above, overshoots, bounces and
        // settles; at the end the arm lifts it out upward, and the gate goes white with the lamp
        // ([`lamp_flashes`]) until the next one drops.
        let t = slide.enters;
        let hh = f64::from(height);
        let mut keys = vec![
            json!({ "time": t, "value": [cx, cy - 0.16 * hh] }),
            json!({ "time": t + 0.11, "value": [cx, cy + 0.012 * hh] }),
            json!({ "time": t + 0.19, "value": [cx, cy - 0.004 * hh] }),
            json!({ "time": t + SETTLE, "value": [cx, cy] }),
        ];
        if slide.leaves - LIFT > t + SETTLE {
            keys.push(json!({ "time": slide.leaves - LIFT, "value": [cx, cy] }));
            keys.push(json!({ "time": slide.leaves, "value": [cx, cy - 0.18 * hh] }));
        }
        call(
            session,
            "add_keyframe",
            json!({ "layer": layer, "timeBase": "comp", "path": "transform/position", "interpolation": "easyEase",
                    "keys": keys }),
        )?;
        call(
            session,
            "add_keyframe",
            json!({ "layer": layer, "timeBase": "comp", "path": "transform/opacity", "keys": [ { "time": t, "value": 0 }, { "time": t + 0.06, "value": 100 } ] }),
        )?;
        // The frame shakes a pixel and a tenth of a degree once it has settled.
        call(
            session,
            "set_property",
            json!({ "layer": layer, "path": "transform/rotation", "expression": "wiggle(5, 0.1)" }),
        )?;
        // The window of the slide's mount: rounded corners, soft edge.
        session.command(
            "mask.new",
            json!({ "layer": layer, "vertices": [[0, 0], [w, 0], [w, h], [0, h]], "closed": true }),
        )?;
        session.command(
            "mask.setRoundness",
            json!({ "layer": layer, "mask": 1, "roundness": (w.min(h) * 0.025).round() }),
        )?;
        call(
            session,
            "set_property",
            json!({ "layer": layer, "path": "masks/mask/feather", "value": [3, 3] }),
        )?;
        // The slide's own dirt, which goes where the slide goes; the lens blurs it with the photo.
        if options.dust {
            let px = 100.0 / scale;
            call(
                session,
                "add_effect",
                json!({ "layer": layer, "effect": "Film Dust", "values": {
                    "dust": DUST_SPECKS, "hairs": 1 + i % 2, "size": DUST_SIZE * px, "opacity": 75,
                    "holdFrames": 0, "randomSeed": i * 7 + 1 } }),
            )?;
        }
        // Out of focus, then focused; every third slide the focus is touched again.
        let blur = session
            .call(
                "add_effect",
                json!({ "layer": layer, "effect": "Camera Lens Blur", "values": { "blurRadius": 0 } }),
            )?
            .ok()?;
        let path = blur.json()["path"].as_str().unwrap_or("effects/#1").to_owned();
        let mut keys = vec![json!({ "time": t, "value": 30 }), json!({ "time": t + FOCUS, "value": 0 })];
        let refocus = t + options.seconds * 0.55;
        if i % 3 == 2 && refocus + 0.5 < slide.leaves {
            keys.extend([
                json!({ "time": refocus, "value": 0 }),
                json!({ "time": refocus + 0.2, "value": 5 }),
                json!({ "time": refocus + 0.45, "value": 0 }),
            ]);
        }
        call(
            session,
            "add_keyframe",
            json!({ "layer": layer, "timeBase": "comp", "path": format!("{path}/blurRadius"), "keys": keys, "interpolation": "easyEase" }),
        )?;
    }
    // Each caption under its slide, coming in once the slide has settled.
    for slide in gallery.slides.iter().filter(|s| s.caption.is_some()) {
        caption(session, gallery, slide)?;
    }
    lamp_flashes(session, gallery)?;
    // The lamp and the film over everything: flicker, corners falling off, grain (if asked).
    let light = layer_of(&session.command("layer.newAdjustment", json!({ "name": "Luz" }))?)?;
    let mut effects = vec![("Exposure", json!({})), ("Vignette", json!({ "amount": 60 }))];
    if options.grain {
        effects.push(("Add Grain", json!({ "preset": 3 })));
    }
    if options.lens {
        effects.push(("Optics Compensation", json!({ "fieldOfView": LENS_FOV })));
    }
    for (effect, values) in effects {
        session.call("add_effect", json!({ "layer": light, "effect": effect, "values": values }))?.ok()?;
    }
    session
        .call(
            "set_property",
            json!({ "layer": light, "path": "effects/#1/master/exposure", "expression": "wiggle(9, 0.05)" }),
        )?
        .ok()?;
    set_wall(session, gallery, options.wall)?;
    set_style(session, options.style)?;
    if options.burn_last {
        burn(session, gallery.slides.len())?;
    }
    // The sound under it all, starting with the comp.
    let sound = session.command("file.import", json!({ "paths": [gallery.sound] }))?;
    let item = sound["items"].get(0).cloned().unwrap_or(Value::Null);
    session.command("layer.addItem", json!({ "item": item, "time": 0, "index": 999 }))?;
    if let Some(music) = &options.music {
        set_music(session, music)?;
        duck_music(session, gallery)?;
    }
    if options.wall == Wall::Sala3d {
        build_room(session, gallery)?;
    }
    Ok(())
}

/// The empty gate between two slides: the lamp's warm white, dimmer at the edges (the vignette
/// over it), rising as the slide lifts out, flickering while the tray turns and gone once the next
/// slide has dropped in. Like the slides, it is under the lamp and the film.
fn lamp_flashes(session: &mut Session, gallery: &Gallery) -> Result<(), EngineError> {
    // The gate's window, the size the first slide takes on the wall, with soft edges: the light
    // falls where the slide is, not on the whole wall.
    let share = gallery.frame_share();
    let (cw, ch) = (f64::from(gallery.size.0), f64::from(gallery.size.1));
    let (w, h) = gallery.slides.first().map_or((cw * share, ch * share), |s| {
        let (sw, sh) = (f64::from(s.size.0), f64::from(s.size.1));
        let fit = (cw * share / sw).min(ch * share / sh);
        (sw * fit, sh * fit)
    });
    let lamp = solid(session, LAMP, "#fff0d2", Some((w, h)))?;
    session.command(
        "mask.new",
        json!({ "layer": lamp, "vertices": [[0, 0], [w, 0], [w, h], [0, h]], "closed": true }),
    )?;
    session
        .call("set_property", json!({ "layer": lamp, "path": "masks/mask/feather", "value": [40, 40] }))?
        .ok()?;
    let mut keys = vec![json!({ "time": 0.0, "value": 0 })];
    for (i, slide) in gallery.slides.iter().enumerate().skip(1) {
        let lifted = gallery.slides[i - 1].leaves;
        keys.extend([
            json!({ "time": lifted - LIFT, "value": 0 }),
            json!({ "time": lifted - 0.02, "value": 82 }),
            json!({ "time": (lifted + slide.enters) / 2.0, "value": 64 }),
            json!({ "time": slide.enters - 0.01, "value": 86 }),
            json!({ "time": slide.enters + 0.09, "value": 0 }),
        ]);
    }
    session
        .call(
            "add_keyframe",
            json!({ "layer": lamp, "timeBase": "comp", "path": "transform/opacity", "keys": keys }),
        )?
        .ok()
        .map(drop)
}

/// The composition a gallery renders: [`ROOM_COMP`] when it has one, else [`COMP`].
pub fn output_comp(session: &mut Session) -> Result<&'static str, EngineError> {
    let summary = session.command("project.summary", json!({}))?;
    let room = summary["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["type"] == "Composition" && i["name"] == ROOM_COMP);
    Ok(if room { ROOM_COMP } else { COMP })
}

/// Runs `edit` with [`COMP`] active (a change of the gallery lands in it), then makes the
/// composition the gallery renders active again.
fn in_gallery<T>(
    session: &mut Session,
    edit: impl FnOnce(&mut Session) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    session.command("comp.open", json!({ "comp": COMP }))?;
    let done = edit(session)?;
    let output = output_comp(session)?;
    if output != COMP {
        session.command("comp.open", json!({ "comp": output }))?;
    }
    Ok(done)
}

/// A solid named `name` filling the gallery (or `size`), at the back or the front.
fn solid(
    session: &mut Session,
    name: &str,
    color: &str,
    size: Option<(f64, f64)>,
) -> Result<Value, EngineError> {
    let mut params = json!({ "name": name, "color": color });
    if let Some((w, h)) = size {
        // Whole pixels: the engine ignores a size with a fraction and makes the solid the comp's.
        params["width"] = json!(w.round() as u32);
        params["height"] = json!(h.round() as u32);
    }
    layer_of(&session.command("layer.newSolid", params)?)
}

/// A radial light on `layer` of size `size`: `inner` at its centre, falling to `outer` at
/// `reach` of its height from the centre.
fn spill(
    session: &mut Session,
    layer: &Value,
    size: (f64, f64),
    centre: (f64, f64),
    reach: f64,
    inner: [f64; 3],
    outer: [f64; 3],
) -> Result<(), EngineError> {
    session
        .call(
            "add_effect",
            json!({ "layer": layer, "effect": "Gradient Ramp", "values": {
                "start": [centre.0, centre.1], "startColor": [inner[0], inner[1], inner[2], 1.0],
                "end": [centre.0, centre.1 + size.1 * reach], "endColor": [outer[0], outer[1], outer[2], 1.0], "shape": 1 } }),
        )?
        .ok()
        .map(drop)
}

/// A white solid over everything, multiplied, with `Fractal Noise` of this grain: the black
/// stays black, the picture takes the texture.
fn texture(
    session: &mut Session,
    name: &str,
    contrast: f64,
    brightness: f64,
    scale: f64,
) -> Result<(), EngineError> {
    let layer = solid(session, name, "#ffffff", None)?;
    session
        .call(
            "add_effect",
            json!({ "layer": layer, "effect": "Fractal Noise", "values": {
                "contrast": contrast, "brightness": brightness, "transform/scale": scale, "complexity": 4 } }),
        )?
        .ok()?;
    session.command("layer.setBlendMode", json!({ "layers": [layer], "mode": "Multiply" })).map(drop)
}

/// The names of the layers of each wall.
pub const WALL_LAYERS: [&str; 5] = ["Parede", "Luz na parede", "Escuro da sala", "Tela", "Contas da tela"];

/// Puts the gallery on `wall` (the room is built at the end of [`build`], around the rest).
fn set_wall(session: &mut Session, gallery: &Gallery, wall: Wall) -> Result<(), EngineError> {
    let (w, h) = (f64::from(gallery.size.0), f64::from(gallery.size.1));
    match wall {
        Wall::Escuro | Wall::Sala3d => Ok(()),
        Wall::Parede => {
            texture(session, "Parede", 22.0, 42.0, 14.0)?;
            let light = solid(session, "Luz na parede", "#000000", None)?;
            spill(session, &light, (w, h), (w / 2.0, h / 2.0), 0.97, [0.34, 0.31, 0.27], [0.03, 0.03, 0.03])?;
            session.command("layer.arrange", json!({ "layers": [light], "to": "back" })).map(drop)
        }
        Wall::Tela => {
            let dark = solid(session, "Escuro da sala", "#000000", None)?;
            session.command("layer.arrange", json!({ "layers": [dark], "to": "back" }))?;
            let (sw, sh) = ((w * 0.94).round(), (h * 0.94).round());
            let screen = solid(session, "Tela", "#000000", Some((sw, sh)))?;
            spill(
                session,
                &screen,
                (sw, sh),
                (sw / 2.0, sh / 2.0),
                0.8,
                [0.46, 0.46, 0.47],
                [0.17, 0.17, 0.18],
            )?;
            session.command(
                "mask.new",
                json!({ "layer": screen, "vertices": [[0, 0], [sw, 0], [sw, sh], [0, sh]], "closed": true }),
            )?;
            session.command(
                "mask.setRoundness",
                json!({ "layer": screen, "mask": 1, "roundness": (sh * 0.01).round() }),
            )?;
            session.command("layer.arrange", json!({ "layers": [screen], "above": dark }))?;
            texture(session, "Contas da tela", 18.0, 48.0, 3.0)
        }
    }
}

/// [`Wall::Sala3d`]: the composition [`ROOM_COMP`], with the gallery as a 3D layer on its back
/// wall (added, so the wall lit by the spill shows through the dark), the floor, and a 35 mm
/// camera from the left and a little above.
fn build_room(session: &mut Session, gallery: &Gallery) -> Result<(), EngineError> {
    let (w, h) = (f64::from(gallery.size.0), f64::from(gallery.size.1));
    session.command(
        "comp.new",
        json!({ "name": ROOM_COMP, "width": gallery.size.0, "height": gallery.size.1, "frameRate": gallery.fps, "duration": gallery.length, "background": "#000000" }),
    )?;
    let projection = layer_of(&session.command("layer.addItem", json!({ "item": COMP, "time": 0 }))?)?;
    let (ww, wh) = (w * 4.0, h * 2.5);
    let wall = solid(session, "Parede da sala", "#000000", Some((ww, wh)))?;
    spill(session, &wall, (ww, wh), (ww / 2.0, wh / 2.0), 0.53, [0.26, 0.234, 0.208], [0.035, 0.03, 0.028])?;
    let (fw, fd) = (w * 2.5, w * 2.5);
    let floor = solid(session, "Chão", "#000000", Some((fw, fd)))?;
    spill(
        session,
        &floor,
        (fw, fd),
        (fw / 2.0, fd / 2.0 - fd * 0.39),
        0.48,
        [0.12, 0.10, 0.09],
        [0.015, 0.015, 0.015],
    )?;
    session.command(
        "layer.setSwitch",
        json!({ "layers": [projection, wall, floor], "switch": "threeD", "value": true }),
    )?;
    let set = |session: &mut Session, layer: &Value, path: &str, value: Value| {
        session.call("set_property", json!({ "layer": layer, "path": path, "value": value }))?.ok().map(drop)
    };
    set(session, &wall, "transform/position", json!([w / 2.0, h / 2.0, 2.0]))?;
    set(session, &floor, "transform/position", json!([w / 2.0, h * 1.22, -w * 0.47]))?;
    set(session, &floor, "transform/rotationX", json!(90))?;
    session.command("layer.setBlendMode", json!({ "layers": [projection], "mode": "Add" }))?;
    session.command(
        "layer.newCamera",
        json!({ "name": "Câmera", "preset": "35mm", "position": [w / 2.0 - w * 0.74, h / 2.0 - h * 0.22, -w * 1.64],
                "poi": [w / 2.0 + w * 0.047, h / 2.0 + h * 0.153, 0] }),
    )
    .map(drop)
}

/// How much the projector's lens bulges the picture (`Optics Compensation`'s field of view).
pub const LENS_FOV: f64 = 18.0;
/// Specks of dust on each slide.
pub const DUST_SPECKS: u32 = 40;
/// The biggest speck, in pixels of the video.
pub const DUST_SIZE: f64 = 3.0;

/// The name of a slide's caption layer: `Legenda 3`.
pub fn caption_name(number: usize) -> String {
    format!("Legenda {number}")
}

/// Puts `slide`'s caption under it, in light type on the dark below the mount, fading in once
/// the slide has settled and out as it leaves.
fn caption(session: &mut Session, gallery: &Gallery, slide: &Slide) -> Result<(), EngineError> {
    let (width, height) = (f64::from(gallery.size.0), f64::from(gallery.size.1));
    let number = gallery.slides.iter().position(|s| std::ptr::eq(s, slide)).unwrap_or(0) + 1;
    let size = (height.min(width) * 0.045).round();
    let layer = layer_of(&session.command(
        "layer.newText",
        json!({ "text": slide.caption, "name": caption_name(number), "size": size, "fill": "#f1e6cf",
                "position": [width / 2.0, height * (0.47 + gallery.frame_share() / 2.0) + size * 1.45], "justify": "center" }),
    )?)?;
    let shown = slide.enters + SETTLE;
    session
        .call(
            "add_keyframe",
            json!({ "layer": layer, "timeBase": "comp", "path": "transform/opacity", "keys": [
                { "time": 0, "value": 0 }, { "time": shown, "value": 0 }, { "time": shown + 0.3, "value": 92 },
                { "time": slide.leaves - 0.12, "value": 92 }, { "time": slide.leaves, "value": 0 } ] }),
        )?
        .ok()
        .map(drop)
}

/// How far the music ducks under each clack, in dB below its level.
pub const DUCK_DB: f64 = 10.0;

/// The music ducks under each clack: its level dips [`DUCK_DB`] from just before the change and
/// comes back once the slide is in.
pub fn duck_music(session: &mut Session, gallery: &Gallery) -> Result<(), EngineError> {
    let Some(music) = music_layer(session)? else { return Ok(()) };
    let (level, low) = (MUSIC_DB, MUSIC_DB - DUCK_DB);
    let mut keys = vec![json!({ "time": 0, "value": [level, level] })];
    for slide in gallery.slides.iter().filter(|s| s.change > 0.0) {
        keys.extend([
            json!({ "time": slide.change - 0.04, "value": [level, level] }),
            json!({ "time": slide.change + 0.02, "value": [low, low] }),
            json!({ "time": slide.enters + 0.1, "value": [low, low] }),
            json!({ "time": slide.enters + 0.45, "value": [level, level] }),
        ]);
    }
    session
        .call(
            "add_keyframe",
            json!({ "layer": music, "timeBase": "comp", "path": "audio/levels", "keys": keys }),
        )?
        .ok()
        .map(drop)
}

/// The level of the music under the projector, in dB.
pub const MUSIC_DB: f64 = -12.0;

/// The music's layer: the audio layer that is not the projector's own sound.
fn music_layer(session: &mut Session) -> Result<Option<Value>, EngineError> {
    let comp = session.call("get_comp", json!({ "comp": COMP }))?.ok()?.json();
    Ok(comp["layers"].as_array().into_iter().flatten().find_map(|layer| {
        let name = layer["name"].as_str()?;
        let audio = layer["type"] == "Footage" && !name.ends_with(".png") && name != "projetor.wav";
        audio.then(|| layer["id"].clone())
    }))
}

/// The style's layer that is in the project now, and its style.
pub fn current_style(session: &mut Session) -> Result<Option<(String, Option<Style>)>, EngineError> {
    let comp = session.call("get_comp", json!({ "comp": COMP }))?.ok()?.json();
    Ok(comp["layers"].as_array().into_iter().flatten().find_map(|layer| {
        let name = layer["name"].as_str()?;
        let style = name.strip_prefix(COLOR_PREFIX)?.strip_suffix(')').and_then(Style::parse);
        Some((name.to_owned(), style))
    }))
}

/// Gives the gallery the style `style`, changing only the style's layer, in one undo step.
pub fn set_style(session: &mut Session, style: Style) -> Result<(), EngineError> {
    in_gallery(session, |session| style_here(session, style))
}

fn style_here(session: &mut Session, style: Style) -> Result<(), EngineError> {
    let mut steps = Vec::new();
    if let Some((name, _)) = current_style(session)? {
        steps.push(json!({ "command": "edit.clear", "params": { "layers": [name] } }));
    }
    let offset = steps.len();
    for mut step in style.steps() {
        // `$1` is the new layer: after the clear it is step 2.
        if offset > 0 {
            let text = step.to_string().replace("\"$1.layer\"", &format!("\"${}.layer\"", 1 + offset));
            step = serde_json::from_str(&text).unwrap_or(step);
        }
        steps.push(step);
    }
    session
        .call("batch", json!({ "steps": steps, "label": format!("Estilo {}", style.name()) }))?
        .ok()
        .map(drop)
}

/// The slide layers of the gallery, from the first to the last, by their In point.
pub fn slide_layers(session: &mut Session) -> Result<Vec<Value>, EngineError> {
    let comp = session.call("get_comp", json!({ "comp": COMP }))?.ok()?.json();
    let mut layers: Vec<Value> = comp["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l["type"] == "Footage" && l["name"].as_str().is_some_and(|n| n.ends_with(".png")))
        .cloned()
        .collect();
    layers.sort_by(|a, b| a["in"].as_f64().unwrap_or(0.0).total_cmp(&b["in"].as_f64().unwrap_or(0.0)));
    Ok(layers)
}

/// How far the slide has burnt when it leaves: holes, not a black frame.
const BURN_AT_END: f64 = 60.0;

/// Makes slide `number` (from 1) jam and burn in its last second and a half, changing nothing
/// else.
pub fn burn(session: &mut Session, number: usize) -> Result<(), EngineError> {
    let layers = slide_layers(session)?;
    let layer = layers
        .get(number.wrapping_sub(1))
        .ok_or_else(|| EngineError::Tool(format!("não há slide {number}: são {}", layers.len())))?;
    let (id, out) = (layer["id"].clone(), layer["out"].as_f64().unwrap_or(0.0));
    let start = (out - 1.5).max(layer["in"].as_f64().unwrap_or(0.0) + SETTLE);
    let effect = session.call("add_effect", json!({ "layer": id, "effect": "Film Burn" }))?.ok()?;
    let path = effect.json()["path"].as_str().unwrap_or("effects/#2").to_owned();
    session
        .call(
            "add_keyframe",
            json!({ "layer": id, "timeBase": "comp", "path": format!("{path}/burn"), "keys": [ { "time": start, "value": 0 }, { "time": out, "value": BURN_AT_END } ], "interpolation": "easyEase" }),
        )?
        .ok()
        .map(drop)
}

/// Puts `music` under the projector, [`MUSIC_DB`] down, from the start.
pub fn set_music(session: &mut Session, music: &Path) -> Result<(), EngineError> {
    let imported = session.command("file.import", json!({ "paths": [music] }))?;
    let item = imported["items"]
        .get(0)
        .cloned()
        .ok_or_else(|| EngineError::Tool(format!("a trilha não entrou: {imported}")))?;
    let layer =
        layer_of(&session.command("layer.addItem", json!({ "item": item, "time": 0, "index": 999 }))?)?;
    session
        .call(
            "set_property",
            json!({ "layer": layer, "path": "audio/levels", "value": [MUSIC_DB, MUSIC_DB] }),
        )?
        .ok()
        .map(drop)
}

/// How many slides the template has.
pub const TEMPLATE_SLIDES: usize = 4;

/// The name of the template's slide `number` (from 1), the item to replace with a photo.
pub fn template_slide_name(number: usize) -> String {
    format!("Foto {number} (troque)")
}

/// The name of the template's sound, the item to replace with the projector's sound.
pub const TEMPLATE_SOUND: &str = "Som do projetor (troque)";

/// The greys of the template's slides, one per slide, so each change shows.
const TEMPLATE_GREYS: [&str; TEMPLATE_SLIDES] = ["#9a9a9a", "#7a7a7a", "#b0b0b0", "#888888"];

/// Saves at `out` the gallery as a template to open in EffectCraft: [`TEMPLATE_SLIDES`] slides
/// of 3:2 whose source is a grey solid ([`template_slide_name`]) and the sound a placeholder
/// ([`TEMPLATE_SOUND`]), so the project names no file and opens on any computer, showing every
/// slide's movement, focus and mount; Replace Layer Source (or Alt-drag) puts each photo in
/// its place, keeping all of that. `options.photos` is not read.
pub fn save_template(session: &mut Session, options: &Options, out: &Path) -> Result<(), String> {
    let folder = session.workdir().join(".projetor-modelo");
    let photos = folder.join("fotos");
    std::fs::create_dir_all(&photos).map_err(|e| format!("{}: {e}", photos.display()))?;
    for number in 1..=TEMPLATE_SLIDES {
        let path = photos.join(format!("{number:02}.png"));
        image::RgbImage::from_pixel(1200, 800, image::Rgb([128, 128, 128]))
            .save(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let made = (|| -> Result<(), String> {
        let options = Options { photos: photos.clone(), music: None, captions: None, ..options.clone() };
        let gallery = plan(&options, &folder)?;
        let err = |e: EngineError| e.to_string();
        build(session, &gallery, &options).map_err(err)?;
        // The solids go into the gallery, even when the room is the composition open now.
        session.command("comp.open", json!({ "comp": COMP })).map_err(err)?;
        let slides = slide_layers(session).map_err(err)?;
        if slides.len() != TEMPLATE_SLIDES {
            return Err(format!("o modelo ficou com {} slides, e não {TEMPLATE_SLIDES}", slides.len()));
        }
        for (i, (slide, planned)) in slides.iter().zip(&gallery.slides).enumerate() {
            let name = template_slide_name(i + 1);
            let solid = layer_of(&session.command(
                "layer.newSolid",
                json!({ "name": name, "color": TEMPLATE_GREYS[i], "width": planned.size.0, "height": planned.size.1 }),
            ).map_err(err)?).map_err(err)?;
            session
                .command("layer.replaceSource", json!({ "layer": slide["id"], "item": name }))
                .map_err(err)?;
            session.command("edit.clear", json!({ "layers": [solid] })).map_err(err)?;
        }
        let summary = session.command("project.summary", json!({})).map_err(err)?;
        let sound =
            summary["items"].as_array().into_iter().flatten().find(|i| i["name"] == "projetor.wav").cloned();
        if let Some(sound) = sound {
            session
                .command(
                    "file.replaceWithPlaceholder",
                    json!({ "item": sound["id"], "duration": gallery.length }),
                )
                .map_err(err)?;
            session
                .command("project.rename", json!({ "item": sound["id"], "name": TEMPLATE_SOUND }))
                .map_err(err)?;
        }
        session.command("file.removeUnusedFootage", json!({})).map_err(err)?;
        let output = output_comp(session).map_err(err)?;
        session.command("comp.open", json!({ "comp": output })).map_err(err)?;
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        session.save(out).map_err(err)
    })();
    let _ = std::fs::remove_dir_all(&folder);
    made
}

/// Plans and builds the gallery, saves the project next to `out` and renders `out`.
pub fn make(session: &mut Session, options: &Options, out: &Path) -> Result<Gallery, String> {
    make_watching(session, options, out, None)
}

/// [`make`] with the render's progress and cancelling ([`crate::engine::Watch`]): a cancelled
/// render leaves the project saved and no MP4.
pub fn make_watching(
    session: &mut Session,
    options: &Options,
    out: &Path,
    watch: Option<&mut crate::engine::Watch<'_>>,
) -> Result<Gallery, String> {
    if let Some(folder) = out.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let gallery = plan(options, session.workdir())?;
    build(session, &gallery, options).map_err(|e| e.to_string())?;
    let project = out.with_extension("ecproj");
    session.save(&project).map_err(|e| e.to_string())?;
    let comp = output_comp(session).map_err(|e| e.to_string())?;
    session.render_mp4_watching(Some(comp), out, watch).map_err(|e| e.to_string())?;
    Ok(gallery)
}

#[cfg(test)]
mod format_tests {
    use super::Format;

    #[test]
    fn every_format_of_the_networks_at_1080() {
        let sizes: Vec<_> = Format::NAMES.iter().map(|n| Format::parse(n).expect(n).size()).collect();
        assert_eq!(sizes, [(1920, 1080), (1080, 1920), (1080, 1350), (1080, 1080)]);
        assert_eq!(Format::parse("4:3"), None);
    }
}
