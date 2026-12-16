//! The stories of `RulerGuides`: guides pulled out of the rulers over a picture, and locked.

use ravenrs_core::{Color, LinearGradient, Quad, Size};
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, Canvas, Text, VStack};

use crate::{ContentSpace, RulerGuide, RulerGuides};

fn render(args: &Args) -> AnyView {
    let guides = State::new(vec![RulerGuide::horizontal(1333.0), RulerGuide::vertical(2000.0)]);
    let picture = Canvas::new(|frame, scene| {
        // ravenrs-lint: allow(raw_color) the sky of the stand-in photograph the guides are laid over
        let sky = LinearGradient::vertical(Color::rgb(0.3, 0.45, 0.7), Color::rgb(0.85, 0.6, 0.45));
        scene.push_quad(Quad::new(frame, sky));
    })
    .size(360.0, 240.0);
    Box::new(
        VStack::new((
            RulerGuides::new(guides.binding())
                .locked(args.bool("locked"))
                .disabled(args.bool("disabled"))
                .stage(picture)
                .space(ContentSpace::Fit(Size::new(6000.0, 4000.0))),
            Text::bound(&guides, |all| format!("{} guides", all.len())),
        ))
        .spacing(8.0),
    )
}

impl ComponentBook for RulerGuides {
    fn book() -> Meta {
        Meta::new("Media/RulerGuides", render)
            .summary(
                "Rulers along a picture and the guides pulled out of them: a drag from a ruler makes \
                 one, a drag back onto it removes it, and they can be locked.",
            )
            .arg(ArgType::bool("locked", false).description("The guides show and nothing moves them."))
            .arg(ArgType::bool("disabled", false))
            .story("Guides", Args::new())
            .story("Locked", Args::new().with("locked", true))
            .story("Disabled", Args::new().with("disabled", true))
    }
}
