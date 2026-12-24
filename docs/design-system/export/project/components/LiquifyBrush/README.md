# LiquifyBrush

The brush of Liquify: each stroke told whole with its tool, size and pressure, in the dialog that applies or cancels them.

**Family:** Media · **Rust:** `ravenrs::prelude::LiquifyBrush`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `disabled` | on/off | `false` |  |

## Stories

- **Liquify**: 360 × 456 pt, settings `{"disabled":false}`
- **Disabled**: 360 × 456 pt, settings `{"disabled":true}`

## Sizing

Hugs its content: 360 × 456 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 307 pt; in a parent that stretches its children, as a form column, it takes the whole width.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Liquify:

- **Hover** on "Bloat": color ink-muted → ink.
- **Focus** on "Push": adds a rect (border 2.0 focus-ring).
- **Pressed** on "Bloat": color ink-muted → ink.

## Behavior

- **Events**: `on_stroke`.
- **Keys** its first control handles once focused: `ArrowDown`, `ArrowUp`, `ArrowLeft`, `ArrowRight`, `End`.
- **Accessibility**: role `RadioGroup`.
- **Focus order** (Tab): RadioButton "Push" → RadioButton "Bloat" → RadioButton "Pucker" → RadioButton "Reconstruct" → Slider "Size" → Slider "Pressure" → Group "Brush" → Button "Cancel" → Button "OK".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Liquify | RadioButton "Push" | 60.0 × 30.0 | 7.0 | bg-200 | 1.0 border | Inter 600 13.0px ink | — | 14.0 |
| Liquify | RadioButton "Bloat" | 61.0 × 30.0 | — | — | — | Inter 600 13.0px ink-muted | — | 14.0 |
| Liquify | Slider "Size" | 360.0 × 24.0 | — | — | — | — | — | — |
| Liquify | Label "0 strokes to apply" | 127.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |
| Liquify | Button "Cancel" | 87.0 × 40.0 | radius-md | accent | — | Inter 600 15.0px on-accent | — | 18.0 |

## API

Builder methods: `disabled`, `label`, `new`, `on_stroke`, `pressure`, `radius_range`, `space`, `stage`.

## Example

```rust
fn liquify_brush() -> impl View {
    let (tool, radius) = (State::new(LiquifyTool::Push), State::new(28.0_f32));
    let told = State::new(String::from("Drag over the picture"));
    let said = told.clone();
    VStack::new((
        // Moving the pixels is the app's: it hears each stroke whole, when it ends.
        LiquifyBrush::new(tool.binding(), radius.binding())
            .on_stroke(move |stroke| said.set(format!("Pushed along {} points", stroke.points.len())))
            .stage(Image::new(picture(0.6)).size(260.0, 160.0)),
        Text::bound(&told, Clone::clone).foreground(Semantic::InkMuted),
    ))
    .spacing(8.0)
}
```

Every number above is in `LiquifyBrush.json` beside this card.
