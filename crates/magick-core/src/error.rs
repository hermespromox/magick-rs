//! Error type shared by every `magick-core` module and by the product crates.
//!
//! A single [`Error`] enum (`Display` + `std::error::Error`) is exposed; no
//! `anyhow` in the public API. `magick-coders`/`magick-ops` wrap it in their
//! own error types and the CLI maps it to verbatim ImageMagick messages.

use std::path::PathBuf;

use crate::colorspace::Colorspace;
use crate::geometry::{PixelGeometry, Region};
use crate::sample::SampleFormat;

/// Crate-wide result alias.
pub type Result<T> = std::result::Result<T, Error>;

/// Error enum for the whole `magick-core` model (spec §4.8).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("invalid dimensions {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("dimension limit exceeded: {width}x{height} (max {max_width}x{max_height})")]
    DimensionLimitExceeded {
        width: u32,
        height: u32,
        max_width: u32,
        max_height: u32,
    },
    #[error(
        "allocation limit exceeded: required {required_bytes} bytes, limit {limit_bytes} bytes"
    )]
    AllocationLimitExceeded {
        required_bytes: u64,
        limit_bytes: u64,
    },
    #[error("invalid depth {bits} (valid range 1..=16)")]
    InvalidDepth { bits: u8 },
    #[error("depth {depth} exceeds sample format {format}")]
    DepthExceedsFormat { depth: u8, format: SampleFormat },
    #[error("invalid channel map: {reason}")]
    InvalidChannelMap { reason: String },
    #[error("channel layout mismatch: expected {expected} channels, got {actual}")]
    ChannelLayoutMismatch { expected: usize, actual: usize },
    #[error("unsupported colorspace: {0}")]
    UnsupportedColorspace(Colorspace),
    #[error("colorspace conversion {from} -> {to}: {reason}")]
    ColorspaceConversion {
        from: Colorspace,
        to: Colorspace,
        reason: &'static str,
    },
    #[error("region {region} out of bounds for {geometry}")]
    RegionOutOfBounds {
        region: Region,
        geometry: PixelGeometry,
    },
    #[error("sample format mismatch: expected {expected}, got {actual}")]
    SampleFormatMismatch {
        expected: SampleFormat,
        actual: SampleFormat,
    },
    #[error("alpha channel missing")]
    AlphaChannelMissing,
    #[error("alpha channel present")]
    AlphaChannelPresent,
    #[error("alpha trait not representable for this channel layout")]
    AlphaNotRepresentable,
    #[error("invalid profile name: {0}")]
    InvalidProfileName(String),
    #[error("image too large for canonical projection: requires {required} bytes")]
    ImageTooLargeForCanonical { required: u64 },
    #[error("cache I/O error: {source}")]
    CacheIo {
        path: Option<PathBuf>,
        source: std::io::Error,
    },
    #[error("sequence is empty")]
    SequenceEmpty,
    #[error("image is empty")]
    EmptyImage,
    #[error("validation failed on {field}: {reason}")]
    Validation { field: &'static str, reason: String },
    #[error("invalid value for option {option}: {value:?}")]
    InvalidOptionValue { option: &'static str, value: String },
    #[error("unsupported layout")]
    UnsupportedLayout,
    #[error("unsupported operation: {0}")]
    UnsupportedOperation(&'static str),
}
