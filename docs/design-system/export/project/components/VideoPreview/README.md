# VideoPreview

Plays the frames the app makes, fitted to a dark stage, with play and pause, the position and the time; Space, the arrows, Home and End from the keyboard. Every frame goes to one texture, written over: measured on an Apple M2 Pro, about 3,000 frames of 640x360 a second (2,800 to 3,700 in two runs of `visual::video_preview_plays_on_one_texture`, frames already made), so the frame rate is set by whoever makes the frames.

**Family:** Media · **Rust:** `ravenrs::prelude::VideoPreview`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `sample` | Frames · Empty | `Frames` |  |
| `frame_rate` | number 1–120 by 1 | `24` |  |
| `height` | number 60–720 by 1 | `270` |  |
| `position_ms` | number 0–2000 by 1 | `500` | Where it is paused. |
| `looping` | on/off | `false` |  |
| `label` | text | `` | Empty leaves it as the component has it. |

## Stories

- **Example**: 728 × 310 pt, settings `{"frame_rate":24.0,"height":270.0,"label":"","looping":false,"position_ms":500.0,"sample":"Frames"}`
- **Sample: Empty**: 728 × 310 pt, settings `{"frame_rate":24.0,"height":270.0,"label":"","looping":false,"position_ms":500.0,"sample":"Empty"}`
- **Small stage**: 728 × 180 pt, settings `{"frame_rate":24.0,"height":140.0,"label":"","looping":false,"position_ms":1500.0,"sample":"Frames"}`

## Sizing

Fills the width of its parent: 288, 728, 1168 pt wide in parents of 320, 760, 1200 pt.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Example:

- **Hover**: "Video preview" does not change.
- **Focus** on "Video preview": adds a rect (border 2.0 focus-ring).
- **Pressed**: "Video preview" does not change.

## Behavior

- **Events**: `on_seek`.
- **Keys** its first control handles once focused: `ArrowLeft`, `ArrowRight`, `Space`, `Home`, `End`.
- **Accessibility**: role `Group` "Video preview".
- **Focus order** (Tab): Group "Video preview" → Button "Play" → Slider "Position".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Example | Image "Video preview: 0:00.50" | 728.0 × 270.0 | radius-md | bg-000 | — | — | — | — |
| Example | Button "Play" | 32.0 × 32.0 | radius-md | transparent | — | — | play 14.0px ink | 9.0 |
| Example | Slider "Position" | 572.0 × 24.0 | — | — | — | — | — | — |
| Sample: Empty | Image "Video preview: 0:00.00" | 728.0 × 270.0 | radius-md | bg-000 | — | Inter 600 17.0px ink | video 28.0px ink-muted | 292.0 |
| Sample: Empty | Heading "No frames to play" | 145.0 × 24.0 | — | — | — | Inter 600 17.0px ink | — | 0.0 |
| Sample: Empty | Button "Play" | 32.0 × 32.0 | radius-md | transparent | — | — | play 14.0px ink@45 | 9.0 |
| Small stage | Image "Video preview: 0:01.50" | 728.0 × 140.0 | radius-md | bg-000 | — | — | — | — |

## API

Builder methods: `empty`, `frame_rate`, `height`, `label`, `looping`, `new`, `on_seek`, `playing`, `position_ms`.

## Example

```rust
fn video_preview() -> impl View {
    // Two seconds the app makes frame by frame: the sky darkens and a bar grows.
    VideoPreview::new(2_000, |ms| {
        let t = ms as f32 / 2_000.0;
        ImageData::from_fn(160, 90, move |x, y| {
            if y > 78 && (x as f32) < 160.0 * t {
                Color::WHITE
            } else {
                Color::rgb(0.85 - 0.6 * t, 0.6 - 0.4 * t, 0.35 + 0.3 * t)
            }
        })
    })
    .frame_rate(24.0)
    .height(240.0)
}
```

Every number above is in `VideoPreview.json` beside this card.
