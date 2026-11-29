//! The stories of `LedBar`: the shift lights of a wheel, a few lights, the alarm, zones of its own and a level meter.
//! Written by hand for #1114.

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
    let mut it = LedBar::new(args.number("count") as usize)
        .value(args.number("value") as f32)
        .size(args.number("size") as f32)
        .gap(args.number("gap") as f32)
        .glow(args.bool("glow"))
        .unlit_tint(args.bool("unlit_tint"))
        .label(args.text("label"));
    let alarm = args.number("alarm") as f32;
    if alarm >= 0.0 {
        it = it.alarm(alarm);
    }
    let peak = args.number("peak") as f32;
    if peak >= 0.0 {
        it = it.peak(peak);
    }
    if args.bool("vertical") {
        it = it.vertical();
    }
    if args.bool("reverse") {
        it = it.reverse();
    }
    it = it.shape(match args.choice("shape") {
        "Square" => LedShape::Square,
        "Bar" => LedShape::Bar,
        _ => LedShape::Round,
    });
    if args.choice("zones") == "Level meter" {
        it = it.zones(vec![(0.6, Semantic::Success), (0.85, Semantic::Warning), (1.0, Semantic::Danger)]);
    }
    Box::new(it)
}

impl ComponentBook for LedBar {
    fn book() -> Meta {
        Meta::new("Data/LedBar", render)
            .summary("A row of lights that come on with a value, in zones of color, and all blink at a limit: shift lights, a load meter, a level meter.")
            .arg(ArgType::number("count", 15.0, 0.0, 40.0, 1.0))
            .arg(ArgType::number("value", 0.49, 0.0, 1.0, 0.01))
            .arg(ArgType::number("alarm", -1.0, -1.0, 1.0, 0.01).description("-1 has no alarm."))
            .arg(ArgType::number("peak", -1.0, -1.0, 1.0, 0.01).description("-1 keeps no peak."))
            .arg(ArgType::choice("zones", &["Wheel", "Level meter"], "Wheel"))
            .arg(ArgType::choice("shape", &["Round", "Square", "Bar"], "Round"))
            .arg(ArgType::number("size", 14.0, 4.0, 40.0, 1.0))
            .arg(ArgType::number("gap", 6.0, 0.0, 20.0, 1.0))
            .arg(ArgType::bool("glow", true))
            .arg(ArgType::bool("unlit_tint", false))
            .arg(ArgType::bool("vertical", false))
            .arg(ArgType::bool("reverse", false))
            .arg(ArgType::text("label", "Context"))
            .story("Steering wheel (15 lights)", Args::new())
            .story("Few lights (5)", Args::new().with("count", 5.0).with("value", 0.6).with("size", 18.0))
            .story("Alarm", Args::new().with("value", 0.91).with("alarm", 0.8))
            .story(
                "Custom zones",
                Args::new().with("zones", ArgValue::choice("Level meter")).with("shape", ArgValue::choice("Square")).with("value", 0.7).with("unlit_tint", true),
            )
            .story(
                "Level meter",
                Args::new()
                    .with("zones", ArgValue::choice("Level meter"))
                    .with("shape", ArgValue::choice("Bar"))
                    .with("count", 20.0)
                    .with("value", 0.55)
                    .with("peak", 0.8)
                    .with("vertical", true)
                    .with("glow", false)
                    .with("size", 10.0)
                    .with("gap", 3.0),
            )
            .story("From the right", Args::new().with("reverse", true).with("value", 0.4))
    }
}
