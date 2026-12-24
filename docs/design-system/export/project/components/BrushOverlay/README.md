# BrushOverlay

The brush over a picture: the circle of its size and feather follows the pointer, a drag tells the stroke in the units of the picture, and the mask painted so far shows over it.

**Family:** Media · **Rust:** `ravenrs::prelude::BrushOverlay`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `radius` | number 1–60 by 1 | `12` | In the units of the picture: [ and ] change it. |
| `feather` | number 0–1 by 0.05 | `0` | How much of the radius fades, 0 to 1. |
| `mask` | on/off | `false` | A mask already painted, in red. |
| `disabled` | on/off | `false` |  |

## Stories

- **Brush**: 320 × 230 pt, settings `{"disabled":false,"feather":0.0,"mask":false,"radius":12.0}`
- **Brush with feather**: 320 × 230 pt, settings `{"disabled":false,"feather":0.5,"mask":false,"radius":12.0}`
- **Mask shown**: 320 × 230 pt, settings `{"disabled":false,"feather":0.3,"mask":true,"radius":12.0}`
- **Disabled**: 320 × 230 pt, settings `{"disabled":true,"feather":0.0,"mask":false,"radius":12.0}`

## Sizing

Hugs its content: 320 × 230 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 72 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Brush:

- **Hover** on "Brush": adds a rect (border 1.0 bg-000@60); adds a rect (border 1.0 ink).
- **Focus** on "Brush": adds a rect (border 2.0 focus-ring).
- **Pressed** on "Brush": adds a rect (border 1.0 bg-000@60); adds a rect (border 1.0 ink).

## Behavior

- **Events**: `on_stroke_end`, `on_stroke_point`.
- **Accessibility**: role `Label` "Strokes: 0".
- **Focus order** (Tab): Group "Brush".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Brush | Label "Strokes: 0" | 72.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |

## API

Builder methods: `disabled`, `feather`, `grow`, `label`, `mask`, `mask_image`, `mask_opacity`, `mask_shown`, `max_radius`, `min_radius`, `new`, `on_stroke_end`, `on_stroke_point`, `size`, `space`, `stage`.

## Example

```rust
fn brush_overlay() -> impl View {
    let radius = State::new(14.0_f32);
    let wave = |i: u32| Point::new(65.0 + i as f32 * 10.0, 80.0 + (i as f32 * 0.6).sin() * 25.0);
    // What a stroke paints is the app's: here, a dot the size of the brush at each of its points.
    let dots = State::new((0..14).map(|i| (wave(i), 14.0_f32)).collect::<Vec<_>>());
    let (painted, size) = (dots.clone(), radius.clone());
    let canvas = Canvas::new(move |frame, scene| {
        scene.push_clip(frame);
        // ravenrs-lint: allow(raw_color) the stand-in photograph being painted over
        scene.push_quad(Quad::new(frame, Color::rgb(0.2, 0.27, 0.35)));
        for (at, r) in painted.get() {
            let dot = Rect::new(frame.x() + at.x - r, frame.y() + at.y - r, 2.0 * r, 2.0 * r);
            // ravenrs-lint: allow(raw_color) a mask is drawn red, as a rubylith
            scene.push_quad(Quad::new(dot, Color::rgb(0.9, 0.25, 0.25)).radius(r));
        }
        scene.pop_clip();
    })
    .size(260.0, 160.0);
    BrushOverlay::new(radius.binding())
        .feather(0.5)
        .on_stroke_point(move |at| dots.update(|all| all.push((at, size.get()))))
        .stage(canvas)
}
```

Every number above is in `BrushOverlay.json` beside this card.
