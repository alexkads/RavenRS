//! The stories of `Canvas`, from the component gallery's example, by scripts/rcb-scaffold.py.
//! Reviewed for #762: it is no longer written over.

#[allow(unused_imports)]
use crate::book::{ArgType, ArgValue, Args, ComponentBook, Meta};
#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use ravenrs_core::*;
#[allow(unused_imports)]
use ravenrs_layout::*;
#[allow(unused_imports)]
use ravenrs_reactive::*;
#[allow(unused_imports)]
use ravenrs_style::*;
#[allow(unused_imports)]
use std::collections::{BTreeMap, BTreeSet, HashMap};
#[allow(unused_imports)]
use std::rc::Rc;

/// The gallery's example of `Canvas`, with its settings taken from the story.
#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    Box::new({
        {
            let mut it = Canvas::new(|frame, scene| {
                for i in 0..8 {
                    let x = frame.x() + i as f32 * 28.0;
                    let height = 20.0 + i as f32 * 12.0;
                    let bar = Rect::new(x, frame.max_y() - height, 22.0, height);
                    // ravenrs-lint: allow(raw_color) a Canvas paints plain colors: it is drawing, with no theme to read
                    scene.push_quad(Quad::new(bar, Color::rgb(0.3, 0.4, 0.93)).radius(4.0));
                }
            })
            .size(240.0, 130.0);
            it
        }
    })
}

/// A light that runs along a track, painted as time passes in the tokens of the theme.
fn running(_: &Args) -> AnyView {
    Box::new(
        Canvas::live(|frame, time, theme, scene| {
            let radius = frame.height() / 2.0;
            scene.push_quad(Quad::new(frame, theme.color(Semantic::Track)).radius(radius));
            let at = frame.x() + (time / 2.0).fract() as f32 * (frame.width() - 48.0);
            let light = Rect::new(at, frame.y(), 48.0, frame.height());
            scene.push_quad(Quad::new(light, theme.color(Semantic::Highlight)).radius(radius));
        })
        .size(240.0, 8.0),
    )
}

impl ComponentBook for Canvas {
    fn book() -> Meta {
        Meta::new("Media/Canvas", render)
            .summary("Box that draws whatever its closure appends to the scene.")
            .story("Example", Args::new())
            .story_with("Live, in the colors of the theme", Args::new(), running)
    }
}
