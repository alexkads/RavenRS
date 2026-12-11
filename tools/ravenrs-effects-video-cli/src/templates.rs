//! Ready pieces built on the engine's commands, so a model spends one turn where it would spend
//! ten: a title card (background, title coming in, an effect on it). A small local model chooses
//! one tool well; it does not chain fifteen.

use serde_json::{Value, json};

use crate::engine::{EngineError, Session};

/// Where the title comes in from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// From the left edge.
    Left,
    /// From the right edge.
    Right,
    /// From below.
    Below,
    /// Fading in where it stays.
    Fade,
}

impl Entry {
    /// The entry named `name` (`esquerda`, `direita`, `baixo` or `fade`); left when unknown.
    pub fn parse(name: &str) -> Self {
        match name.trim().to_lowercase().as_str() {
            "direita" | "right" => Self::Right,
            "baixo" | "below" | "bottom" => Self::Below,
            "fade" | "fade-in" | "aparecer" => Self::Fade,
            _ => Self::Left,
        }
    }
}

/// A title card.
#[derive(Clone, Debug, PartialEq)]
pub struct TitleCard {
    /// The title.
    pub title: String,
    /// A line under it, if any.
    pub subtitle: Option<String>,
    /// The background colour, `#rrggbb` or a name (azul, preto, branco, vermelho, verde, roxo).
    pub background: String,
    /// Where the title comes in from.
    pub entry: Entry,
    /// An effect on the title (`Glow`), if any.
    pub effect: Option<String>,
    /// Width, height, frames per second and seconds of a new composition.
    pub comp: (u32, u32, u32, f64),
}

/// A colour by its name in Portuguese or English, or as written.
pub fn colour(name: &str) -> String {
    match name.trim().to_lowercase().as_str() {
        "azul" | "blue" => "#1f4fd1",
        "preto" | "black" => "#000000",
        "branco" | "white" => "#ffffff",
        "vermelho" | "red" => "#c62828",
        "verde" | "green" => "#2e7d32",
        "roxo" | "purple" => "#6a1b9a",
        "amarelo" | "yellow" => "#f9a825",
        other if other.starts_with('#') => return other.to_owned(),
        _ => "#1f4fd1",
    }
    .to_owned()
}

fn layer(reply: &Value) -> Result<Value, EngineError> {
    reply
        .get("layer")
        .cloned()
        .ok_or_else(|| EngineError::Tool(format!("o motor não disse a camada: {reply}")))
}

/// Builds the title card in a new composition named `Título`: background, title coming in over
/// the first second with easy ease, the effect on it, the subtitle fading in at 1.5 s.
pub fn title_card(session: &mut Session, card: &TitleCard) -> Result<Value, EngineError> {
    title_card_named(session, card, "Título")
}

/// [`title_card`] in a new composition named `name`.
pub fn title_card_named(session: &mut Session, card: &TitleCard, name: &str) -> Result<Value, EngineError> {
    let (width, height, fps, seconds) = card.comp;
    session.command(
        "comp.new",
        json!({ "name": name, "width": width, "height": height, "frameRate": fps, "duration": seconds, "background": "#000000" }),
    )?;
    session.command("layer.newSolid", json!({ "name": "Fundo", "color": colour(&card.background) }))?;
    let size = f64::from(height) * 0.24;
    let title = layer(&session.command(
        "layer.newText",
        json!({ "text": card.title, "size": size, "fill": "#ffffff", "name": "Título" }),
    )?)?;
    let (cx, cy) = (
        f64::from(width) / 2.0,
        f64::from(height) / 2.0 - if card.subtitle.is_some() { size * 0.3 } else { 0.0 },
    );
    let from = match card.entry {
        Entry::Left => Some([-f64::from(width) * 0.3, cy]),
        Entry::Right => Some([f64::from(width) * 1.3, cy]),
        Entry::Below => Some([cx, f64::from(height) * 1.2]),
        Entry::Fade => None,
    };
    match from {
        Some(from) => session
            .call(
                "add_keyframe",
                json!({ "layer": title, "path": "transform/position", "interpolation": "easyEase",
                        "keys": [ { "time": 0, "value": from }, { "time": 1.0, "value": [cx, cy] } ] }),
            )?
            .ok()
            .map(drop)?,
        None => {
            session
                .call(
                    "set_property",
                    json!({ "layer": title, "path": "transform/position", "value": [cx, cy] }),
                )?
                .ok()?;
            session
                .call("add_keyframe", json!({ "layer": title, "path": "transform/opacity", "keys": [ { "time": 0, "value": 0 }, { "time": 1.0, "value": 100 } ] }))?
                .ok()
                .map(drop)?
        }
    }
    if let Some(effect) = &card.effect {
        // A glow that shows: the defaults barely do on white text.
        let values = if effect.to_lowercase().contains("glow") {
            json!({ "radius": 40, "intensity": 2 })
        } else {
            json!({})
        };
        session.call("add_effect", json!({ "layer": title, "effect": effect, "values": values }))?.ok()?;
    }
    if let Some(subtitle) = &card.subtitle {
        let line = layer(&session.command(
            "layer.newText",
            json!({ "text": subtitle, "size": size * 0.4, "fill": "#e0e0e0", "name": "Subtítulo" }),
        )?)?;
        session
            .call(
                "set_property",
                json!({ "layer": line, "path": "transform/position", "value": [cx, cy + size * 0.9] }),
            )?
            .ok()?;
        session
            .call("add_keyframe", json!({ "layer": line, "path": "transform/opacity", "keys": [ { "time": 1.5, "value": 0 }, { "time": 2.2, "value": 100 } ] }))?
            .ok()?;
    }
    Ok(json!({ "comp": name, "title": title }))
}
