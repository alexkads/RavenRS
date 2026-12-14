# CommandPalette

Searchable list of commands, opened with Cmd/Ctrl+K.

**Family:** Overlays · **Rust:** `ravenrs::prelude::CommandPalette`

## Settings

| Setting | Control | Default | What it does |
|---|---|---|---|
| `placeholder` | text | `` | Empty leaves it as the component has it. |
| `open` | on/off | `false` | How the example starts. |
| `key_hints` | on/off | `true` | The strip with the keys at the bottom. |
| `width` | number 280–960 by 20 | `560` |  |
| `more` | number 0–30 by 1 | `0` | More commands, in a group of their own. |

## Stories

- **Example**: 153 × 40 pt, settings `{"key_hints":true,"more":0.0,"open":false,"placeholder":"","width":560.0}`
- **Open**: 644 × 341 pt, settings `{"key_hints":true,"more":0.0,"open":true,"placeholder":"","width":560.0}`
- **Scrolls**: 644 × 885 pt, settings `{"key_hints":true,"more":30.0,"open":true,"placeholder":"","width":560.0}`
- **No key hints**: 644 × 305 pt, settings `{"key_hints":false,"more":0.0,"open":true,"placeholder":"","width":560.0}`

## Sizing

Hugs its content: 153 × 40 pt in a parent of 760 pt.

- **Open**: Hugs its content: 560 × 217 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 288 pt; its height follows the width, as its content wraps.
- **Scrolls**: Hugs its content: 560 × 761 pt in a parent of 760 pt; in a parent of 320 pt it narrows to 288 pt; its height follows the width, as its content wraps.

## Interaction

The pointer over the first control, the focus brought to it with Tab and the button held down on it, measured in Raven Dark on the story Example:

- **Hover** on "Open palette": fill accent → accent-hover.
- **Focus** on "Open palette": adds a rect (border 2.0 focus-ring).
- **Pressed** on "Open palette": fill accent → accent-pressed, rect [0.0,0.0,153.0,40.0] → [2.29,0.6,148.41,38.8].

## Behavior

- **Keys** its first control handles once focused: `Enter`, `Space`, `Escape`.
- **Accessibility**: role `Button` "Open palette".
- **Focus order** (Tab): Button "Open palette".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Example | Button "Open palette" | 153.0 × 40.0 | radius-md | accent | — | Inter 600 15.0px on-accent | command 16.0px on-accent | 18.0 |
| Open | Dialog "Command palette" | 560.0 × 217.0 | radius-lg | bg-200 | 1.0 border | Inter 400 15.0px ink-muted | search 16.0px ink-muted | space-6 |
| Open | TextInput "Command palette" | 536.0 × 40.0 | radius-md | bg-300 | 1.39 #506ad6 | Inter 400 15.0px ink-muted | search 16.0px ink-muted | space-3 |
| Open | ListBox | 560.0 × 116.0 | — | — | — | Inter 600 12.0px ink-muted | file-text 16.0px ink-muted | space-6 |
| Open | Label "PAGES" | 42.0 × 16.0 | — | — | — | Inter 600 12.0px ink-muted | — | 0.0 |
| Open | ListBoxOption "Go to reports" | 536.0 × 40.0 | radius-md | accent@16 | — | Inter 400 15.0px ink | file-text 16.0px ink-muted | space-3 |
| Open | ListBoxOption "Open settings" | 536.0 × 40.0 | radius-md | transparent | — | Inter 400 15.0px ink | settings 16.0px ink-muted | space-3 |
| Scrolls | Dialog "Command palette" | 560.0 × 761.0 | radius-lg | bg-200 | 1.0 border | Inter 400 15.0px ink-muted | search 16.0px ink-muted | space-6 |
| Scrolls | ListBox | 560.0 × 660.0 | — | — | — | Inter 600 12.0px ink-muted | file-text 16.0px ink-muted | space-6 |
| Scrolls | ListBoxOption "Open report 1" | 536.0 × 40.0 | radius-md | transparent | — | Inter 400 15.0px ink | — | space-3 |
| Scrolls | ListBoxOption "Open report 16" | 536.0 × 40.0 | — | — | — | — | — | — |
| No key hints | Dialog "Command palette" | 560.0 × 181.0 | radius-lg | bg-200 | 1.0 border | Inter 400 15.0px ink-muted | search 16.0px ink-muted | space-6 |

## API

Builder methods: `command`, `hotkey`, `key_hints`, `new`, `placeholder`, `width`.

## Example

```rust
fn command_palette() -> impl View {
    let open = State::new(false);
    let show = open.clone();
    VStack::new((
        Button::new("Open palette").icon(IconName::Command).on_click(move || show.set(true)),
        CommandPalette::new(open.binding())
            .command(Command::new("Go to reports", || {}).icon(IconName::FileText).group("Pages"))
            .command(Command::new("Open settings", || {}).icon(IconName::Settings).group("Pages")),
    ))
}
```

Every number above is in `CommandPalette.json` beside this card.
