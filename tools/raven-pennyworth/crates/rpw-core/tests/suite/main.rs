//! The core of Raven Pennyworth (#835, #836, #838, #839, #861): the register of plugins, external plugins over
//! JSON-RPC, the model of jobs and builds, the queue, and the life of a build around its steps.
#![allow(clippy::expect_used, clippy::print_stderr, reason = "tests fail loudly and say what they skip")]

mod agents;
mod api;
mod capacity;
mod common;
mod config;
mod external;
mod fleet;
mod lifecycle;
mod model;
mod panel;
mod pauses;
mod placing;
mod queue;
mod registry;
mod update;
mod yielding;
