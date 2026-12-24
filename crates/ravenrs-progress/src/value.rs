//! The values most work reports: how much of it is done, and how many of how many.

/// How far the work got, from 0 to 1, and what it is doing now: what a bar shows.
///
/// ```
/// use ravenrs_progress::Fraction;
///
/// assert_eq!(Fraction::new(1.5, "saving").done(), Some(1.0));
/// assert_eq!(Fraction::doing("connecting").done(), None);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fraction {
    done: Option<f32>,
    what: String,
}

impl Fraction {
    /// This far, doing `what`. What is outside 0 to 1 is brought in, and what is not a number is 0.
    pub fn new(done: f32, what: impl Into<String>) -> Self {
        Self { done: Some(unit(done)), what: what.into() }
    }

    /// Doing `what`, with no way to tell how far.
    pub fn doing(what: impl Into<String>) -> Self {
        Self { done: None, what: what.into() }
    }

    /// How far it got, from 0 to 1, or nothing when it cannot tell.
    pub fn done(&self) -> Option<f32> {
        self.done
    }

    /// What it is doing; empty when it does not say.
    pub fn what(&self) -> &str {
        &self.what
    }

    /// The same inside the part from `start` to `end`, which are in order and from 0 to 1.
    pub(crate) fn within(self, start: f32, end: f32) -> Self {
        // Weighed from both ends, 0 gives `start` and 1 gives `end` with no rounding, so a part ends
        // exactly where the next begins.
        let done = self.done.map(|done| (start * (1.0 - done) + end * done).clamp(start, end));
        Self { done, ..self }
    }
}

/// `value` between 0 and 1, and 0 when it is not a number.
pub(crate) fn unit(value: f32) -> f32 {
    if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) }
}

/// How many of how many: files, pages, bytes.
///
/// ```
/// use ravenrs_progress::Count;
///
/// assert_eq!(Count::new(3, 12).fraction(), 0.25);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    /// How many are done.
    pub done: u64,
    /// How many there are; 0 while it is not known.
    pub total: u64,
}

impl Count {
    /// `done` of `total`.
    pub fn new(done: u64, total: u64) -> Self {
        Self { done, total }
    }

    /// How far that is, from 0 to 1; 0 while the total is not known.
    pub fn fraction(self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        // More than the total is still only all of it.
        unit((self.done as f64 / self.total as f64) as f32)
    }
}
