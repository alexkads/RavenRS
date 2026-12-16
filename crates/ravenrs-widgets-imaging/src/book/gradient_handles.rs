//! The stories of `GradientHandles`: a linear gradient, a radial one and a radial one inverted.

use ravenrs_core::{Color, ImageData, Point, Size};
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, Image, Text, VStack};

use crate::{ContentSpace, Gradient, GradientHandles, GradientKind};

/// A picture made in Rust, so the stories need no file.
fn picture() -> Option<ImageData> {
    // ravenrs-lint: allow(raw_color) the pixels of a picture, not a color of the interface
    ImageData::from_fn(160, 100, |x, y| Color::rgb(0.3 + x as f32 / 400.0, 0.45 - y as f32 / 400.0, 0.6))
}

fn render(args: &Args) -> AnyView {
    let radial = args.bool("radial");
    let first = if radial {
        let g = Gradient::radial(Point::new(80.0, 50.0), Size::new(45.0, 28.0)).turned(-12.0);
        if args.bool("inverted") { g.inverted() } else { g }
    } else {
        Gradient::linear(Point::new(80.0, 10.0), Point::new(80.0, 55.0))
    };
    let value = State::new(Some(first));
    let kind = if radial { GradientKind::Radial } else { GradientKind::Linear };
    let said = State::new(String::from("Drag a handle, or on empty ground for a new one"));
    let told = said.clone();
    let mut handles = GradientHandles::new(value.binding(), kind)
        .disabled(args.bool("disabled"))
        .on_commit(move |g| told.set(format!("{:.0}°", g.map_or(0.0, |g| g.angle()))))
        .space(ContentSpace::Fit(Size::new(160.0, 100.0)))
        .size(320.0, 200.0);
    if let Some(picture) = picture() {
        handles = handles.stage(Image::new(picture).size(320.0, 200.0));
    }
    Box::new(VStack::new((Text::bound(&said, Clone::clone), handles)).spacing(8.0))
}

impl ComponentBook for GradientHandles {
    fn book() -> Meta {
        Meta::new("Media/GradientHandles", render)
            .summary(
                "The handles of a linear or radial gradient over a picture: they tell its geometry in the units \
                 of the picture, and the app draws the mask.",
            )
            .arg(ArgType::bool("radial", false).description("An ellipse with its feather instead of three lines."))
            .arg(ArgType::bool("inverted", false).description("Whole outside the ellipse."))
            .arg(ArgType::bool("disabled", false))
            .story("Linear", Args::new())
            .story("Radial", Args::new().with("radial", true))
            .story("Radial inverted", Args::new().with("radial", true).with("inverted", true))
            .story("Disabled", Args::new().with("disabled", true))
    }
}
