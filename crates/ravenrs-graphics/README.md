# ravenrs-graphics

Drawing logic shared across [RavenRS](https://github.com/alexkads/RavenRS): vector shapes with a software rasterizer, chart layout and barcodes. It knows nothing about reports or widgets, so every engine draws the same chart and the same barcode: reports use it directly, and `Chart` and `Barcode` in `ravenrs-widgets` show it in the UI.

## Diagrams to start from

`flow` holds the model behind `FlowCanvas`. A `FlowTemplate` is a diagram whose texts have `{{ key }}` where each person puts their own words: the title and subtitle of a node, the names of its ports and the texts inside its `data`.

```rust
use std::collections::BTreeMap;
use ravenrs_graphics::flow::{FlowGraph, FlowMark, FlowNode, FlowTemplate};

let hello = FlowNode::new("hello", "message", "Welcome to {{ store }}, {{ item.name }}", 0.0, 0.0);
let template = FlowTemplate::new("Welcome", FlowGraph::new().node(hello))
    .param("store", "Name of the store", "My store");

// A value that is missing is the default; a key that is not a parameter is an error.
let values = BTreeMap::from([("store".to_owned(), "Raven Bakery".to_owned())]);
let graph = template.instantiate(&values)?;

// The other way round: the marked words of a finished diagram become parameters.
let again = FlowTemplate::from_graph("Welcome", graph, [FlowMark::new("Raven Bakery", "store")])?;
assert_eq!(again.uses("store"), 1);
```

Only the keys a template declares are filled in. `{{ item.name }}` above is an expression that a run of the flow works out later, so it stays as it is written. `FlowShelf` keeps the templates in the same JSON as the diagrams, and `FlowLibrary` in `ravenrs-widgets` lists them.

Licensed under MIT or Apache-2.0.
