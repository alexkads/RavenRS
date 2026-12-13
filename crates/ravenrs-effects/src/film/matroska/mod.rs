//! Matroska (MKV) and WebM demuxer and muxer: a re-export of [`crate::craft::media::matroska`] from
//! craft-libs. Supported elements and limitations are in the craft-media README.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub use crate::craft::media::matroska::*;
