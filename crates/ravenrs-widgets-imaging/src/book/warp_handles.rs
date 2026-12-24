//! The stories of `WarpHandles`: a flat mesh over a picture, one already bent, and disabled.

use ravenrs_core::{Color, LinearGradient, Point, Quad, Rect, Size};
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, Canvas, Text, VStack};

use crate::{ContentSpace, WarpHandles, WarpMesh};

fn render(args: &Args) -> AnyView {
    let mut first = WarpMesh::grid(Rect::new(30.0, 20.0, 300.0, 200.0), 3, 3);
    if args.bool("bent") {
        // The middle bulges: the four inner points pushed out from the centre.
        for (i, (dx, dy)) in [(5, (-12.0, -10.0)), (6, (12.0, -10.0)), (9, (-12.0, 10.0)), (10, (12.0, 10.0))]
        {
            first.points[i] = Point::new(first.points[i].x + dx, first.points[i].y + dy);
            first.handles[i] = first.handles[i].map(|h| Point::new(h.x + dx, h.y + dy));
        }
    }
    let mesh = State::new(first);
    let committed = State::new(0_usize);
    let count = committed.clone();
    let picture = Canvas::new(|frame, scene| {
        // ravenrs-lint: allow(raw_color) the sky of the stand-in photograph the mesh is laid over
        let sky = LinearGradient::vertical(Color::rgb(0.3, 0.45, 0.7), Color::rgb(0.85, 0.6, 0.45));
        scene.push_quad(Quad::new(frame, sky));
    })
    .size(360.0, 240.0);
    Box::new(
        VStack::new((
            WarpHandles::new(mesh.binding())
                .on_commit(move |_| count.update(|n| *n += 1))
                .disabled(args.bool("disabled"))
                .stage(picture)
                .space(ContentSpace::Fit(Size::new(360.0, 240.0))),
            Text::bound(&committed, |n| format!("Committed {n} times")),
        ))
        .spacing(8.0),
    )
}

impl ComponentBook for WarpHandles {
    fn book() -> Meta {
        Meta::new("Media/WarpHandles", render)
            .summary(
                "The warp of an image editor: a mesh over a layer whose points and handles bend it; \
                 Enter commits and Escape puts it back.",
            )
            .arg(ArgType::bool("bent", false).description("The mesh already bent."))
            .arg(ArgType::bool("disabled", false))
            .story("Warp", Args::new())
            .story("Bent", Args::new().with("bent", true))
            .story("Disabled", Args::new().with("bent", true).with("disabled", true))
    }
}
