# ParticleField

Thousands of points of light that form a shape, morph into another, flow along a path, show depth through a camera and answer the pointer with springs and a wake.

**Family:** Data · **Rust:** `ravenrs::prelude::ParticleField`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `from` | Cloud · Circle | `Cloud` |  |
| `shape` | Cloud · Text · Runner · Circle · Grid · Path · Racetrack · Terrain · Track on terrain · Sphere · Tesseract | `Text` |  |
| `progress` | number -1–1 by 0.01 | `1` | -1 lets the change run; 0 to 1 holds it there, as a scroll would. |
| `count` | number 0–20000 by 100 | `2000` |  |
| `height` | number 80–800 by 1 | `280` |  |
| `camera` | Flat · Orbit | `Flat` |  |
| `pitch` | number -1.5–1.5 by 0.01 | `0.55` |  |
| `spin` | number -0.5–0.5 by 0.005 | `0` |  |
| `colors` | Accent · Gradient · Height · Sectors · Palette | `Accent` |  |
| `bloom` | number 0–3 by 0.05 | `0.8` |  |
| `trail` | number 0–1 by 0.05 | `0` |  |
| `twinkle` | number 0–1 by 0.05 | `0` |  |
| `flow` | number -0.5–0.5 by 0.005 | `0` |  |
| `marker` | number -1–1 by 0.01 | `-1` | -1 shows no marker. |
| `drift` | number -0.5–0.5 by 0.005 | `0` |  |
| `scatter` | number 0–2 by 0.05 | `0` |  |
| `physics` | Lively · Gentle · Fluid · None | `Lively` |  |
| `label` | text | `` | Empty: decoration, hidden from screen readers. |

## Stories

- **Logo in particles**: 728 × 280 pt, settings `{"bloom":0.8,"camera":"Flat","colors":"Accent","count":1000.0,"drift":0.0,"flow":0.0,"from":"Cloud","height":280.0,"label":"RavenRS in points of light","marker":-1.0,"physics":"Lively","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Text","spin":0.0,"trail":0.0,"twinkle":0.0}`
- **Morph between two shapes**: 619 × 288 pt, settings `{"bloom":0.8,"camera":"Flat","colors":"Accent","count":2000.0,"drift":0.0,"flow":0.0,"from":"Circle","height":280.0,"label":"","marker":-1.0,"physics":"Lively","pitch":0.55,"progress":0.5,"scatter":0.0,"shape":"Grid","spin":0.0,"trail":0.0,"twinkle":0.0}`
- **Flow along a path with sectors**: 672 × 242 pt, settings `{"bloom":0.8,"camera":"Flat","colors":"Sectors","count":2000.0,"drift":0.0,"flow":0.04,"from":"Cloud","height":280.0,"label":"","marker":0.42,"physics":"Lively","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Path","spin":0.0,"trail":0.4,"twinkle":0.0}`
- **Dust**: 723 × 277 pt, settings `{"bloom":0.4,"camera":"Flat","colors":"Accent","count":400.0,"drift":0.02,"flow":0.0,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Gentle","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Cloud","spin":0.0,"trail":0.0,"twinkle":0.6}`
- **Race track**: 682 × 249 pt, settings `{"bloom":0.8,"camera":"Flat","colors":"Accent","count":2000.0,"drift":0.0,"flow":0.05,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Lively","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Racetrack","spin":0.0,"trail":0.3,"twinkle":0.0}`
- **Track on rolling ground**: 512 × 277 pt, settings `{"bloom":0.5,"camera":"Orbit","colors":"Height","count":9000.0,"drift":0.0,"flow":0.04,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Lively","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Track on terrain","spin":0.0,"trail":0.0,"twinkle":0.0}`
- **Tesseract**: 454 × 232 pt, settings `{"bloom":0.8,"camera":"Orbit","colors":"Gradient","count":4000.0,"drift":0.0,"flow":0.0,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Lively","pitch":0.3,"progress":1.0,"scatter":0.0,"shape":"Tesseract","spin":0.03,"trail":0.0,"twinkle":0.0}`
- **Runner sprite**: 496 × 274 pt, settings `{"bloom":1.0,"camera":"Flat","colors":"Accent","count":1200.0,"drift":0.0,"flow":0.0,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Lively","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Runner","spin":0.0,"trail":0.0,"twinkle":0.0}`
- **Sphere**: 493 × 271 pt, settings `{"bloom":0.8,"camera":"Orbit","colors":"Gradient","count":3000.0,"drift":0.0,"flow":0.0,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Lively","pitch":0.25,"progress":1.0,"scatter":0.0,"shape":"Sphere","spin":0.02,"trail":0.0,"twinkle":0.0}`
- **Rolling terrain**: 512 × 274 pt, settings `{"bloom":0.8,"camera":"Orbit","colors":"Height","count":6000.0,"drift":0.0,"flow":0.0,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Lively","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Terrain","spin":0.0,"trail":0.0,"twinkle":0.0}`
- **Ring in a palette**: 493 × 270 pt, settings `{"bloom":0.8,"camera":"Flat","colors":"Palette","count":2000.0,"drift":0.0,"flow":0.0,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"None","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Circle","spin":0.0,"trail":0.0,"twinkle":0.0}`
- **Fluid pointer**: 706 × 268 pt, settings `{"bloom":0.8,"camera":"Flat","colors":"Gradient","count":5000.0,"drift":0.0,"flow":0.0,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Fluid","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Grid","spin":0.0,"trail":0.5,"twinkle":0.0}`
- **Growing in a column**: 54 × 420 pt, settings `{"bloom":0.8,"camera":"Flat","colors":"Accent","count":2000.0,"drift":0.0,"flow":0.0,"from":"Cloud","height":280.0,"label":"","marker":-1.0,"physics":"Lively","pitch":0.55,"progress":1.0,"scatter":0.0,"shape":"Text","spin":0.0,"trail":0.0,"twinkle":0.0}`

## Sizing

Fills the width of its parent: 288, 728, 1168 pt wide in parents of 320, 760, 1200 pt.

- **Morph between two shapes**: Hugs its content: 619 × 288 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 295 pt.
- **Flow along a path with sectors**: Hugs its content: 672 × 242 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 264 pt.
- **Dust**: Hugs its content: 723 × 277 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 285 pt.
- **Race track**: Hugs its content: 682 × 249 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 268 pt.
- **Track on rolling ground**: Hugs its content: 512 × 277 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 292 pt.
- **Tesseract**: Hugs its content: 454 × 232 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 234 pt.
- **Runner sprite**: Hugs its content: 496 × 274 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 276 pt.
- **Sphere**: Hugs its content: 493 × 271 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 273 pt.
- **Rolling terrain**: Hugs its content: 512 × 274 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 292 pt.
- **Ring in a palette**: Hugs its content: 493 × 270 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 273 pt.
- **Fluid pointer**: Hugs its content: 706 × 268 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 279 pt.
- **Growing in a column**: Hugs its content: 54 × 420 pt in a parent of 760 pt; in a parent that stretches its children, as a form column, it takes the whole width.

## Behavior

- **Accessibility**: role `Image` "RavenRS in points of light".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Logo in particles | Image "RavenRS in points of light" | 728.0 × 280.0 | — | — | — | — | — | — |
| Growing in a column | Label "All quiet" | 51.0 × 16.0 | — | — | — | Inter 600 12.0px ink-muted | — | 0.0 |

## API

Builder methods: `bloom`, `camera`, `color`, `count`, `depth_of_field`, `drift`, `flow`, `fog`, `glow`, `gradient`, `grow`, `height`, `intensity`, `label`, `lane`, `marker`, `morph_progress`, `morph_to`, `new`, `padding`, `palette`, `physics`, `scatter`, `seed`, `segments`, `size`, `spread`, `stagger`, `swell`, `trail`, `twinkle`, `width`.

## Example

```rust
fn particle_field() -> impl View {
    ParticleField::new(ParticleShape::cloud())
        .morph_to(ParticleShape::text("RAVEN"), None)
        .count(2_000)
        .bloom(0.6)
        .height(260.0)
        .label("Points of light that form the word RAVEN")
}
```

Every number above is in `ParticleField.json` beside this card.
