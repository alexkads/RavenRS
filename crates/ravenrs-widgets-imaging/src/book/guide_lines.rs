//! The stories of `GuideLines`: two guides, and four, which is the most by default.

use ravenrs_core::{Color, ImageData, Point, Size};
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, Image, Text, VStack};

use crate::{ContentSpace, GuideLine, GuideLines};

/// A picture made in Rust, a building that leans, so the stories need no file.
fn picture() -> Option<ImageData> {
    ImageData::from_fn(160, 100, |x, y| {
        let wall = (x as f32 - 50.0 - y as f32 * 0.12).abs() < 2.0
            || (x as f32 - 110.0 + y as f32 * 0.12).abs() < 2.0;
        // ravenrs-lint: allow(raw_color) the pixels of a picture, not a color of the interface
        if wall { Color::rgb(0.9, 0.85, 0.75) } else { Color::rgb(0.25, 0.3 + y as f32 / 500.0, 0.45) }
    })
}

fn render(args: &Args) -> AnyView {
    let how_many = args.number("guides") as usize;
    let all = [
        GuideLine::new(Point::new(50.0, 5.0), Point::new(61.0, 95.0)),
        GuideLine::new(Point::new(110.0, 5.0), Point::new(99.0, 95.0)),
        GuideLine::new(Point::new(10.0, 80.0), Point::new(150.0, 83.0)),
        GuideLine::new(Point::new(10.0, 20.0), Point::new(150.0, 18.0)),
    ];
    let lines = State::new(all.iter().copied().take(how_many).collect::<Vec<_>>());
    let said = State::new(String::from("Drag on empty ground for a new guide"));
    let told = said.clone();
    let mut guides = GuideLines::new(lines.binding())
        .max(args.number("max") as usize)
        .disabled(args.bool("disabled"))
        .on_change(move |lines| told.set(format!("{} guides", lines.len())))
        .space(ContentSpace::Fit(Size::new(160.0, 100.0)))
        .size(320.0, 200.0);
    if let Some(picture) = picture() {
        guides = guides.loupe(picture.clone()).stage(Image::new(picture).size(320.0, 200.0));
    }
    Box::new(VStack::new((Text::bound(&said, Clone::clone), guides)).spacing(8.0))
}

impl ComponentBook for GuideLines {
    fn book() -> Meta {
        Meta::new("Media/GuideLines", render)
            .summary(
                "Straight guides over a picture, as for a perspective correction: drawn with a drag, moved by their \
                 ends and removed with Delete, told in the units of the picture.",
            )
            .arg(ArgType::number("guides", 2.0, 0.0, 4.0, 1.0).description("How many there are at first."))
            .arg(ArgType::number("max", 4.0, 1.0, 8.0, 1.0).description("How many there may be."))
            .arg(ArgType::bool("disabled", false))
            .story("Two guides", Args::new())
            .story("Four guides", Args::new().with("guides", 4.0))
            .story("Disabled", Args::new().with("disabled", true))
    }
}
