//! Compatibility facade for the shared `craft-cfb` reader and writer.
//! AAF application mapping stays in `filmcraft-interchange`; all CFB format logic lives upstream.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub use crate::craft::cfb::*;

#[cfg(any())]
mod tests;
