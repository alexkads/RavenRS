//! The stories of `SplitHandle`, from the component gallery's example, by scripts/rcb-scaffold.py.
//! Reviewed for #760: it is no longer written over.

#[allow(unused_imports)]
use crate::book::{ArgType, ArgValue, Args, ComponentBook, Meta};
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
use std::collections::{BTreeMap, BTreeSet, HashMap};
#[allow(unused_imports)]
use std::rc::Rc;

/// The gallery's example of `SplitHandle`, with its settings taken from the story.
#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    Box::new({
        let arg_inverted = args.bool("inverted");
        let arg_highlighted = args.bool("highlighted");
        let arg_label = args.text("label");

        let height = State::new(120.0_f32);
        // The size is yours to use; the bar only changes it.
        let usual = height.clone();
        let hint = "Drag the bar, or focus it and use the arrow keys. A double click or Enter puts the usual size back.";
        VStack::new((Text::new(hint), {
            let mut it = SplitHandle::new(Axis::Vertical, height.binding())
                .range(80.0, 300.0)
                .on_reset(move || usual.set(120.0))
                .highlighted(arg_highlighted);
            if arg_inverted {
                it = it.inverted();
            }
            if !arg_label.is_empty() {
                it = it.label(arg_label.clone());
            }
            it
        }))
        .spacing(8.0)
        .align(Align::Stretch)
    })
}

impl ComponentBook for SplitHandle {
    fn book() -> Meta {
        Meta::new("Layout/SplitHandle", render)
            .summary("A bar to drag that changes a size.")
            .arg(ArgType::bool("inverted", true))
            .arg(
                ArgType::bool("highlighted", false)
                    .description("Its line in the accent, as while a drop would land on it."),
            )
            .arg(ArgType::text("label", "").description("Empty leaves it as the component has it."))
            .story("Example", Args::new())
            .story("Not inverted", Args::new().with("inverted", false))
            .story("Highlighted", Args::new().with("highlighted", true))
    }
}
