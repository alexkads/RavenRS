//! The stories of `Checkbox`, `Toggle`, `Slider` and `SegmentedControl`.

use ravenrs_layout::Align;
use ravenrs_reactive::State;

use super::{ArgType, ArgValue, Args, ComponentBook, Meta};
use crate::{AnyView, Checkbox, IconName, SegmentedControl, Slider, Toggle, VStack};

fn checkbox(args: &Args) -> AnyView {
    let checkbox = if args.bool("optional") {
        let answer = State::new(None::<bool>);
        Checkbox::optional(args.text("label"), answer.binding())
    } else {
        let on = State::new(args.bool("checked"));
        Checkbox::new(args.text("label"), on.binding()).mixed(args.bool("mixed"))
    };
    Box::new(checkbox.disabled(args.bool("disabled")).read_only(args.bool("read_only")))
}

fn toggle(args: &Args) -> AnyView {
    let on = State::new(args.bool("on"));
    let mut toggle =
        Toggle::new(on.binding()).disabled(args.bool("disabled")).read_only(args.bool("read_only"));
    if !args.text("label").is_empty() {
        toggle = toggle.label(args.text("label"));
    }
    if !args.text("accessible_name").is_empty() {
        toggle = toggle.accessible_name(args.text("accessible_name"));
    }
    if args.bool("small") {
        toggle = toggle.small();
    }
    Box::new(toggle)
}

fn slider(args: &Args) -> AnyView {
    let value = State::new(args.number("value") as f32);
    let mut slider = Slider::new(value.binding())
        .label(args.text("label"))
        .range(args.number("min") as f32, args.number("max") as f32)
        .step(args.number("step") as f32);
    if args.bool("show_value") {
        slider = slider.show_value();
    }
    let inline = args.text("inline_label");
    if !inline.is_empty() {
        slider = slider.inline_label(inline);
        let width = args.number("label_width") as f32;
        if width > 0.0 {
            slider = slider.label_width(width);
        }
    }
    Box::new(slider)
}

fn segmented(args: &Args) -> AnyView {
    let options: Vec<String> = args.text("options").split(',').map(|s| s.trim().to_owned()).collect();
    let chosen = State::new((args.number("selected") as usize).min(options.len().saturating_sub(1)));
    let mut control = match args.choice("look") {
        "Icons only" => {
            let icons = [
                IconName::Trophy,
                IconName::List,
                IconName::Circle,
                IconName::Clock,
                IconName::LayoutDashboard,
                IconName::CircleCheck,
                IconName::Settings,
                IconName::Search,
            ];
            SegmentedControl::icons(chosen.binding(), icons.into_iter().zip(options).collect::<Vec<_>>())
        }
        _ => SegmentedControl::new(chosen.binding(), options),
    }
    .label(args.text("label"));
    if args.bool("fill") {
        control = control.fill();
    }
    if args.bool("or_select") {
        let width = args.number("width") as f32;
        return Box::new(VStack::new((control.or_select(),)).align(Align::Stretch).width(width));
    }
    Box::new(control)
}

impl ComponentBook for Checkbox {
    fn book() -> Meta {
        Meta::new("Actions and inputs/Checkbox", checkbox)
            .summary("Check box with its label; clicking the label toggles it.")
            .arg(ArgType::text("label", "I accept the terms"))
            .arg(ArgType::bool("checked", true))
            .arg(ArgType::bool("disabled", false))
            .arg(ArgType::bool("read_only", false))
            .arg(
                ArgType::bool("mixed", false)
                    .description("A select all whose children are partly checked; a click checks it."),
            )
            .arg(
                ArgType::bool("optional", false)
                    .description("An answer that may be unknown, shown mixed; clicks go unknown, on, off."),
            )
            .story("Checked", Args::new())
            .story("Unchecked", Args::new().with("checked", false).with("label", "Send me product news"))
            .story("Disabled", Args::new().with("disabled", true))
            .story("Read only", Args::new().with("read_only", true))
            .story("Mixed", Args::new().with("mixed", true).with("label", "Select all"))
            .story("Unknown answer", Args::new().with("optional", true).with("label", "Has a car"))
    }
}

impl ComponentBook for Toggle {
    fn book() -> Meta {
        Meta::new("Actions and inputs/Toggle", toggle)
            .summary("On and off switch for a setting that applies at once.")
            .arg(ArgType::text("label", "Push notifications"))
            .arg(ArgType::bool("on", true))
            .arg(ArgType::bool("small", false).description("The compact switch, for lists and toolbars."))
            .arg(
                ArgType::text("accessible_name", "")
                    .description("What a screen reader calls it, with no text shown."),
            )
            .arg(ArgType::bool("disabled", false))
            .arg(ArgType::bool("read_only", false))
            .story("On", Args::new())
            .story("Off", Args::new().with("on", false).with("label", "Email digest"))
            .story("Small", Args::new().with("small", true))
            .story(
                "Accessible name only",
                Args::new().with("label", "").with("small", true).with("accessible_name", "Turn docker on"),
            )
            .story("Disabled", Args::new().with("disabled", true))
            .story("Read only", Args::new().with("read_only", true))
    }
}

impl ComponentBook for Slider {
    fn book() -> Meta {
        Meta::new("Actions and inputs/Slider", slider)
            .summary("Picks a number in a range by dragging, with keys and an optional value at the side.")
            .arg(ArgType::text("label", "Volume"))
            .arg(ArgType::number("value", 0.6, -5.0, 5.0, 0.1))
            .arg(ArgType::number("min", 0.0, -10.0, 0.0, 1.0))
            .arg(ArgType::number("max", 1.0, 1.0, 10.0, 1.0))
            .arg(ArgType::number("step", 0.01, 0.01, 1.0, 0.01))
            .arg(ArgType::bool("show_value", false).description("The value at the right of the label."))
            .arg(ArgType::text("inline_label", "").description(
                "A label at the left of the track, in the same row of 32 pt, as in a panel of adjustments.",
            ))
            .arg(ArgType::number("label_width", 0.0, 0.0, 240.0, 1.0).description(
                "The width of the column of the inline label, so the tracks of a panel line up; 0 hugs the text.",
            ))
            .story("Volume", Args::new())
            .story(
                "Exposure",
                Args::new()
                    .with("label", "Exposure")
                    .with("value", 1.5)
                    .with("min", -5.0)
                    .with("max", 5.0)
                    .with("step", 0.1)
                    .with("show_value", true),
            )
            .story(
                "Inline label",
                Args::new()
                    .with("label", "Exposure")
                    .with("value", 0.4)
                    .with("min", -2.0)
                    .with("max", 2.0)
                    .with("step", 0.1)
                    .with("show_value", true)
                    .with("inline_label", "Exposure")
                    .with("label_width", 96.0),
            )
    }
}

impl ComponentBook for SegmentedControl {
    fn book() -> Meta {
        Meta::new("Actions and inputs/SegmentedControl", segmented)
            .summary("Picks one of a few options laid side by side on a track.")
            .arg(ArgType::text("label", "Period"))
            .arg(
                ArgType::text("options", "Day, Week, Month").description("The options, separated by commas."),
            )
            .arg(ArgType::number("selected", 1.0, 0.0, 7.0, 1.0))
            .arg(ArgType::choice("look", &["Labels", "Icons only"], "Labels"))
            .arg(ArgType::bool("fill", false).description("The segments share the width of the parent."))
            .arg(
                ArgType::bool("or_select", false)
                    .description("Becomes a select with the same options where the segments do not fit."),
            )
            .arg(
                ArgType::number("width", 280.0, 160.0, 640.0, 10.0)
                    .description("With or_select, the room the control gets."),
            )
            .story("Three options", Args::new())
            .story(
                "Five options in a narrow place",
                Args::new()
                    .with("options", "Once, Daily, Weekly, Monthly, Yearly")
                    .with("label", "Repeats")
                    .with("or_select", true),
            )
            .story(
                "Two options",
                Args::new().with("options", "List, Board").with("selected", 0.0).with("label", "View"),
            )
            .story(
                "Icons only (8)",
                Args::new()
                    .with("look", ArgValue::choice("Icons only"))
                    .with("options", "Cockpit, Timeline, Focus, Time, Grid, Checklist, Settings, Search")
                    .with("selected", 4.0)
                    .with("label", "Layout"),
            )
            .story("Filling the width", Args::new().with("fill", true))
    }
}
