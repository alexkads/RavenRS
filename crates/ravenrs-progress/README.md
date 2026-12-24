# ravenrs-progress

How work reports its progress, for RavenRS apps, engines and tools: one trait, `Progress<T>`, so the same code moves a bar on the screen, writes to a terminal, feeds a test or is ignored, and never changes. It uses only the standard library and no other crate of RavenRS.

## What it does

| Piece | What it does |
|---|---|
| `Progress<T>` | The trait, with one method: `report(value)`. A closure that takes the value is one already, and so are a `&dyn Progress<T>`, a `Box<dyn Progress<T>>` and an `Arc` of any. |
| `Silent`, `Tee` | Nobody listens; two listen. |
| `Map`, `Sub` | Each value becomes another, as bytes become a `Fraction`; a piece of the work becomes a piece of the bar. |
| `Throttle` | At most one value in each interval, and always the last. |
| `Channel` | The values come out on the thread that holds the receiver, in order; the work never waits. |
| `Recorder` | Keeps every value, for a test. |
| `Fraction`, `Count` | The values most work needs: from 0 to 1 with what it is doing, and how many of how many. |

## Example

```rust
use std::time::Duration;
use ravenrs_progress::{Count, Fraction, Map, Progress, Throttle};

fn download(total: u64, progress: &dyn Progress<Count>) {
    for done in (0..=total).step_by(4096) {
        progress.report(Count::new(done, total));
    }
}

let bar = |now: Fraction| println!("{} {:?}", now.what(), now.done());
let bytes = Map::new(bar, |count: Count| Fraction::new(count.fraction(), "model.bin"));
download(1 << 20, &Throttle::new(bytes, Duration::from_millis(100)));
```

In a browser everything works but `Throttle::new`, whose clock the standard library cannot read there: `Throttle::with_clock` takes the page's. When to use each piece is in [docs/PROGRESS.md](https://github.com/alexkads/RavenRS/blob/master/docs/PROGRESS.md).
