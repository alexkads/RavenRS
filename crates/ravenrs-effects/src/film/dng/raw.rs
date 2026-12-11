//! Bounded DNG raw layout and strip/tile decoding from the shared RAW library.

pub use crate::craft::raw::dng_lines::{MAX_SAMPLES, PHOTOMETRIC_CFA, PHOTOMETRIC_LINEAR_RAW, RawImage, RawLayout};
use crate::film::dng::tiff::{Ifd, Tiff};
use crate::film::dng::{Error, Result};

/// Unpack `w` × `h` × `spp` uncompressed samples of `bits` bits, as the shared decoder does.
pub fn unpack(bytes: &[u8], w: usize, h: usize, spp: usize, bits: u32, big_endian: bool) -> Result<Vec<u16>> {
    crate::craft::raw::dng_lines::unpack(bytes, w, h, spp, bits, big_endian).map_err(error)
}

pub(crate) fn error(e: crate::craft::raw::dng_lines::Error) -> Error {
    match e {
        crate::craft::raw::dng_lines::Error::NotTiff => Error::NotDng,
        crate::craft::raw::dng_lines::Error::Truncated => Error::Truncated,
        crate::craft::raw::dng_lines::Error::TooLarge => Error::TooLarge,
        crate::craft::raw::dng_lines::Error::Malformed(s) => Error::Malformed(s),
        crate::craft::raw::dng_lines::Error::Unsupported(s) => Error::Unsupported(s),
    }
}

/// Find the largest full-resolution raw IFD.
pub fn find_raw_ifd<'i>(t: &Tiff, ifds: &'i [Ifd]) -> Result<&'i Ifd> {
    crate::craft::raw::dng_lines::find_raw_ifd(&t.inner(), ifds).map_err(error)
}
/// Read and validate a raw IFD's layout.
pub fn layout(t: &Tiff, ifd: &Ifd) -> Result<RawLayout> {
    crate::craft::raw::dng_lines::layout(&t.inner(), ifd).map_err(error)
}
/// Decode the raw samples of an IFD.
pub fn read(t: &Tiff, ifd: &Ifd) -> Result<RawImage> {
    crate::craft::raw::dng_lines::read(&t.inner(), ifd).map_err(error)
}

#[cfg(any())]
mod tests {
    use super::*;

    #[cfg(any())]
    fn unpack_keeps_its_public_signature_and_errors() {
        assert_eq!(unpack(&[0x12, 0x34], 2, 1, 1, 8, true).unwrap(), [0x12, 0x34]);
        assert!(matches!(unpack(&[0x12], 1, 1, 1, 0, false), Err(Error::Malformed(_))));
    }
}
