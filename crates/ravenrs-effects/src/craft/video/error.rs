//! [`VideoError`], the error of the codec-agnostic layer ([`crate::craft::video::TrackDecoder`]).

use crate::craft::video::frame::FrameError;

/// Errors from the codec-agnostic layer.
///
/// Codec errors convert into it, so code mixing [`crate::craft::video::TrackDecoder`] with the codec modules can
/// use `?` throughout: a codec's "unsupported" stays [`VideoError::Unsupported`], anything else in
/// the input is [`VideoError::Malformed`]. The message starts with the codec's name.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum VideoError {
    /// The codec, or a feature of the stream, is valid but not supported (or its decoder is not
    /// in this build).
    #[error("unsupported video: {0}")]
    Unsupported(String),
    /// The input is corrupt or not what it claims to be.
    #[error("malformed video: {0}")]
    Malformed(String),
    /// A decoded picture did not convert into a [`crate::craft::video::frame::VideoFrame`].
    #[error(transparent)]
    Frame(#[from] FrameError),
}

impl From<crate::craft::video::h264::decode::Error> for VideoError {
    fn from(e: crate::craft::video::h264::decode::Error) -> Self {
        match e {
            crate::craft::video::h264::decode::Error::Unsupported(_) => VideoError::Unsupported(format!("H.264: {e}")),
            _ => VideoError::Malformed(format!("H.264: {e}")),
        }
    }
}

impl From<crate::craft::video::hevc::decode::Error> for VideoError {
    fn from(e: crate::craft::video::hevc::decode::Error) -> Self {
        match e {
            crate::craft::video::hevc::decode::Error::Unsupported(_) => VideoError::Unsupported(format!("HEVC: {e}")),
            _ => VideoError::Malformed(format!("HEVC: {e}")),
        }
    }
}

impl From<crate::craft::video::vp9::decode::Error> for VideoError {
    fn from(e: crate::craft::video::vp9::decode::Error) -> Self {
        match e {
            crate::craft::video::vp9::decode::Error::Unsupported(_) => VideoError::Unsupported(format!("VP9: {e}")),
            _ => VideoError::Malformed(format!("VP9: {e}")),
        }
    }
}

impl From<crate::craft::video::av1::decode::Error> for VideoError {
    fn from(e: crate::craft::video::av1::decode::Error) -> Self {
        match e {
            crate::craft::video::av1::decode::Error::Unsupported(_) => VideoError::Unsupported(format!("AV1: {e}")),
            _ => VideoError::Malformed(format!("AV1: {e}")),
        }
    }
}

impl From<crate::craft::video::mpeg2::Error> for VideoError {
    fn from(e: crate::craft::video::mpeg2::Error) -> Self {
        match e {
            crate::craft::video::mpeg2::Error::Unsupported(_) => VideoError::Unsupported(format!("MPEG-2: {e}")),
            crate::craft::video::mpeg2::Error::Invalid(_) => VideoError::Malformed(format!("MPEG-2: {e}")),
        }
    }
}

impl From<crate::craft::video::prores::Error> for VideoError {
    fn from(e: crate::craft::video::prores::Error) -> Self {
        match e {
            crate::craft::video::prores::Error::Unsupported(_) => VideoError::Unsupported(format!("ProRes: {e}")),
            _ => VideoError::Malformed(format!("ProRes: {e}")),
        }
    }
}

impl From<crate::craft::video::dnx::Error> for VideoError {
    fn from(e: crate::craft::video::dnx::Error) -> Self {
        match e {
            crate::craft::video::dnx::Error::UnknownCid(_) => VideoError::Unsupported(format!("DNx: {e}")),
            _ => VideoError::Malformed(format!("DNx: {e}")),
        }
    }
}

impl From<crate::craft::video::apv::Error> for VideoError {
    fn from(e: crate::craft::video::apv::Error) -> Self {
        VideoError::Malformed(format!("APV: {e}"))
    }
}

impl From<crate::craft::video::ffv1::Error> for VideoError {
    fn from(e: crate::craft::video::ffv1::Error) -> Self {
        match e {
            crate::craft::video::ffv1::Error::Unsupported(_) => VideoError::Unsupported(format!("FFV1: {e}")),
            _ => VideoError::Malformed(format!("FFV1: {e}")),
        }
    }
}

impl From<crate::craft::video::vp8::Error> for VideoError {
    fn from(e: crate::craft::video::vp8::Error) -> Self {
        VideoError::Malformed(format!("VP8: {e}"))
    }
}

#[cfg(any())]
impl From<crate::craft::video::mjpeg::Error> for VideoError {
    fn from(e: crate::craft::video::mjpeg::Error) -> Self {
        match e {
            crate::craft::video::mjpeg::Error::Unsupported(_) => VideoError::Unsupported(format!("Motion JPEG: {e}")),
            _ => VideoError::Malformed(format!("Motion JPEG: {e}")),
        }
    }
}
