# RulerGuides

Rulers along a picture and the guides pulled out of them: a drag from a ruler makes one, a drag back onto it removes it, and they can be locked.

**Family:** Media · **Rust:** `ravenrs::prelude::RulerGuides`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `locked` | on/off | `false` | The guides show and nothing moves them. |
| `disabled` | on/off | `false` |  |

## Stories

- **Guides**: 378 × 288 pt, settings `{"disabled":false,"locked":false}`
- **Locked**: 378 × 288 pt, settings `{"disabled":false,"locked":true}`
- **Disabled**: 378 × 288 pt, settings `{"disabled":true,"locked":false}`

## Sizing

Hugs its content: 378 × 288 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 288 pt; in a parent that stretches its children, as a form column, it takes the whole width.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Guides:

- **Hover**: "Guides" does not change.
- **Focus** on "Guides": adds a rect (border 2.0 focus-ring).
- **Pressed**: "Guides" does not change.

## Behavior

- **Events**: `on_change`.
- **Accessibility**: role `Image` "Ruler".
- **Focus order** (Tab): Group "Guides".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Guides | Image "Ruler" | 360.0 × 18.0 | 0.0 | bg-100 | — | Inter 600 9.0px ink-muted | — | 3.0 |
| Guides | Image "Ruler" | 18.0 × 240.0 | 0.0 | bg-100 | — | Inter 600 9.0px ink-muted | — | space-1 |
| Guides | Label "2 guides" | 61.0 × 22.0 | — | — | — | Inter 600 9.0px ink-muted | — | space-1 |

## API

Builder methods: `disabled`, `grow`, `label`, `locked`, `new`, `on_change`, `size`, `space`, `stage`, `thickness`.

## Example

```rust
fn ruler_guides() -> impl View {
    // Drag from a ruler to pull out a guide, and back onto it to remove one.
    let guides = State::new(vec![RulerGuide::horizontal(54.0), RulerGuide::vertical(87.0)]);
    RulerGuides::new(guides.binding()).size(240.0, 160.0).stage(Image::new(picture(0.6)).size(240.0, 160.0))
}
```

Every number above is in `RulerGuides.json` beside this card.
