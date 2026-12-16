//! The stories of `ParametricCurve`: neutral, and parametric with the histogram behind.

use ravenrs_core::Color;
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, Text, VStack};

use crate::{HistogramChannel, HistogramScale, ParametricCurve, ToneRegion, ToneRegions};

fn render(args: &Args) -> AnyView {
    let mut first = ToneRegions::default();
    if args.bool("edited") {
        first = first
            .with(ToneRegion::Highlights, -30.0)
            .with(ToneRegion::Lights, 20.0)
            .with(ToneRegion::Shadows, 15.0);
    }
    let tone = State::new(first);
    let mut curve = ParametricCurve::new(tone.binding()).size(240.0, 240.0).disabled(args.bool("disabled"));
    if args.bool("histogram") {
        let hill: Vec<f32> = (0..128).map(|i| 50.0 * (-((i as f32 - 60.0) / 30.0).powi(2)).exp()).collect();
        // ravenrs-lint: allow(raw_color) the light of a picture, as data
        let light = HistogramChannel::new("Light", Color::rgb(0.6, 0.6, 0.6), hill);
        curve = curve.histogram([light], HistogramScale::Linear);
    }
    Box::new(
        VStack::new((
            Text::bound(&tone, |t| {
                format!("{:+.0} {:+.0} {:+.0} {:+.0}", t.shadows, t.darks, t.lights, t.highlights)
            }),
            curve,
        ))
        .spacing(8.0),
    )
}

impl ComponentBook for ParametricCurve {
    fn book() -> Meta {
        Meta::new("Media/ParametricCurve", render)
            .summary(
                "The parametric tone curve: four regions raised or lowered by a drag in the graph, split by \
                 three dividers in the strip under it.",
            )
            .arg(ArgType::bool("edited", false).description("Regions already raised and lowered."))
            .arg(ArgType::bool("histogram", false).description("The histogram of the picture behind."))
            .arg(ArgType::bool("disabled", false))
            .story("Neutral", Args::new())
            .story("Parametric", Args::new().with("edited", true).with("histogram", true))
            .story("Disabled", Args::new().with("edited", true).with("disabled", true))
    }
}
