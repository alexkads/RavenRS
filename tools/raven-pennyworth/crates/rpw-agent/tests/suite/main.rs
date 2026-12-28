//! The agent itself: a server answering HTTP in the test and `rpw-agent` as a program.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;
mod fleet;
mod launch;
mod leftovers;
mod limits;
mod orphans;
mod remote;
mod resume;
mod run;
mod yielding;
