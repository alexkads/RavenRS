//! The stories of `TrackMap`: the views, the camera on the car and the race.
//! Written by hand for #1120.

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
use ravenrs_widgets_kit::*;
#[allow(unused_imports)]
use std::collections::{BTreeMap, BTreeSet, HashMap};
#[allow(unused_imports)]
use std::rc::Rc;

/// `count` sectors of a work session, the hard ones every third, done up to `progress` (in
/// sectors: 2.4 is 40% of the third).
fn session(count: usize, progress: f32) -> Vec<TrackSegment> {
    let tones = [Tone::Success, Tone::Warning, Tone::Success, Tone::Danger, Tone::Accent, Tone::Success];
    (0..count)
        .map(|i| {
            let state = if (i as f32) + 1.0 <= progress {
                SegmentState::Done
            } else if (i as f32) <= progress {
                SegmentState::Current
            } else {
                SegmentState::Upcoming
            };
            TrackSegment::new(6.0 + (i * 7 % 11) as f32)
                .difficulty(if i % 3 == 1 { 0.85 } else { 0.15 * (i % 2) as f32 })
                .seed(i as u32 * 31 + 7)
                .tone(if state == SegmentState::Current { Tone::Accent } else { tones[i % tones.len()] })
                .label(format!("Sector {}", i + 1))
                .detail(format!("{} min", 6 + i * 7 % 11))
                .state(state)
                .timed(i as f64 * 600.0, (i + 1) as f64 * 600.0)
        })
        .collect()
}

#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    let count = (args.number("sectors") as usize).max(1);
    let progress = args.number("progress") as f32;
    let mut it = TrackMap::new(session(count, progress))
        .closed(args.bool("closed"))
        .kerbs(args.bool("kerbs"))
        .pit_lane(args.bool("pit_lane"))
        .marker_in_pit(args.bool("marker_in_pit"))
        .safety_car(args.bool("safety_car"))
        .drs_zones(args.bool("drs_zones"))
        .drs_active(args.bool("drs_active"))
        .celebrate(args.bool("celebrate"))
        .animated(args.bool("animated"))
        .height(args.number("height") as f32)
        .label("Session");
    let current = (progress.floor() as usize).min(count - 1);
    it = it.marker(current, progress.fract());
    if args.choice("view") == "Tilted" {
        it = it.perspective(TrackView::tilted());
    }
    if args.choice("camera") == "Chase" {
        it = it.camera(TrackCamera::Chase).minimap(TrackCorner::TopRight);
    }
    if args.choice("marker") == "Car" {
        it = it.marker_shape(MarkerShape::Car);
    }
    it = match args.choice("flag") {
        "Yellow" => it.flag(Flag::Yellow),
        "Checkered" => it.flag(Flag::Checkered),
        _ => it,
    };
    it = match args.choice("weather") {
        "Overcast" => it.weather(Weather::Overcast),
        "Rain" => it.weather(Weather::Rain),
        _ => it,
    };
    let ghost = args.number("ghost") as f32;
    if ghost >= 0.0 {
        it = it.ghost((ghost.floor() as usize).min(count - 1), ghost.fract());
    }
    let replay = args.number("replay_minutes");
    if replay >= 0.0 {
        it = it.time(replay * 60.0);
    }
    Box::new(it)
}

/// Every flag, each on a small track.
fn all_flags(_: &Args) -> AnyView {
    let flags = [Flag::Green, Flag::Yellow, Flag::Red, Flag::Blue, Flag::Checkered];
    let tracks: Vec<AnyView> = flags
        .into_iter()
        .map(|flag| -> AnyView {
            Box::new(TrackMap::new(session(4, 1.5)).flag(flag).marker(1, 0.5).width(180.0).height(110.0))
        })
        .collect();
    Box::new(HStack::new(tracks).spacing(12.0))
}

/// As tall as the column it is in lets it.
fn growing(_: &Args) -> AnyView {
    Box::new(
        VStack::new((
            TrackMap::new(session(6, 2.4)).marker(2, 0.4).grow(1.0).label("Session"),
            Text::new("2 of 6 sectors").style(TextStyle::Caption).foreground(Semantic::InkMuted),
        ))
        .spacing(12.0)
        .align(Align::Stretch)
        .height(420.0),
    )
}

impl ComponentBook for TrackMap {
    fn book() -> Meta {
        Meta::new("Data/TrackMap", render)
            .summary("A race circuit made from the stretches of something that goes in steps: sectors colored as they are done, a marker where things are, a camera that can ride it, flags, pit lane, safety car, DRS, weather and a replay.")
            .arg(ArgType::number("sectors", 6.0, 1.0, 20.0, 1.0))
            .arg(ArgType::number("progress", 2.4, 0.0, 20.0, 0.05).description("In sectors: 2.4 is 40% of the third."))
            .arg(ArgType::bool("closed", true))
            .arg(ArgType::choice("view", &["Flat", "Tilted"], "Flat"))
            .arg(ArgType::choice("camera", &["Overview", "Chase"], "Overview"))
            .arg(ArgType::choice("marker", &["Dot", "Car"], "Dot"))
            .arg(ArgType::bool("kerbs", false))
            .arg(ArgType::choice("flag", &["None", "Yellow", "Checkered"], "None"))
            .arg(ArgType::bool("pit_lane", false))
            .arg(ArgType::bool("marker_in_pit", false))
            .arg(ArgType::bool("safety_car", false))
            .arg(ArgType::number("ghost", -1.0, -1.0, 20.0, 0.05).description("-1 shows no ghost."))
            .arg(ArgType::bool("drs_zones", false))
            .arg(ArgType::bool("drs_active", false))
            .arg(ArgType::choice("weather", &["Dry", "Overcast", "Rain"], "Dry"))
            .arg(ArgType::bool("celebrate", false))
            .arg(ArgType::number("replay_minutes", -1.0, -1.0, 200.0, 1.0).description("-1 shows the states as given."))
            .arg(ArgType::bool("animated", true))
            .arg(ArgType::number("height", 240.0, 80.0, 800.0, 1.0))
            .story("Example", Args::new())
            .story("3D circuit", Args::new().with("view", ArgValue::choice("Tilted")).with("marker", ArgValue::choice("Car")))
            .story(
                "Chase camera",
                Args::new()
                    .with("view", ArgValue::choice("Tilted"))
                    .with("camera", ArgValue::choice("Chase"))
                    .with("marker", ArgValue::choice("Car"))
                    .with("weather", ArgValue::choice("Overcast")),
            )
            .story("With kerbs", Args::new().with("kerbs", true))
            .story("6-sector circuit", Args::new().with("sectors", 6.0).with("progress", 3.5))
            .story("12-sector circuit", Args::new().with("sectors", 12.0).with("progress", 7.2))
            .story("Open route", Args::new().with("closed", false).with("sectors", 5.0).with("progress", 2.6))
            .story("Reduced motion", Args::new().with("animated", false))
            .story(
                "Race day",
                Args::new()
                    .with("view", ArgValue::choice("Tilted"))
                    .with("marker", ArgValue::choice("Car"))
                    .with("flag", ArgValue::choice("Yellow"))
                    .with("pit_lane", true)
                    .with("safety_car", true)
                    .with("ghost", 2.8)
                    .with("drs_zones", true)
                    .with("drs_active", true),
            )
            .story("In the pit", Args::new().with("pit_lane", true).with("marker_in_pit", true).with("marker", ArgValue::choice("Car")))
            .story("Rain", Args::new().with("view", ArgValue::choice("Tilted")).with("weather", ArgValue::choice("Rain")))
            .story(
                "Celebration",
                Args::new().with("progress", 6.0).with("celebrate", true).with("flag", ArgValue::choice("Checkered")),
            )
            .story("Replay", Args::new().with("replay_minutes", 17.0))
            .story_with("All flags", Args::new(), all_flags)
            .story_with("Growing in a column", Args::new(), growing)
    }
}
