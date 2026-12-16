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

Every number above is in `BrushOverlay.json` beside this card.
