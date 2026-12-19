//! `-depth`: requantises samples onto the target depth lattice (frozen
//! behavior, plan Task 10 / spec §7.2).
//!
//! `-depth` never changes `SampleFormat`; it sets `ImageHeader.depth` via
//! [`Image::set_depth`]. Formulas:
//!
//! - **U16 storage**: `norm = q / 65535`; `d = normalized_to_depth(norm, depth)`;
//!   `q' = round_half_away(d * 65535 / ((1 << bits) - 1))`. For `depth = 8`
//!   this yields exact multiples of 257 matching `ScaleQuantumToChar` and for
//!   `depth = 16` it is the identity on 8-bit-lattice values.
//! - **F32 storage**: finite values are clamped to `[0, 1]`, `NaN → 0.0`,
//!   `+Inf → 1.0`, `-Inf → 0.0`, quantised to the `d / ((1 << bits) - 1)`
//!   lattice and stored as `f32`. F32 `-depth` ImageMagick parity is
//!   unverified (no HDRI recording in Phase 2).
//! - **U8 storage**: quantised to target depth levels within `0..=255`; a
//!   depth exceeding the 8-bit storage capacity is rejected with
//!   [`Error::DepthExceedsFormat`] (as in [`Image::set_depth`]).

use magick_core::sample::quantize;
use magick_core::{Depth, Error, Image, RowMut, RowRef, Sample, SampleFormat};

fn lattice_max(depth: Depth) -> f64 {
    ((1u64 << u32::from(depth.bits())) - 1) as f64
}

fn quantize_u16_sample(q: u16, depth: Depth) -> u16 {
    let max = lattice_max(depth);
    let norm = f64::from(q) / 65535.0;
    let d = f64::from(quantize::normalized_to_depth(norm, depth));
    let scaled = quantize::round_half_away(d * 65535.0 / max);
    // `d <= max` and the rounding is monotone, so `scaled` lies in [0, 65535].
    scaled.clamp(0.0, 65535.0) as u16
}

fn quantize_u8_sample(q: u8, depth: Depth) -> u8 {
    let max = lattice_max(depth);
    let norm = f64::from(q) / 255.0;
    let d = f64::from(quantize::normalized_to_depth(norm, depth));
    let scaled = quantize::round_half_away(d * 255.0 / max);
    scaled.clamp(0.0, 255.0) as u8
}

/// Clamps an F32 sample for `-depth`: NaN → 0, ±Inf → 0/1, finite → `[0, 1]`.
fn clamp_f32_sample(v: f32) -> f64 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else if v >= 1.0 {
        1.0
    } else {
        f64::from(v)
    }
}

fn quantize_f32_sample(v: f32, depth: Depth) -> f32 {
    let max = lattice_max(depth);
    let d = f64::from(quantize::normalized_to_depth(clamp_f32_sample(v), depth));
    <f32 as Sample>::from_normalized_raw(d / max)
}

/// Returns a requantised copy of `image` at `depth`.
///
/// The input image is never mutated; `SampleFormat` is preserved and
/// `header.depth` is updated to `depth`.
pub fn depth(image: &Image, depth: Depth) -> Result<Image, Error> {
    let format = image.format();
    // Validate before cloning/allocating so U8 + depth > 8 fails cleanly.
    depth.validate_for(format)?;
    let mut out = image.clone_image();
    let row_len = out.width() as usize * out.channels();
    match format {
        SampleFormat::U8 => {
            let mut row = vec![0u8; row_len];
            for y in 0..out.height() {
                out.read_row(y, &mut RowMut::U8(&mut row))?;
                for sample in &mut row {
                    *sample = quantize_u8_sample(*sample, depth);
                }
                out.write_row(y, RowRef::U8(&row))?;
            }
        }
        SampleFormat::U16 => {
            let mut row = vec![0u16; row_len];
            for y in 0..out.height() {
                out.read_row(y, &mut RowMut::U16(&mut row))?;
                for sample in &mut row {
                    *sample = quantize_u16_sample(*sample, depth);
                }
                out.write_row(y, RowRef::U16(&row))?;
            }
        }
        SampleFormat::F32 => {
            let mut row = vec![0.0f32; row_len];
            for y in 0..out.height() {
                out.read_row(y, &mut RowMut::F32(&mut row))?;
                for sample in &mut row {
                    *sample = quantize_f32_sample(*sample, depth);
                }
                out.write_row(y, RowRef::F32(&row))?;
            }
        }
        // `SampleFormat` is `#[non_exhaustive]`; future formats require a
        // dedicated frozen requantisation rule before being accepted here.
        _ => return Err(Error::UnsupportedLayout),
    }
    out.set_depth(depth)?;
    Ok(out)
}
