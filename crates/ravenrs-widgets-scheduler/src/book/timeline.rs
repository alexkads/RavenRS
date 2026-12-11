//! The stories of `Timeline`, from the component gallery's example, by scripts/rcb-scaffold.py.
//! Reviewed for #756: it is no longer written over.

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

const MIN: u64 = 60_000;

/// The tracks of a sample: a video, a slideshow with the click of each change of slide, a work
/// session of an hour, or a working day.
fn tracks(sample: &str) -> (Vec<TimelineTrack>, u64, Vec<TimelineRange>) {
    match sample {
        "Slideshow" => {
            let slide = 5_000;
            let slides = (0..4).map(|i| {
                TimelineItem::new(i + 1, i * slide, slide, format!("Slide {}", i + 1)).tone(Tone::Accent)
            });
            let clacks = (1..4)
                .map(|i| TimelineMarker { at_ms: i * slide, title: format!("Clack · slide {}", i + 1) });
            (
                vec![
                    TimelineTrack::new("Slides", 44.0, slides.collect()),
                    TimelineTrack::new(
                        "Music",
                        34.0,
                        vec![TimelineItem::new(10, 0, 20_000, "Music").trimmable()],
                    ),
                    TimelineTrack::new("Clack", 28.0, Vec::new()).marks(clacks.collect()),
                ],
                7_000,
                Vec::new(),
            )
        }
        "Session" => {
            let step = |name: &str, icon: IconName, tone: Tone, item: TimelineItem| {
                TimelineTrack::new(name, 30.0, vec![item]).icon(icon, tone)
            };
            (
                vec![
                    step(
                        "Read the issue and the design",
                        IconName::CircleCheck,
                        Tone::Success,
                        TimelineItem::new(1, 0, 4 * MIN, "4:00")
                            .tone(Tone::Success)
                            .tooltip("Read the issue and the design · 0:00–0:04"),
                    ),
                    step(
                        "Build the component",
                        IconName::CircleCheck,
                        Tone::Warning,
                        TimelineItem::new(2, 4 * MIN, 19 * MIN, "19:00").tone(Tone::Warning),
                    ),
                    step(
                        "Write the tests",
                        IconName::CircleCheck,
                        Tone::Success,
                        TimelineItem::new(3, 23 * MIN, 6 * MIN, "6:00").tone(Tone::Success),
                    ),
                    step(
                        "Use it in the app",
                        IconName::LoaderCircle,
                        Tone::Accent,
                        TimelineItem::new(4, 29 * MIN, 18 * MIN, "18:03")
                            .tone(Tone::Accent)
                            .selected(true)
                            .progress(0.7),
                    ),
                    step(
                        "Open the pull request",
                        IconName::Circle,
                        Tone::Neutral,
                        TimelineItem::new(5, 47 * MIN, 9 * MIN, "~9:40").planned(),
                    ),
                    step(
                        "Check and wrap up",
                        IconName::Circle,
                        Tone::Neutral,
                        TimelineItem::new(6, 56 * MIN, 9 * MIN, "~9:40").planned(),
                    ),
                ],
                47 * MIN,
                Vec::new(),
            )
        }
        "Work day" => {
            let hour = 60 * MIN;
            let row = |name: &str, items: Vec<TimelineItem>| TimelineTrack::new(name, 34.0, items);
            (
                vec![
                    row(
                        "Meetings",
                        vec![
                            TimelineItem::new(1, hour, 30 * MIN, "Stand-up").tone(Tone::Accent),
                            TimelineItem::new(2, 5 * hour, hour, "Review").tone(Tone::Accent),
                        ],
                    ),
                    row(
                        "Focus",
                        vec![
                            TimelineItem::new(3, 2 * hour, 2 * hour, "Reports engine")
                                .color(Semantic::FocusRing),
                            TimelineItem::new(4, 6 * hour + 30 * MIN, 90 * MIN, "Release notes").planned(),
                        ],
                    ),
                    row(
                        "Support",
                        vec![TimelineItem::new(5, 90 * MIN, 25 * MIN, "Tickets").tone(Tone::Warning)],
                    ),
                ],
                5 * hour + 20 * MIN,
                vec![TimelineRange {
                    from_ms: 4 * hour,
                    to_ms: 5 * hour,
                    tone: Tone::Neutral,
                    title: "Lunch".to_owned(),
                }],
            )
        }
        _ => (
            vec![
                TimelineTrack::new(
                    "Notes",
                    34.0,
                    vec![TimelineItem::new(1, 2_000, 3_000, "Callout").selected(true).movable()],
                ),
                TimelineTrack::new(
                    "Screen",
                    34.0,
                    vec![TimelineItem::new(2, 6_000, 4_000, "Zoom").tone(Tone::Success)],
                ),
                TimelineTrack::new(
                    "Film",
                    44.0,
                    vec![TimelineItem::new(3, 0, 14_000, "Take 1").tone(Tone::Accent).trimmable()],
                ),
            ],
            4_000,
            Vec::new(),
        ),
    }
}

/// The gallery's example of `Timeline`, with its settings taken from the story.
#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    Box::new({
        let sample = args.choice("sample").to_owned();
        let (tracks, position, ranges) = tracks(&sample);
        let unit = match args.choice("unit") {
            "Minutes" => TimeUnit::Minutes,
            "Millis" => TimeUnit::Millis,
            _ => TimeUnit::Seconds,
        };
        let mut it = Timeline::new(tracks)
            .ranges(ranges)
            .unit(unit)
            .heads_width(args.number("heads_width") as f32)
            .pixels_per_second(args.number("pixels_per_second") as f32)
            .grid(args.bool("grid"))
            .striped(args.bool("striped"))
            .playhead(args.bool("playhead"))
            .playhead_label(args.bool("playhead_label"));
        if sample == "Video" {
            it = it.markers(vec![TimelineMarker { at_ms: 6_000, title: "Chapter two".to_owned() }]);
        }
        let at = args.number("position_ms");
        it = it.position_ms(if at < 0.0 { position } else { at as u64 });
        if args.bool("fit") {
            it = it.fit();
        }
        it
    })
}

impl ComponentBook for Timeline {
    fn book() -> Meta {
        Meta::new("Forms/Timeline", render)
            .summary("Blocks along time on named tracks: a video in seconds, or a session or a day in minutes, fitted to the width, with planned blocks, progress, shaded ranges and moments marked on a track.")
            .arg(ArgType::choice("sample", &["Video", "Slideshow", "Session", "Work day"], "Video"))
            .arg(ArgType::choice("unit", &["Seconds", "Minutes", "Millis"], "Seconds"))
            .arg(ArgType::bool("fit", false).description("Fits from the start to the end in the width it gets."))
            .arg(ArgType::number("position_ms", -1.0, -1.0, 36_000_000.0, 1.0).description("-1 takes the sample's own."))
            .arg(ArgType::number("heads_width", 112.0, 0.0, 448.0, 1.0))
            .arg(ArgType::number("pixels_per_second", 28.0, 0.0, 112.0, 0.01))
            .arg(ArgType::bool("grid", false))
            .arg(ArgType::bool("striped", false))
            .arg(ArgType::bool("playhead", true))
            .arg(ArgType::bool("playhead_label", false))
            .story("Example", Args::new())
            .story("Slideshow with clacks", Args::new().with("sample", ArgValue::choice("Slideshow")))
            .story(
                "Session of 1 h (fit)",
                Args::new()
                    .with("sample", ArgValue::choice("Session"))
                    .with("unit", ArgValue::choice("Minutes"))
                    .with("fit", true)
                    .with("grid", true)
                    .with("heads_width", 168.0)
                    .with("playhead_label", true),
            )
            .story(
                "Work day (minutes)",
                Args::new()
                    .with("sample", ArgValue::choice("Work day"))
                    .with("unit", ArgValue::choice("Minutes"))
                    .with("fit", true)
                    .with("grid", true)
                    .with("striped", true),
            )
            .story(
                "Planned",
                Args::new()
                    .with("sample", ArgValue::choice("Session"))
                    .with("unit", ArgValue::choice("Minutes"))
                    .with("fit", true)
                    .with("heads_width", 168.0),
            )
            .story(
                "Audio in milliseconds",
                Args::new().with("unit", ArgValue::choice("Millis")).with("pixels_per_second", 112.0),
            )
    }
}
