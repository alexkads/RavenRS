//! What the work said, kept for a test.

use std::sync::{Arc, Mutex};

use crate::Progress;
use crate::lock::locked;

/// Keeps every value, in the order they came, for a test to look at. Its clones keep them together.
///
/// ```
/// use ravenrs_progress::{Count, Progress, Recorder};
///
/// fn copy(files: u64, progress: &dyn Progress<Count>) {
///     (1..=files).for_each(|done| progress.report(Count::new(done, files)));
/// }
///
/// let heard = Recorder::new();
/// copy(2, &heard);
/// assert_eq!(heard.heard(), [Count::new(1, 2), Count::new(2, 2)]);
/// ```
#[derive(Debug)]
pub struct Recorder<T> {
    values: Arc<Mutex<Vec<T>>>,
}

impl<T> Recorder<T> {
    /// A recorder with nothing in it.
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes what came so far, and leaves it empty.
    pub fn take(&self) -> Vec<T> {
        std::mem::take(&mut *locked(&self.values))
    }
}

impl<T: Clone> Recorder<T> {
    /// What came so far.
    pub fn heard(&self) -> Vec<T> {
        locked(&self.values).clone()
    }
}

impl<T: Send> Progress<T> for Recorder<T> {
    fn report(&self, value: T) {
        locked(&self.values).push(value);
    }
}

impl<T> Default for Recorder<T> {
    fn default() -> Self {
        Self { values: Arc::default() }
    }
}

impl<T> Clone for Recorder<T> {
    fn clone(&self) -> Self {
        Self { values: self.values.clone() }
    }
}
