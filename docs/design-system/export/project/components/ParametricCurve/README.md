# ParametricCurve

The parametric tone curve: four regions raised or lowered by a drag in the graph, split by three dividers in the strip under it.

**Family:** Media · **Rust:** `ravenrs::prelude::ParametricCurve`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `edited` | on/off | `false` | Regions already raised and lowered. |
| `histogram` | on/off | `false` | The histogram of the picture behind. |
| `disabled` | on/off | `false` |  |

## Stories

- **Neutral**: 240 × 290 pt, settings `{"disabled":false,"edited":false,"histogram":false}`
- **Parametric**: 240 × 290 pt, settings `{"disabled":false,"edited":true,"histogram":true}`
- **Disabled**: 240 × 290 pt, settings `{"disabled":true,"edited":true,"histogram":false}`

## Sizing

Hugs its content: 240 × 290 pt in a parent of 760 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Neutral:

- **Hover**: "Parametric curve" does not change.
- **Focus** on "Parametric curve": fill ink-muted@60 → ink-muted@18; fill ink-muted@60 → ink; adds a rect (border 2.0 focus-ring); fill ink-muted@60 → ink.
- **Pressed**: "Parametric curve" does not change.

## Behavior

- **Keys** its first control handles once focused: `Escape`.
- **Accessibility**: role `Label` "+0 +0 +0 +0".
- **Focus order** (Tab): Slider "Parametric curve" → Slider "Region splits".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Neutral | Label "+0 +0 +0 +0" | 91.0 × 22.0 | — | — | — | Inter 400 15.0px ink | — | 0.0 |
| Neutral | Slider "Parametric curve" | 240.0 × 240.0 | radius-sm | bg-000 | 1.0 border | — | — | — |
| Neutral | Slider "Region splits" | 240.0 × 18.0 | — | — | — | — | — | — |

## API

Builder methods: `disabled`, `histogram`, `label`, `new`, `size`.

## Example

```rust
fn parametric_curve() -> impl View {
    let tone =
        State::new(ToneRegions::default().with(ToneRegion::Shadows, -30.0).with(ToneRegion::Lights, 25.0));
    let shown = tone.clone();
    VStack::new((
        ParametricCurve::new(tone.binding()).size(260.0, 180.0),
        Text::bound(&shown, |t| format!("Shadows {:.0}, lights {:.0}", t.shadows, t.lights))
            .foreground(Semantic::InkMuted),
    ))
    .spacing(8.0)
}
```

Every number above is in `ParametricCurve.json` beside this card.
