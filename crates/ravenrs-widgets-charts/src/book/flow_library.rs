//! The stories of `FlowLibrary`, the diagrams kept beside a `FlowCanvas`. Written by hand: it has
//! no example in the gallery.

use ravenrs_reactive::State;
use ravenrs_widgets_base::AnyView;
use ravenrs_widgets_base::book::{ArgType, Args, ComponentBook, Meta};

use super::flow_graph_sample::graph;
use crate::{FlowLibrary, FlowTemplate};

fn render(args: &Args) -> AnyView {
    let sample = graph();
    let graph = State::new(sample.clone());
    let mut library = FlowLibrary::new(graph.binding()).width(args.number("width") as f32);
    if !args.text("title").is_empty() {
        library = library.title(args.text("title"));
    }
    if args.bool("templates") {
        library = library
            .templates([
                FlowTemplate::new("Counter sale", sample.clone())
                    .describe("From the register to the receipt"),
                FlowTemplate::new("Empty sale", sample.extract(&["sale".to_owned()])),
            ])
            .on_save_template(|_| {});
    }
    Box::new(library)
}

impl ComponentBook for FlowLibrary {
    fn book() -> Meta {
        Meta::new("Data/FlowLibrary", render)
            .summary("The diagrams kept beside a FlowCanvas: open, save, rename and start new ones.")
            .arg(ArgType::text("title", "").description("Empty: no title."))
            .arg(ArgType::number("width", 240.0, 160.0, 400.0, 8.0))
            .arg(
                ArgType::bool("templates", false).description("Templates to start from, under the diagrams."),
            )
            .story("Library", Args::new())
            .story("With title", Args::new().with("title", "Scenarios"))
            .story("Templates", Args::new().with("templates", true))
    }
}
