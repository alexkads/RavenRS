//! The stories of `DockArea`, from the component gallery's example, by scripts/rcb-scaffold.py.
//! Reviewed for #760: it is no longer written over.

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

/// The gallery's example of `DockArea`, with its settings taken from the story.
#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    Box::new({
        let arg_auto_hide = args.bool("auto_hide");
        let arg_badge = args.text("badge");
        let arg_collapse_below = args.number("collapse_below");
        let arg_default_layout = args.bool("default_layout");
        let arg_floatable = args.bool("floatable");
        let arg_free_placement = args.bool("free_placement");
        let arg_floating = args.bool("floating");
        let arg_label = args.text("label");
        let arg_movable = args.bool("movable");
        let arg_tab_bar = match args.choice("tab_bar") {
            "WhenSeveral" => DockTabBar::WhenSeveral,
            "Never" => DockTabBar::Never,
            _ => DockTabBar::Always,
        };

        let mut start = DockLayout::new()
            .center(DockNode::tabs(["photo", "grid"]))
            .left(DockNode::tabs(["folders", "search"]), 220.0)
            .right(DockNode::vertical([DockNode::tabs(["layers"]), DockNode::tabs(["history"])]), 200.0)
            .bottom(DockNode::tabs(["log"]), 110.0)
            .top(DockNode::tabs(["filters"]), 64.0);
        if arg_floating {
            // A window over the area, of two panels.
            start.float("layers", Rect::new(260.0, 130.0, 260.0, 180.0));
            start.move_panel("history", DockDrop::Tab { beside: "layers".into(), at: 1 });
        }
        let first = start.clone();
        let layout = State::new(start);
        let panels = vec![
            DockPanel::new("photo", "Photo").icon(IconName::Camera).closable(false),
            DockPanel::new("grid", "Grid").unsaved(true),
            DockPanel::new("folders", "Folders").icon(IconName::Folder),
            DockPanel::new("search", "Search").icon(IconName::Search),
            DockPanel::new("layers", "Layers").badge(arg_badge.clone(), Tone::Accent),
            DockPanel::new("history", "History"),
            DockPanel::new("log", "Log").badge(arg_badge, Tone::Danger),
            DockPanel::new("filters", "Filters").icon(IconName::Filter),
        ];
        {
            let mut it = DockArea::new(layout.binding(), panels, |id| -> AnyView {
                Box::new(VStack::new((Text::new(format!("What {id} shows")),)).padding(12.0))
            });
            it = it.auto_hide(arg_auto_hide);
            it = it.collapse_below(arg_collapse_below as f32, [DockSide::Right]);
            if arg_default_layout {
                it =
                    it.default_layout(move || first.clone()).on_restore(|| println!("The saved text can go"));
            }
            it = it.floatable(arg_floatable);
            it = it.free_placement(arg_free_placement);
            if !arg_label.is_empty() {
                it = it.label(arg_label.clone());
            }
            it = it.movable(arg_movable);
            it = it.tab_bar(arg_tab_bar.clone());
            it
        }
        // Keep this text, and give it to DockLayout::parse the next time.
        .on_end(|layout| println!("{}", layout.to_text()))
        .height(420.0)
    })
}

impl ComponentBook for DockArea {
    fn book() -> Meta {
        Meta::new("Layout/DockArea", render)
            .summary("Panels in a tree of splits and tabs that move by a drag, by keys or by a menu, resize, collapse, close, and save their arrangement as text.")
            .arg(ArgType::bool("auto_hide", true))
            .arg(ArgType::text("badge", "").description("On the Layers and the Log. Empty shows none."))
            .arg(
                ArgType::number("collapse_below", 0.0, 0.0, 2000.0, 50.0)
                    .description("Narrower than this, the right dock is a rail."),
            )
            .arg(ArgType::bool("default_layout", false).description("Restore layout, in the menus of the panels."))
            .arg(ArgType::bool("floatable", true))
            .arg(ArgType::bool("floating", false).description("Opens with two panels in a window over the area."))
            .arg(ArgType::bool("free_placement", false))
            .arg(ArgType::text("label", "").description("Empty leaves it as the component has it."))
            .arg(ArgType::bool("movable", true))
            .arg(ArgType::choice("tab_bar", &["Always", "WhenSeveral", "Never"], "Always"))
            .story("Example", Args::new())
            .story("Floating window of two panels", Args::new().with("floating", true))
            .story("Badges", Args::new().with("badge", "3"))
            .story("Right dock collapsed by the width", Args::new().with("collapse_below", 2000.0).with("badge", "3"))
            .story("With a way back to the first layout", Args::new().with("default_layout", true))
            .story("Tab bar: WhenSeveral", Args::new().with("tab_bar", ArgValue::choice("WhenSeveral")))
            .story("Tab bar: Never", Args::new().with("tab_bar", ArgValue::choice("Never")))
    }
}
