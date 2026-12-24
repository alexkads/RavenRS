//! The tests of ravenrs-progress, in one binary. No test sleeps: a throttle has a clock moved by hand,
//! and what comes from another thread is waited for.

mod adapters;
mod channel;
mod throttle;
mod values;
