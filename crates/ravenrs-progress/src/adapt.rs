//! The adapters with nothing to remember: nobody, two listeners, another value, a piece of the bar.

use std::fmt;
use std::ops::Range;

use crate::value::unit;
use crate::{Fraction, Progress};

/// Drops every value: what the work is given when nobody listens.
///
/// ```
/// use ravenrs_progress::{Progress, Silent};
///
/// Silent.report("any value, of any type");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Silent;

impl<T> Progress<T> for Silent {
    fn report(&self, _: T) {}
}

/// Tells each value to two listeners, the first before the second.
///
/// ```
/// use ravenrs_progress::{Progress, Recorder, Tee};
///
/// let heard = Recorder::new();
/// let both = Tee::new(|now: u32| println!("{now}"), heard.clone());
/// both.report(7);
/// assert_eq!(heard.heard(), [7]);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Tee<A, B> {
    first: A,
    second: B,
}

impl<A, B> Tee<A, B> {
    /// Tells `first` and then `second`.
    pub fn new(first: A, second: B) -> Self {
        Self { first, second }
    }
}

impl<T: Clone, A: Progress<T>, B: Progress<T>> Progress<T> for Tee<A, B> {
    fn report(&self, value: T) {
        self.first.report(value.clone());
        self.second.report(value);
    }
}

/// Turns each value into another before it goes on, such as bytes into a [`Fraction`].
///
/// ```
/// use ravenrs_progress::{Fraction, Map, Progress, Recorder};
///
/// let bar = Recorder::new();
/// let bytes = Map::new(bar.clone(), |done: u64| Fraction::new(done as f32 / 2048.0, "model.bin"));
/// bytes.report(1024);
/// assert_eq!(bar.heard(), [Fraction::new(0.5, "model.bin")]);
/// ```
#[derive(Clone, Copy)]
pub struct Map<P, F> {
    inner: P,
    turn: F,
}

impl<P, F> Map<P, F> {
    /// Tells `inner` what `turn` makes of each value.
    pub fn new(inner: P, turn: F) -> Self {
        Self { inner, turn }
    }
}

impl<A, B, P: Progress<B>, F: Fn(A) -> B + Send + Sync> Progress<A> for Map<P, F> {
    fn report(&self, value: A) {
        self.inner.report((self.turn)(value));
    }
}

impl<P: fmt::Debug, F> fmt::Debug for Map<P, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Map").field("inner", &self.inner).finish_non_exhaustive()
    }
}

/// Makes a piece of the work a piece of the whole bar: its 0 to 1 becomes the part it was given.
///
/// ```
/// use ravenrs_progress::{Fraction, Progress, Recorder, Sub};
///
/// let bar = Recorder::new();
/// let reading = Sub::new(bar.clone(), 0.0..0.25);
/// let writing = Sub::new(bar.clone(), 0.25..1.0);
/// reading.report(Fraction::new(1.0, "reading"));
/// writing.report(Fraction::new(0.5, "writing"));
/// assert_eq!(bar.heard(), [Fraction::new(0.25, "reading"), Fraction::new(0.625, "writing")]);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Sub<P> {
    inner: P,
    start: f32,
    end: f32,
}

impl<P> Sub<P> {
    /// The `part` of `inner` that this piece fills. What is outside 0 to 1 is brought in, what is not a
    /// number is 0, and a part that ends before it starts stays where it starts.
    pub fn new(inner: P, part: Range<f32>) -> Self {
        let start = unit(part.start);
        Self { inner, start, end: unit(part.end).max(start) }
    }
}

impl<P: Progress<Fraction>> Progress<Fraction> for Sub<P> {
    fn report(&self, value: Fraction) {
        self.inner.report(value.within(self.start, self.end));
    }
}
