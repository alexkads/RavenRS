//! Ready pieces from the engine's own templates (`templates.list`): a lower third and a logo
//! reveal filled in one call, the brand of the working folder (colours, font, logo) that they
//! use when the request does not say, and the export of the open composition in each format the
//! engine writes.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::engine::{EngineError, Session, Watch};

/// The file of the brand, in the working folder.
pub const BRAND_FILE: &str = "marca.json";

/// The brand of the working folder: what the pieces use when the request does not say.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Brand {
    /// Its colours, `#rrggbb`, the main one first.
    #[serde(default)]
    pub colors: Vec<String>,
    /// The font family of its text, as `list_fonts` names it.
    #[serde(default)]
    pub font: Option<String>,
    /// Its logo, a picture inside the working folder (relative to it).
    #[serde(default)]
    pub logo: Option<PathBuf>,
}

impl Brand {
    /// The brand saved in `workdir`, or none.
    pub fn load(workdir: &Path) -> Result<Option<Self>, String> {
        let path = workdir.join(BRAND_FILE);
        match std::fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map(Some).map_err(|e| format!("{}: {e}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Saves it in `workdir`, after checking its colours.
    pub fn save(&self, workdir: &Path) -> Result<PathBuf, String> {
        if let Some(bad) = self.colors.iter().find(|c| hex(c).is_none()) {
            return Err(format!("cor inválida: {bad} (use #rrggbb)"));
        }
        let path = workdir.join(BRAND_FILE);
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Its main colour.
    pub fn main_color(&self) -> Option<&str> {
        self.colors.first().map(String::as_str)
    }
}

/// `#rrggbb` as the engine's colour, from 0 to 1 with alpha; `None` when it is not one.
pub fn hex(text: &str) -> Option<[f64; 4]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok().map(|v| f64::from(v) / 255.0);
    Some([part(0)?, part(2)?, part(4)?, 1.0])
}

/// What to put in one control of a template: its name in `essential.list` and the value.
pub type Fill<'a> = (&'a str, Value);

/// Starts a new untitled project from the engine's template `id` (this replaces the open
/// project, as "New Project from Template" does) and fills its controls by name.
pub fn from_template(session: &mut Session, id: &str, fills: &[Fill<'_>]) -> Result<Value, EngineError> {
    let created = session.command("templates.create", json!({ "id": id }))?;
    let controls = session.command("essential.list", json!({}))?;
    for (name, value) in fills {
        let control =
            controls["controls"].as_array().into_iter().flatten().find(|c| c["name"] == *name).ok_or_else(
                || EngineError::Tool(format!("o modelo {id} não tem o campo {name}: {controls}")),
            )?;
        session
            .call(
                "set_property",
                json!({ "layer": control["layer"], "path": control["path"], "value": value }),
            )?
            .ok()?;
    }
    Ok(json!({ "comp": created["comp"], "template": created["template"] }))
}

/// The layers of the active composition.
fn layers(session: &mut Session) -> Result<Vec<Value>, EngineError> {
    Ok(session.call("get_comp", json!({}))?.ok()?.json()["layers"].as_array().cloned().unwrap_or_default())
}

/// Puts the template over `footage` (a video or a picture of the working folder): the footage
/// goes under everything, whole and in its own proportion (never cut nor stretched: it fills the
/// width or the height, whichever it reaches first), and the template's preview background goes
/// away.
pub fn over(session: &mut Session, footage: &Path) -> Result<(), EngineError> {
    let imported = session.command("file.import", json!({ "paths": [footage] }))?;
    let item = imported["items"]
        .get(0)
        .cloned()
        .ok_or_else(|| EngineError::Tool(format!("{} não entrou: {imported}", footage.display())))?;
    let layer =
        session.command("layer.addItem", json!({ "item": item, "time": 0, "index": 999 }))?["layer"].clone();
    // `fit` is Fit to Comp, which stretches; fitting the side that reaches first keeps the
    // proportion and shows the whole picture.
    let (width, height) = item_size(session, &item)?;
    let comp = session.call("get_comp", json!({}))?.ok()?.json();
    let (cw, ch) = (comp["width"].as_f64().unwrap_or(1.0), comp["height"].as_f64().unwrap_or(1.0));
    let op = if width / height.max(1.0) > cw / ch.max(1.0) { "fitWidth" } else { "fitHeight" };
    session.command("layer.transform", json!({ "layers": [layer], "op": op }))?;
    let backgrounds: Vec<Value> = layers(session)?
        .into_iter()
        .filter(|l| l["name"].as_str().is_some_and(|n| n.starts_with("Preview Background")))
        .map(|l| l["id"].clone())
        .collect();
    if !backgrounds.is_empty() {
        session.command("edit.clear", json!({ "layers": backgrounds }))?;
    }
    Ok(())
}

/// Gives every text layer of the active composition the font `family`.
pub fn use_font(session: &mut Session, family: &str) -> Result<(), EngineError> {
    let texts: Vec<Value> =
        layers(session)?.into_iter().filter(|l| l["type"] == "Text").map(|l| l["id"].clone()).collect();
    if texts.is_empty() {
        return Ok(());
    }
    session.command("layer.setText", json!({ "layers": texts, "font": family })).map(drop)
}

/// A lower third: a name, a line under it and a bar of colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LowerThird {
    /// The name, on top.
    pub name: String,
    /// The line under it.
    pub title: Option<String>,
    /// The bar's colour, `#rrggbb`; the brand's when missing.
    pub color: Option<String>,
    /// A video or picture to put it over.
    pub over: Option<PathBuf>,
}

/// Builds `piece` from the engine's `lower-third`, in the brand of `workdir` when it has one.
pub fn lower_third(
    session: &mut Session,
    piece: &LowerThird,
    brand: Option<&Brand>,
) -> Result<Value, EngineError> {
    let color = piece.color.as_deref().or_else(|| brand.and_then(Brand::main_color));
    let mut fills = vec![("Name", json!(piece.name))];
    fills.push(("Title", json!(piece.title.clone().unwrap_or_default())));
    if let Some(color) = color {
        fills.push(("Bar Color", json!(checked(color)?)));
    }
    let made = from_template(session, "lower-third", &fills)?;
    finish(session, piece.over.as_deref(), brand)?;
    Ok(made)
}

/// A logo reveal: the brand's name and its logo (a shape of colour, or the brand's picture).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogoReveal {
    /// The name under the logo.
    pub name: String,
    /// The logo's colour, `#rrggbb`; the brand's when missing.
    pub color: Option<String>,
    /// A picture of the logo, inside the working folder; the brand's when missing.
    pub logo: Option<PathBuf>,
    /// A video or picture to put it over.
    pub over: Option<PathBuf>,
}

/// Builds `piece` from the engine's `logo-reveal`: with a picture, it takes the place, the size
/// and the animation of the template's logo shape, which goes away.
pub fn logo_reveal(
    session: &mut Session,
    piece: &LogoReveal,
    brand: Option<&Brand>,
) -> Result<Value, EngineError> {
    let color = piece.color.as_deref().or_else(|| brand.and_then(Brand::main_color));
    let mut fills = vec![("Brand Name", json!(piece.name))];
    if let Some(color) = color {
        fills.push(("Logo Color", json!(checked(color)?)));
    }
    let made = from_template(session, "logo-reveal", &fills)?;
    let workdir = session.workdir().to_path_buf();
    let logo = piece.logo.clone().or_else(|| brand.and_then(|b| b.logo.as_ref()).map(|l| workdir.join(l)));
    if let Some(logo) = logo {
        let shape = layers(session)?
            .into_iter()
            .find(|l| l["name"].as_str().is_some_and(|n| n.starts_with("Logo")))
            .ok_or_else(|| EngineError::Tool("o modelo logo-reveal não tem a camada do logo".into()))?;
        let imported = session.command("file.import", json!({ "paths": [logo] }))?;
        let item = imported["items"].get(0).cloned().unwrap_or(Value::Null);
        let index = shape["index"].clone();
        let picture =
            session.command("layer.addItem", json!({ "item": item, "time": 0, "index": index }))?["layer"]
                .clone();
        // The picture takes the shape's place at the end of the reveal, a fifth of the height
        // tall, then follows the shape (its keys of place, scale and opacity) as its child.
        let comp = session.call("get_comp", json!({}))?.ok()?.json();
        let end = comp["duration"].as_f64().unwrap_or(5.0);
        let place = session
            .call("get_property", json!({ "layer": shape["id"], "path": "transform/position", "time": end }))?
            .ok()?
            .json()["value"]
            .clone();
        let size = item_size(session, &item)?;
        let tall = comp["height"].as_f64().unwrap_or(1080.0) * 0.2;
        let scale = (tall / size.1.max(1.0))
            .min(comp["width"].as_f64().unwrap_or(1920.0) * 0.5 / size.0.max(1.0))
            * 100.0;
        session
            .call("set_property", json!({ "layer": picture, "path": "transform/position", "value": place }))?
            .ok()?;
        session
            .call(
                "set_property",
                json!({ "layer": picture, "path": "transform/scale", "value": [scale, scale] }),
            )?
            .ok()?;
        session.command(
            "layer.setParent",
            json!({ "layers": [picture], "parent": shape["id"], "compensate": true }),
        )?;
        session.command(
            "layer.setSwitch",
            json!({ "layers": [shape["id"]], "switch": "video", "value": false }),
        )?;
    }
    finish(session, piece.over.as_deref(), brand)?;
    Ok(made)
}

/// Width and height of a project item.
fn item_size(session: &mut Session, item: &Value) -> Result<(f64, f64), EngineError> {
    let project = session.call("get_project", json!({}))?.ok()?.json();
    let found = project["items"].as_array().into_iter().flatten().find(|i| i["id"] == *item);
    let size = found.map(|i| i["size"].clone()).unwrap_or(Value::Null);
    Ok((size[0].as_f64().unwrap_or(1.0), size[1].as_f64().unwrap_or(1.0)))
}

/// The colour `text` if it is `#rrggbb`, else why not.
fn checked(text: &str) -> Result<&str, EngineError> {
    hex(text).map(|_| text).ok_or_else(|| EngineError::Tool(format!("cor inválida: {text} (use #rrggbb)")))
}

fn finish(session: &mut Session, over: Option<&Path>, brand: Option<&Brand>) -> Result<(), EngineError> {
    if let Some(font) = brand.and_then(|b| b.font.as_deref()) {
        use_font(session, font)?;
    }
    if let Some(footage) = over {
        self::over(session, footage)?;
    }
    Ok(())
}

/// The formats [`export`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    /// H.264 in MP4, with sound.
    Mp4,
    /// ProRes 422 HQ in MOV, with sound, for editing.
    ProRes,
    /// VP9 in WebM, for the web.
    WebM,
    /// An animated GIF.
    Gif,
    /// One PNG per frame, in a folder.
    Png,
    /// Lottie JSON, for apps (vector; effects that are not vector are left out, with a warning).
    Lottie,
}

impl ExportFormat {
    /// The format named `name`.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.trim().to_lowercase().as_str() {
            "mp4" | "h264" => Self::Mp4,
            "prores" | "mov" => Self::ProRes,
            "webm" => Self::WebM,
            "gif" => Self::Gif,
            "png" | "sequencia" | "sequência" | "sequence" => Self::Png,
            "lottie" | "json" => Self::Lottie,
            _ => return None,
        })
    }

    /// Every name, for a schema.
    pub const NAMES: [&'static str; 6] = ["mp4", "prores", "webm", "gif", "png", "lottie"];
}

/// Renders the active composition (or `comp`) as `format` to `out`: a file, or for [`ExportFormat::Png`]
/// a folder that gets `quadro_00000.png`… The project must be saved first.
pub fn export(
    session: &mut Session,
    format: ExportFormat,
    comp: Option<&str>,
    out: &Path,
    watch: Option<&mut Watch<'_>>,
) -> Result<Value, EngineError> {
    let (engine_format, output) = match format {
        ExportFormat::Mp4 => return session.render_mp4_watching(comp, out, watch),
        ExportFormat::Lottie => {
            return session.command("file.exportLottie", json!({ "comp": comp, "path": out }));
        }
        ExportFormat::ProRes => ("prores", out.to_path_buf()),
        ExportFormat::WebM => ("webm", out.to_path_buf()),
        ExportFormat::Gif => ("gif", out.to_path_buf()),
        ExportFormat::Png => {
            std::fs::create_dir_all(out).map_err(|e| EngineError::Tool(format!("{}: {e}", out.display())))?;
            ("png", out.join("quadro_[#####].png"))
        }
    };
    let mut add = json!({ "format": engine_format, "output": output });
    if matches!(format, ExportFormat::ProRes | ExportFormat::WebM) {
        add["audio"] = json!("auto");
    }
    if let Some(comp) = comp {
        add["comp"] = json!(comp);
    }
    session.render_watching(add, watch)
}
