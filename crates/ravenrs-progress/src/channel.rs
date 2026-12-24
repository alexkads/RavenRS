//! Values that come out on another thread.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::Progress;

/// Delivers each value on the thread that holds the receiver, such as the screen's, in the order each
/// thread told them.
///
/// The work never waits for the listener, so the channel has no limit: put a
/// [`Throttle`](crate::Throttle) before it when the values come by the thousand. When the receiver is
/// gone the values are dropped, and the work goes on.
///
/// ```
/// use ravenrs_progress::{Channel, Progress};
///
/// let (progress, values) = Channel::new();
/// std::thread::spawn(move || (1..=3).for_each(|now: u32| progress.report(now)));
/// assert_eq!(values.iter().collect::<Vec<_>>(), [1, 2, 3]);
/// ```
///
/// A screen reads with `try_iter`, which does not wait, and takes the last.
pub struct Channel<T> {
    sender: Sender<T>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl<T> Channel<T> {
    /// The channel to report to, and where its values come out.
    pub fn new() -> (Self, Receiver<T>) {
        let (sender, receiver) = channel();
        (Self { sender, wake: None }, receiver)
    }

    /// Calls `wake` after each value, on the thread that told it: what a screen that sleeps until
    /// something changes needs to come and read.
    pub fn waking(mut self, wake: impl Fn() + Send + Sync + 'static) -> Self {
        self.wake = Some(Arc::new(wake));
        self
    }
}

impl<T: Send> Progress<T> for Channel<T> {
    fn report(&self, value: T) {
        // An error only says that nobody listens any more.
        if self.sender.send(value).is_ok()
            && let Some(wake) = &self.wake
        {
            wake();
        }
    }
}

impl<T> Clone for Channel<T> {
    fn clone(&self) -> Self {
        Self { sender: self.sender.clone(), wake: self.wake.clone() }
    }
}

impl<T> fmt::Debug for Channel<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Channel").field("wakes", &self.wake.is_some()).finish_non_exhaustive()
    }
}
