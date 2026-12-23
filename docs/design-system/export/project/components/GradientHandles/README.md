# GradientHandles

The handles of a linear or radial gradient over a picture: they tell its geometry in the units of the picture, and the app draws the mask.

**Family:** Media · **Rust:** `ravenrs::prelude::GradientHandles`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `radial` | on/off | `false` | An ellipse with its feather instead of three lines. |
| `inverted` | on/off | `false` | Whole outside the ellipse. |
| `disabled` | on/off | `false` |  |

## Stories

- **Linear**: 350 × 230 pt, settings `{"disabled":false,"inverted":false,"radial":false}`
- **Radial**: 350 × 230 pt, settings `{"disabled":false,"inverted":false,"radial":true}`
- **Radial inverted**: 350 × 230 pt, settings `{"disabled":false,"inverted":true,"radial":true}`
- **Disabled**: 350 × 230 pt, settings `{"disabled":true,"inverted":false,"radial":false}`

## Sizing

Hugs its content: 350 × 230 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 294 pt; its height follows the width, as its content wraps.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Linear:

- **Hover**: "Linear gradient" does not change.
- **Focus** on "Linear gradient": fill bg-000@45 → ink; fill bg-000@45 → ink@70; fill bg-000@45 → ink; adds a rect (border 2.0 focus-ring).
- **Pressed**: "Linear gradient" does not change.

## Behavior

- **Events**: `on_commit`.
- **Keys** its first control handles once focused: `ArrowDown`, `ArrowUp`, `ArrowLeft`, `ArrowRight`, `Escape`.
- **Accessibility**: role `Label` "Drag a handle, or on empty ground for a new one".
- **Focus order** (Tab): Group "Linear gradient".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Linear | Label "Drag a handle, or on empty ground for a new one" | 349.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |

## API

Builder methods: `disabled`, `grow`, `label`, `new`, `on_commit`, `size`, `space`, `stage`.

## Example

```rust
fn gradient_handles() -> impl View {
    let sky = Gradient::linear(Point::new(130.0, 30.0), Point::new(130.0, 90.0)).turned(-10.0);
    let face = Gradient::radial(Point::new(130.0, 72.0), Size::new(60.0, 34.0));
    let (sky, face) = (State::new(Some(sky)), State::new(Some(face)));
    let photo = || Image::new(picture(0.6)).size(260.0, 130.0);
    // They only say where each gradient is. Changing the picture by it is the app's.
    VStack::new((
        GradientHandles::new(sky.binding(), GradientKind::Linear).stage(photo()),
        GradientHandles::new(face.binding(), GradientKind::Radial).stage(photo()),
    ))
    .spacing(12.0)
}
```

Every number above is in `GradientHandles.json` beside this card.
