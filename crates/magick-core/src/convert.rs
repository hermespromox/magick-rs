//! Minimal colourspace and alpha conversions (spec §4.9).
//!
//! The pivot space is normalised sRGB/RGB `0..=1`; no ICC profile handling
//! exists in Phase 2. All conversions go through the normalised [`Pixel`]
//! representation (P0 path): readable and exact for integer formats through
//! the centralised [`crate::sample::quantize`] helpers, while F32 values
//! (NaN, ±Inf, out-of-range, `-0.0`) stay unclamped.

use crate::cache::{Cache, Storage};
use crate::channel::{ChannelMap, PixelChannel};
use crate::colorspace::{AlphaTrait, Colorspace, PixelIntensityMethod};
use crate::error::Error;
use crate::image::Image;
use crate::pixel::Pixel;
use crate::sample::Sample;

/// Converts a normalised grey value to normalised RGB.
pub fn gray_to_rgb(g: f64) -> [f64; 3] {
    [g, g, g]
}

/// Converts a normalised CMYK quadruple to normalised RGB.
///
/// `cmyk_to_rgb(c, m, y, k) = [(1 - c)(1 - k), (1 - m)(1 - k), (1 - y)(1 - k)]`.
pub fn cmyk_to_rgb(c: f64, m: f64, y: f64, k: f64) -> [f64; 3] {
    [
        (1.0 - c) * (1.0 - k),
        (1.0 - m) * (1.0 - k),
        (1.0 - y) * (1.0 - k),
    ]
}

/// Converts normalised RGB to normalised CMYK.
///
/// `k = 1 - max(r, g, b)`; when `k == 1` (or `1 - k == 0`) then `c = m = y =
/// 0`, otherwise `x = (1 - v - k) / (1 - k)`. No ICC conversion.
pub fn rgb_to_cmyk(r: f64, g: f64, b: f64) -> [f64; 4] {
    let max = r.max(g).max(b);
    let k = 1.0 - max;
    let denom = 1.0 - k;
    if denom == 0.0 {
        return [0.0, 0.0, 0.0, k];
    }
    [
        (1.0 - r - k) / denom,
        (1.0 - g - k) / denom,
        (1.0 - b - k) / denom,
        k,
    ]
}

/// sRGB EOTF used by the linear luminance intensity methods.
///
/// Not differentially confirmed against ImageMagick (documented approximation
/// for Phase 2; explicit luma methods use IM coefficients directly).
fn srgb_decode(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Reduces normalised RGB to a single intensity/grey value.
///
/// Explicit methods are implemented; [`PixelIntensityMethod::Undefined`] maps
/// to the Rec.709 luma coefficients `0.212656, 0.715158, 0.072186`
/// **pending differential confirmation** (Task 16 recorded case). NaN in any
/// input propagates (NaN result).
pub fn rgb_to_gray(r: f64, g: f64, b: f64, method: PixelIntensityMethod) -> f64 {
    if r.is_nan() || g.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    // IM Rec.601 luma constants.
    const R601: f64 = 0.298_839;
    const G601: f64 = 0.586_811;
    const B601: f64 = 0.114_350;
    // Rec.709 luma constants (also used by Undefined pending confirmation).
    const R709: f64 = 0.212_656;
    const G709: f64 = 0.715_158;
    const B709: f64 = 0.072_186;
    match method {
        PixelIntensityMethod::Undefined | PixelIntensityMethod::Rec709Luma => {
            R709 * r + G709 * g + B709 * b
        }
        PixelIntensityMethod::Rec601Luma => R601 * r + G601 * g + B601 * b,
        PixelIntensityMethod::Average => (r + g + b) / 3.0,
        PixelIntensityMethod::Brightness => r.max(g).max(b),
        PixelIntensityMethod::Lightness => {
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            (max + min) / 2.0
        }
        PixelIntensityMethod::MS => (r * r + g * g + b * b) / 3.0,
        PixelIntensityMethod::RMS => ((r * r + g * g + b * b) / 3.0).sqrt(),
        PixelIntensityMethod::Rec601Luminance => {
            R601 * srgb_decode(r) + G601 * srgb_decode(g) + B601 * srgb_decode(b)
        }
        PixelIntensityMethod::Rec709Luminance => {
            R709 * srgb_decode(r) + G709 * srgb_decode(g) + B709 * srgb_decode(b)
        }
    }
}

/// Extension point for future profile-aware colour transforms (Phase 2 has no
/// ICC support; default conversions are free functions above).
pub trait ColorTransform {
    /// Transforms one normalised pixel to `target`.
    fn transform_pixel(
        &self,
        pixel: &Pixel,
        target: Colorspace,
        intensity: PixelIntensityMethod,
    ) -> Result<Pixel, Error>;
}

/// Colourspace family used by the Phase 2 linear conversions.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Gray,
    Rgb,
    Cmyk,
}

fn family(colorspace: Colorspace) -> Option<Family> {
    match colorspace {
        Colorspace::Gray | Colorspace::LinearGray => Some(Family::Gray),
        Colorspace::SRGB | Colorspace::RGB => Some(Family::Rgb),
        Colorspace::CMYK => Some(Family::Cmyk),
        _ => None,
    }
}

fn convert_pixel(
    pixel: &Pixel,
    source_family: Family,
    target_family: Family,
    target: Colorspace,
    intensity: PixelIntensityMethod,
) -> Pixel {
    let alpha = pixel.alpha;
    let mut out = Pixel {
        colorspace: target,
        alpha_trait: pixel.alpha_trait,
        red: 0.0,
        green: 0.0,
        blue: 0.0,
        black: 0.0,
        alpha,
        index: pixel.index,
    };
    match (source_family, target_family) {
        // Same family: distinction (SRGB/RGB, Gray/LinearGray) is metadata
        // only in Phase 2, values are copied untouched.
        (Family::Gray, Family::Gray) => {
            out.red = pixel.red;
        }
        (Family::Rgb, Family::Rgb) => {
            out.red = pixel.red;
            out.green = pixel.green;
            out.blue = pixel.blue;
        }
        (Family::Cmyk, Family::Cmyk) => {
            out.red = pixel.red;
            out.green = pixel.green;
            out.blue = pixel.blue;
            out.black = pixel.black;
        }
        (Family::Gray, Family::Rgb) => {
            let [r, g, b] = gray_to_rgb(pixel.red);
            out.red = r;
            out.green = g;
            out.blue = b;
        }
        (Family::Gray, Family::Cmyk) => {
            let [r, g, b] = gray_to_rgb(pixel.red);
            let [c, m, y, k] = rgb_to_cmyk(r, g, b);
            out.red = c;
            out.green = m;
            out.blue = y;
            out.black = k;
        }
        (Family::Rgb, Family::Gray) => {
            out.red = rgb_to_gray(pixel.red, pixel.green, pixel.blue, intensity);
        }
        (Family::Rgb, Family::Cmyk) => {
            let [c, m, y, k] = rgb_to_cmyk(pixel.red, pixel.green, pixel.blue);
            out.red = c;
            out.green = m;
            out.blue = y;
            out.black = k;
        }
        (Family::Cmyk, Family::Rgb) => {
            let [r, g, b] = cmyk_to_rgb(pixel.red, pixel.green, pixel.blue, pixel.black);
            out.red = r;
            out.green = g;
            out.blue = b;
        }
        (Family::Cmyk, Family::Gray) => {
            let [r, g, b] = cmyk_to_rgb(pixel.red, pixel.green, pixel.blue, pixel.black);
            out.red = rgb_to_gray(r, g, b, intensity);
        }
    }
    out
}

/// Transforms `image` to `target` colorspace in place.
///
/// Same-family changes (`SRGB <-> RGB`, `Gray <-> LinearGray`) only update the
/// colorspace metadata and leave every sample bit-identical (I11: F32 NaN/Inf
/// and `-0.0` are preserved). Cross-family conversions go through the
/// normalised [`Pixel`] path with the image's `intensity` method for
/// RGB→Gray. Metadata, page, delay and other header fields are preserved.
pub fn transform_colorspace(image: &mut Image, target: Colorspace) -> Result<(), Error> {
    let source = image.colorspace();
    if !target.is_supported_phase2() {
        return Err(Error::UnsupportedColorspace(target));
    }
    if !source.is_supported_phase2() {
        return Err(Error::UnsupportedColorspace(source));
    }
    if source == target {
        return Ok(());
    }
    if image.class() != crate::image::ImageClass::Direct {
        return Err(Error::UnsupportedLayout);
    }
    let alpha_trait = image.alpha_trait();
    let intensity = image.header().intensity;
    let new_map = ChannelMap::for_colorspace(target, alpha_trait)?;
    let (Some(source_family), Some(target_family)) = (family(source), family(target)) else {
        return Err(Error::UnsupportedColorspace(target));
    };
    if source_family == target_family {
        // Metadata-only change: update only the header layout and keep the
        // existing pixel storage untouched (no deep copy, bit-identical HDRI
        // special values preserved).
        let header = image.header_with_layout(target, alpha_trait)?;
        image.replace_header(header);
        return Ok(());
    }
    let storage = image.build_transformed_storage(&new_map, |pixel| {
        convert_pixel(&pixel, source_family, target_family, target, intensity)
    })?;
    let header = image.header_with_layout(target, alpha_trait)?;
    image.replace_layout(header, storage);
    Ok(())
}

/// Applies `c *= a` (associate) or `c /= a` (disassociate, `0` when `a == 0`)
/// to every colour channel of an image.
fn apply_alpha(image: &mut Image, associate: bool) -> Result<(), Error> {
    let map = image.channel_map();
    let channels = map.len();
    let alpha_offset = map
        .offset(PixelChannel::Alpha)
        .map(usize::from)
        .ok_or(Error::AlphaChannelMissing)?;
    let color_offsets: Vec<usize> = map
        .entries()
        .iter()
        .filter(|entry| {
            !matches!(
                entry.channel,
                PixelChannel::Alpha
                    | PixelChannel::Index
                    | PixelChannel::ReadMask
                    | PixelChannel::WriteMask
                    | PixelChannel::Meta(_)
            )
        })
        .map(|entry| usize::from(entry.offset))
        .collect();
    let geometry = image.pixels().geometry();
    let width = geometry.width as usize;
    let height = geometry.height;
    match image.pixels_mut() {
        Storage::U8(cache) => process_alpha_rows(
            cache,
            width,
            height,
            channels,
            alpha_offset,
            &color_offsets,
            associate,
        )?,
        Storage::U16(cache) => process_alpha_rows(
            cache,
            width,
            height,
            channels,
            alpha_offset,
            &color_offsets,
            associate,
        )?,
        Storage::F32(cache) => process_alpha_rows(
            cache,
            width,
            height,
            channels,
            alpha_offset,
            &color_offsets,
            associate,
        )?,
    }
    Ok(())
}

fn process_alpha_rows<S: Sample>(
    cache: &mut Cache<S>,
    width: usize,
    height: u32,
    channels: usize,
    alpha_offset: usize,
    color_offsets: &[usize],
    associate: bool,
) -> Result<(), Error> {
    let row_len = width * channels;
    let mut row = vec![S::from_normalized_raw(0.0); row_len];
    for y in 0..height {
        cache.read_row(y, &mut row)?;
        for x in 0..width {
            let base = x * channels;
            let alpha = row[base + alpha_offset].to_normalized();
            for &offset in color_offsets {
                let value = row[base + offset].to_normalized();
                let transformed = if associate {
                    value * alpha
                } else if alpha > 0.0 {
                    value / alpha
                } else {
                    0.0
                };
                row[base + offset] = S::from_normalized_raw(transformed);
            }
        }
        cache.write_row(y, &row)?;
    }
    Ok(())
}

/// Associates alpha: multiplies colour channels by the alpha channel.
///
/// Requires an alpha channel ([`Error::AlphaChannelMissing`] otherwise). F32
/// is unclamped (NaN/Inf propagate); integer formats round through
/// `quantize`.
pub fn associate_alpha(image: &mut Image) -> Result<(), Error> {
    match image.alpha_trait() {
        AlphaTrait::None => Err(Error::AlphaChannelMissing),
        AlphaTrait::Premultiplied => Ok(()),
        AlphaTrait::Straight => {
            apply_alpha(image, true)?;
            image.set_alpha_trait_internal(AlphaTrait::Premultiplied);
            Ok(())
        }
    }
}

/// Disassociates alpha: divides colour channels by alpha (`0` when `alpha <=
/// 0` or NaN).
///
/// Requires an alpha channel ([`Error::AlphaChannelMissing`] otherwise).
pub fn disassociate_alpha(image: &mut Image) -> Result<(), Error> {
    match image.alpha_trait() {
        AlphaTrait::None => Err(Error::AlphaChannelMissing),
        AlphaTrait::Straight => Ok(()),
        AlphaTrait::Premultiplied => {
            apply_alpha(image, false)?;
            image.set_alpha_trait_internal(AlphaTrait::Straight);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::{RowMut, RowRef};
    use crate::geometry::Geometry;
    use crate::limits::Limits;
    use crate::sample::{quantize, Depth, SampleFormat};

    fn img(w: u32, h: u32, cs: Colorspace, alpha: AlphaTrait, fmt: SampleFormat) -> Image {
        let depth = if fmt == SampleFormat::U8 {
            Depth::BITS_8
        } else {
            Depth::BITS_16
        };
        Image::new(
            Geometry::new(w, h).unwrap(),
            cs,
            alpha,
            fmt,
            depth,
            &Limits::default(),
        )
        .unwrap()
    }

    #[test]
    fn gray_rgb_helpers() {
        assert_eq!(gray_to_rgb(0.0), [0.0, 0.0, 0.0]);
        assert_eq!(gray_to_rgb(0.5), [0.5, 0.5, 0.5]);
        assert_eq!(gray_to_rgb(1.0), [1.0, 1.0, 1.0]);
        let nan = gray_to_rgb(f64::NAN);
        assert!(nan.iter().all(|v| v.is_nan()));
        let inf = gray_to_rgb(f64::INFINITY);
        assert_eq!(inf, [f64::INFINITY; 3]);
    }

    #[test]
    fn cmyk_rgb_known_vectors() {
        assert_eq!(cmyk_to_rgb(0.0, 0.0, 0.0, 0.0), [1.0, 1.0, 1.0]);
        assert_eq!(cmyk_to_rgb(0.0, 0.0, 0.0, 1.0), [0.0, 0.0, 0.0]);
        assert_eq!(cmyk_to_rgb(1.0, 0.0, 0.0, 0.0), [0.0, 1.0, 1.0]);
        assert_eq!(cmyk_to_rgb(0.0, 1.0, 0.0, 0.0), [1.0, 0.0, 1.0]);
        assert_eq!(cmyk_to_rgb(0.0, 0.0, 1.0, 0.0), [1.0, 1.0, 0.0]);
        let [r, g, b] = cmyk_to_rgb(0.5, 0.25, 0.0, 0.2);
        assert!((r - 0.4).abs() < 1e-12);
        assert!((g - 0.6).abs() < 1e-12);
        assert!((b - 0.8).abs() < 1e-12);
    }

    #[test]
    fn rgb_cmyk_roundtrip_and_edge_cases() {
        for &(r, g, b) in &[
            (0.0, 0.0, 0.0),
            (1.0, 1.0, 1.0),
            (1.0, 0.0, 0.0),
            (0.2, 0.4, 0.6),
            (0.1, 0.1, 0.1),
            (0.0, 0.5, 1.0),
        ] {
            let [c, m, y, k] = rgb_to_cmyk(r, g, b);
            let [r2, g2, b2] = cmyk_to_rgb(c, m, y, k);
            assert!((r2 - r).abs() < 1e-12, "r {r} -> {r2}");
            assert!((g2 - g).abs() < 1e-12, "g {g} -> {g2}");
            assert!((b2 - b).abs() < 1e-12, "b {b} -> {b2}");
        }
        // Black: k == 1 -> c = m = y = 0.
        assert_eq!(rgb_to_cmyk(0.0, 0.0, 0.0), [0.0, 0.0, 0.0, 1.0]);
        // White: k == 0.
        assert_eq!(rgb_to_cmyk(1.0, 1.0, 1.0), [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(rgb_to_cmyk(1.0, 0.0, 0.0), [0.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn intensity_methods_explicit() {
        let r = 0.25;
        let g = 0.5;
        let b = 0.75;
        assert!((rgb_to_gray(r, g, b, PixelIntensityMethod::Average) - 0.5).abs() < 1e-12);
        assert_eq!(rgb_to_gray(r, g, b, PixelIntensityMethod::Brightness), 0.75);
        assert!((rgb_to_gray(r, g, b, PixelIntensityMethod::Lightness) - 0.5).abs() < 1e-12);
        let ms = (0.25f64 * 0.25 + 0.5 * 0.5 + 0.75 * 0.75) / 3.0;
        assert!((rgb_to_gray(r, g, b, PixelIntensityMethod::MS) - ms).abs() < 1e-12);
        assert!((rgb_to_gray(r, g, b, PixelIntensityMethod::RMS) - ms.sqrt()).abs() < 1e-12);
        let luma601 = 0.298_839 * r + 0.586_811 * g + 0.114_350 * b;
        assert!((rgb_to_gray(r, g, b, PixelIntensityMethod::Rec601Luma) - luma601).abs() < 1e-12);
        let luma709 = 0.212_656 * r + 0.715_158 * g + 0.072_186 * b;
        assert!((rgb_to_gray(r, g, b, PixelIntensityMethod::Rec709Luma) - luma709).abs() < 1e-12);
        // Undefined maps to the Rec709 luma coefficients pending confirmation.
        assert_eq!(
            rgb_to_gray(r, g, b, PixelIntensityMethod::Undefined),
            rgb_to_gray(r, g, b, PixelIntensityMethod::Rec709Luma)
        );
        // Luminance methods apply the linearisation curve.
        let lin_r = srgb_decode(r);
        let lin_g = srgb_decode(g);
        let lin_b = srgb_decode(b);
        let expected_luminance = 0.212_656 * lin_r + 0.715_158 * lin_g + 0.072_186 * lin_b;
        assert!(
            (rgb_to_gray(r, g, b, PixelIntensityMethod::Rec709Luminance) - expected_luminance)
                .abs()
                < 1e-12
        );
        let expected_luminance601 = 0.298_839 * lin_r + 0.586_811 * lin_g + 0.114_350 * lin_b;
        assert!(
            (rgb_to_gray(r, g, b, PixelIntensityMethod::Rec601Luminance) - expected_luminance601)
                .abs()
                < 1e-12
        );
        // NaN propagates through every method.
        for method in [
            PixelIntensityMethod::Undefined,
            PixelIntensityMethod::Average,
            PixelIntensityMethod::Brightness,
            PixelIntensityMethod::Lightness,
            PixelIntensityMethod::MS,
            PixelIntensityMethod::RMS,
            PixelIntensityMethod::Rec601Luma,
            PixelIntensityMethod::Rec709Luma,
            PixelIntensityMethod::Rec601Luminance,
            PixelIntensityMethod::Rec709Luminance,
        ] {
            assert!(rgb_to_gray(f64::NAN, 0.5, 0.5, method).is_nan());
        }
    }

    #[test]
    fn transform_gray_to_rgb_and_back() {
        let mut image = img(2, 1, Colorspace::Gray, AlphaTrait::None, SampleFormat::U16);
        image.write_row(0, RowRef::U16(&[32_768, 65_535])).unwrap();
        image.transform_colorspace(Colorspace::SRGB).unwrap();
        assert_eq!(image.colorspace(), Colorspace::SRGB);
        assert_eq!(image.channels(), 3);
        image.validate().unwrap();
        let mut row = [0u16; 6];
        image.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
        assert_eq!(row, [32_768, 32_768, 32_768, 65_535, 65_535, 65_535]);

        // Back to Gray with Undefined (Rec709 luma): grey stays grey.
        image.transform_colorspace(Colorspace::Gray).unwrap();
        let mut row = [0u16; 2];
        image.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
        assert_eq!(row, [32_768, 65_535]);
    }

    #[test]
    fn transform_rgb_to_gray_uses_documented_coefficients() {
        let mut image = img(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::F32);
        image.write_row(0, RowRef::F32(&[0.25, 0.5, 0.75])).unwrap();
        image.transform_colorspace(Colorspace::Gray).unwrap();
        let p = image.pixel(0, 0).unwrap();
        let expected = 0.212_656 * 0.25 + 0.715_158 * 0.5 + 0.072_186 * 0.75;
        assert!((p.red - expected).abs() < 1e-6);
        assert_eq!(image.channels(), 1);
        image.validate().unwrap();
    }

    #[test]
    fn transform_cmyk_and_alpha_preservation() {
        let mut image = img(
            1,
            1,
            Colorspace::CMYK,
            AlphaTrait::Straight,
            SampleFormat::U16,
        );
        // c=0, m=0, y=0, k=0, a=1 -> white.
        image
            .write_row(0, RowRef::U16(&[0, 0, 0, 0, 65_535]))
            .unwrap();
        image.transform_colorspace(Colorspace::SRGB).unwrap();
        assert_eq!(image.colorspace(), Colorspace::SRGB);
        assert_eq!(image.alpha_trait(), AlphaTrait::Straight);
        assert_eq!(image.channels(), 4);
        let p = image.pixel(0, 0).unwrap();
        assert_eq!(p.red, 1.0);
        assert_eq!(p.green, 1.0);
        assert_eq!(p.blue, 1.0);
        assert_eq!(p.alpha, 1.0);
        image.validate().unwrap();

        // RGB -> CMYK -> RGB roundtrip on 8-bit.
        let mut image = img(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U8);
        image.write_row(0, RowRef::U8(&[51, 102, 153])).unwrap();
        image.transform_colorspace(Colorspace::CMYK).unwrap();
        assert_eq!(image.channels(), 4);
        image.transform_colorspace(Colorspace::RGB).unwrap();
        assert_eq!(image.colorspace(), Colorspace::RGB);
        assert_eq!(image.channels(), 3);
        let mut row = [0u8; 3];
        image.read_row(0, &mut RowMut::U8(&mut row)).unwrap();
        assert_eq!(row, [51, 102, 153]);
    }

    #[test]
    fn transform_identity_and_same_family_preserve_f32_bits() {
        let mut image = img(1, 1, Colorspace::RGB, AlphaTrait::None, SampleFormat::F32);
        let nan_payload = f32::from_bits(0x7fc0_0042);
        image
            .write_row(0, RowRef::F32(&[nan_payload, f32::INFINITY, -0.0]))
            .unwrap();
        // Identity colorspace is a no-op.
        image.transform_colorspace(Colorspace::RGB).unwrap();
        let mut row = [0.0f32; 3];
        image.read_row(0, &mut RowMut::F32(&mut row)).unwrap();
        assert_eq!(row[0].to_bits(), nan_payload.to_bits());
        assert_eq!(row[1], f32::INFINITY);
        assert!(row[2].is_sign_negative());

        // SRGB <-> RGB is metadata-only, no sample change.
        image.transform_colorspace(Colorspace::SRGB).unwrap();
        let mut row = [0.0f32; 3];
        image.read_row(0, &mut RowMut::F32(&mut row)).unwrap();
        assert_eq!(row[0].to_bits(), nan_payload.to_bits());
        assert_eq!(row[1], f32::INFINITY);
        assert!(row[2].is_sign_negative());
    }

    #[test]
    fn transform_f32_nan_and_inf_survive_cross_family() {
        let mut image = img(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::F32);
        let nan_payload = f32::from_bits(0x7fc0_0007);
        image
            .write_row(0, RowRef::F32(&[nan_payload, 0.5, f32::INFINITY]))
            .unwrap();
        image.transform_colorspace(Colorspace::Gray).unwrap();
        let mut row = [0.0f32; 1];
        image.read_row(0, &mut RowMut::F32(&mut row)).unwrap();
        assert!(row[0].is_nan());

        let mut image = img(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::F32);
        image
            .write_row(0, RowRef::F32(&[nan_payload, 0.5, 0.25]))
            .unwrap();
        image.transform_colorspace(Colorspace::Gray).unwrap();
        let mut row = [0.0f32; 1];
        image.read_row(0, &mut RowMut::F32(&mut row)).unwrap();
        assert!(row[0].is_nan());

        // Gray -> RGB preserves NaN in every replicated channel.
        image.transform_colorspace(Colorspace::SRGB).unwrap();
        let p = image.pixel(0, 0).unwrap();
        assert!(p.red.is_nan());
        assert!(p.green.is_nan());
        assert!(p.blue.is_nan());
    }

    #[test]
    fn transform_u16_gray_to_rgb_is_exact() {
        let mut image = img(4, 1, Colorspace::Gray, AlphaTrait::None, SampleFormat::U16);
        let values = [0u16, 1, 257, 32_768, 65_535, 12_345, 54_321, 60_000];
        // 4 pixels = 4 samples, use two images to cover all values.
        image.write_row(0, RowRef::U16(&values[..4])).unwrap();
        image.transform_colorspace(Colorspace::SRGB).unwrap();
        let mut row = [0u16; 12];
        image.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
        for (i, v) in values[..4].iter().enumerate() {
            assert_eq!(row[i * 3], *v, "sample {i}");
            assert_eq!(row[i * 3 + 1], *v);
            assert_eq!(row[i * 3 + 2], *v);
        }
        let mut image = img(4, 1, Colorspace::Gray, AlphaTrait::None, SampleFormat::U16);
        image.write_row(0, RowRef::U16(&values[4..])).unwrap();
        image.transform_colorspace(Colorspace::SRGB).unwrap();
        let mut row = [0u16; 12];
        image.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
        for (i, v) in values[4..].iter().enumerate() {
            assert_eq!(row[i * 3], *v, "sample {}", i + 4);
        }
    }

    #[test]
    fn transform_gray_alpha_to_rgba_preserves_alpha() {
        let mut image = img(
            1,
            1,
            Colorspace::Gray,
            AlphaTrait::Straight,
            SampleFormat::U16,
        );
        image.write_row(0, RowRef::U16(&[32_768, 16_384])).unwrap();
        image.transform_colorspace(Colorspace::SRGB).unwrap();
        assert_eq!(image.alpha_trait(), AlphaTrait::Straight);
        let p = image.pixel(0, 0).unwrap();
        assert_eq!(p.red, 32_768.0 / 65_535.0);
        assert_eq!(p.green, p.red);
        assert_eq!(p.blue, p.red);
        assert_eq!(p.alpha, 16_384.0 / 65_535.0);
        image.validate().unwrap();
    }

    #[test]
    fn transform_rejects_unsupported_and_pseudo() {
        let mut image = img(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        let err = image.transform_colorspace(Colorspace::Lab).unwrap_err();
        assert!(matches!(err, Error::UnsupportedColorspace(Colorspace::Lab)));
        assert_eq!(image.colorspace(), Colorspace::SRGB);
    }

    #[test]
    fn alpha_associate_and_disassociate_vectors() {
        let mut image = img(
            1,
            1,
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::F32,
        );
        image
            .write_row(0, RowRef::F32(&[0.5, 1.0, 0.0, 0.5]))
            .unwrap();
        associate_alpha(&mut image).unwrap();
        let p = image.pixel(0, 0).unwrap();
        assert_eq!(p.red, 0.25);
        assert_eq!(p.green, 0.5);
        assert_eq!(p.blue, 0.0);
        assert_eq!(p.alpha, 0.5);
        assert_eq!(image.alpha_trait(), AlphaTrait::Premultiplied);

        disassociate_alpha(&mut image).unwrap();
        let p = image.pixel(0, 0).unwrap();
        assert_eq!(p.red, 0.5);
        assert_eq!(p.green, 1.0);
        assert_eq!(p.blue, 0.0);
        assert_eq!(p.alpha, 0.5);
        assert_eq!(image.alpha_trait(), AlphaTrait::Straight);

        // a == 0 disassociate -> colour 0.
        let mut image = img(
            1,
            1,
            Colorspace::SRGB,
            AlphaTrait::Premultiplied,
            SampleFormat::F32,
        );
        image
            .write_row(0, RowRef::F32(&[0.5, 0.5, 0.5, 0.0]))
            .unwrap();
        disassociate_alpha(&mut image).unwrap();
        let p = image.pixel(0, 0).unwrap();
        assert_eq!(p.red, 0.0);
        assert_eq!(p.green, 0.0);
        assert_eq!(p.blue, 0.0);
        assert_eq!(p.alpha, 0.0);
    }

    #[test]
    fn alpha_f32_unclamped_nan_and_inf() {
        let mut image = img(
            1,
            1,
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::F32,
        );
        image
            .write_row(0, RowRef::F32(&[0.5, 2.5, f32::NAN, 0.5]))
            .unwrap();
        associate_alpha(&mut image).unwrap();
        let p = image.pixel(0, 0).unwrap();
        assert_eq!(p.red, 0.25);
        assert_eq!(p.green, 1.25);
        assert!(p.blue.is_nan());
        assert_eq!(p.alpha, 0.5);
    }

    #[test]
    fn alpha_integer_rounds_with_quantize() {
        let mut image = img(
            1,
            1,
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::U8,
        );
        image.write_row(0, RowRef::U8(&[128, 255, 0, 128])).unwrap();
        associate_alpha(&mut image).unwrap();
        let p = image.pixel(0, 0).unwrap();
        assert_eq!(
            p.red,
            quantize::normalized_to_u8(128.0 / 255.0 * 128.0 / 255.0) as f64 / 255.0
        );
        image.validate().unwrap();
    }

    #[test]
    fn alpha_requires_channel() {
        let mut image = img(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        assert!(matches!(
            associate_alpha(&mut image).unwrap_err(),
            Error::AlphaChannelMissing
        ));
        assert!(matches!(
            disassociate_alpha(&mut image).unwrap_err(),
            Error::AlphaChannelMissing
        ));
    }

    #[test]
    fn same_family_transform_reuses_storage_without_deep_copy() {
        let mut image = img(4, 2, Colorspace::RGB, AlphaTrait::None, SampleFormat::F32);
        let before = image.storage_ptr_for_test();
        assert_ne!(before, 0);
        image.transform_colorspace(Colorspace::SRGB).unwrap();
        assert_eq!(image.colorspace(), Colorspace::SRGB);
        // Same backing allocation: no deep copy/fork for a metadata-only
        // same-family change.
        assert_eq!(image.storage_ptr_for_test(), before);
        image.validate().unwrap();

        // The shared storage is still writable and readable.
        image.write_row(0, RowRef::F32(&[0.25; 12])).unwrap();
        let mut out = [0.0f32; 12];
        image.read_row(0, &mut RowMut::F32(&mut out)).unwrap();
        assert!(out.iter().all(|v| *v == 0.25));
        assert_eq!(image.storage_ptr_for_test(), before);

        // Gray <-> LinearGray is also metadata-only.
        let mut gray = img(3, 1, Colorspace::Gray, AlphaTrait::None, SampleFormat::U16);
        let before_gray = gray.storage_ptr_for_test();
        gray.transform_colorspace(Colorspace::LinearGray).unwrap();
        assert_eq!(gray.colorspace(), Colorspace::LinearGray);
        assert_eq!(gray.storage_ptr_for_test(), before_gray);

        // A cross-family conversion does allocate a new storage.
        let mut rgb = img(3, 1, Colorspace::RGB, AlphaTrait::None, SampleFormat::U16);
        let before_rgb = rgb.storage_ptr_for_test();
        rgb.transform_colorspace(Colorspace::Gray).unwrap();
        assert_ne!(rgb.storage_ptr_for_test(), before_rgb);
    }

    #[test]
    fn transform_respects_stored_allocation_budget() {
        // Gray U16 16384x12 = 393_216 bytes fits in 1 MiB; RGB needs
        // 1_179_648 bytes and must be rejected before allocating.
        let limits = Limits::with_memory(1024 * 1024);
        let mut image = Image::new(
            Geometry::new(16_384, 12).unwrap(),
            Colorspace::Gray,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
            &limits,
        )
        .unwrap();
        let err = image.transform_colorspace(Colorspace::SRGB).unwrap_err();
        assert!(
            matches!(
                err,
                Error::AllocationLimitExceeded {
                    required_bytes: 1_179_648,
                    limit_bytes: 1_048_576
                }
            ),
            "unexpected error: {err:?}"
        );
        // Image left unchanged.
        assert_eq!(image.colorspace(), Colorspace::Gray);
        assert_eq!(image.channels(), 1);

        // Alpha add: Gray U16 16384x20 = 655_360 bytes fits; adding alpha
        // needs 1_310_720 bytes and must be rejected.
        let mut image = Image::new(
            Geometry::new(16_384, 20).unwrap(),
            Colorspace::Gray,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
            &limits,
        )
        .unwrap();
        let err = image.set_alpha_trait(AlphaTrait::Straight).unwrap_err();
        assert!(
            matches!(
                err,
                Error::AllocationLimitExceeded {
                    required_bytes: 1_310_720,
                    limit_bytes: 1_048_576
                }
            ),
            "unexpected error: {err:?}"
        );
        assert_eq!(image.alpha_trait(), AlphaTrait::None);
        assert_eq!(image.channels(), 1);

        // Cloning carries the limits, so the clone enforces the same budget.
        let mut clone = image.clone();
        assert_eq!(clone.limits().max_memory_bytes, 1024 * 1024);
        let err = clone.transform_colorspace(Colorspace::SRGB).unwrap_err();
        assert!(matches!(err, Error::AllocationLimitExceeded { .. }));
    }
}
