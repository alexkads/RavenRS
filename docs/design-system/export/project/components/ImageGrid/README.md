# ImageGrid

A grid of thumbnails of any length, built a row at a time, whose cells come from the app.

**Family:** Media · **Rust:** `ravenrs::prelude::ImageGrid`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `mode` | None · Single · Multiple | `Multiple` |  |
| `count` | number 0–5000 by 1 | `240` |  |
| `cell_size` | number 16–480 by 1 | `160` |  |
| `cell_height` | number 0–600 by 1 | `200` | 0 makes it as tall as it is wide. |
| `spacing` | number 0–24 by 0.1 | `8` |  |
| `height` | number 100–900 by 1 | `420` |  |
| `label` | text | `` | Empty leaves it as the component has it. |

## Stories

- **Example**: 728 × 420 pt, settings `{"cell_height":200.0,"cell_size":160.0,"count":240.0,"height":420.0,"label":"","mode":"Multiple","spacing":8.0}`
- **Large**: 728 × 420 pt, settings `{"cell_height":200.0,"cell_size":160.0,"count":5000.0,"height":420.0,"label":"","mode":"Multiple","spacing":8.0}`
- **Zoomed**: 728 × 420 pt, settings `{"cell_height":320.0,"cell_size":280.0,"count":240.0,"height":420.0,"label":"","mode":"Multiple","spacing":8.0}`
- **Mode: None**: 728 × 420 pt, settings `{"cell_height":200.0,"cell_size":160.0,"count":240.0,"height":420.0,"label":"","mode":"None","spacing":8.0}`
- **Mode: Single**: 728 × 420 pt, settings `{"cell_height":200.0,"cell_size":160.0,"count":240.0,"height":420.0,"label":"","mode":"Single","spacing":8.0}`
- **Empty**: 728 × 420 pt, settings `{"cell_height":200.0,"cell_size":160.0,"count":0.0,"height":420.0,"label":"","mode":"Multiple","spacing":8.0}`

## Sizing

Fills the width of its parent: 288, 728, 1168 pt wide in parents of 320, 760, 1200 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Example:

- **Hover**: "Thumbnails" does not change.
- **Focus** on "Thumbnails": border {color:border,width:1.0} → {color:ink,width:2.0}; fill ink-muted@35 → warning; fill ink-muted@35 → warning; fill ink-muted@35 → warning.
- **Pressed**: "Thumbnails" does not change.

## Behavior

- **Events**: `on_activate`, `on_context_menu`, `on_visible`.
- **Keys** its first control handles once focused: `ArrowDown`, `ArrowUp`, `ArrowLeft`, `ArrowRight`, `Space`, `Escape`, `Home`, `End`.
- **Accessibility**: role `ListBox` "Thumbnails".
- **Focus order** (Tab): ListBox "Thumbnails".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Example | ListBox "Thumbnails" | 728.0 × 420.0 | — | — | — | Inter 600 12.0px ink | — | 10.0 |
| Example | ListBoxOption "Photo 1" | 160.0 × 200.0 | radius-sm | bg-100 | 1.0 border | Inter 600 12.0px ink | — | 2.0 |
| Example | Image "Rating" | 55.0 × 11.0 | — | — | — | — | — | — |
| Example | ListBoxOption "Photo 2" | 160.0 × 200.0 | radius-sm | bg-100 | 2.0 accent | Inter 600 12.0px ink | — | 2.0 |
| Example | ListBoxOption "Photo 9" | 160.0 × 200.0 | radius-sm | bg-100 | 1.0 border | — | — | — |
| Example | ListBoxOption "Photo 13" | 160.0 × 200.0 | — | — | — | — | — | — |
| Zoomed | ListBox "Thumbnails" | 728.0 × 420.0 | — | — | — | Inter 600 12.0px ink | — | 10.0 |
| Zoomed | ListBoxOption "Photo 1" | 280.0 × 320.0 | radius-sm | bg-100 | 1.0 border | Inter 600 12.0px ink | — | 2.0 |
| Zoomed | ListBoxOption "Photo 2" | 280.0 × 320.0 | radius-sm | bg-100 | 2.0 accent | Inter 600 12.0px ink | — | 2.0 |
| Zoomed | ListBoxOption "Photo 3" | 280.0 × 320.0 | radius-sm | bg-100 | 2.0 accent | — | — | — |
| Zoomed | ListBoxOption "Photo 5" | 280.0 × 320.0 | — | — | — | — | — | — |
| Empty | ListBox "Thumbnails" | 728.0 × 420.0 | — | — | — | — | — | — |

## API

Builder methods: `cell_height`, `cell_name`, `cell_size`, `height`, `key`, `label`, `mode`, `new`, `on_activate`, `on_context_menu`, `on_visible`, `selection`, `spacing`.

## Example

```rust
fn image_grid() -> impl View {
    let selected = State::new(BTreeSet::from([1_usize, 2, 3]));
    ImageGrid::new(5_000, |cell: ImageGridCell| {
        // The cell belongs to the app: its picture, its name, its stars.
        let shade = (cell.index % 10) as f32 / 10.0;
        let picture = ImageData::from_fn(64, 48, move |x, y| {
            Color::rgb(0.2 + shade * 0.5, 0.3 + y as f32 / 160.0, 0.7 - x as f32 / 200.0)
        });
        let picture: AnyView = match picture {
            Some(picture) => Box::new(Image::new(picture).stretch()),
            None => Box::new(Spacer::new()),
        };
        VStack::new((
            picture,
            Text::new(format!("IMG_{:04}.jpg", cell.index + 1)).style(TextStyle::Caption),
            Rating::read_only((cell.index % 6) as u32).size(11.0),
        ))
        .spacing(4.0)
        .align(Align::Stretch)
    })
    .cell_name(|index| format!("Photo {}", index + 1))
    .selection(selected.binding())
    .cell_size(160.0)
    .cell_height(200.0)
    .height(320.0)
}
```

Every number above is in `ImageGrid.json` beside this card.
