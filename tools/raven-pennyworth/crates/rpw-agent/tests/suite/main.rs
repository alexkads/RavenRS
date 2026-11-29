//! The agent of verdade: a server answering HTTP in the test and `rpw-agent` as a program.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;
mod launch;
mod limits;
mod orphans;
mod remote;
mod resume;
mod run;
