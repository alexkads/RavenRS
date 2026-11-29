//! The stories of `Speedometer`: classic, a rev counter, an arc, digital, a red line, a goal and a peak.
//! Written by hand for #1133.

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
use ravenrs_widgets_base::book::{ArgType, ArgValue, Args, ComponentBook, Meta};
#[allow(unused_imports)]
use ravenrs_widgets_base::*;
#[allow(unused_imports)]
use std::collections::{BTreeMap, BTreeSet, HashMap};
#[allow(unused_imports)]
use std::rc::Rc;

#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    let mut it = Speedometer::new(args.number("value") as f32)
        .range(args.number("min") as f32, args.number("max") as f32)
        .unit(args.text("unit"))
        .label(args.text("label"))
        .sweep(args.number("sweep") as f32)
        .size(args.number("size") as f32)
        .sweep_on_appear(args.bool("sweep_on_appear"))
        .style(match args.choice("style") {
            "Racing" => SpeedometerStyle::Racing,
            "Arc" => SpeedometerStyle::Arc,
            "Digital" => SpeedometerStyle::Digital,
            _ => SpeedometerStyle::Classic,
        });
    let major = args.number("major") as f32;
    if major > 0.0 {
        it = it.ticks(major, 4);
    }
    for (name, apply) in [("redline", 0), ("peak", 1), ("target", 2)] {
        let v = args.number(name) as f32;
        if v >= 0.0 {
            it = match apply {
                0 => it.redline(v),
                1 => it.peak(v),
                _ => it.target(v),
            };
        }
    }
    if args.choice("zones") == "Eco" {
        it = it.zones(vec![(0.0, 90.0, Semantic::Success), (90.0, 140.0, Semantic::Warning)]);
    }
    Box::new(it)
}

impl ComponentBook for Speedometer {
    fn book() -> Meta {
        Meta::new("Data/Speedometer", render)
            .summary("A dial with a scale, colored zones, a red line and a needle that springs to the value: a classic speedometer, a rev counter, an arc or a digital number.")
            .arg(ArgType::number("value", 142.0, -20.0, 20_000.0, 1.0))
            .arg(ArgType::number("min", 0.0, -1_000.0, 1_000.0, 1.0))
            .arg(ArgType::number("max", 240.0, 1.0, 20_000.0, 1.0))
            .arg(ArgType::number("major", 0.0, 0.0, 5_000.0, 1.0).description("0 picks a round step."))
            .arg(ArgType::text("unit", "km/h"))
            .arg(ArgType::text("label", "Speed"))
            .arg(ArgType::choice("style", &["Classic", "Racing", "Arc", "Digital"], "Classic"))
            .arg(ArgType::number("redline", -1.0, -1.0, 20_000.0, 1.0).description("-1 has no red line."))
            .arg(ArgType::number("peak", -1.0, -1.0, 20_000.0, 1.0).description("-1 keeps no peak."))
            .arg(ArgType::number("target", -1.0, -1.0, 20_000.0, 1.0).description("-1 marks no goal."))
            .arg(ArgType::choice("zones", &["None", "Eco"], "None"))
            .arg(ArgType::number("sweep", 240.0, 30.0, 360.0, 1.0))
            .arg(ArgType::number("size", 200.0, 48.0, 480.0, 1.0))
            .arg(ArgType::bool("sweep_on_appear", false))
            .story("Classic", Args::new())
            .story(
                "Racing (rev counter)",
                Args::new()
                    .with("style", ArgValue::choice("Racing"))
                    .with("value", 11_200.0)
                    .with("max", 15_000.0)
                    .with("major", 1_000.0)
                    .with("unit", "rpm")
                    .with("label", "Revs")
                    .with("redline", 12_500.0),
            )
            .story("Arc", Args::new().with("style", ArgValue::choice("Arc")).with("value", 64.0).with("max", 100.0).with("unit", "%").with("label", "Context"))
            .story("Digital", Args::new().with("style", ArgValue::choice("Digital")).with("value", 38.0).with("max", 60.0).with("unit", "min").with("label", "Session"))
            .story("With a red line", Args::new().with("value", 212.0).with("redline", 200.0))
            .story("With a goal and a peak", Args::new().with("value", 96.0).with("peak", 171.0).with("target", 120.0))
            .story("Custom zones", Args::new().with("zones", ArgValue::choice("Eco")).with("value", 72.0).with("redline", 200.0))
            .story("Sweep on start", Args::new().with("sweep_on_appear", true))
    }
}
