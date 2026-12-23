//! Fewer values, and always the last.

use std::fmt;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use crate::Progress;
use crate::lock::locked;

/// Lets at most one value through in each interval, so a bar is not drawn ten thousand times a
/// second, and never loses the last.
///
/// The first value goes at once. One that comes too soon is held, and a newer one takes its place;
/// after the interval the next value goes, newer than the one held. What is still held goes with
/// [`flush`](Self::flush) and when the throttle is dropped, as the last bytes of a
/// [`BufWriter`](std::io::BufWriter) do. No thread does it, so nothing comes after the end of the
/// work, and it works in a browser.
///
/// The listener is told one value at a time, never an older one after a newer. What comes meanwhile,
/// from another thread or from the listener itself, is held like a value that came too soon, and
/// whoever told it goes on. A listener that panicked is told nothing more.
///
/// It is for values where the newest says it all, such as [`Fraction`](crate::Fraction) and
/// [`Count`](crate::Count), not for events that each count.
///
/// ```
/// use std::time::Duration;
/// use ravenrs_progress::{Progress, Recorder, Throttle};
///
/// let bar = Recorder::new();
/// let few = Throttle::new(bar.clone(), Duration::from_secs(60));
/// (1..=10_000).for_each(|now: u32| few.report(now));
/// drop(few);
/// assert_eq!(bar.heard(), [1, 10_000]);
/// ```
pub struct Throttle<T, P: Progress<T>> {
    inner: P,
    every: Duration,
    clock: Box<dyn Fn() -> Duration + Send + Sync>,
    gate: Mutex<Gate<T>>,
}

struct Gate<T> {
    /// When a value last went; nothing before the first.
    went: Option<Duration>,
    /// The newest value that has not gone.
    held: Option<T>,
    /// Whether the listener is being told a value. It stays so when the listener panics.
    telling: bool,
    /// Whether what is held goes right after that value, for a flush that came meanwhile.
    flushed: bool,
}

impl<T, P: Progress<T>> Throttle<T, P> {
    /// Tells `inner` at most one value every `every`. Not in a browser, whose clock the standard
    /// library cannot read: use [`with_clock`](Self::with_clock) there.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(inner: P, every: Duration) -> Self {
        let start = std::time::Instant::now();
        Self::with_clock(inner, every, move || start.elapsed())
    }

    /// The same by `clock`, which gives the time since a moment of its choice: a test moves it by hand,
    /// and a browser gives the page's.
    pub fn with_clock(
        inner: P,
        every: Duration,
        clock: impl Fn() -> Duration + Send + Sync + 'static,
    ) -> Self {
        let gate = Mutex::new(Gate { went: None, held: None, telling: false, flushed: false });
        Self { inner, every, clock: Box::new(clock), gate }
    }

    /// Tells the value held, if any, without waiting for the interval: before a part of the work that
    /// goes long with nothing to say. While another value is being told, it goes right after that one.
    pub fn flush(&self) {
        let mut gate = locked(&self.gate);
        if gate.telling {
            gate.flushed = gate.held.is_some();
        } else {
            self.tell(gate);
        }
    }

    /// Tells the listener what is held. The lock is free meanwhile, so whoever comes with another value
    /// leaves it there and goes on, and `telling` keeps the values one at a time and in order.
    fn tell<'a>(&'a self, mut gate: MutexGuard<'a, Gate<T>>) {
        while let Some(value) = gate.held.take() {
            gate.went = Some((self.clock)());
            gate.telling = true;
            drop(gate);
            self.inner.report(value);
            gate = locked(&self.gate);
            gate.telling = false;
            if !std::mem::take(&mut gate.flushed) {
                break;
            }
        }
    }
}

impl<T: Send, P: Progress<T>> Progress<T> for Throttle<T, P> {
    fn report(&self, value: T) {
        let mut gate = locked(&self.gate);
        // In the place of the one held, which is older.
        gate.held = Some(value);
        // A clock set back gives no time gone, and the value goes instead of waiting for it.
        let gone = gate.went.and_then(|went| (self.clock)().checked_sub(went));
        if !gate.telling && gone.is_none_or(|gone| gone >= self.every) {
            self.tell(gate);
        }
    }
}

impl<T, P: Progress<T>> Drop for Throttle<T, P> {
    fn drop(&mut self) {
        self.flush();
    }
}

impl<T, P: Progress<T> + fmt::Debug> fmt::Debug for Throttle<T, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Throttle")
            .field("inner", &self.inner)
            .field("every", &self.every)
            .finish_non_exhaustive()
    }
}
