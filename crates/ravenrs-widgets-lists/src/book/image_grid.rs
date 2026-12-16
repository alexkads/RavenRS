//! The stories of `ImageGrid`, written for #1340 from the component gallery's example.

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
use std::collections::BTreeSet;

/// The gallery's example of `ImageGrid`, with its settings taken from the story.
#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    Box::new({
        let arg_mode = match args.choice("mode") {
            "None" => SelectionMode::None,
            "Single" => SelectionMode::Single,
            _ => SelectionMode::Multiple,
        };
        let arg_count = args.number("count") as usize;
        let arg_cell_size = args.number("cell_size") as f32;
        let arg_cell_height = args.number("cell_height") as f32;
        let arg_spacing = args.number("spacing") as f32;
        let arg_height = args.number("height") as f32;
        let arg_label = args.text("label");

        let selected = State::new(BTreeSet::from([1_usize, 2, 3]));
        let mut it = ImageGrid::new(arg_count, |cell: ImageGridCell| {
            // The cell belongs to the app: its picture, its name, its stars.
            let shade = (cell.index % 10) as f32 / 10.0;
            let picture = ImageData::from_fn(64, 48, move |x, y| {
                Color::rgb(0.2 + shade * 0.5, 0.3 + y as f32 / 160.0, 0.7 - x as f32 / 200.0)
            });
            let picture: AnyView = match picture {
                Some(picture) => Box::new(Image::new(picture).stretch()),
                None => Box::new(Spacer::new()),
            };
            VStack::new((
                picture,
                Text::new(format!("IMG_{:04}.jpg", cell.index + 1)).style(TextStyle::Caption),
                Rating::read_only((cell.index % 6) as u32).size(11.0),
            ))
            .spacing(4.0)
            .align(Align::Stretch)
        })
        .cell_name(|index| format!("Photo {}", index + 1))
        .selection(selected.binding())
        .mode(arg_mode)
        .cell_size(arg_cell_size)
        .spacing(arg_spacing)
        .height(arg_height);
        if arg_cell_height > 0.0 {
            it = it.cell_height(arg_cell_height);
        }
        if !arg_label.is_empty() {
            it = it.label(arg_label.clone());
        }
        it
    })
}

impl ComponentBook for ImageGrid {
    fn book() -> Meta {
        Meta::new("Media/ImageGrid", render)
            .summary(
                "A grid of thumbnails of any length, built a row at a time, whose cells come from the app.",
            )
            .arg(ArgType::choice("mode", &["None", "Single", "Multiple"], "Multiple"))
            .arg(ArgType::number("count", 240.0, 0.0, 5000.0, 1.0))
            .arg(ArgType::number("cell_size", 160.0, 16.0, 480.0, 1.0))
            .arg(
                ArgType::number("cell_height", 200.0, 0.0, 600.0, 1.0)
                    .description("0 makes it as tall as it is wide."),
            )
            .arg(ArgType::number("spacing", 8.0, 0.0, 24.0, 0.1))
            .arg(ArgType::number("height", 420.0, 100.0, 900.0, 1.0))
            .arg(ArgType::text("label", "").description("Empty leaves it as the component has it."))
            .story("Example", Args::new())
            .story("Large", Args::new().with("count", 5000.0))
            .story("Zoomed", Args::new().with("cell_size", 280.0).with("cell_height", 320.0))
            .story("Mode: None", Args::new().with("mode", ArgValue::choice("None")))
            .story("Mode: Single", Args::new().with("mode", ArgValue::choice("Single")))
            .story("Empty", Args::new().with("count", 0.0))
    }
}
