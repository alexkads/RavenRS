# SegmentedControl

Picks one of a few options laid side by side on a track.

**Family:** Actions and inputs · **Rust:** `ravenrs::prelude::SegmentedControl`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `label` | text | `Period` |  |
| `options` | text | `Day, Week, Month` | The options, separated by commas. |
| `selected` | number 0–7 by 1 | `1` |  |
| `look` | Labels · Icons only | `Labels` |  |
| `fill` | on/off | `false` | The segments share the width of the parent. |
| `or_select` | on/off | `false` | Becomes a select with the same options where the segments do not fit. |
| `width` | number 160–640 by 10 | `280` | With or_select, the room the control gets. |

## Stories

- **Three options**: 196 × 36 pt, settings `{"fill":false,"label":"Period","look":"Labels","options":"Day, Week, Month","or_select":false,"selected":1.0,"width":280.0}`
- **Five options in a narrow place**: 280 × 40 pt, settings `{"fill":false,"label":"Repeats","look":"Labels","options":"Once, Daily, Weekly, Monthly, Yearly","or_select":true,"selected":1.0,"width":280.0}`
- **Two options**: 125 × 36 pt, settings `{"fill":false,"label":"View","look":"Labels","options":"List, Board","or_select":false,"selected":0.0,"width":280.0}`
- **Icons only (8)**: 260 × 36 pt, settings `{"fill":false,"label":"Layout","look":"Icons only","options":"Cockpit, Timeline, Focus, Time, Grid, Checklist, Settings, Search","or_select":false,"selected":4.0,"width":280.0}`
- **Filling the width**: 728 × 36 pt, settings `{"fill":true,"label":"Period","look":"Labels","options":"Day, Week, Month","or_select":false,"selected":1.0,"width":280.0}`

## Sizing

Hugs its content: 196 × 36 pt in a parent of 760 pt.

- **Filling the width**: Fills the width of its parent: 288, 728, 1168 pt wide in parents of 320, 760, 1200 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Three options:

- **Hover** on "Day": color ink-muted → ink.
- **Focus** on "Day": adds a rect (border 2.0 focus-ring).
- **Pressed** on "Day": color ink-muted → ink.

## Behavior

- **Keys** its first control handles once focused: `ArrowDown`, `ArrowUp`, `ArrowLeft`, `ArrowRight`, `Enter`, `Space`, `Home`, `End`.
- **Accessibility**: role `RadioGroup` "Period".
- **Focus order** (Tab): RadioButton "Day" → RadioButton "Week" → RadioButton "Month".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Three options | RadioButton "Day" | 53.0 × 30.0 | — | — | — | Inter 600 13.0px ink-muted | — | 14.0 |
| Three options | RadioButton "Week" | 64.0 × 30.0 | 7.0 | bg-200 | 1.0 border | Inter 600 13.0px ink | — | 14.0 |
| Five options in a narrow place | ComboBox "Repeats" | 280.0 × 40.0 | radius-md | bg-300 | 1.0 control-border | Inter 400 15.0px ink | chevron-down 16.0px ink-muted | space-3 |
| Icons only (8) | RadioButton "Cockpit" | 30.0 × 30.0 | — | — | — | — | trophy 14.0px ink-muted | space-2 |
| Icons only (8) | RadioButton "Timeline" | 30.0 × 30.0 | — | — | — | — | list 14.0px ink-muted | space-2 |
| Icons only (8) | RadioButton "Focus" | 30.0 × 30.0 | — | — | — | — | circle 14.0px ink-muted | space-2 |
| Icons only (8) | RadioButton "Time" | 30.0 × 30.0 | — | — | — | — | clock 14.0px ink-muted | space-2 |
| Icons only (8) | RadioButton "Grid" | 30.0 × 30.0 | 7.0 | bg-200 | 1.0 border | — | layout-dashboard 14.0px ink | space-2 |
| Icons only (8) | RadioButton "Checklist" | 30.0 × 30.0 | — | — | — | — | circle-check 14.0px ink-muted | space-2 |
| Icons only (8) | RadioButton "Settings" | 30.0 × 30.0 | — | — | — | — | settings 14.0px ink-muted | space-2 |
| Icons only (8) | RadioButton "Search" | 30.0 × 30.0 | — | — | — | — | search 14.0px ink-muted | space-2 |
| Filling the width | RadioButton "Day" | 230.0 × 30.0 | — | — | — | Inter 600 13.0px ink-muted | — | 103.0 |
| Filling the width | RadioButton "Week" | 242.0 × 30.0 | 7.0 | bg-200 | 1.0 border | Inter 600 13.0px ink | — | 103.0 |
| Filling the width | RadioButton "Month" | 246.0 × 30.0 | — | — | — | Inter 600 13.0px ink-muted | — | 102.0 |

## API

Builder methods: `disable_option`, `disabled`, `fill`, `icons`, `label`, `new`, `or_select`, `read_only`, `with_icons`.

## Example

```rust
fn segmented_control() -> impl View {
    let period = State::new(1);
    SegmentedControl::new(period.binding(), ["Day", "Week", "Month"]).label("Period")
}
```

Every number above is in `SegmentedControl.json` beside this card.
