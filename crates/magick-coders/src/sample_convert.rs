//! Shared sample helpers for 8-bit encoders (PPM and JPEG).
//!
//! Both `ppm::encode_ppm` and `jpeg::encode_jpeg` convert a colour row to
//! interleaved 8-bit RGB/Gray, dropping alpha and disassociating premultiplied
//! colour. Keeping the exact rounding rules in one place avoids drift between
//! the two encoders (invariant: same pixel source => same 8-bit samples).

use magick_core::quantize;

/// Disassociates a normalised colour sample from a normalised alpha sample.
pub(crate) fn disassociate(value: f64, alpha: f64) -> f64 {
    if alpha > 0.0 {
        value / alpha
    } else {
        0.0
    }
}

/// Returns the 8-bit value for one U8 colour sample (dropping premultiplied
/// alpha when `premultiplied` and an alpha sample is present).
pub(crate) fn u8_sample(value: u8, alpha: Option<u8>, premultiplied: bool) -> u8 {
    match alpha {
        Some(alpha) if premultiplied => {
            let color = f64::from(value) / 255.0;
            let alpha = f64::from(alpha) / 255.0;
            quantize::normalized_to_u8(disassociate(color, alpha))
        }
        _ => value,
    }
}

/// Returns the 8-bit value for one U16 colour sample (IM `ScaleQuantumToChar`,
/// after disassociation when premultiplied).
pub(crate) fn u16_sample(value: u16, alpha: Option<u16>, premultiplied: bool) -> u8 {
    match alpha {
        Some(alpha) if premultiplied => {
            let color = f64::from(value) / 65_535.0;
            let alpha = f64::from(alpha) / 65_535.0;
            let requantised = quantize::normalized_to_u16(disassociate(color, alpha));
            quantize::u16_to_u8(requantised)
        }
        _ => quantize::u16_to_u8(value),
    }
}

/// Returns the 8-bit value for one F32 sample (mirror of `convert::apply_alpha`:
/// compute in f64, store back as f32, then quantise to 8 bits).
pub(crate) fn f32_sample(value: f32, alpha: Option<f32>, premultiplied: bool) -> u8 {
    match alpha {
        Some(alpha) if premultiplied => {
            let color = f64::from(value);
            let alpha = f64::from(alpha);
            let requantised = disassociate(color, alpha) as f32;
            quantize::normalized_to_u8(f64::from(requantised))
        }
        _ => quantize::normalized_to_u8(f64::from(value)),
    }
}
