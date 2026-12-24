//! The trait, and what implements it with nothing around it: closures, and the pointers to a listener.

use std::sync::Arc;

/// Where the work says how it is going. The code that does it calls [`report`](Self::report) and goes
/// on; whoever listens decides what to do with each value.
///
/// A closure that takes the value is one already. Write the type of what it takes:
///
/// ```
/// use ravenrs_progress::Progress;
///
/// fn count_to(last: u32, progress: &dyn Progress<u32>) {
///     (1..=last).for_each(|now| progress.report(now));
/// }
///
/// count_to(3, &|now: u32| println!("{now}"));
/// ```
///
/// Take it as a `&dyn Progress<T>`: a closure, an adapter and what came from another function all fit.
/// An `Arc` of any listener, a `Box<dyn Progress<T>>` and a `&dyn Progress<T>` implement it too, so an
/// adapter can go around the one a function was given. A plain `&Recorder<T>` does not: clone the
/// recorder, or write `&recorder as &dyn Progress<T>`.
///
/// Any thread may tell it, so it is `Send` and `Sync`. An implementation returns soon, does not panic
/// and has nothing to say back: a value nobody could take is lost, and the work goes on.
pub trait Progress<T>: Send + Sync {
    /// Tells `value` to whoever listens.
    fn report(&self, value: T);
}

impl<T, F: Fn(T) + Send + Sync> Progress<T> for F {
    fn report(&self, value: T) {
        self(value);
    }
}

impl<T, P: Progress<T> + ?Sized> Progress<T> for Arc<P> {
    fn report(&self, value: T) {
        (**self).report(value);
    }
}

impl<T> Progress<T> for Box<dyn Progress<T> + '_> {
    fn report(&self, value: T) {
        (**self).report(value);
    }
}

impl<T> Progress<T> for &(dyn Progress<T> + '_) {
    fn report(&self, value: T) {
        (**self).report(value);
    }
}
