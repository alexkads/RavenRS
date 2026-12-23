//! The stories of `Badge`, `Alert`, `Avatar` and `ProgressBar`.

use ravenrs_layout::{Align, Justify};

use super::button::{ICONS, icon};
use super::{ArgType, ArgValue, Args, ComponentBook, Meta};
use ravenrs_core::{Color, ImageData};

use crate::{Alert, AnyView, Avatar, AvatarShape, Badge, HStack, Image, ProgressBar, Tone, VStack, ZStack};

const TONES: &[&str] = &["Neutral", "Accent", "Success", "Warning", "Danger"];
const BADGE_TONES: &[&str] = &["Neutral", "Accent", "Success", "Warning", "Danger", "Ink"];

fn tone(name: &str) -> Tone {
    match name {
        "Accent" => Tone::Accent,
        "Success" => Tone::Success,
        "Warning" => Tone::Warning,
        "Danger" => Tone::Danger,
        "Ink" => Tone::Ink,
        _ => Tone::Neutral,
    }
}

fn badge(args: &Args) -> AnyView {
    let mut badge = Badge::new(args.text("text")).tone(tone(args.choice("tone")));
    if let Some(icon) = icon(args.choice("icon")) {
        badge = badge.icon(icon);
    }
    if args.bool("outline") {
        badge = badge.outline();
    }
    if args.bool("solid") {
        badge = badge.solid();
    }
    Box::new(badge)
}

fn alert(args: &Args) -> AnyView {
    let mut alert = if args.text("title").is_empty() {
        Alert::message(args.text("message"))
    } else {
        Alert::new(args.text("title"), args.text("message"))
    }
    .tone(tone(args.choice("tone")));
    if args.bool("compact") {
        alert = alert.compact();
    }
    let action = args.text("action");
    if !action.is_empty() {
        let pressed = ravenrs_reactive::State::new(0);
        return Box::new(alert.action(action, move || pressed.update(|n| *n += 1)));
    }
    Box::new(alert)
}

/// A square gradient, standing in for a picture, `light` of the way to white.
fn picture(light: f32) -> ImageData {
    ImageData::from_fn(64, 64, |x, y| {
        let (u, v) = (x as f32 / 64.0, y as f32 / 64.0);
        Color::rgb(0.25 + 0.5 * u, 0.35 + 0.3 * v, 0.85 - 0.4 * u).lerp(Color::WHITE, light)
    })
    .unwrap_or_else(|| unreachable!("the size is not zero"))
}

fn avatar(args: &Args) -> AnyView {
    let shape = if args.choice("shape") == "Rounded" { AvatarShape::Rounded } else { AvatarShape::Circle };
    let mut it = Avatar::new(args.text("name")).size(args.number("size") as f32).shape(shape);
    if args.bool("picture") {
        it = it.image(Image::new(picture(0.0)));
    }
    Box::new(it)
}

fn progress(args: &Args) -> AnyView {
    let mut bar = ProgressBar::new(args.number("value") as f32).tone(tone(args.choice("tone")));
    if !args.text("label").is_empty() {
        bar = bar.label(args.text("label"));
    }
    if args.bool("percent") {
        bar = bar.percent();
    }
    if !args.text("detail").is_empty() {
        bar = bar.detail(args.text("detail"));
    }
    bar = bar.detail_inline(args.bool("detail_inline"));
    let marker = args.number("marker") as f32;
    if marker > 0.0 {
        bar = bar.marker(marker);
        if !args.text("marker_label").is_empty() {
            bar = bar.marker_label(args.text("marker_label"));
        }
    }
    Box::new(bar)
}

impl ComponentBook for Badge {
    fn book() -> Meta {
        Meta::new("Display and feedback/Badge", badge)
            .summary("Short label for a state or a count, in a tone that says what it means.")
            .arg(ArgType::text("text", "New"))
            .arg(ArgType::choice("tone", BADGE_TONES, "Accent"))
            .arg(ArgType::choice("icon", ICONS, "none"))
            .arg(ArgType::bool("outline", false).description("Only the edge, for a draft or a quiet tag."))
            .arg(ArgType::bool("solid", false).description("An opaque fill with no edge, over a picture."))
            .story("Accent", Args::new())
            .story("Neutral", Args::new().with("tone", ArgValue::choice("Neutral")).with("text", "Neutral"))
            .story(
                "Success with icon",
                Args::new()
                    .with("tone", ArgValue::choice("Success"))
                    .with("text", "Paid")
                    .with("icon", ArgValue::choice("check")),
            )
            .story("Danger", Args::new().with("tone", ArgValue::choice("Danger")).with("text", "Overdue"))
            .story(
                "Outline",
                Args::new()
                    .with("tone", ArgValue::choice("Neutral"))
                    .with("text", "Draft")
                    .with("outline", true),
            )
            .story("Warning", Args::new().with("tone", ArgValue::choice("Warning")).with("text", "Pending"))
            .story("Ink", Args::new().with("tone", ArgValue::choice("Ink")).with("text", "Running"))
            .story_with("Solid", Args::new().with("solid", true), all_badge_tones)
    }
}

impl ComponentBook for Alert {
    fn book() -> Meta {
        Meta::new("Display and feedback/Alert", alert)
            .summary("A message about the page, with a tone, an icon and an optional title.")
            .arg(
                ArgType::text("title", "Deployment finished")
                    .description("Leave it empty when it would only repeat where it is."),
            )
            .arg(ArgType::text("message", "The site is live."))
            .arg(ArgType::choice("tone", TONES, "Success"))
            .arg(ArgType::bool("compact", false))
            .arg(
                ArgType::text("action", "")
                    .description("A button at the end that says what to do; empty shows none."),
            )
            .story("Success", Args::new())
            .story(
                "Danger",
                Args::new()
                    .with("title", "Payment failed")
                    .with("message", "Update your card.")
                    .with("tone", ArgValue::choice("Danger")),
            )
            .story(
                "With an action",
                Args::new()
                    .with("title", "1 part not converted")
                    .with("message", "Line 13 runs free Groovy, which the server does not run.")
                    .with("tone", ArgValue::choice("Danger"))
                    .with("action", "Go to line 13"),
            )
            .story(
                "Message only",
                Args::new()
                    .with("title", "")
                    .with("message", "Moving deletes the originals.")
                    .with("tone", ArgValue::choice("Warning"))
                    .with("compact", true),
            )
            .story_with("All tones", Args::new(), all_alert_tones)
    }
}

impl ComponentBook for Avatar {
    fn book() -> Meta {
        Meta::new("Display and feedback/Avatar", avatar)
            .summary("A person's initials or picture, in a circle or a rounded square.")
            .arg(ArgType::text("name", "Ana Lima").description("The initials come from it."))
            .arg(ArgType::number("size", 32.0, 20.0, 96.0, 4.0))
            .arg(ArgType::choice("shape", &["Circle", "Rounded"], "Circle").description(
                "A circle, or a square with radius-md corners as a profile picture is often shown.",
            ))
            .arg(
                ArgType::bool("picture", false)
                    .description("A picture in place of the initials, cropped to the shape."),
            )
            .story("Default", Args::new())
            .story("Large", Args::new().with("name", "Carla Dias").with("size", 44.0))
            .story("Shape: Rounded", Args::new().with("shape", ArgValue::choice("Rounded")))
            .story(
                "Rounded, with a picture",
                Args::new().with("shape", ArgValue::choice("Rounded")).with("picture", true),
            )
    }
}

impl ComponentBook for ProgressBar {
    fn book() -> Meta {
        Meta::new("Display and feedback/ProgressBar", progress)
            .summary("How far a task is, with an optional label, percent and detail.")
            .arg(ArgType::number("value", 0.4, 0.0, 1.0, 0.01))
            .arg(ArgType::choice("tone", TONES, "Accent"))
            .arg(ArgType::text("label", ""))
            .arg(ArgType::bool("percent", false))
            .arg(ArgType::text("detail", ""))
            .arg(
                ArgType::bool("detail_inline", false)
                    .description("The detail on the line of the label, before the percent."),
            )
            .arg(
                ArgType::number("marker", 0.0, 0.0, 1.0, 0.01)
                    .description("A value of reference on the track, such as a limit; 0 for none."),
            )
            .arg(ArgType::text("marker_label", "").description("The marker's name, read after the value."))
            .story("Plain", Args::new().with("value", 0.25))
            .story("Success", Args::new().with("value", 0.9).with("tone", ArgValue::choice("Success")))
            .story(
                "With label",
                Args::new().with("label", "Copying").with("percent", true).with("detail", "12 of 30 photos"),
            )
            .story(
                "Detail inline",
                Args::new()
                    .with("value", 0.6)
                    .with("label", "Stage 3 of 5 · Tests")
                    .with("percent", true)
                    .with("detail", "812 of 1,360 tests")
                    .with("detail_inline", true),
            )
            .story(
                "With a marker",
                Args::new()
                    .with("value", 0.89)
                    .with("label", "Confidence")
                    .with("percent", true)
                    .with("marker", 0.85)
                    .with("marker_label", "limit 0.85"),
            )
            .story_with("All tones", Args::new(), all_progress_tones)
    }
}

/// Over a light picture, in two rows so that it fits in a narrow column.
fn all_badge_tones(args: &Args) -> AnyView {
    let badges: Vec<AnyView> = BADGE_TONES
        .iter()
        .map(|name| badge(&args.clone().with("text", *name).with("tone", ArgValue::choice(*name))))
        .collect();
    Box::new(
        ZStack::new((
            Image::new(picture(0.7)).size(288.0, 88.0).corner_radius(12.0),
            HStack::new(badges).spacing(8.0).justify(Justify::Center).width(240.0).wrap(),
        ))
        .align(Align::Center),
    )
}

fn all_alert_tones(_: &Args) -> AnyView {
    let rows: Vec<AnyView> = TONES
        .iter()
        .map(|name| Box::new(Alert::new(*name, "Shown in this tone.").tone(tone(name))) as AnyView)
        .collect();
    Box::new(VStack::new(rows).spacing(8.0).align(Align::Stretch))
}

fn all_progress_tones(_: &Args) -> AnyView {
    let rows: Vec<AnyView> =
        TONES.iter().map(|name| Box::new(ProgressBar::new(0.6).tone(tone(name))) as AnyView).collect();
    Box::new(VStack::new(rows).spacing(12.0).align(Align::Stretch))
}
