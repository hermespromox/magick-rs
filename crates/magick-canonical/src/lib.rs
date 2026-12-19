//! Frozen canonical comparison DTO shared between the harness and product crates.
//!
//! This crate is intentionally tiny and frozen: it contains only the
//! comparison DTO types and decode-limit constants, with `serde` as its sole
//! dependency. The differential harness re-exports these types under its
//! Phase 1 public API (`magick_harness::raster::*`, with
//! [`CanonicalColorspace`] aliased back to `Colorspace`) and keeps all decode
//! logic (`decode_to_raster`, PAM/PNM parsing) in the harness itself.
//!
//! The JSON representation is frozen:
//! `{"width":1,"height":1,"colorspace":"rgb","storage":{"type":"u8","samples":[1,2,3]}}`.

use serde::{Deserialize, Serialize};

/// Sample storage of a canonical raster. Floating samples are kept without
/// clamping so HDRI values outside `[0, 1]` remain comparable.
#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(tag = "type", content = "samples", rename_all = "snake_case")]
pub enum SampleStorage {
    U8(Vec<u8>),
    U16(Vec<u16>),
    F32(Vec<f32>),
}

/// Channel layout of a canonical raster.
///
/// Named `CanonicalColorspace` here to distinguish it from the product
/// crate's `magick_core::Colorspace` (which separates colours from alpha);
/// the harness re-exports it under its historical name `Colorspace`.
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum CanonicalColorspace {
    Gray,
    GrayAlpha,
    // Explicit renames: serde's `snake_case` would render `RGB` as `r_g_b`,
    // but the frozen canonical JSON uses `"rgb"`, `"rgba"`, `"cmyk"`,
    // `"cmyka"` (spec §5.1 and the Task 4 golden test).
    #[serde(rename = "rgb")]
    RGB,
    #[serde(rename = "rgba")]
    RGBA,
    #[serde(rename = "cmyk")]
    CMYK,
    #[serde(rename = "cmyka")]
    CMYKA,
    Unknown,
}

impl CanonicalColorspace {
    /// Number of interleaved channels per pixel.
    pub fn channels(self) -> u32 {
        match self {
            CanonicalColorspace::Gray => 1,
            CanonicalColorspace::GrayAlpha => 2,
            CanonicalColorspace::RGB => 3,
            CanonicalColorspace::RGBA => 4,
            CanonicalColorspace::CMYK => 4,
            CanonicalColorspace::CMYKA => 5,
            CanonicalColorspace::Unknown => 0,
        }
    }
}

/// Canonical decoded image.
#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub colorspace: CanonicalColorspace,
    pub storage: SampleStorage,
}

/// Shape-only view used to report divergences.
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
pub struct RasterShape {
    pub width: u32,
    pub height: u32,
    pub colorspace: CanonicalColorspace,
}

impl Raster {
    /// Number of interleaved channels for this raster's colorspace.
    pub fn channels(&self) -> u32 {
        self.colorspace.channels()
    }

    /// Width, height and colorspace of this raster.
    pub fn shape(&self) -> RasterShape {
        RasterShape {
            width: self.width,
            height: self.height,
            colorspace: self.colorspace,
        }
    }

    /// Build a raster from arbitrary bytes for fuzzing and smoke tests.
    ///
    /// Layout: byte 0 selects the storage (`0` → U8, `1` → U16 little-endian,
    /// `2` → F32 little-endian), byte 1 selects the colorspace, and the rest is
    /// interpreted as interleaved samples. Trailing bytes that do not form a
    /// whole sample or pixel are ignored, so the function never panics.
    pub fn from_fuzz_bytes(bytes: &[u8]) -> Raster {
        let selector = bytes.first().copied().unwrap_or(0);
        let colorspace = match bytes.get(1).copied().unwrap_or(0) % 7 {
            0 => CanonicalColorspace::Gray,
            1 => CanonicalColorspace::GrayAlpha,
            2 => CanonicalColorspace::RGB,
            3 => CanonicalColorspace::RGBA,
            4 => CanonicalColorspace::CMYK,
            5 => CanonicalColorspace::CMYKA,
            _ => CanonicalColorspace::Unknown,
        };
        let data = bytes.get(2..).unwrap_or(&[]);
        let storage = match selector % 3 {
            0 => SampleStorage::U8(data.to_vec()),
            1 => SampleStorage::U16(
                data.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect(),
            ),
            _ => SampleStorage::F32(
                data.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f32::from_le_bytes(*c))
                    .collect(),
            ),
        };
        let samples = match &storage {
            SampleStorage::U8(v) => v.len(),
            SampleStorage::U16(v) => v.len(),
            SampleStorage::F32(v) => v.len(),
        };
        let channels = colorspace.channels().max(1) as usize;
        let width = (samples / channels) as u32;
        Raster {
            width,
            height: 1,
            colorspace,
            storage,
        }
    }
}

/// Maximum width/height accepted when decoding untrusted image bytes.
///
/// The corpus and suites are far below this bound; it exists so a tiny
/// malformed header cannot make the decoder allocate tens of millions of
/// pixels (see the fuzz regression test in `harness/tests/raster.rs`).
pub const MAX_DECODE_DIMENSION: u32 = 16_384;
/// Maximum decoder allocation in bytes for a single decode.
pub const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;
