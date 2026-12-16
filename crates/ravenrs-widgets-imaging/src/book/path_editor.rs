//! The stories of `PathEditor`: an open path, a closed one and one with its handles to edit.

use ravenrs_core::{Color, LinearGradient, Point, Quad, Size};
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, ArgValue, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, Canvas, Text, VStack};

use crate::{ContentSpace, PathEditor, PenPath, PenPoint};

/// The path a story starts with, in the 360 by 240 units of the stand-in photograph.
fn start(kind: &str) -> PenPath {
    let p = Point::new;
    match kind {
        "Open" => PenPath::new(
            [
                PenPoint::corner(p(40.0, 180.0)),
                PenPoint::smooth(p(140.0, 80.0), p(190.0, 60.0)),
                PenPoint::corner(p(300.0, 150.0)),
            ],
            false,
        ),
        "Closed" => PenPath::new(
            [
                PenPoint::corner(p(60.0, 60.0)),
                PenPoint::smooth(p(280.0, 70.0), p(320.0, 140.0)),
                PenPoint::corner(p(150.0, 200.0)),
            ],
            true,
        ),
        _ => PenPath::new(
            [
                PenPoint { at: p(50.0, 190.0), handle_in: None, handle_out: Some(p(90.0, 40.0)) },
                PenPoint::smooth(p(180.0, 120.0), p(240.0, 170.0)),
                PenPoint { at: p(310.0, 60.0), handle_in: Some(p(280.0, 20.0)), handle_out: None },
            ],
            false,
        ),
    }
}

fn render(args: &Args) -> AnyView {
    let path = State::new(start(args.choice("path")));
    let picture = Canvas::new(|frame, scene| {
        // ravenrs-lint: allow(raw_color) the sky of the stand-in photograph the path is drawn over
        let sky = LinearGradient::vertical(Color::rgb(0.3, 0.45, 0.7), Color::rgb(0.85, 0.6, 0.45));
        scene.push_quad(Quad::new(frame, sky));
    })
    .size(360.0, 240.0);
    Box::new(
        VStack::new((
            PathEditor::new(path.binding())
                .disabled(args.bool("disabled"))
                .stage(picture)
                .space(ContentSpace::Fit(Size::new(360.0, 240.0))),
            Text::bound(&path, |p| {
                format!("{} points, {}", p.points.len(), if p.closed { "closed" } else { "open" })
            }),
        ))
        .spacing(8.0),
    )
}

impl ComponentBook for PathEditor {
    fn book() -> Meta {
        Meta::new("Media/PathEditor", render)
            .summary(
                "The pen of an image editor: points with Bézier handles, made by clicks and drags, \
                 closed on the first point and edited afterwards.",
            )
            .arg(ArgType::choice("path", &["Open", "Closed", "Handles"], "Open"))
            .arg(ArgType::bool("disabled", false))
            .story("Open path", Args::new())
            .story("Closed path", Args::new().with("path", ArgValue::choice("Closed")))
            .story("Editing handles", Args::new().with("path", ArgValue::choice("Handles")))
            .story("Disabled", Args::new().with("path", ArgValue::choice("Closed")).with("disabled", true))
    }
}
