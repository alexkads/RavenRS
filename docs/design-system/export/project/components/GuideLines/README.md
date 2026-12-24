# GuideLines

Straight guides over a picture, as for a perspective correction: drawn with a drag, moved by their ends and removed with Delete, told in the units of the picture.

**Family:** Media · **Rust:** `ravenrs::prelude::GuideLines`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `guides` | number 0–4 by 1 | `2` | How many there are at first. |
| `max` | number 1–8 by 1 | `4` | How many there may be. |
| `disabled` | on/off | `false` |  |

## Stories

- **Two guides**: 320 × 230 pt, settings `{"disabled":false,"guides":2.0,"max":4.0}`
- **Four guides**: 320 × 230 pt, settings `{"disabled":false,"guides":4.0,"max":4.0}`
- **Disabled**: 320 × 230 pt, settings `{"disabled":true,"guides":2.0,"max":4.0}`

## Sizing

Hugs its content: 320 × 230 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 275 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Two guides:

- **Hover**: "Guide lines" does not change.
- **Focus** on "Guide lines": fill bg-000@45 → ink; fill bg-000@45 → ink; adds a rect (border 2.0 focus-ring).
- **Pressed**: "Guide lines" does not change.

## Behavior

- **Events**: `on_change`.
- **Keys** its first control handles once focused: `Escape`.
- **Accessibility**: role `Label` "Drag on empty ground for a new guide".
- **Focus order** (Tab): Group "Guide lines".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Two guides | Label "Drag on empty ground for a new guide" | 275.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |

## API

Builder methods: `disabled`, `grow`, `label`, `loupe`, `max`, `new`, `on_change`, `size`, `space`, `stage`.

## Example

```rust
fn guide_lines() -> impl View {
    let guides = State::new(vec![
        GuideLine::new(Point::new(65.0, 140.0), Point::new(85.0, 20.0)),
        GuideLine::new(Point::new(195.0, 140.0), Point::new(175.0, 20.0)),
    ]);
    let (shown, photo) = (guides.clone(), picture(0.6));
    VStack::new((
        // While an end is dragged, the loupe shows the picture larger beside it.
        GuideLines::new(guides.binding()).loupe(photo.clone()).stage(Image::new(photo).size(260.0, 160.0)),
        Text::bound(&shown, |all| {
            let leans: Vec<String> = all.iter().map(|line| format!("{:.1}°", line.lean())).collect();
            format!("Lean: {}", leans.join(", "))
        })
        .foreground(Semantic::InkMuted),
    ))
    .spacing(8.0)
}
```

Every number above is in `GuideLines.json` beside this card.
