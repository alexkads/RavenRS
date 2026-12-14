# TrackMap

A race circuit made from the stretches of something that goes in steps: sectors colored as they are done, a marker where things are, a camera that can ride it, flags, pit lane, safety car, DRS, weather and a replay.

**Family:** Data · **Rust:** `ravenrs::prelude::TrackMap`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `sectors` | number 1–20 by 1 | `6` |  |
| `progress` | number 0–20 by 0.05 | `2.4` | In sectors: 2.4 is 40% of the third. |
| `closed` | on/off | `true` |  |
| `view` | Flat · Tilted | `Flat` |  |
| `camera` | Overview · Chase | `Overview` |  |
| `marker` | Dot · Car | `Dot` |  |
| `kerbs` | on/off | `false` |  |
| `flag` | None · Yellow · Checkered | `None` |  |
| `pit_lane` | on/off | `false` |  |
| `marker_in_pit` | on/off | `false` |  |
| `safety_car` | on/off | `false` |  |
| `ghost` | number -1–20 by 0.05 | `-1` | -1 shows no ghost. |
| `drs_zones` | on/off | `false` |  |
| `drs_active` | on/off | `false` |  |
| `weather` | Dry · Overcast · Rain | `Dry` |  |
| `celebrate` | on/off | `false` |  |
| `replay_minutes` | number -1–200 by 1 | `-1` | -1 shows the states as given. |
| `animated` | on/off | `true` |  |
| `height` | number 80–800 by 1 | `240` |  |

## Stories

- **Example**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`
- **3D circuit**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Car","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Tilted","weather":"Dry"}`
- **Chase camera**: 728 × 240 pt, settings `{"animated":true,"camera":"Chase","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Car","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Tilted","weather":"Overcast"}`
- **With kerbs**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":true,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`
- **6-sector circuit**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":3.5,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`
- **12-sector circuit**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":7.2,"replay_minutes":-1.0,"safety_car":false,"sectors":12.0,"view":"Flat","weather":"Dry"}`
- **Open route**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":false,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":2.6,"replay_minutes":-1.0,"safety_car":false,"sectors":5.0,"view":"Flat","weather":"Dry"}`
- **Reduced motion**: 728 × 240 pt, settings `{"animated":false,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`
- **Race day**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":true,"drs_zones":true,"flag":"Yellow","ghost":2.8,"height":240.0,"kerbs":false,"marker":"Car","marker_in_pit":false,"pit_lane":true,"progress":2.4,"replay_minutes":-1.0,"safety_car":true,"sectors":6.0,"view":"Tilted","weather":"Dry"}`
- **In the pit**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Car","marker_in_pit":true,"pit_lane":true,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`
- **Rain**: 753 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Tilted","weather":"Rain"}`
- **Celebration**: 756 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":true,"closed":true,"drs_active":false,"drs_zones":false,"flag":"Checkered","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":6.0,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`
- **Replay**: 728 × 240 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":17.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`
- **All flags**: 948 × 110 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`
- **Growing in a column**: 86 × 420 pt, settings `{"animated":true,"camera":"Overview","celebrate":false,"closed":true,"drs_active":false,"drs_zones":false,"flag":"None","ghost":-1.0,"height":240.0,"kerbs":false,"marker":"Dot","marker_in_pit":false,"pit_lane":false,"progress":2.4,"replay_minutes":-1.0,"safety_car":false,"sectors":6.0,"view":"Flat","weather":"Dry"}`

## Sizing

Fills the width of its parent: 288, 728, 1168 pt wide in parents of 320, 760, 1200 pt.

- **Rain**: Hugs its content: 753 × 240 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 313 pt.
- **Celebration**: Hugs its content: 756 × 240 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 317 pt.
- **All flags**: Hugs its content: 948 × 110 pt in a parent of 760 pt.
- **Growing in a column**: Hugs its content: 86 × 420 pt in a parent of 760 pt; in a parent that stretches its children, as a form column, it takes the whole width.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Example:

- **Hover** on "Session": border {color:ink@66,width:2.05} → {color:ink@35,width:2.05}, rect [501.63,30.65,31.96,31.96] → [498.48,27.5,38.25,38.25].
- **Focus** on "Session": fill bg-100 → bg-300; fill bg-100 → ink-muted@80; fill bg-100 → ink-muted@80; fill bg-100 → success@18.
- **Pressed** on "Session": border {color:ink@66,width:2.05} → {color:ink@35,width:2.05}, rect [501.63,30.65,31.96,31.96] → [498.48,27.5,38.25,38.25].

## Behavior

- **Events**: `on_flag`, `on_sector_closed`, `on_segment_click`, `on_segment_hover`.
- **Keys** its first control handles once focused: `ArrowDown`, `ArrowUp`, `ArrowLeft`, `ArrowRight`, `Enter`, `Space`, `Escape`, `Home`, `End`.
- **Accessibility**: role `ProgressIndicator` "Session".
- **Focus order** (Tab): ProgressIndicator "Session".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Example | ProgressIndicator "Session" | 728.0 × 240.0 | — | — | — | — | — | — |
| Chase camera | ProgressIndicator "Session" | 728.0 × 240.0 | 0.0 | bg-000@16 | — | — | — | — |
| Rain | ProgressIndicator "Session" | 728.0 × 240.0 | 0.0 | bg-000@26 | — | — | — | — |
| All flags | ProgressIndicator "Track" | 180.0 × 110.0 | — | — | — | — | — | — |
| Growing in a column | ProgressIndicator "Session" | 86.0 × 392.0 | — | — | — | — | — | — |
| Growing in a column | Label "2 of 6 sectors" | 86.0 × 16.0 | — | — | — | Inter 600 12.0px ink-muted | — | 0.0 |

## API

Builder methods: `animated`, `camera`, `celebrate`, `closed`, `drs_active`, `drs_zones`, `edge_lines`, `flag`, `ghost`, `grow`, `height`, `kerbs`, `label`, `marker`, `marker_color`, `marker_in_pit`, `marker_shape`, `minimap`, `new`, `on_flag`, `on_sector_closed`, `on_segment_click`, `on_segment_hover`, `perspective`, `pit_lane`, `racing_line`, `runoff`, `safety_car`, `sector_marks`, `start_line`, `time`, `weather`, `width`, `zoom`, `zoomable`.

## Example

```rust
fn track_map() -> impl View {
    TrackMap::new(vec![
        TrackSegment::new(12.0).label("Read").tone(Tone::Success).state(SegmentState::Done),
        TrackSegment::new(19.0).difficulty(0.8).label("Build").tone(Tone::Warning).state(SegmentState::Done),
        TrackSegment::new(8.0).label("Test").tone(Tone::Accent).state(SegmentState::Current),
        TrackSegment::new(10.0).difficulty(0.4).label("Ship"),
    ])
    .marker(2, 0.4)
    .height(300.0)
    .label("Release")
}
```

Every number above is in `TrackMap.json` beside this card.
