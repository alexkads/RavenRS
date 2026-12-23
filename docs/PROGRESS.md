# Progress

How work says where it is, and how a screen, a job, a terminal or a test listens. One trait, `Progress<T>`, in [`ravenrs-progress`](../crates/ravenrs-progress/README.md): the code that does the work never changes with who listens. The crate uses only the standard library, so an engine with no screen may depend on it as much as an app.

## Report

Long work takes a `&dyn Progress<T>` and tells it where it is:

```rust
use ravenrs_progress::{Count, Progress};

fn import(rows: &[Row], progress: &dyn Progress<Count>) {
    let total = rows.len() as u64;
    for (row, done) in rows.iter().zip(1..) {
        save(row);
        progress.report(Count::new(done, total));
    }
}
```

Reporting gives nothing back and never fails: a value nobody could take is lost, and the work goes on. Stopping the work is another matter, such as `JobContext::cancelled`.

| Value | Says | For |
|---|---|---|
| `Fraction` | how far, from 0 to 1, or that it cannot tell, and what it is doing | a bar, a job |
| `Count` | how many of how many | files, pages, bytes |
| any other type | what the work has to say | an engine with events of its own |

A `Fraction` is always between 0 and 1, and what is not a number is 0.

## Listen

A closure is a `Progress<T>` with nothing around it. Write the type of what it takes:

```rust
import(&rows, &|count: Count| println!("{} of {}", count.done, count.total));
```

The adapters stand between the work and who listens, and go inside each other:

| To | Use |
|---|---|
| ignore the values | `Silent` |
| tell two listeners | `Tee::new(first, second)` |
| turn bytes into what a bar shows | `Map::new(bar, turn)`, where `turn` makes a `Fraction` of a `Count` |
| make a piece of the work a piece of the bar | `Sub::new(bar, 0.3..0.6)` |
| not draw a bar ten thousand times a second | `Throttle::new(bar, Duration::from_millis(100))` |
| hear on another thread, such as the screen's | `Channel::new()`, which gives the channel to report to and the receiver |
| see in a test what the work said | `Recorder::new()`, and then `heard()` |

- **`Throttle`** lets the first value through at once, and then at most one in each interval. One that comes too soon is held, a newer one takes its place, and what is still held goes when the throttle is dropped: the last always arrives, on top of the others. Call `flush` before a part that goes long with nothing to say, or the bar keeps the words of the part before. It is for values where the newest says it all, not for events that each count.
- **The listener of a `Throttle`** is told one value at a time, in order. What comes meanwhile is held too, so no other thread waits for it, and it may report to the same throttle itself, as when "Cancel" on the bar makes the work say so at once. A listener that panicked is told nothing more.
- **`Channel`** never makes the work wait, so it has no limit: put a `Throttle` before it when values come by the thousand. A screen reads with `try_iter` and takes the last; `waking` calls what wakes it, such as `UiWaker::wake`. When the receiver is gone, the work goes on.
- **`Sub`** ends exactly where the next piece begins. A piece that cannot tell how far it got passes on only what it is doing.
- **A `&dyn Progress<T>`, a `Box<dyn Progress<T>>` and an `Arc` of any listener** implement the trait too, so an adapter goes around the one a function was given. It does not go around a plain `&Recorder<T>`: clone the recorder.

## In a browser

There are no threads there, and the standard library has no clock. Everything works but `Throttle::new`: `Throttle::with_clock` takes the page's clock.

```rust
let clock = || Duration::from_millis(ravenrs_core::clock::wall_ms() as u64);
let few = Throttle::with_clock(bar, Duration::from_millis(100), clock);
```

Read a `Channel` with `try_iter`: waiting for a value would stop the page.
