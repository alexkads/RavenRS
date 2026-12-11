# Timeline

Blocks along time on named tracks: a video in seconds, or a session or a day in minutes, fitted to the width, with planned blocks, progress, shaded ranges and moments marked on a track.

**Family:** Forms · **Rust:** `ravenrs::prelude::Timeline`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `sample` | Video · Slideshow · Session · Work day | `Video` |  |
| `unit` | Seconds · Minutes · Millis | `Seconds` |  |
| `fit` | on/off | `false` | Fits from the start to the end in the width it gets. |
| `position_ms` | number -1–36000000 by 1 | `-1` | -1 takes the sample's own. |
| `heads_width` | number 0–448 by 1 | `112` |  |
| `pixels_per_second` | number 0–112 by 0.01 | `28` |  |
| `grid` | on/off | `false` |  |
| `striped` | on/off | `false` |  |
| `playhead` | on/off | `true` |  |
| `playhead_label` | on/off | `false` |  |

## Stories

- **Example**: 728 × 138 pt, settings `{"fit":false,"grid":false,"heads_width":112.0,"pixels_per_second":28.0,"playhead":true,"playhead_label":false,"position_ms":-1.0,"sample":"Video","striped":false,"unit":"Seconds"}`
- **Slideshow with clacks**: 728 × 132 pt, settings `{"fit":false,"grid":false,"heads_width":112.0,"pixels_per_second":28.0,"playhead":true,"playhead_label":false,"position_ms":-1.0,"sample":"Slideshow","striped":false,"unit":"Seconds"}`
- **Session of 1 h (fit)**: 728 × 206 pt, settings `{"fit":true,"grid":true,"heads_width":168.0,"pixels_per_second":28.0,"playhead":true,"playhead_label":true,"position_ms":-1.0,"sample":"Session","striped":false,"unit":"Minutes"}`
- **Work day (minutes)**: 728 × 128 pt, settings `{"fit":true,"grid":true,"heads_width":112.0,"pixels_per_second":28.0,"playhead":true,"playhead_label":false,"position_ms":-1.0,"sample":"Work day","striped":true,"unit":"Minutes"}`
- **Planned**: 728 × 206 pt, settings `{"fit":true,"grid":false,"heads_width":168.0,"pixels_per_second":28.0,"playhead":true,"playhead_label":false,"position_ms":-1.0,"sample":"Session","striped":false,"unit":"Minutes"}`
- **Audio in milliseconds**: 728 × 138 pt, settings `{"fit":false,"grid":false,"heads_width":112.0,"pixels_per_second":112.0,"playhead":true,"playhead_label":false,"position_ms":-1.0,"sample":"Video","striped":false,"unit":"Millis"}`

## Sizing

Fills the width of its parent: 288, 728, 1168 pt wide in parents of 320, 760, 1200 pt.

## Behavior

- **Events**: `on_edit`, `on_seek`, `on_select`.
- **Accessibility**: role `Group`.

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Example | Label "Notes" | 37.0 × 18.0 | — | — | — | Inter 400 13.0px ink | — | 0.0 |
| Example | Button "Callout" | 82.0 × 26.0 | radius-sm | ink-muted@34 | 2.0 focus-ring | Inter 600 12.0px ink | — | 10.0 |
| Example | Button "Zoom" | 110.0 × 26.0 | radius-sm | success@18 | 1.0 success | Inter 600 12.0px ink | — | 10.0 |
| Example | Button "Take 1" | 390.0 × 36.0 | radius-sm | #8196f92e | 1.0 mix(accent, focus-ring, 35) | Inter 600 12.0px ink | — | 10.0 |
| Example | Button "Chapter two" | 10.0 × 10.0 | radius-full | warning | — | — | — | — |
| Slideshow with clacks | Button "Music" | 558.0 × 26.0 | radius-sm | ink-muted@18 | 1.0 ink-muted | Inter 600 12.0px ink | — | 10.0 |
| Slideshow with clacks | Button "Clack · slide 2" | 10.0 × 20.0 | — | — | — | — | — | — |
| Session of 1 h (fit) | Button "4:00" | 32.0 × 22.0 | radius-sm | success@18 | 1.0 success | — | — | — |
| Session of 1 h (fit) | Button "19:00" | 160.0 × 22.0 | radius-sm | warning@18 | 1.0 warning | Inter 600 12.0px ink | — | 10.0 |
| Session of 1 h (fit) | Button "6:00" | 49.0 × 22.0 | radius-sm | success@18 | 1.0 success | Inter 600 12.0px ink | — | 10.0 |
| Session of 1 h (fit) | Button "18:03" | 152.0 × 22.0 | radius-sm | #8196f957 | 2.0 focus-ring | Inter 600 12.0px ink | — | 10.0 |
| Session of 1 h (fit) | Button "~9:40" | 74.0 × 22.0 | — | — | — | Inter 600 12.0px ink | — | 10.0 |
| Session of 1 h (fit) | Label "0:47" | 41.0 × 18.0 | radius-full | danger | — | Inter 400 13.0px ink-muted | — | space-8 |
| Work day (minutes) | Label "Lunch" | 76.0 × 3.0 | 0.0 | ink-muted@70 | — | — | — | — |
| Work day (minutes) | Button "Stand-up" | 36.0 × 26.0 | radius-sm | #8196f92e | 1.0 mix(accent, focus-ring, 35) | — | — | — |
| Work day (minutes) | Button "Review" | 74.0 × 26.0 | radius-sm | #8196f92e | 1.0 mix(accent, focus-ring, 35) | Inter 600 12.0px ink | — | 10.0 |
| Work day (minutes) | Button "Reports engine" | 150.0 × 26.0 | radius-sm | focus-ring@18 | 1.0 focus-ring | Inter 600 12.0px ink | — | 10.0 |
| Work day (minutes) | Button "Release notes" | 112.0 × 26.0 | — | — | — | Inter 600 12.0px ink | — | 10.0 |
| Work day (minutes) | Button "Tickets" | 30.0 × 26.0 | radius-sm | warning@18 | 1.0 warning | — | — | — |
| Audio in milliseconds | Button "Zoom" | 446.0 × 26.0 | radius-sm | success@18 | 1.0 success | — | — | — |

## API

Builder methods: `fit`, `grid`, `heads_width`, `markers`, `new`, `on_edit`, `on_seek`, `on_select`, `pixels_per_second`, `playhead`, `playhead_label`, `position_ms`, `ranges`, `striped`, `total_height`, `unit`, `until_ms`.

`TimelineEdit`: `Began`, `Moved`, `TrimmedEnd`, `TrimmedStart`.

## Example

```rust
fn timeline() -> impl View {
    Timeline::new(vec![
        TimelineTrack::new(
            "Notes",
            34.0,
            vec![TimelineItem::new(1, 2_000, 3_000, "Callout").selected(true).movable()],
        ),
        TimelineTrack::new(
            "Screen",
            34.0,
            vec![TimelineItem::new(2, 6_000, 4_000, "Zoom").tone(Tone::Success)],
        ),
        TimelineTrack::new(
            "Film",
            44.0,
            vec![TimelineItem::new(3, 0, 14_000, "Take 1").tone(Tone::Accent).trimmable()],
        ),
    ])
    .markers(vec![TimelineMarker { at_ms: 6_000, title: "Chapter two".to_owned() }])
    .position_ms(4_000)
}
```

Every number above is in `Timeline.json` beside this card.
