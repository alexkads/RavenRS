//! One way for work to say where it is, whoever listens: a bar on the screen, a job, a line in a
//! terminal, a test, or nobody.
//!
//! The code that does the work takes a [`Progress`] and reports; its caller chooses what becomes of
//! each value, and a closure is enough:
//!
//! ```
//! use ravenrs_progress::{Count, Progress};
//!
//! fn copy(files: &[&str], progress: &dyn Progress<Count>) {
//!     let total = files.len() as u64;
//!     for (file, done) in files.iter().zip(1..) {
//!         // `file` is copied here.
//!         progress.report(Count::new(done, total));
//!     }
//! }
//!
//! copy(&["a.txt", "b.txt"], &|count: Count| println!("{} of {}", count.done, count.total));
//! ```
//!
//! The adapters stand between the two, and go inside each other:
//!
//! - [`Silent`] for nobody, [`Tee`] for two listeners, [`Recorder`] for a test;
//! - [`Map`] turns each value into another, [`Sub`] makes a piece of the work a piece of the bar;
//! - [`Throttle`] lets through only so many values a second, and always the last;
//! - [`Channel`] delivers on another thread, such as the screen's.
//!
//! [`Fraction`] and [`Count`] are the values most work needs; any other type does as well. The crate
//! uses the standard library only and no other crate of RavenRS, so anything may depend on it.

mod adapt;
mod channel;
mod lock;
mod progress;
mod recorder;
mod throttle;
mod value;

pub use adapt::{Map, Silent, Sub, Tee};
pub use channel::Channel;
pub use progress::Progress;
pub use recorder::Recorder;
pub use throttle::Throttle;
pub use value::{Count, Fraction};
