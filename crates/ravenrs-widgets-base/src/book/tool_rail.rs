//! The stories of `ToolRail`, from the component gallery's example, by scripts/rcb-scaffold.py.
//! Reviewed for #756: it is no longer written over.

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

/// The gallery's example of `ToolRail`, with its settings taken from the story.
#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    if args.bool("groups") {
        return groups(args.number("columns").max(1.0) as usize);
    }
    Box::new({
        let arg_separator = args.bool("separator");

        let open = State::new(args.number("open") as _);
        {
            let mut it = ToolRail::new(
                open.binding(),
                [(IconName::Type, "Text"), (IconName::ZoomIn, "Zoom"), (IconName::Layers, "Fades")],
            );
            if arg_separator {
                it = it.separator();
            }
            it
        }
        // Hold the button, right-click or press Right for the tools that share its place.
        .separator()
        .tool(ToolRailItem::new(IconName::Square, "Shape").variant(IconName::Circle, "Ellipse"))
    })
}

impl ComponentBook for ToolRail {
    fn book() -> Meta {
        Meta::new("Forms/ToolRail", render)
            .summary("A narrow bar of tools with their names under their icons.")
            .arg(ArgType::bool("separator", false))
            .arg(ArgType::number("open", 0.0, 0.0, 5.0, 1.0).description("How the example starts."))
            .arg(ArgType::bool("groups", false).description("A photo editor's rail, its groups and keys."))
            .arg(ArgType::number("columns", 1.0, 1.0, 2.0, 1.0))
            .story("Example", Args::new())
            .story("Groups", Args::new().with("groups", true))
            .story("Two columns", Args::new().with("groups", true).with("columns", 2.0))
    }
}

/// A photo editor's rail: tools that share a place, shown by the triangle, with their keys
/// working: the letter opens the place and Shift with it goes through the group.
fn groups(columns: usize) -> AnyView {
    let tool = State::new(0);
    Box::new(
        ToolRail::new(tool.binding(), [(IconName::MousePointer, "Move")])
            .tool(ToolRailItem::new(IconName::Scissors, "Crop").shortcut("C"))
            .separator()
            .tool(
                ToolRailItem::new(IconName::Circle, "Lasso")
                    .shortcut("L")
                    .variant(IconName::Shapes, "Polygonal lasso")
                    .shortcut("L"),
            )
            .tool(
                ToolRailItem::new(IconName::Paintbrush, "Brush")
                    .shortcut("B")
                    .variant(IconName::Pencil, "Pencil")
                    .shortcut("B")
                    .variant(IconName::Highlighter, "Mixer brush")
                    .shortcut("B"),
            )
            .tool(
                ToolRailItem::new(IconName::Route, "Pen")
                    .shortcut("P")
                    .variant(IconName::Baseline, "Curvature pen"),
            )
            .separator()
            .tool(ToolRailItem::new(IconName::Type, "Text").shortcut("T"))
            .tool(ToolRailItem::new(IconName::ZoomIn, "Zoom").shortcut("Z"))
            .columns(columns)
            .shortcut_keys(true),
    )
}
