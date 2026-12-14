//! Lossless JPEG (T.81 process 14) decoding for DNG, using the shared line-restart decoder.

pub use crate::craft::raw::ljpeg_lines::{Decoded, predict};
use crate::film::dng::{Error, Result};

/// Decode a lossless JPEG stream, capping the total number of samples.
pub fn decode(data: &[u8], max_samples: usize) -> Result<Decoded> {
    crate::craft::raw::ljpeg_lines::decode(data, max_samples).map_err(|e| match e {
        crate::craft::raw::ljpeg_lines::Error::Truncated => Error::Truncated,
        crate::craft::raw::ljpeg_lines::Error::TooLarge => Error::TooLarge,
        crate::craft::raw::ljpeg_lines::Error::Malformed(s) => Error::Malformed(s),
        crate::craft::raw::ljpeg_lines::Error::Unsupported(s) => Error::Unsupported(s),
    })
}
