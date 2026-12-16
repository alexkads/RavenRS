//! The stories of `BrushOverlay`: the circle with its feather, and the mask painted so far.

use ravenrs_core::{Color, ImageData, Size};
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, Image, Text, VStack};

use crate::{BrushOverlay, ContentSpace};

/// A picture made in Rust, so the stories need no file.
fn picture() -> Option<ImageData> {
    // ravenrs-lint: allow(raw_color) the pixels of a picture, not a color of the interface
    ImageData::from_fn(160, 100, |x, y| Color::rgb(0.25 + x as f32 / 320.0, 0.35 + y as f32 / 300.0, 0.55))
}

/// A painted round spot in the middle, as a mask that came back from the engine.
fn spot() -> Option<ImageData> {
    let coverage: Vec<u8> = (0..100_u32)
        .flat_map(|y| (0..160_u32).map(move |x| (x, y)))
        .map(|(x, y)| {
            let d = ((x as f32 - 80.0).powi(2) + (y as f32 - 50.0).powi(2)).sqrt();
            ((1.0 - (d - 20.0) / 15.0).clamp(0.0, 1.0) * 255.0) as u8
        })
        .collect();
    // ravenrs-lint: allow(raw_color) a mask is drawn red, as a rubylith
    BrushOverlay::mask_image(160, 100, &coverage, Color::rgb(1.0, 0.1, 0.1))
}

fn render(args: &Args) -> AnyView {
    let radius = State::new(args.number("radius") as f32);
    let strokes = State::new(0_u32);
    let counted = strokes.clone();
    let mut brush = BrushOverlay::new(radius.binding())
        .feather(args.number("feather") as f32)
        .disabled(args.bool("disabled"))
        .on_stroke_end(move || counted.update(|n| *n += 1))
        .space(ContentSpace::Fit(Size::new(160.0, 100.0)))
        .size(320.0, 200.0);
    if let Some(picture) = picture() {
        brush = brush.stage(Image::new(picture).size(320.0, 200.0));
    }
    if args.bool("mask") {
        if let Some(mask) = spot() {
            brush = brush.mask(mask);
        }
    }
    Box::new(VStack::new((Text::bound(&strokes, |n| format!("Strokes: {n}")), brush)).spacing(8.0))
}

impl ComponentBook for BrushOverlay {
    fn book() -> Meta {
        Meta::new("Media/BrushOverlay", render)
            .summary(
                "The brush over a picture: the circle of its size and feather follows the pointer, a drag tells \
                 the stroke in the units of the picture, and the mask painted so far shows over it.",
            )
            .arg(ArgType::number("radius", 12.0, 1.0, 60.0, 1.0).description("In the units of the picture: [ and ] change it."))
            .arg(ArgType::number("feather", 0.0, 0.0, 1.0, 0.05).description("How much of the radius fades, 0 to 1."))
            .arg(ArgType::bool("mask", false).description("A mask already painted, in red."))
            .arg(ArgType::bool("disabled", false))
            .story("Brush", Args::new())
            .story("Brush with feather", Args::new().with("feather", 0.5))
            .story("Mask shown", Args::new().with("mask", true).with("feather", 0.3))
            .story("Disabled", Args::new().with("disabled", true))
    }
}
