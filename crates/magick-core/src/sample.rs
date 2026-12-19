//! Samples, storage formats, bit depth and centralised quantization.
//!
//! Every rounding/scaling operation of the model lives in [`quantize`]; the
//! rest of the crate and the product crates must go through these helpers
//! instead of scattering `as` casts or ad-hoc `round()` calls.

use core::fmt;

use crate::error::Error;

/// Physical container of a pixel sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SampleFormat {
    /// 8-bit unsigned integer.
    U8,
    /// 16-bit unsigned integer (Q16 semantics in Phase 2).
    U16,
    /// 32-bit floating point (HDRI, unclamped).
    F32,
}

impl SampleFormat {
    /// Number of bits per sample: `8`, `16` or `32`.
    pub const fn bits(self) -> u8 {
        match self {
            Self::U8 => 8,
            Self::U16 => 16,
            Self::F32 => 32,
        }
    }

    /// Size in bytes of one sample: `1`, `2` or `4`.
    pub const fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 => 2,
            Self::F32 => 4,
        }
    }

    /// Whether this is an HDRI (floating-point) storage format.
    pub const fn is_hdri(self) -> bool {
        matches!(self, Self::F32)
    }
}

impl fmt::Display for SampleFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::U8 => f.write_str("U8"),
            Self::U16 => f.write_str("U16"),
            Self::F32 => f.write_str("F32"),
        }
    }
}

/// Significant quantization bit depth, `1..=16`.
///
/// This is metadata (encoding depth, `identify %z`) and never determines the
/// physical storage size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Depth(u8);

impl Depth {
    /// 1-bit depth.
    pub const BITS_1: Depth = Depth(1);
    /// 2-bit depth.
    pub const BITS_2: Depth = Depth(2);
    /// 4-bit depth.
    pub const BITS_4: Depth = Depth(4);
    /// 8-bit depth.
    pub const BITS_8: Depth = Depth(8);
    /// 10-bit depth.
    pub const BITS_10: Depth = Depth(10);
    /// 12-bit depth.
    pub const BITS_12: Depth = Depth(12);
    /// 16-bit depth.
    pub const BITS_16: Depth = Depth(16);

    /// Builds a depth, rejecting values outside `1..=16`.
    pub fn new(bits: u8) -> Result<Self, Error> {
        if (1..=16).contains(&bits) {
            Ok(Self(bits))
        } else {
            Err(Error::InvalidDepth { bits })
        }
    }

    /// Number of significant bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Checks this depth is representable in `format`: `depth <= min(format.bits(), 16)`.
    pub fn validate_for(self, format: SampleFormat) -> Result<(), Error> {
        if u16::from(self.0) <= u16::from(format.bits().min(16)) {
            Ok(())
        } else {
            Err(Error::DepthExceedsFormat {
                depth: self.0,
                format,
            })
        }
    }
}

/// A single pixel sample backed by native integer/float types.
pub trait Sample: Copy + Send + Sync + 'static + PartialEq + core::fmt::Debug {
    /// Physical storage format of this sample type.
    const FORMAT: SampleFormat;

    /// Normalises a native sample to `[0, 1]` in `f64` (F32 cast is faithful).
    fn to_normalized(self) -> f64;

    /// Converts a normalised value to this sample type.
    ///
    /// Integer targets clamp and round half away from zero; F32 casts without
    /// clamping, preserving NaN, ±Inf, out-of-range values and `-0.0`.
    fn from_normalized_raw(v: f64) -> Self;

    /// Converts a normalised value to this sample type, bounded to `[0, 1]`
    /// for every target (NaN is preserved by F32, mapped to 0 by integers).
    fn from_normalized_clamped(v: f64) -> Self;
}

impl Sample for u8 {
    const FORMAT: SampleFormat = SampleFormat::U8;

    fn to_normalized(self) -> f64 {
        f64::from(self) / 255.0
    }

    fn from_normalized_raw(v: f64) -> Self {
        quantize::normalized_to_u8(v)
    }

    fn from_normalized_clamped(v: f64) -> Self {
        quantize::normalized_to_u8(v)
    }
}

impl Sample for u16 {
    const FORMAT: SampleFormat = SampleFormat::U16;

    fn to_normalized(self) -> f64 {
        f64::from(self) / 65535.0
    }

    fn from_normalized_raw(v: f64) -> Self {
        quantize::normalized_to_u16(v)
    }

    fn from_normalized_clamped(v: f64) -> Self {
        quantize::normalized_to_u16(v)
    }
}

impl Sample for f32 {
    const FORMAT: SampleFormat = SampleFormat::F32;

    fn to_normalized(self) -> f64 {
        f64::from(self)
    }

    fn from_normalized_raw(v: f64) -> Self {
        v as f32
    }

    fn from_normalized_clamped(v: f64) -> Self {
        if v.is_nan() {
            f32::NAN
        } else {
            v.clamp(0.0, 1.0) as f32
        }
    }
}

/// Centralised scaling and rounding.
///
/// This is the only module allowed to perform numeric quantisation casts.
pub mod quantize {
    use super::Depth;

    /// Rounds to the nearest integer, ties away from zero.
    ///
    /// Non-finite inputs (NaN, ±Inf) pass through unchanged.
    pub fn round_half_away(v: f64) -> f64 {
        v.round()
    }

    /// Exact 8-bit → 16-bit expansion: `v * 257` (`65535 / 255`).
    pub fn u8_to_u16(v: u8) -> u16 {
        u16::from(v) * 257
    }

    /// ImageMagick Q16 `ScaleQuantumToChar`.
    ///
    /// `x = q + 128; ((x) - ((x) >> 8)) >> 8`, which equals
    /// `floor((q + 128) / 257)` for every `q ∈ [0, 65535]`.
    pub fn scale_quantum_to_char(q: u16) -> u8 {
        let x = u32::from(q) + 128;
        let scaled = (x - (x >> 8)) >> 8;
        scaled as u8
    }

    /// Alias of [`scale_quantum_to_char`] under the generic conversion name.
    pub fn u16_to_u8(v: u16) -> u8 {
        scale_quantum_to_char(v)
    }

    /// Normalised `f64` → U16: NaN → 0, clamp `[0, 1]`, round half away.
    pub fn normalized_to_u16(x: f64) -> u16 {
        if x.is_nan() || x <= 0.0 {
            return 0;
        }
        if x >= 1.0 {
            return 65_535;
        }
        round_half_away(x * 65_535.0) as u16
    }

    /// Normalised `f64` → U8: NaN → 0, clamp `[0, 1]`, round half away.
    pub fn normalized_to_u8(x: f64) -> u8 {
        if x.is_nan() || x <= 0.0 {
            return 0;
        }
        if x >= 1.0 {
            return 255;
        }
        round_half_away(x * 255.0) as u8
    }

    /// Maps an integer sample of `depth` bits to the `[0, 1]` normalised range:
    /// `v / ((1 << d) - 1)`.
    pub fn depth_to_normalized(v: u32, depth: Depth) -> f64 {
        let max = (1u64 << u32::from(depth.bits())) - 1;
        f64::from(v) / max as f64
    }

    /// Maps a normalised value to an integer of `depth` bits.
    ///
    /// NaN → 0; values are clamped to `[0, (1 << d) - 1]`; ties round away
    /// from zero via [`round_half_away`].
    pub fn normalized_to_depth(x: f64, depth: Depth) -> u32 {
        let max = (1u64 << u32::from(depth.bits())) - 1;
        if x.is_nan() || x <= 0.0 {
            return 0;
        }
        let scaled = round_half_away(x * max as f64);
        if scaled >= max as f64 {
            max as u32
        } else {
            scaled as u32
        }
    }
}

/// Parses a `-depth` option value: integer in `1..=16`.
pub fn parse_depth(value: &str) -> Result<Depth, Error> {
    let invalid = || Error::InvalidOptionValue {
        option: "depth",
        value: value.to_string(),
    };
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let bits: u8 = value.parse().map_err(|_| invalid())?;
    Depth::new(bits).map_err(|_| invalid())
}

/// Parses a `-quality` option value: integer in `1..=100`.
pub fn parse_quality(value: &str) -> Result<u8, Error> {
    let invalid = || Error::InvalidOptionValue {
        option: "quality",
        value: value.to_string(),
    };
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let quality: u16 = value.parse().map_err(|_| invalid())?;
    if (1..=100).contains(&quality) {
        Ok(quality as u8)
    } else {
        Err(invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_format_properties() {
        assert_eq!(SampleFormat::U8.bits(), 8);
        assert_eq!(SampleFormat::U8.bytes(), 1);
        assert!(!SampleFormat::U8.is_hdri());
        assert_eq!(SampleFormat::U16.bits(), 16);
        assert_eq!(SampleFormat::U16.bytes(), 2);
        assert!(!SampleFormat::U16.is_hdri());
        assert_eq!(SampleFormat::F32.bits(), 32);
        assert_eq!(SampleFormat::F32.bytes(), 4);
        assert!(SampleFormat::F32.is_hdri());
        assert_eq!(SampleFormat::U8.to_string(), "U8");
    }

    #[test]
    fn depth_validation() {
        assert_eq!(Depth::BITS_1.bits(), 1);
        assert_eq!(Depth::BITS_2.bits(), 2);
        assert_eq!(Depth::BITS_4.bits(), 4);
        assert_eq!(Depth::BITS_8.bits(), 8);
        assert_eq!(Depth::BITS_10.bits(), 10);
        assert_eq!(Depth::BITS_12.bits(), 12);
        assert_eq!(Depth::BITS_16.bits(), 16);
        for bits in 1..=16u8 {
            assert_eq!(Depth::new(bits).unwrap().bits(), bits);
        }
        assert!(matches!(
            Depth::new(0).unwrap_err(),
            Error::InvalidDepth { bits: 0 }
        ));
        assert!(matches!(
            Depth::new(17).unwrap_err(),
            Error::InvalidDepth { bits: 17 }
        ));
        assert!(matches!(
            Depth::new(255).unwrap_err(),
            Error::InvalidDepth { bits: 255 }
        ));

        Depth::BITS_1.validate_for(SampleFormat::U8).unwrap();
        Depth::BITS_8.validate_for(SampleFormat::U8).unwrap();
        Depth::BITS_8.validate_for(SampleFormat::U16).unwrap();
        Depth::BITS_16.validate_for(SampleFormat::U16).unwrap();
        Depth::BITS_16.validate_for(SampleFormat::F32).unwrap();
        assert!(matches!(
            Depth::BITS_16.validate_for(SampleFormat::U8).unwrap_err(),
            Error::DepthExceedsFormat {
                depth: 16,
                format: SampleFormat::U8
            }
        ));
        assert!(matches!(
            Depth::BITS_12.validate_for(SampleFormat::U8).unwrap_err(),
            Error::DepthExceedsFormat {
                depth: 12,
                format: SampleFormat::U8
            }
        ));
    }

    #[test]
    fn round_half_away_semantics() {
        assert_eq!(quantize::round_half_away(0.5), 1.0);
        assert_eq!(quantize::round_half_away(-0.5), -1.0);
        assert_eq!(quantize::round_half_away(1.5), 2.0);
        assert_eq!(quantize::round_half_away(2.5), 3.0);
        assert_eq!(quantize::round_half_away(-2.5), -3.0);
        assert_eq!(quantize::round_half_away(127.5), 128.0);
        assert_eq!(quantize::round_half_away(0.49999999999999994), 0.0);
        assert!(quantize::round_half_away(f64::NAN).is_nan());
        assert_eq!(quantize::round_half_away(f64::INFINITY), f64::INFINITY);
        assert_eq!(
            quantize::round_half_away(f64::NEG_INFINITY),
            f64::NEG_INFINITY
        );
    }

    #[test]
    fn u8_u16_scaling_is_exact() {
        assert_eq!(quantize::u8_to_u16(0), 0);
        assert_eq!(quantize::u8_to_u16(128), 32_896);
        assert_eq!(quantize::u8_to_u16(255), 65_535);
        for v in 0..=255u8 {
            assert_eq!(quantize::u8_to_u16(v), u16::from(v) * 257);
            assert_eq!(quantize::u16_to_u8(quantize::u8_to_u16(v)), v);
        }
    }

    #[test]
    fn u16_to_u8_matches_im_scale_quantum_to_char_for_all_values() {
        for q in 0..=u16::MAX {
            let expected_im = {
                let x = u32::from(q) + 128;
                ((x - (x >> 8)) >> 8) as u8
            };
            let expected_floor = ((u32::from(q) + 128) / 257) as u8;
            let expected_round = quantize::round_half_away(f64::from(q) * 255.0 / 65_535.0) as u8;
            let actual = quantize::scale_quantum_to_char(q);
            assert_eq!(actual, expected_im, "q={q}");
            assert_eq!(actual, expected_floor, "q={q}");
            assert_eq!(actual, expected_round, "q={q}");
            assert_eq!(quantize::u16_to_u8(q), actual, "q={q}");
        }
        assert_eq!(quantize::scale_quantum_to_char(0), 0);
        assert_eq!(quantize::scale_quantum_to_char(128), 0);
        assert_eq!(quantize::scale_quantum_to_char(129), 1);
        assert_eq!(quantize::scale_quantum_to_char(65_535), 255);
    }

    #[test]
    fn normalized_to_u8_literals_and_edges() {
        assert_eq!(quantize::normalized_to_u8(0.0), 0);
        assert_eq!(quantize::normalized_to_u8(0.5), 128);
        assert_eq!(quantize::normalized_to_u8(1.0), 255);
        assert_eq!(quantize::normalized_to_u8(f64::NAN), 0);
        assert_eq!(quantize::normalized_to_u8(2.0), 255);
        assert_eq!(quantize::normalized_to_u8(-1.0), 0);
        assert_eq!(quantize::normalized_to_u8(-0.0), 0);
        assert_eq!(quantize::normalized_to_u8(f64::INFINITY), 255);
        assert_eq!(quantize::normalized_to_u8(f64::NEG_INFINITY), 0);
        assert_eq!(quantize::normalized_to_u8(1.0 / 255.0), 1);
        assert_eq!(quantize::normalized_to_u8(0.5 / 255.0), 1);
    }

    #[test]
    fn normalized_to_u16_literals_and_edges() {
        assert_eq!(quantize::normalized_to_u16(0.0), 0);
        assert_eq!(quantize::normalized_to_u16(0.5), 32_768);
        assert_eq!(quantize::normalized_to_u16(1.0), 65_535);
        assert_eq!(quantize::normalized_to_u16(f64::NAN), 0);
        assert_eq!(quantize::normalized_to_u16(2.0), 65_535);
        assert_eq!(quantize::normalized_to_u16(-1.0), 0);
        assert_eq!(quantize::normalized_to_u16(f64::INFINITY), 65_535);
        assert_eq!(quantize::normalized_to_u16(f64::NEG_INFINITY), 0);
        assert_eq!(quantize::normalized_to_u16(1.0 / 65_535.0), 1);
    }

    #[test]
    fn sample_trait_u8_u16_conversions() {
        assert_eq!(<u8 as Sample>::FORMAT, SampleFormat::U8);
        assert_eq!(<u16 as Sample>::FORMAT, SampleFormat::U16);
        assert_eq!(<f32 as Sample>::FORMAT, SampleFormat::F32);
        assert_eq!(255u8.to_normalized(), 1.0);
        assert_eq!(0u8.to_normalized(), 0.0);
        assert_eq!(u8::from_normalized_raw(0.5), 128);
        assert_eq!(u8::from_normalized_clamped(2.5), 255);
        assert_eq!(u16::from_normalized_raw(0.5), 32_768);
        assert_eq!(u16::from_normalized_clamped(-3.0), 0);
    }

    #[test]
    fn sample_trait_f32_preserves_raw_values() {
        assert_eq!(<f32 as Sample>::to_normalized(2.5), 2.5);
        let raw = <f32 as Sample>::from_normalized_raw(2.5);
        assert_eq!(raw, 2.5);
        let raw = <f32 as Sample>::from_normalized_raw(-0.0);
        assert!(raw.is_sign_negative());
        assert_eq!(raw.to_bits(), (-0.0f32).to_bits());
        let raw = <f32 as Sample>::from_normalized_raw(f64::NAN);
        assert!(raw.is_nan());
        assert_eq!(
            <f32 as Sample>::from_normalized_raw(f64::INFINITY),
            f32::INFINITY
        );
        assert_eq!(
            <f32 as Sample>::from_normalized_raw(f64::NEG_INFINITY),
            f32::NEG_INFINITY
        );
        assert_eq!(<f32 as Sample>::from_normalized_raw(-5.5), -5.5);

        assert_eq!(<f32 as Sample>::from_normalized_clamped(2.5), 1.0);
        assert_eq!(<f32 as Sample>::from_normalized_clamped(-2.5), 0.0);
        assert_eq!(<f32 as Sample>::from_normalized_clamped(0.25), 0.25);
        assert!(<f32 as Sample>::from_normalized_clamped(f64::NAN).is_nan());
        assert_eq!(<f32 as Sample>::from_normalized_clamped(f64::INFINITY), 1.0);
        assert_eq!(
            <f32 as Sample>::from_normalized_clamped(f64::NEG_INFINITY),
            0.0
        );
        let clamped_zero = <f32 as Sample>::from_normalized_clamped(-0.0);
        assert!(clamped_zero.is_sign_negative());
    }

    #[test]
    fn depth_mapping() {
        assert_eq!(quantize::depth_to_normalized(0, Depth::BITS_8), 0.0);
        assert_eq!(quantize::depth_to_normalized(255, Depth::BITS_8), 1.0);
        assert_eq!(
            quantize::depth_to_normalized(128, Depth::BITS_8),
            128.0 / 255.0
        );
        assert_eq!(quantize::depth_to_normalized(1, Depth::BITS_1), 1.0);
        assert_eq!(quantize::depth_to_normalized(65_535, Depth::BITS_16), 1.0);
        assert_eq!(quantize::depth_to_normalized(1023, Depth::BITS_10), 1.0);

        assert_eq!(quantize::normalized_to_depth(0.0, Depth::BITS_8), 0);
        assert_eq!(quantize::normalized_to_depth(0.5, Depth::BITS_8), 128);
        assert_eq!(quantize::normalized_to_depth(1.0, Depth::BITS_8), 255);
        assert_eq!(quantize::normalized_to_depth(2.0, Depth::BITS_8), 255);
        assert_eq!(quantize::normalized_to_depth(-1.0, Depth::BITS_8), 0);
        assert_eq!(quantize::normalized_to_depth(f64::NAN, Depth::BITS_8), 0);
        assert_eq!(quantize::normalized_to_depth(0.5, Depth::BITS_1), 1);
        assert_eq!(quantize::normalized_to_depth(0.4, Depth::BITS_1), 0);
        assert_eq!(quantize::normalized_to_depth(1.0, Depth::BITS_16), 65_535);
        for bits in 1..=16u8 {
            let depth = Depth::new(bits).unwrap();
            let max = (1u64 << bits) - 1;
            for v in [0u32, 1, (max / 2) as u32, max as u32] {
                let norm = quantize::depth_to_normalized(v, depth);
                assert_eq!(
                    quantize::normalized_to_depth(norm, depth),
                    v,
                    "depth {bits} v {v}"
                );
            }
        }
    }

    #[test]
    fn parse_depth_values_and_errors() {
        assert_eq!(parse_depth("1").unwrap(), Depth::BITS_1);
        assert_eq!(parse_depth("8").unwrap(), Depth::BITS_8);
        assert_eq!(parse_depth("16").unwrap(), Depth::BITS_16);
        for bad in [
            "0", "17", "x", "", "-1", "+8", " 8", "8 ", "256", "abc", "8.0",
        ] {
            let err = parse_depth(bad).unwrap_err();
            assert!(
                matches!(&err, Error::InvalidOptionValue { option, value } if *option == "depth" && value == bad),
                "input {bad:?} -> {err:?}"
            );
        }
    }

    #[test]
    fn parse_quality_values_and_errors() {
        assert_eq!(parse_quality("1").unwrap(), 1);
        assert_eq!(parse_quality("80").unwrap(), 80);
        assert_eq!(parse_quality("100").unwrap(), 100);
        for bad in [
            "0", "101", "", "x", "-1", "+5", " 5", "5 ", "1000", "80.0", "255",
        ] {
            let err = parse_quality(bad).unwrap_err();
            assert!(
                matches!(&err, Error::InvalidOptionValue { option, value } if *option == "quality" && value == bad),
                "input {bad:?} -> {err:?}"
            );
        }
    }
}
