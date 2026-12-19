//! Codec boundary error type (spec §6).
//!
//! `CoderError` classifies failures at the codec boundary. Its `Display`
//! output is neutral diagnostic text; the CLI maps variants to verbatim
//! ImageMagick messages, so no ImageMagick error string is baked in here.

use core::fmt;

use magick_core::Colorspace;

/// Errors produced by `magick-coders`.
#[derive(Debug)]
#[non_exhaustive]
pub enum CoderError {
    /// Input magic is unknown and no hint (or an unknown hint) was provided.
    UnknownFormat {
        /// Caller-provided format hint, if any.
        hint: Option<String>,
    },
    /// A format name is not supported for encode/decode in this build.
    UnsupportedFormat {
        /// Requested format name.
        format: String,
    },
    /// Input ended prematurely (unexpected EOF / insufficient data).
    Truncated {
        /// Format identifier (`"PNG"`, `"JPEG"`, `"PPM"`).
        format: &'static str,
    },
    /// Input is malformed (bad CRC, bad chunk layout, invalid header, …).
    InvalidData {
        /// Format identifier.
        format: &'static str,
        /// Human-readable diagnostic detail.
        detail: String,
    },
    /// Colorspace cannot be represented by the requested output format.
    UnsupportedColorspace(Colorspace),
    /// JPEG quality is outside the valid `1..=100` range.
    InvalidQuality {
        /// Rejected quality value (as provided by the caller).
        quality: u8,
    },
    /// A structural limit (dimensions or memory budget) was exceeded.
    Limit(magick_core::Error),
    /// Any other error coming from `magick-core`.
    Core(magick_core::Error),
}

impl fmt::Display for CoderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFormat { hint: Some(hint) } => {
                write!(f, "unknown image format (hint: {hint:?})")
            }
            Self::UnknownFormat { hint: None } => f.write_str("unknown image format"),
            Self::UnsupportedFormat { format } => {
                write!(f, "unsupported image format: {format}")
            }
            Self::Truncated { format } => write!(f, "{format}: truncated image data"),
            Self::InvalidData { format, detail } => {
                write!(f, "{format}: invalid image data: {detail}")
            }
            Self::UnsupportedColorspace(colorspace) => {
                write!(f, "unsupported colorspace: {colorspace}")
            }
            Self::InvalidQuality { quality } => {
                write!(f, "invalid JPEG quality: {quality} (expected 1..=100)")
            }
            Self::Limit(error) => write!(f, "image limit exceeded: {error}"),
            Self::Core(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for CoderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Limit(error) | Self::Core(error) => Some(error),
            _ => None,
        }
    }
}

impl From<magick_core::Error> for CoderError {
    fn from(error: magick_core::Error) -> Self {
        Self::Core(error)
    }
}
