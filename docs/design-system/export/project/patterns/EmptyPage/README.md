# EmptyPage

A page with nothing yet: what will be here, how to start and a way to learn more.

**Family:** Patterns · **Rust:** `ravenrs::prelude::EmptyPage`

## Stories

- **Pattern**: 728 × 334 pt, settings `{}`

## Sizing

Fills the width of its parent: 308, 728, 1168 pt wide in parents of 320, 760, 1200 pt; in a parent of 320 pt it narrows to 308 pt; its height follows the width, as its content wraps.

## Behavior

- **Accessibility**: role `Heading` "Invoices".
- **Focus order** (Tab): Button "New invoice" → Button "New invoice" → Button "Learn more".

## Anatomy (Raven Dark, every story)

Measured from what RavenRS paints, in points. Colors are tokens; `token@N` is the token at N% opacity. Parts that measure the same are listed once, with the story they come from.

| Story | Part | Size | Radius | Fill | Border | Text | Icon | Left padding |
|---|---|---|---|---|---|---|---|---|
| Pattern | Heading "Invoices" | 89.0 × 28.0 | — | — | — | Inter 600 22.0px ink | — | 0.0 |
| Pattern | Button "New invoice" | 149.0 × 40.0 | radius-md | accent | — | Inter 600 15.0px on-accent | plus 16.0px on-accent | 18.0 |
| Pattern | Heading "No invoices yet" | 126.0 × 24.0 | — | — | — | Inter 600 17.0px ink | — | 0.0 |
| Pattern | Label "Invoices you send show up here, newest first." | 324.0 × 22.0 | — | — | — | Inter 400 15.0px ink-muted | — | 0.0 |
| Pattern | Button "New invoice" | 125.0 × 40.0 | radius-md | accent | — | Inter 600 15.0px on-accent | — | 18.0 |
| Pattern | Button "Learn more" | 119.0 × 40.0 | radius-md | transparent | — | Inter 600 15.0px ink | — | 18.0 |

Every number above is in `EmptyPage.json` beside this card.
