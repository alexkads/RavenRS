//! The stories of `VideoPreview`: frames made by the app, paused at a moment, and a preview with
//! nothing to play.

use ravenrs_core::{Color, ImageData};
use ravenrs_reactive::State;
use ravenrs_widgets_base::book::{ArgType, ArgValue, Args, ComponentBook, Meta};
use ravenrs_widgets_base::{AnyView, View};

use crate::VideoPreview;

/// The frame of `ms` of a sample of two seconds: a sky that darkens, with a bar that grows, as a
/// slideshow of 48 frames would.
fn frame(ms: u64) -> Option<ImageData> {
    let t = (ms as f32 / 2_000.0).clamp(0.0, 1.0);
    ImageData::from_fn(160, 90, move |x, y| {
        let sky = Color::rgb(0.85 - 0.6 * t, 0.6 - 0.4 * t, 0.35 + 0.3 * t);
        if y > 78 && (x as f32) < 160.0 * t {
            Color::rgb(0.95, 0.95, 0.95)
        } else {
            sky.lerp(Color::BLACK, y as f32 / 300.0)
        }
    })
}

/// A preview with its settings taken from the story.
fn render(args: &Args) -> AnyView {
    let position = State::new(args.number("position_ms").max(0.0) as u64);
    let mut preview = match args.choice("sample") {
        "Empty" => VideoPreview::empty(),
        _ => VideoPreview::new(2_000, frame),
    }
    .frame_rate(args.number("frame_rate") as f32)
    .height(args.number("height") as f32)
    .looping(args.bool("looping"))
    .position_ms(position.binding());
    let label = args.text("label");
    if !label.is_empty() {
        preview = preview.label(label);
    }
    Box::new(preview) as Box<dyn View>
}

impl ComponentBook for VideoPreview {
    fn book() -> Meta {
        Meta::new("Media/VideoPreview", render)
            .summary("Plays the frames the app makes, fitted to a dark stage, with play and pause, the position and the time; Space, the arrows, Home and End from the keyboard. Every frame goes to one texture, written over: measured on an Apple M2 Pro, about 3,000 frames of 640x360 a second (2,800 to 3,700 in two runs of `visual::video_preview_plays_on_one_texture`, frames already made), so the frame rate is set by whoever makes the frames.")
            .arg(ArgType::choice("sample", &["Frames", "Empty"], "Frames"))
            .arg(ArgType::number("frame_rate", 24.0, 1.0, 120.0, 1.0))
            .arg(ArgType::number("height", 270.0, 60.0, 720.0, 1.0))
            .arg(ArgType::number("position_ms", 500.0, 0.0, 2_000.0, 1.0).description("Where it is paused."))
            .arg(ArgType::bool("looping", false))
            .arg(ArgType::text("label", "").description("Empty leaves it as the component has it."))
            .story("Example", Args::new())
            .story("Sample: Empty", Args::new().with("sample", ArgValue::choice("Empty")))
            .story("Small stage", Args::new().with("height", 140.0).with("position_ms", 1_500.0))
    }
}
