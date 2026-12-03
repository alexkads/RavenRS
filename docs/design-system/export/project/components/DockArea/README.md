# DockArea

Panels in a tree of splits and tabs that move by a drag, by keys or by a menu, resize, collapse, close, and save their arrangement as text.

**Family:** Layout · **Rust:** `ravenrs::prelude::DockArea`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `auto_hide` | on/off | `true` |  |
| `badge` | text | `` | On the Layers and the Log. Empty shows none. |
| `collapse_below` | number 0–2000 by 50 | `0` | Narrower than this, the right dock is a rail. |
| `default_layout` | on/off | `false` | Restore layout, in the menus of the panels. |
| `floatable` | on/off | `true` |  |
| `floating` | on/off | `false` | Opens with two panels in a window over the area. |
| `free_placement` | on/off | `false` |  |
| `label` | text | `` | Empty leaves it as the component has it. |
| `movable` | on/off | `true` |  |
| `tab_bar` | Always · WhenSeveral · Never | `Always` |  |

## Stories

- **Example**: 728 × 420 pt, settings `{"auto_hide":true,"badge":"","collapse_below":0.0,"default_layout":false,"floatable":true,"floating":false,"free_placement":false,"label":"","movable":true,"tab_bar":"Always"}`
- **Floating window of two panels**: 728 × 420 pt, settings `{"auto_hide":true,"badge":"","collapse_below":0.0,"default_layout":false,"floatable":true,"floating":true,"free_placement":false,"label":"","movable":true,"tab_bar":"Always"}`
- **Badges**: 728 × 420 pt, settings `{"auto_hide":true,"badge":"3","collapse_below":0.0,"default_layout":false,"floatable":true,"floating":false,"free_placement":false,"label":"","movable":true,"tab_bar":"Always"}`
- **Right dock collapsed by the width**: 728 × 420 pt, settings `{"auto_hide":true,"badge":"3","collapse_below":2000.0,"default_layout":false,"floatable":true,"floating":false,"free_placement":false,"label":"","movable":true,"tab_bar":"Always"}`
- **With a way back to the first layout**: 728 × 420 pt, settings `{"auto_hide":true,"badge":"","collapse_below":0.0,"default_layout":true,"floatable":true,"floating":false,"free_placement":false,"label":"","movable":true,"tab_bar":"Always"}`
- **Tab bar: WhenSeveral**: 728 × 420 pt, settings `{"auto_hide":true,"badge":"","collapse_below":0.0,"default_layout":false,"floatable":true,"floating":false,"free_placement":false,"label":"","movable":true,"tab_bar":"WhenSeveral"}`
- **Tab bar: Never**: 728 × 420 pt, settings `{"auto_hide":true,"badge":"","collapse_below":0.0,"default_layout":false,"floatable":true,"floating":false,"free_placement":false,"label":"","movable":true,"tab_bar":"Never"}`

## Sizing

Fills the width of its parent: 288, 728, 1168 pt wide in parents of 320, 760, 1200 pt.

- **Floating window of two panels**: Hugs its content: 260 × 180 pt in a parent of 760 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Example:

- **Hover** on "Close Folders": fill transparent → ink@7.
- **Focus** on "Folders": adds a rect (border 2.0 focus-ring).
- **Pressed** on "Close Folders": fill transparent → ink@12, rect [101.0,5.0,22.0,22.0] → [101.33,5.33,21.34,21.34].

## Behavior

- **Events**: `on_change`, `on_documents_empty`, `on_end`, `on_restore`.
- **Keys** its first control handles once focused: `ArrowDown`, `ArrowUp`, `ArrowLeft`, `ArrowRight`, `End`.
- **Accessibility**: role `Group` "Docked panels".
- **Focus order** (Tab): Tab "Folders" → Button "Close Folders" → Tab "Search" → Button "Close Search" → Button "Scroll forward" → Button "Auto-hide Folders" → Button "Options of Folders" → Tab "Layers" → Button "Close Layers" → Button "Auto-hide Layers" → Button "Options of Layers" → Tab "History" → Button "Close History" → Button "Auto-hide History" → Button "Options of History" → Tab "Log" → Button "Close Log" → Button "Auto-hide Log" → Button "Options of Log" → Tab "Filters" → Button "Close Filters" → Button "Auto-hide Filters" → Button "Options of Filters" → Tab "Photo" → Tab "Grid" → Button "Close Grid" → Button "Options of Photo" → Slider "Resize left dock" → Slider "Resize between Layers and History" → Slider "Resize right dock" → Slider "Resize bottom dock" → Slider "Resize top dock" → Button "Hide left dock" → Button "Hide right dock" → Button "Hide top dock" → Button "Hide bottom dock".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Example | Tab "Folders" | 115.0 × 32.0 | radius-sm | bg-100 | — | Inter 400 13.0px ink | folder 14.0px ink | space-3 |
| Example | Button "Close Folders" | 22.0 × 22.0 | radius-md | transparent | — | — | x 12.0px ink | 5.0 |
| Example | Tab "Search" | 113.0 × 32.0 | — | — | — | Inter 400 13.0px ink-muted | search 14.0px ink-muted | space-3 |
| Example | Button "Scroll forward" | 40.0 × 32.0 | 0.0 | {"end":[-16.0,-15.5],"from":"bg-000","start":[-15.0,-15.5],"to":"transparent"} | — | Inter 400 13.0px ink-muted | search 14.0px ink-muted | 5.0 |
| Example | Button "Auto-hide Folders" | 22.0 × 22.0 | radius-md | transparent | — | — | pin 12.0px ink | 5.0 |
| Example | Button "Options of Folders" | 22.0 × 22.0 | radius-md | transparent | — | — | x 12.0px ink | 15.0 |
| Example | Label "What folders shows" | 141.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |
| Example | Tab "Layers" | 88.0 × 32.0 | radius-sm | bg-100 | — | Inter 400 13.0px ink | x 12.0px ink | space-3 |
| Example | Button "Options of Layers" | 22.0 × 22.0 | radius-md | transparent | — | — | ellipsis 12.0px ink | 5.0 |
| Example | Tab "Filters" | 107.0 × 32.0 | radius-sm | bg-100 | — | Inter 400 13.0px ink | filter 14.0px ink | space-3 |
| Example | Tab "Photo" | 83.0 × 32.0 | radius-sm | bg-100 | — | Inter 400 13.0px ink | camera 14.0px ink | space-3 |
| Example | Tab "Grid" | 88.0 × 32.0 | — | — | — | Inter 400 13.0px ink-muted | x 12.0px ink | space-3 |
| Example | Slider "Resize left dock" | 10.0 × 420.0 | — | — | — | — | — | — |
| Example | Slider "Resize between Layers and History" | 200.0 × 10.0 | — | — | — | — | — | — |
| Example | Button "Hide left dock" | 12.0 × 420.0 | 0.0 | transparent | — | — | chevron-left 10.0px ink-muted | 1.0 |
| Example | Button "Hide right dock" | 12.0 × 420.0 | 0.0 | transparent | — | — | chevron-right 10.0px ink-muted | 1.0 |
| Example | Button "Hide top dock" | 264.0 × 12.0 | 0.0 | transparent | — | — | chevron-up 10.0px ink-muted | 127.0 |
| Example | Button "Hide bottom dock" | 264.0 × 12.0 | 0.0 | transparent | — | — | chevron-down 10.0px ink-muted | 127.0 |
| Example | Status "" | 0.0 × 0.0 | — | — | — | — | — | — |
| Floating window of two panels | Label "What photo shows" | 132.0 × 22.0 | — | — | — | Inter 400 15.0px ink | x 12.0px ink | 0.0 |
| Floating window of two panels | Button "Hide top dock" | 486.0 × 12.0 | 0.0 | transparent | — | — | chevron-up 10.0px ink-muted | 238.0 |
| Floating window of two panels | Button "Hide bottom dock" | 486.0 × 12.0 | 0.0 | transparent | — | — | chevron-down 10.0px ink-muted | 238.0 |
| Floating window of two panels | Dialog "History and 1 more, floating" | 260.0 × 180.0 | radius-md | bg-100 | 1.0 border | Inter 400 13.0px ink-muted | x 12.0px ink | 34.0 |
| Floating window of two panels | Button "Move History" | 260.0 × 32.0 | radius-md | bg-200 | — | Inter 400 13.0px ink-muted | x 12.0px ink | 34.0 |
| Floating window of two panels | Button "Dock History back" | 22.0 × 22.0 | radius-md | transparent | — | — | minimize-2 12.0px ink | 5.0 |
| Right dock collapsed by the width | Button "Hide top dock" | 458.0 × 12.0 | 0.0 | transparent | — | — | chevron-up 10.0px ink-muted | 224.0 |
| Right dock collapsed by the width | Button "Hide bottom dock" | 458.0 × 12.0 | 0.0 | transparent | — | — | chevron-down 10.0px ink-muted | 224.0 |
| Right dock collapsed by the width | Toolbar "Right dock" | 28.0 × 420.0 | 0.0 | bg-000 | — | Inter 400 13.0px ink | — | 10.0 |
| Right dock collapsed by the width | Button "Layers, hidden in the right dock" | 28.0 × 96.0 | — | — | — | Inter 400 13.0px ink | — | 10.0 |
| Right dock collapsed by the width | Button "History, hidden in the right dock" | 28.0 × 68.0 | — | — | — | Inter 400 13.0px ink | — | 9.0 |

## API

Builder methods: `auto_hide`, `center_min`, `collapse_below`, `default_layout`, `dock_limits`, `edge_toggles`, `floatable`, `free_placement`, `height`, `label`, `movable`, `new`, `on_change`, `on_documents_empty`, `on_end`, `on_restore`, `pane_min`, `tab_bar`.

## Example

```rust
fn dock_area() -> impl View {
    let layout = State::new(
        DockLayout::new()
            .center(DockNode::tabs(["photo", "grid"]))
            .left(DockNode::tabs(["folders", "search"]), 220.0)
            .right(DockNode::vertical([DockNode::tabs(["layers"]), DockNode::tabs(["history"])]), 200.0)
            .bottom(DockNode::tabs(["log"]), 110.0)
            .top(DockNode::tabs(["filters"]), 64.0),
    );
    let panels = vec![
        DockPanel::new("photo", "Photo").icon(IconName::Camera).closable(false),
        DockPanel::new("grid", "Grid").unsaved(true),
        DockPanel::new("folders", "Folders").icon(IconName::Folder),
        DockPanel::new("search", "Search").icon(IconName::Search),
        DockPanel::new("layers", "Layers"),
        DockPanel::new("history", "History"),
        DockPanel::new("log", "Log"),
        DockPanel::new("filters", "Filters").icon(IconName::Filter),
    ];
    DockArea::new(layout.binding(), panels, |id| -> AnyView {
        Box::new(VStack::new((Text::new(format!("What {id} shows")),)).padding(12.0))
    })
    // Keep this text, and give it to DockLayout::parse the next time.
    .on_end(|layout| println!("{}", layout.to_text()))
    .height(420.0)
}
```

Every number above is in `DockArea.json` beside this card.
