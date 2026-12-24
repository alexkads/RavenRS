# Nothing

A view with nothing to show: it takes no place and adds no spacing.

**Family:** Layout · **Rust:** `ravenrs::prelude::Nothing`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `low` | on/off | `false` | Off, nothing between the two lines, which stay one spacing apart. |

## Stories

- **Example**: 79 × 56 pt, settings `{"low":false}`
- **With something to show**: 82 × 90 pt, settings `{"low":true}`

## Sizing

Hugs its content: 79 × 56 pt in a parent of 760 pt.

## Behavior

- **Accessibility**: role `Label` "Raven mug".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Example | Label "Raven mug" | 79.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |
| With something to show | Label "Only 3 left" | 64.0 × 16.0 | — | — | — | Inter 600 12.0px mix(ink, warning, 30) | — | 0.0 |

## Example

```rust
fn nothing() -> impl View {
    // With 3 in stock the warning shows. With plenty, it takes no place, not even its spacing.
    let stock = 80;
    let warning: AnyView = if stock > 5 { Box::new(Nothing) } else { Box::new(Text::new("Few left")) };
    VStack::new((Text::new("Raven mug"), warning, Text::new("$12.00"))).spacing(12.0)
}
```

Every number above is in `Nothing.json` beside this card.
