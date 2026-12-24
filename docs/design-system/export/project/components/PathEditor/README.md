# PathEditor

The pen of an image editor: points with Bézier handles, made by clicks and drags, closed on the first point and edited afterwards.

**Family:** Media · **Rust:** `ravenrs::prelude::PathEditor`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `path` | Open · Closed · Handles | `Open` |  |
| `disabled` | on/off | `false` |  |

## Stories

- **Open path**: 360 × 270 pt, settings `{"disabled":false,"path":"Open"}`
- **Closed path**: 360 × 270 pt, settings `{"disabled":false,"path":"Closed"}`
- **Editing handles**: 360 × 270 pt, settings `{"disabled":false,"path":"Handles"}`
- **Disabled**: 360 × 270 pt, settings `{"disabled":true,"path":"Closed"}`

## Sizing

Hugs its content: 360 × 270 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 288 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Open path:

- **Hover**: "Pen path" does not change.
- **Focus** on "Pen path": fill bg-000@45 → ink; fill bg-000@45 → accent@80; fill bg-000@45 → accent@80; adds a rect (border 2.0 focus-ring).
- **Pressed** on "Pen path": fill bg-000@45 → ink; fill bg-000@45 → accent@80; fill bg-000@45 → accent@80; adds a rect (border 1.25 ink).

## Behavior

- **Events**: `on_change`.
- **Accessibility**: role `Group` "Pen path".
- **Focus order** (Tab): Group "Pen path".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Open path | Label "3 points, open" | 102.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |

## API

Builder methods: `disabled`, `grow`, `label`, `new`, `on_change`, `size`, `space`, `stage`.

## Example

```rust
fn path_editor() -> impl View {
    let corner = |x: f32, y: f32| PenPoint::corner(Point::new(x, y));
    let curve = PenPoint::smooth(Point::new(130.0, 45.0), Point::new(170.0, 45.0));
    // Open, so a click goes on drawing it, and one on its first point closes it.
    let path = State::new(PenPath::new([corner(50.0, 120.0), curve, corner(210.0, 120.0)], false));
    let shown = path.clone();
    VStack::new((
        PathEditor::new(path.binding()).stage(Image::new(picture(0.6)).size(260.0, 160.0)),
        Text::bound(&shown, |path| {
            let state = if path.closed { "closed" } else { "open" };
            format!("{} points, {state}", path.points.len())
        })
        .foreground(Semantic::InkMuted),
    ))
    .spacing(8.0)
}
```

Every number above is in `PathEditor.json` beside this card.
