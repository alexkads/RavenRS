# LedBar

A row of lights that come on with a value, in zones of color, and all blink at a limit: shift lights, a load meter, a level meter.

**Family:** Data · **Rust:** `ravenrs::prelude::LedBar`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `count` | number 0–40 by 1 | `15` |  |
| `value` | number 0–1 by 0.01 | `0.49` |  |
| `alarm` | number -1–1 by 0.01 | `-1` | -1 has no alarm. |
| `peak` | number -1–1 by 0.01 | `-1` | -1 keeps no peak. |
| `zones` | Wheel · Level meter | `Wheel` |  |
| `shape` | Round · Square · Bar | `Round` |  |
| `size` | number 4–40 by 1 | `14` |  |
| `gap` | number 0–20 by 1 | `6` |  |
| `glow` | on/off | `true` |  |
| `unlit_tint` | on/off | `false` |  |
| `vertical` | on/off | `false` |  |
| `reverse` | on/off | `false` |  |
| `label` | text | `Context` |  |

## Stories

- **Steering wheel (15 lights)**: 294 × 28 pt, settings `{"alarm":-1.0,"count":15.0,"gap":6.0,"glow":true,"label":"Context","peak":-1.0,"reverse":false,"shape":"Round","size":14.0,"unlit_tint":false,"value":0.49,"vertical":false,"zones":"Wheel"}`
- **Few lights (5)**: 114 × 36 pt, settings `{"alarm":-1.0,"count":5.0,"gap":6.0,"glow":true,"label":"Context","peak":-1.0,"reverse":false,"shape":"Round","size":18.0,"unlit_tint":false,"value":0.6,"vertical":false,"zones":"Wheel"}`
- **Alarm**: 294 × 28 pt, settings `{"alarm":0.8,"count":15.0,"gap":6.0,"glow":true,"label":"Context","peak":-1.0,"reverse":false,"shape":"Round","size":14.0,"unlit_tint":false,"value":0.91,"vertical":false,"zones":"Wheel"}`
- **Custom zones**: 294 × 28 pt, settings `{"alarm":-1.0,"count":15.0,"gap":6.0,"glow":true,"label":"Context","peak":-1.0,"reverse":false,"shape":"Square","size":14.0,"unlit_tint":true,"value":0.7,"vertical":false,"zones":"Level meter"}`
- **Level meter**: 16 × 257 pt, settings `{"alarm":-1.0,"count":20.0,"gap":3.0,"glow":false,"label":"Context","peak":0.8,"reverse":false,"shape":"Bar","size":10.0,"unlit_tint":false,"value":0.55,"vertical":true,"zones":"Level meter"}`
- **From the right**: 294 × 28 pt, settings `{"alarm":-1.0,"count":15.0,"gap":6.0,"glow":true,"label":"Context","peak":-1.0,"reverse":true,"shape":"Round","size":14.0,"unlit_tint":false,"value":0.4,"vertical":false,"zones":"Wheel"}`

## Sizing

Hugs its content: 294 × 28 pt in a parent of 760 pt.

## Behavior

- **Accessibility**: role `ProgressIndicator` "Context".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Steering wheel (15 lights) | ProgressIndicator "Context" | 294.0 × 28.0 | — | — | — | — | — | — |
| Few lights (5) | ProgressIndicator "Context" | 114.0 × 36.0 | — | — | — | — | — | — |
| Level meter | ProgressIndicator "Context" | 16.0 × 257.0 | — | — | — | — | — | — |

## API

Builder methods: `alarm`, `blink`, `gap`, `glow`, `label`, `new`, `peak`, `reverse`, `shape`, `size`, `unlit_tint`, `value`, `vertical`, `zones`.

## Example

```rust
fn led_bar() -> impl View {
    let load = State::new(0.72_f32);
    VStack::new((
        LedBar::new(15).value(load.get()).alarm(0.9).label("Load"),
        Slider::new(load.binding()).label("Load"),
    ))
    .spacing(16.0)
}
```

Every number above is in `LedBar.json` beside this card.
