//! Vorbis I: the pure-Rust [`decoder`] (feature `vorbis-decode`) and [`encoder`] (feature
//! `vorbis-encode`). `crate::craft::audio::decode` still reads Vorbis files through symphonia.

#[cfg(any())]
pub mod decoder;
#[cfg(any())]
pub mod encoder;
