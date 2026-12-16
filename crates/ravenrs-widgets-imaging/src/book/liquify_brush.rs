//! The stories of `LiquifyBrush`: the whole Liquify dialog, with the tools, the sliders, the
//! brush over the picture and the buttons that apply or cancel.

use ravenrs_core::{Color, LinearGradient, Quad, Size};
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, Button, Canvas, HStack, SegmentedControl, Slider, Text, VStack};

use crate::{ContentSpace, LiquifyBrush, LiquifyStroke, LiquifyTool};

const TOOLS: &[&str] = &["Push", "Bloat", "Pucker", "Reconstruct"];

fn render(args: &Args) -> AnyView {
    let tool = State::new(LiquifyTool::Push);
    let radius = State::new(40.0_f32);
    let pressure = State::new(0.5_f32);
    let strokes = State::new(Vec::<LiquifyStroke>::new());
    let applied = State::new(0_usize);
    let picture = Canvas::new(|frame, scene| {
        // ravenrs-lint: allow(raw_color) the sky of the stand-in photograph being liquified
        let sky = LinearGradient::vertical(Color::rgb(0.3, 0.45, 0.7), Color::rgb(0.85, 0.6, 0.45));
        scene.push_quad(Quad::new(frame, sky));
    })
    .size(360.0, 240.0);
    let kept = strokes.clone();
    let brush = LiquifyBrush::new(tool.binding(), radius.binding())
        .pressure(pressure.get())
        .on_stroke(move |stroke| kept.update(|all| all.push(stroke)))
        .disabled(args.bool("disabled"))
        .stage(picture)
        .space(ContentSpace::Fit(Size::new(360.0, 240.0)));
    let chosen = tool.binding().map(
        |t| LiquifyTool::ALL.iter().position(|x| x == t).unwrap_or(0),
        |t, i| *t = LiquifyTool::ALL[i.min(3)],
    );
    let (cancel, apply, done) = (strokes.clone(), strokes.clone(), applied.clone());
    Box::new(
        VStack::new((
            SegmentedControl::new(chosen, TOOLS.iter().copied()),
            Slider::new(radius.binding()).range(4.0, 200.0).label("Size"),
            Slider::new(pressure.binding()).range(0.0, 1.0).label("Pressure"),
            brush,
            Text::bound(&strokes, |all| format!("{} strokes to apply", all.len())),
            HStack::new((
                Button::new("Cancel").on_click(move || cancel.set(Vec::new())),
                Button::new("OK").on_click(move || {
                    done.update(|n| *n += apply.get().len());
                    apply.set(Vec::new());
                }),
            ))
            .spacing(8.0),
            Text::bound(&applied, |n| format!("{n} strokes applied")),
        ))
        .spacing(8.0),
    )
}

impl ComponentBook for LiquifyBrush {
    fn book() -> Meta {
        Meta::new("Media/LiquifyBrush", render)
            .summary(
                "The brush of Liquify: each stroke told whole with its tool, size and pressure, in \
                 the dialog that applies or cancels them.",
            )
            .arg(ArgType::bool("disabled", false))
            .story("Liquify", Args::new())
            .story("Disabled", Args::new().with("disabled", true))
    }
}
