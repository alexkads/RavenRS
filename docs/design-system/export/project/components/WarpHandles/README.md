# WarpHandles

The warp of an image editor: a mesh over a layer whose points and handles bend it; Enter commits and Escape puts it back.

**Family:** Media · **Rust:** `ravenrs::prelude::WarpHandles`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `bent` | on/off | `false` | The mesh already bent. |
| `disabled` | on/off | `false` |  |

## Stories

- **Warp**: 360 × 270 pt, settings `{"bent":false,"disabled":false}`
- **Bent**: 360 × 270 pt, settings `{"bent":true,"disabled":false}`
- **Disabled**: 360 × 270 pt, settings `{"bent":true,"disabled":true}`

## Sizing

Hugs its content: 360 × 270 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 288 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Warp:

- **Hover**: "Warp" does not change.
- **Focus** on "Warp": fill bg-000@40 → ink; fill bg-000@40 → ink; fill bg-000@40 → ink; fill bg-000@40 → ink.
- **Pressed**: "Warp" does not change.

## Behavior

- **Events**: `on_cancel`, `on_commit`.
- **Keys** its first control handles once focused: `ArrowDown`, `ArrowUp`, `ArrowLeft`, `ArrowRight`.
- **Accessibility**: role `Group` "Warp".
- **Focus order** (Tab): Group "Warp".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Warp | Label "Committed 0 times" | 134.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |

## API

Builder methods: `disabled`, `grow`, `label`, `new`, `on_cancel`, `on_commit`, `size`, `space`, `stage`.

## Example

```rust
fn warp_handles() -> impl View {
    let mesh = State::new(WarpMesh::grid(Rect::new(30.0, 20.0, 200.0, 120.0), 2, 2));
    let told = State::new(String::from("Drag a point, then Enter or Escape"));
    let (done, back) = (told.clone(), told.clone());
    VStack::new((
        // Bending the layer by the mesh is the app's.
        WarpHandles::new(mesh.binding())
            .on_commit(move |_mesh| done.set(String::from("Committed")))
            .on_cancel(move || back.set(String::from("Put back")))
            .stage(Image::new(picture(0.6)).size(260.0, 160.0)),
        Text::bound(&told, Clone::clone).foreground(Semantic::InkMuted),
    ))
    .spacing(8.0)
}
```

Every number above is in `WarpHandles.json` beside this card.
