//! A storyboard: scenes in order, each a title card (its words coming in over a colour or a
//! photo, with an effect), in a composition of its own (`Cena 1`, `Cena 2`…), joined in the
//! composition [`COMP`] by a short dissolve. One call builds it all, so a model spends one turn
//! on a whole video of several scenes, and each scene stays a composition to open and change.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::engine::{EngineError, Session};
use crate::pieces;
use crate::templates::{self, Entry, TitleCard};

/// The composition that joins the scenes.
pub const COMP: &str = "Storyboard";

/// How long one scene takes to dissolve into the next, by default.
pub const TRANSITION: f64 = 0.5;

/// The shortest scene, in seconds: its title needs a second to come in.
pub const SHORTEST: f64 = 1.0;

/// One scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// Its words.
    pub text: String,
    /// A line under them, if any.
    pub subtitle: Option<String>,
    /// The background colour, `#rrggbb` or a name ([`templates::colour`]).
    pub background: String,
    /// A photo or video of the working folder under the words, whole (never cut nor stretched),
    /// with the colour where it does not reach.
    pub photo: Option<PathBuf>,
    /// Where the words come in from.
    pub entry: Entry,
    /// An effect on the words (`Glow`), if any.
    pub effect: Option<String>,
    /// How long it lasts, in seconds, its dissolve into the next included.
    pub seconds: f64,
}

/// The scenes and the video they make.
#[derive(Clone, Debug, PartialEq)]
pub struct Storyboard {
    /// The scenes, in order.
    pub scenes: Vec<Scene>,
    /// Width and height.
    pub size: (u32, u32),
    /// Frames per second.
    pub fps: u32,
    /// How long each dissolve takes, in seconds (0 cuts).
    pub transition: f64,
}

/// The name of scene `number` (from 1): `Cena 1`.
pub fn scene_name(number: usize) -> String {
    format!("Cena {number}")
}

impl Storyboard {
    /// When each scene starts in [`COMP`], and the whole length: a scene starts as the one before
    /// it begins to dissolve.
    pub fn timing(&self) -> (Vec<f64>, f64) {
        let mut starts = Vec::with_capacity(self.scenes.len());
        let mut at = 0.0;
        for scene in &self.scenes {
            starts.push(at);
            at += scene.seconds - self.transition;
        }
        (starts, at + self.transition)
    }

    /// Why it cannot be built, if it cannot.
    pub fn problem(&self) -> Option<String> {
        if self.scenes.is_empty() {
            return Some("o storyboard precisa de ao menos uma cena".into());
        }
        if !(0.0..=2.0).contains(&self.transition) {
            return Some(format!("a transição vai de 0 a 2 s ({})", self.transition));
        }
        let shortest = SHORTEST.max(self.transition * 2.0);
        self.scenes.iter().enumerate().find_map(|(i, scene)| {
            if scene.text.trim().is_empty() {
                Some(format!("a cena {} não tem texto", i + 1))
            } else if scene.seconds.is_nan() || scene.seconds < shortest {
                Some(format!("a cena {} dura {} s; o mínimo é {shortest} s", i + 1, scene.seconds))
            } else {
                None
            }
        })
    }
}

/// The storyboard of `value`, as the MCP tool and the CLI's file give it: `{scenes: [...],
/// width?, height?, fps?, transition?}` or the list of scenes alone. Each scene is `{text,
/// subtitle?, background?, photo?, entry?, effect?, seconds?}`; `photo` goes through `path`,
/// which places it in the working folder or says why not.
pub fn from_json(
    value: &Value,
    path: &dyn Fn(&str) -> Result<PathBuf, String>,
) -> Result<Storyboard, String> {
    let scenes = value.get("scenes").unwrap_or(value);
    let list = scenes.as_array().ok_or("scenes: uma lista de cenas")?;
    let text =
        |scene: &Value, key: &str| scene[key].as_str().filter(|s| !s.trim().is_empty()).map(str::to_owned);
    let mut out = Vec::with_capacity(list.len());
    for scene in list {
        out.push(Scene {
            text: text(scene, "text").unwrap_or_default(),
            subtitle: text(scene, "subtitle"),
            background: text(scene, "background").unwrap_or_else(|| "preto".into()),
            photo: text(scene, "photo").map(|p| path(&p)).transpose()?,
            entry: Entry::parse(scene["entry"].as_str().unwrap_or("fade")),
            effect: text(scene, "effect"),
            seconds: scene["seconds"].as_f64().unwrap_or(3.0),
        });
    }
    let number = |key: &str, default: u64| value[key].as_u64().unwrap_or(default);
    let board = Storyboard {
        scenes: out,
        size: (number("width", 1280) as u32, number("height", 720) as u32),
        fps: number("fps", 30) as u32,
        transition: value["transition"].as_f64().unwrap_or(TRANSITION),
    };
    match board.problem() {
        Some(problem) => Err(problem),
        None => Ok(board),
    }
}

/// Builds `board` in the open project: one composition per scene, then [`COMP`] with them in
/// order, each dissolving in over the one before.
pub fn build(session: &mut Session, board: &Storyboard) -> Result<Value, EngineError> {
    if let Some(problem) = board.problem() {
        return Err(EngineError::Tool(problem));
    }
    let (width, height) = board.size;
    for (i, scene) in board.scenes.iter().enumerate() {
        let card = TitleCard {
            title: scene.text.clone(),
            subtitle: scene.subtitle.clone(),
            background: scene.background.clone(),
            entry: scene.entry,
            effect: scene.effect.clone(),
            comp: (width, height, board.fps, scene.seconds),
        };
        templates::title_card_named(session, &card, &scene_name(i + 1))?;
        if let Some(photo) = &scene.photo {
            // The photo under the words, whole and in its proportion; the scene's colour shows
            // where it does not reach.
            pieces::over(session, photo)?;
            let comp = session.call("get_comp", json!({}))?.ok()?.json();
            let fill: Vec<Value> = comp["layers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|l| l["name"] == "Fundo")
                .map(|l| l["id"].clone())
                .collect();
            session.command("layer.arrange", json!({ "layers": fill, "to": "back" }))?;
        }
    }
    let (starts, length) = board.timing();
    session.command(
        "comp.new",
        json!({ "name": COMP, "width": width, "height": height, "frameRate": board.fps, "duration": length, "background": "#000000" }),
    )?;
    for (i, start) in starts.iter().enumerate() {
        let layer = session.command("layer.addItem", json!({ "item": scene_name(i + 1), "time": start, "index": 1 }))?
            ["layer"]
            .clone();
        if i > 0 && board.transition > 0.0 {
            session
                .call(
                    "add_keyframe",
                    json!({ "layer": layer, "timeBase": "comp", "path": "transform/opacity",
                            "keys": [ { "time": start, "value": 0 }, { "time": start + board.transition, "value": 100 } ] }),
                )?
                .ok()?;
        }
    }
    Ok(json!({ "comp": COMP, "scenes": board.scenes.len(), "seconds": length, "starts": starts }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(seconds: f64) -> Scene {
        Scene {
            text: "Olá".into(),
            subtitle: None,
            background: "azul".into(),
            photo: None,
            entry: Entry::Left,
            effect: None,
            seconds,
        }
    }

    #[test]
    fn each_scene_starts_as_the_one_before_dissolves() {
        let board = Storyboard {
            scenes: vec![scene(3.0), scene(2.0), scene(4.0)],
            size: (640, 360),
            fps: 24,
            transition: 0.5,
        };
        assert_eq!(board.timing(), (vec![0.0, 2.5, 4.0], 8.0));
        assert_eq!(board.problem(), None);
        let cut = Storyboard { transition: 0.0, ..board };
        assert_eq!(cut.timing(), (vec![0.0, 3.0, 5.0], 9.0));
    }

    #[test]
    fn a_board_that_cannot_be_built_says_why() {
        let board = |scenes, transition| Storyboard { scenes, size: (640, 360), fps: 24, transition };
        assert!(board(vec![], 0.5).problem().unwrap().contains("ao menos uma cena"));
        assert!(board(vec![scene(0.8)], 0.5).problem().unwrap().contains("cena 1"));
        assert!(board(vec![scene(3.0), scene(1.5)], 1.0).problem().unwrap().contains("cena 2"));
        assert!(board(vec![scene(3.0)], 3.0).problem().unwrap().contains("transição"));
    }
}
