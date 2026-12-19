//! JPEG decoding via `turbojpeg` (vendored libjpeg-turbo 3.1.0).
//!
//! Facts verified by `spike-jpeg-turbojpeg.md` (0/663 sample difference on all
//! three `jpeg-basic` fixtures against ImageMagick 7.1.2-38 Q16):
//! - crate defaults match IM (`fastDCT = false` → `JDCT_ISLOW`,
//!   `fastUpsample = false` → `do_fancy_upsampling = TRUE`); never enable
//!   fast upsampling or FASTDCT in decode;
//! - strict warnings (`accept_warnings = false`, the default) — never call
//!   `set_accept_warnings(true)`;
//! - `read_header()` is not validation: a truncated baseline file can yield a
//!   header, so `decompress()` must return `Ok` before any output exists;
//! - CMYK/YCCK cannot be converted to RGB by TurboJPEG: decode as
//!   `PixelFormat::CMYK`, then invert to the IM convention (`C_im = 255 - C_tj`).
//!
//! Known divergence (spec §11): IM accepts a truncated baseline JPEG with
//! `exit 0` + warnings while the product is strict (any truncated JPEG is an
//! error, exit 1, no partial output).

use magick_core::{
    quantize, AlphaTrait, Colorspace, Depth, Error as CoreError, Geometry, Image, RowRef,
    SampleFormat,
};
use turbojpeg::{Decompressor, PixelFormat};

use crate::{CoderError, DecodeOptions};

/// Output layout chosen from the JPEG header.
struct Layout {
    /// TurboJPEG pixel format requested from the decoder.
    pixel_format: PixelFormat,
    /// Core colorspace for the decoded image.
    colorspace: Colorspace,
    /// Samples per pixel in `pixel_format`.
    channels: usize,
    /// Whether bytes must be inverted to the IM CMYK convention.
    cmyk: bool,
}

/// Maps a JPEG header colorspace onto the core model.
///
/// Color JPEG (`YCbCr`/`RGB`) always decodes to 3-channel sRGB; grayscale to
/// 1-channel Gray; `CMYK`/`YCCK` to 4-channel CMYK (TurboJPEG cannot convert
/// those to RGB).
fn classify_header(header: &turbojpeg::DecompressHeader) -> Layout {
    match header.colorspace {
        turbojpeg::Colorspace::Gray => Layout {
            pixel_format: PixelFormat::GRAY,
            colorspace: Colorspace::Gray,
            channels: 1,
            cmyk: false,
        },
        turbojpeg::Colorspace::CMYK | turbojpeg::Colorspace::YCCK => Layout {
            pixel_format: PixelFormat::CMYK,
            colorspace: Colorspace::CMYK,
            channels: 4,
            cmyk: true,
        },
        turbojpeg::Colorspace::RGB | turbojpeg::Colorspace::YCbCr => Layout {
            pixel_format: PixelFormat::RGB,
            colorspace: Colorspace::SRGB,
            channels: 3,
            cmyk: false,
        },
    }
}

/// Validates dimensions and allocation budget **before** any allocation.
///
/// Returns the U8 decode-buffer length in bytes (`width * height * channels`).
/// Both the U8 decode buffer and the U16 core storage (`* 2`) must fit in
/// `limits.max_memory_bytes`.
fn check_limits(
    width: usize,
    height: usize,
    channels: usize,
    limits: &magick_core::Limits,
) -> Result<usize, CoderError> {
    let invalid = |detail: String| CoderError::InvalidData {
        format: "JPEG",
        detail,
    };
    let width_u32 =
        u32::try_from(width).map_err(|_| invalid(format!("width {width} exceeds u32")))?;
    let height_u32 =
        u32::try_from(height).map_err(|_| invalid(format!("height {height} exceeds u32")))?;
    if width_u32 == 0 || height_u32 == 0 {
        return Err(invalid(format!(
            "invalid dimensions {width_u32}x{height_u32}"
        )));
    }
    if width_u32 > limits.max_width || height_u32 > limits.max_height {
        return Err(CoderError::Limit(CoreError::DimensionLimitExceeded {
            width: width_u32,
            height: height_u32,
            max_width: limits.max_width,
            max_height: limits.max_height,
        }));
    }
    let pixels = u64::from(width_u32) * u64::from(height_u32);
    if let Some(max_pixels) = limits.max_pixels {
        if pixels > max_pixels {
            return Err(CoderError::Limit(CoreError::DimensionLimitExceeded {
                width: width_u32,
                height: height_u32,
                max_width: limits.max_width,
                max_height: limits.max_height,
            }));
        }
    }
    let overflow = || {
        CoderError::Limit(CoreError::AllocationLimitExceeded {
            required_bytes: u64::MAX,
            limit_bytes: limits.max_memory_bytes,
        })
    };
    let decode_bytes = pixels.checked_mul(channels as u64).ok_or_else(overflow)?;
    let storage_bytes = decode_bytes.checked_mul(2).ok_or_else(overflow)?;
    if decode_bytes > limits.max_memory_bytes {
        return Err(CoderError::Limit(CoreError::AllocationLimitExceeded {
            required_bytes: decode_bytes,
            limit_bytes: limits.max_memory_bytes,
        }));
    }
    if storage_bytes > limits.max_memory_bytes {
        return Err(CoderError::Limit(CoreError::AllocationLimitExceeded {
            required_bytes: storage_bytes,
            limit_bytes: limits.max_memory_bytes,
        }));
    }
    usize::try_from(decode_bytes).map_err(|_| overflow())
}

/// Maps a TurboJPEG failure onto the coder error classification.
///
/// Messages signalling a premature end / incomplete data become
/// [`CoderError::Truncated`]; every other failure is
/// [`CoderError::InvalidData`].
fn map_turbojpeg_error(error: turbojpeg::Error) -> CoderError {
    match &error {
        turbojpeg::Error::TurboJpegError(message) if is_truncation_message(message) => {
            CoderError::Truncated { format: "JPEG" }
        }
        _ => CoderError::InvalidData {
            format: "JPEG",
            detail: error.to_string(),
        },
    }
}

/// Both libjpeg warnings promoted to errors by strict mode and TurboJPEG
/// header failures are plain strings; classify the truncation family.
fn is_truncation_message(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "premature end",
        "unexpected end",
        "end of file",
        "end of data",
        "eof",
        "insufficient",
        "truncated",
        "incomplete",
        "not enough",
        "bogus huffman",
        "invalid progressive",
        "invalid lossless",
    ];
    MARKERS.iter().any(|marker| lower.contains(marker))
}

/// Maps core errors: limit failures stay [`CoderError::Limit`], the rest are
/// [`CoderError::Core`].
fn map_core_error(error: CoreError) -> CoderError {
    match error {
        CoreError::DimensionLimitExceeded { .. } | CoreError::AllocationLimitExceeded { .. } => {
            CoderError::Limit(error)
        }
        other => CoderError::Core(other),
    }
}

/// Converts one TurboJPEG-convention CMYK pixel (255 = no ink) into the
/// ImageMagick internal CMYK convention: `C_im = 255 - C_tj` (M/Y/K likewise).
pub(crate) fn cmyk_tj_to_core(c_tj: u8, m_tj: u8, y_tj: u8, k_tj: u8) -> [u8; 4] {
    [255 - c_tj, 255 - m_tj, 255 - y_tj, 255 - k_tj]
}

/// `round(a * b / 255)` using half-up round-to-nearest.
fn multiply_round_255(a: u8, b: u8) -> u8 {
    let product = u32::from(a) * u32::from(b);
    ((product + 127) / 255) as u8
}

/// Converts TurboJPEG-convention CMYK (inverted vs IM: `255` = no ink = white)
/// to sRGB 8-bit exactly as ImageMagick 7.1.2-38 does for `im-cmyk.jpg ... ppm:-`:
/// `rgb[c] = round(C_tj * K_tj / 255)` per component (R←C, G←M, B←Y; 0/663 in
/// the spike). This helper is provided for callers that need sRGB; the decode
/// path never converts silently — CMYK JPEGs stay `Colorspace::CMYK`.
pub fn cmyk_tj_to_srgb(c_tj: u8, m_tj: u8, y_tj: u8, k_tj: u8) -> [u8; 3] {
    [
        multiply_round_255(c_tj, k_tj),
        multiply_round_255(m_tj, k_tj),
        multiply_round_255(y_tj, k_tj),
    ]
}

/// Decodes JPEG bytes into a Q16 U16 core image.
///
/// Header limits are checked before allocation; `decompress()` must succeed
/// before any output is produced. The result has `Colorspace::SRGB` (3
/// channels), `Gray` (1) or `CMYK` (4, IM convention), `AlphaTrait::None`,
/// `SampleFormat::U16`, `Depth::BITS_8`, and `header.magick = Some("JPEG")`.
pub(crate) fn decode_jpeg(bytes: &[u8], opts: &DecodeOptions) -> Result<Image, CoderError> {
    let mut decompressor = Decompressor::new().map_err(map_turbojpeg_error)?;
    // Strict defaults: no set_accept_warnings(true), no fast upsample, no
    // FASTDCT. Only the memory budget is set explicitly.
    let max_memory = usize::try_from(opts.limits.max_memory_bytes).unwrap_or(usize::MAX);
    decompressor
        .set_max_memory(Some(max_memory))
        .map_err(map_turbojpeg_error)?;

    // `read_header()` is not validation (truncated baseline files can yield a
    // header); it is used only to size the limits check and output buffer.
    let header = decompressor
        .read_header(bytes)
        .map_err(map_turbojpeg_error)?;
    let layout = classify_header(&header);
    let (width, height) = (header.width, header.height);
    let buffer_len = check_limits(width, height, layout.channels, &opts.limits)?;
    let pitch = width.checked_mul(layout.channels).ok_or(CoderError::Limit(
        CoreError::AllocationLimitExceeded {
            required_bytes: u64::MAX,
            limit_bytes: opts.limits.max_memory_bytes,
        },
    ))?;
    if pitch.checked_mul(height) != Some(buffer_len) {
        return Err(CoderError::InvalidData {
            format: "JPEG",
            detail: format!("buffer geometry overflow for {width}x{height}"),
        });
    }

    let mut buf = vec![0u8; buffer_len];
    let out = turbojpeg::Image {
        pixels: &mut buf[..],
        width,
        pitch,
        height,
        format: layout.pixel_format,
    };
    // Require complete success: on any warning/error no image is produced.
    decompressor
        .decompress(bytes, out)
        .map_err(map_turbojpeg_error)?;

    let width_u32 = u32::try_from(width).map_err(|_| CoderError::InvalidData {
        format: "JPEG",
        detail: format!("width {width} exceeds u32"),
    })?;
    let height_u32 = u32::try_from(height).map_err(|_| CoderError::InvalidData {
        format: "JPEG",
        detail: format!("height {height} exceeds u32"),
    })?;
    let geometry = Geometry::new(width_u32, height_u32).map_err(map_core_error)?;
    let mut image = Image::new(
        geometry,
        layout.colorspace,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_8,
        &opts.limits,
    )
    .map_err(map_core_error)?;
    image.header_mut().magick = Some("JPEG".to_string());

    let mut row = vec![0u16; pitch];
    for y in 0..height {
        let start = y * pitch;
        let src = &buf[start..start + pitch];
        if layout.cmyk {
            let (dst_chunks, _) = row.as_chunks_mut::<4>();
            let (src_chunks, _) = src.as_chunks::<4>();
            for (dst, px) in dst_chunks.iter_mut().zip(src_chunks.iter()) {
                let im = cmyk_tj_to_core(px[0], px[1], px[2], px[3]);
                dst[0] = quantize::u8_to_u16(im[0]);
                dst[1] = quantize::u8_to_u16(im[1]);
                dst[2] = quantize::u8_to_u16(im[2]);
                dst[3] = quantize::u8_to_u16(im[3]);
            }
        } else {
            for (dst, &value) in row.iter_mut().zip(src.iter()) {
                *dst = quantize::u8_to_u16(value);
            }
        }
        image
            .write_row(y as u32, RowRef::U16(&row))
            .map_err(map_core_error)?;
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmyk_tj_to_srgb_vectors_and_rounding() {
        // Plan vectors: TJ convention 255 = no ink (white).
        assert_eq!(cmyk_tj_to_srgb(255, 255, 255, 255), [255, 255, 255]);
        assert_eq!(cmyk_tj_to_srgb(0, 0, 0, 0), [0, 0, 0]);
        // round(1 * 128 / 255) = round(0.50196) = 1; floor would give 0.
        assert_eq!(cmyk_tj_to_srgb(1, 1, 1, 128), [1, 1, 1]);
        // R <- C, G <- M, B <- Y.
        assert_eq!(cmyk_tj_to_srgb(0, 255, 255, 255), [0, 255, 255]);
        // Rounding half-up boundaries: 255*1 -> 1, 1*1 -> 0, 0*1 -> 0.
        assert_eq!(cmyk_tj_to_srgb(255, 1, 0, 1), [1, 0, 0]);
    }

    #[test]
    fn cmyk_tj_to_core_inverts_channels() {
        assert_eq!(cmyk_tj_to_core(0, 0, 0, 0), [255, 255, 255, 255]);
        assert_eq!(cmyk_tj_to_core(255, 255, 255, 255), [0, 0, 0, 0]);
        assert_eq!(cmyk_tj_to_core(10, 20, 30, 40), [245, 235, 225, 215]);
    }

    #[test]
    fn truncation_message_classification() {
        assert!(is_truncation_message("Premature end of JPEG file"));
        assert!(is_truncation_message(
            "Corrupt JPEG data: premature end of data segment"
        ));
        assert!(is_truncation_message("Bogus Huffman table definition"));
        assert!(is_truncation_message(
            "Invalid progressive/lossless parameters Ss=0"
        ));
        assert!(!is_truncation_message(
            "Unsupported color conversion request"
        ));
        assert!(!is_truncation_message("JPEG datastream contains no image"));
    }
}
