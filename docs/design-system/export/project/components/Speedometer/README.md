# Speedometer

A dial with a scale, colored zones, a red line and a needle that springs to the value: a classic speedometer, a rev counter, an arc or a digital number.

**Family:** Data · **Rust:** `ravenrs::prelude::Speedometer`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `value` | number -20–20000 by 1 | `142` |  |
| `min` | number -1000–1000 by 1 | `0` |  |
| `max` | number 1–20000 by 1 | `240` |  |
| `major` | number 0–5000 by 1 | `0` | 0 picks a round step. |
| `unit` | text | `km/h` |  |
| `label` | text | `Speed` |  |
| `style` | Classic · Racing · Arc · Digital | `Classic` |  |
| `redline` | number -1–20000 by 1 | `-1` | -1 has no red line. |
| `peak` | number -1–20000 by 1 | `-1` | -1 keeps no peak. |
| `target` | number -1–20000 by 1 | `-1` | -1 marks no goal. |
| `zones` | None · Eco | `None` |  |
| `sweep` | number 30–360 by 1 | `240` |  |
| `size` | number 48–480 by 1 | `200` |  |
| `sweep_on_appear` | on/off | `false` |  |

## Stories

- **Classic**: 200 × 170 pt, settings `{"label":"Speed","major":0.0,"max":240.0,"min":0.0,"peak":-1.0,"redline":-1.0,"size":200.0,"style":"Classic","sweep":240.0,"sweep_on_appear":false,"target":-1.0,"unit":"km/h","value":142.0,"zones":"None"}`
- **Racing (rev counter)**: 200 × 164 pt, settings `{"label":"Revs","major":1000.0,"max":15000.0,"min":0.0,"peak":-1.0,"redline":12500.0,"size":200.0,"style":"Racing","sweep":240.0,"sweep_on_appear":false,"target":-1.0,"unit":"rpm","value":11200.0,"zones":"None"}`
- **Arc**: 200 × 164 pt, settings `{"label":"Context","major":0.0,"max":100.0,"min":0.0,"peak":-1.0,"redline":-1.0,"size":200.0,"style":"Arc","sweep":240.0,"sweep_on_appear":false,"target":-1.0,"unit":"%","value":64.0,"zones":"None"}`
- **Digital**: 200 × 164 pt, settings `{"label":"Session","major":0.0,"max":60.0,"min":0.0,"peak":-1.0,"redline":-1.0,"size":200.0,"style":"Digital","sweep":240.0,"sweep_on_appear":false,"target":-1.0,"unit":"min","value":38.0,"zones":"None"}`
- **With a red line**: 200 × 170 pt, settings `{"label":"Speed","major":0.0,"max":240.0,"min":0.0,"peak":-1.0,"redline":200.0,"size":200.0,"style":"Classic","sweep":240.0,"sweep_on_appear":false,"target":-1.0,"unit":"km/h","value":212.0,"zones":"None"}`
- **With a goal and a peak**: 200 × 170 pt, settings `{"label":"Speed","major":0.0,"max":240.0,"min":0.0,"peak":171.0,"redline":-1.0,"size":200.0,"style":"Classic","sweep":240.0,"sweep_on_appear":false,"target":120.0,"unit":"km/h","value":96.0,"zones":"None"}`
- **Custom zones**: 200 × 170 pt, settings `{"label":"Speed","major":0.0,"max":240.0,"min":0.0,"peak":-1.0,"redline":200.0,"size":200.0,"style":"Classic","sweep":240.0,"sweep_on_appear":false,"target":-1.0,"unit":"km/h","value":72.0,"zones":"Eco"}`
- **Sweep on start**: 200 × 170 pt, settings `{"label":"Speed","major":0.0,"max":240.0,"min":0.0,"peak":-1.0,"redline":-1.0,"size":200.0,"style":"Classic","sweep":240.0,"sweep_on_appear":true,"target":-1.0,"unit":"km/h","value":142.0,"zones":"None"}`

## Sizing

Hugs its content: 200 × 170 pt in a parent of 760 pt.

## Behavior

- **Accessibility**: role `ProgressIndicator` "Speed".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Classic | ProgressIndicator "Speed" | 200.0 × 164.0 | — | — | — | Inter 600 12.0px ink-muted | — | 37.0 |
| Racing (rev counter) | ProgressIndicator "Revs" | 200.0 × 164.0 | — | — | — | Inter 600 12.0px ink-muted | — | 46.0 |
| Arc | ProgressIndicator "Context" | 200.0 × 164.0 | — | — | — | Inter 600 22.0px ink | — | 86.0 |

## API

Builder methods: `color`, `format`, `label`, `new`, `peak`, `range`, `redline`, `size`, `start_angle`, `style`, `sweep`, `sweep_on_appear`, `target`, `ticks`, `unit`, `zones`.

`SpeedometerStyle`: `Arc`, `Classic`, `Digital`, `Racing`.

## Example

```rust
fn speedometer() -> impl View {
    Speedometer::new(142.0).range(0.0, 240.0).unit("km/h").redline(200.0).label("Speed").size(220.0)
}
```

Every number above is in `Speedometer.json` beside this card.
