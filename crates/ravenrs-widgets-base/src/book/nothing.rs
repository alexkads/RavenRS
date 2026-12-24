//! The stories of `Nothing`. Written by hand: it draws nothing, so they show the column around it.

use crate::book::{ArgType, Args, ComponentBook, Meta};
use crate::{AnyView, Badge, Nothing, Text, Tone, VStack};

/// A place between two lines that only sometimes has something to say.
fn render(args: &Args) -> AnyView {
    let warning: AnyView = if args.bool("low") {
        Box::new(Badge::new("Only 3 left").tone(Tone::Warning))
    } else {
        Box::new(Nothing)
    };
    Box::new(VStack::new((Text::new("Raven mug"), warning, Text::new("$12.00"))).spacing(12.0))
}

impl ComponentBook for Nothing {
    fn book() -> Meta {
        Meta::new("Layout/Nothing", render)
            .summary("A view with nothing to show: it takes no place and adds no spacing.")
            .arg(
                ArgType::bool("low", false)
                    .description("Off, nothing between the two lines, which stay one spacing apart."),
            )
            .story("Example", Args::new())
            .story("With something to show", Args::new().with("low", true))
    }
}
