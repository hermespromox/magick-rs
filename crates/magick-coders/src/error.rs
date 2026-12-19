//! Error type for `magick-coders`.
//!
//! Variants are frozen by the Phase 2 plan (Task 5 / Task 7) so parallel
//! codec work merges cleanly: shared by PNG, PPM and JPEG coders.

use magick_core::Colorspace;

/// Errors produced by the coder crate (decode/encode/format detection).
#[derive(Debug)]
#[non_exhaustive]
pub enum CoderError {
    /// Input magic is unknown and the hint is absent/unknown.
    UnknownFormat {
        /// Optional format hint supplied by the caller.
        hint: Option<String>,
    },
    /// Requested/decode format is not supported by this coder build.
    UnsupportedFormat {
        /// Format name that was requested.
        format: String,
    },
    /// Input ended before the codec could finish decoding.
    Truncated {
        /// Format name (e.g. `"PNG"`, `"JPEG"`).
        format: &'static str,
    },
    /// Input was malformed / semantically invalid.
    InvalidData {
        /// Format name (e.g. `"PNG"`, `"JPEG"`).
        format: &'static str,
        /// Human-readable detail.
        detail: String,
    },
    /// Encoder/decoder cannot represent this colorspace.
    UnsupportedColorspace(Colorspace),
    /// A core limit (dimensions, allocation) was exceeded.
    Limit(magick_core::Error),
    /// Any other core error.
    Core(magick_core::Error),
}

impl std::fmt::Display for CoderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownFormat { hint: Some(hint) } => {
                write!(f, "unknown image format (hint: {hint})")
            }
            Self::UnknownFormat { hint: None } => write!(f, "unknown image format"),
            Self::UnsupportedFormat { format } => write!(f, "unsupported format: {format}"),
            Self::Truncated { format } => write!(f, "truncated {format} data"),
            Self::InvalidData { format, detail } => write!(f, "invalid {format} data: {detail}"),
            Self::UnsupportedColorspace(colorspace) => {
                write!(f, "unsupported colorspace: {colorspace}")
            }
            Self::Limit(error) => write!(f, "limit exceeded: {error}"),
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
