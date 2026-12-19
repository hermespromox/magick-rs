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

use core::ffi::CStr;
use core::ptr;

use magick_core::{
    quantize, AlphaTrait, Colorspace, Depth, Error as CoreError, Geometry, Image, PixelChannel,
    RowRef, SampleFormat,
};
use turbojpeg::{raw, Decompressor, PixelFormat};

use crate::{CoderError, DecodeOptions, EncodeOptions};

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

/// ImageMagick 7.1.2-38 `coders/jpeg.c` encoder parameters for a quality.
///
/// Returns `(subsampling, fastdct, optimize)` in TurboJPEG raw terms:
/// - `TJSAMP_444` (4:4:4) when `quality >= 90`, else `TJSAMP_420` (4:2:0);
/// - `FASTDCT = 1` (`JDCT_IFAST`) when `quality <= 90`, else `0` (`JDCT_ISLOW`);
/// - `optimize = 1` always (IM `optimize_coding = TRUE`).
pub(crate) fn jpeg_params(quality: u8) -> (i32, i32, i32) {
    let subsamp = if quality >= 90 {
        raw::TJSAMP_TJSAMP_444
    } else {
        raw::TJSAMP_TJSAMP_420
    };
    let fastdct = if quality <= 90 { 1 } else { 0 };
    (subsamp, fastdct, 1)
}

/// RAII guard around a raw TurboJPEG handle; `tj3Destroy` runs on every path.
struct TurboHandle(raw::tjhandle);

impl Drop for TurboHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle was returned by `tj3Init` and is destroyed once.
            unsafe { raw::tj3Destroy(self.0) };
        }
    }
}

/// RAII guard around a `tj3Compress8` output buffer; `tj3Free` runs on every
/// path.
struct JpegBuffer(*mut u8);

impl Drop for JpegBuffer {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the buffer was allocated by TurboJPEG and freed once.
            unsafe { raw::tj3Free(self.0 as *mut core::ffi::c_void) };
        }
    }
}

/// Builds an `InvalidData` JPEG error from the handle's last TurboJPEG error.
fn raw_jpeg_error(handle: raw::tjhandle, fallback: &str) -> CoderError {
    let detail = if handle.is_null() {
        fallback.to_string()
    } else {
        // SAFETY: `handle` is a live TurboJPEG handle.
        let message = unsafe { raw::tj3GetErrorStr(handle) };
        if message.is_null() {
            fallback.to_string()
        } else {
            // SAFETY: TurboJPEG returns a NUL-terminated string.
            unsafe { CStr::from_ptr(message) }
                .to_string_lossy()
                .into_owned()
        }
    };
    CoderError::InvalidData {
        format: "JPEG",
        detail,
    }
}

fn invalid_jpeg(detail: impl Into<String>) -> CoderError {
    CoderError::InvalidData {
        format: "JPEG",
        detail: detail.into(),
    }
}

/// Disassociates a normalised colour sample from a normalised alpha sample.
/// Same rule as the PPM encoder (`ppm.rs`).
fn disassociate(value: f64, alpha: f64) -> f64 {
    if alpha > 0.0 {
        value / alpha
    } else {
        0.0
    }
}

fn u8_sample(value: u8, alpha: Option<u8>, premultiplied: bool) -> u8 {
    match alpha {
        Some(alpha) if premultiplied => {
            let color = f64::from(value) / 255.0;
            let alpha = f64::from(alpha) / 255.0;
            quantize::normalized_to_u8(disassociate(color, alpha))
        }
        _ => value,
    }
}

fn u16_sample(value: u16, alpha: Option<u16>, premultiplied: bool) -> u8 {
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

fn f32_sample(value: f32, alpha: Option<f32>, premultiplied: bool) -> u8 {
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

/// Accumulates one row of interleaved RGB8 (`TJPF_RGB`) or Gray8
/// (`TJPF_GRAY`) samples, dropping alpha (disassociating when premultiplied).
fn encode_row_into(
    row: RowRef<'_>,
    colorspace: Colorspace,
    alpha_trait: AlphaTrait,
    alpha_offset: Option<usize>,
    width: usize,
    out: &mut Vec<u8>,
) -> Result<(), CoderError> {
    let channels = match alpha_trait {
        AlphaTrait::None => colorspace.color_channels() as usize,
        _ => colorspace.color_channels() as usize + 1,
    };
    if row.len() != width * channels {
        return Err(invalid_jpeg(format!(
            "row length {} does not match {width}x{channels}",
            row.len()
        )));
    }
    let premultiplied = alpha_trait == AlphaTrait::Premultiplied;
    match row {
        RowRef::U8(samples) => {
            for x in 0..width {
                let base = x * channels;
                let alpha = alpha_offset.map(|offset| samples[base + offset]);
                match colorspace {
                    Colorspace::Gray | Colorspace::LinearGray => {
                        out.push(u8_sample(samples[base], alpha, premultiplied));
                    }
                    Colorspace::SRGB | Colorspace::RGB => {
                        out.push(u8_sample(samples[base], alpha, premultiplied));
                        out.push(u8_sample(samples[base + 1], alpha, premultiplied));
                        out.push(u8_sample(samples[base + 2], alpha, premultiplied));
                    }
                    other => return Err(CoderError::UnsupportedColorspace(other)),
                }
            }
        }
        RowRef::U16(samples) => {
            for x in 0..width {
                let base = x * channels;
                let alpha = alpha_offset.map(|offset| samples[base + offset]);
                match colorspace {
                    Colorspace::Gray | Colorspace::LinearGray => {
                        out.push(u16_sample(samples[base], alpha, premultiplied));
                    }
                    Colorspace::SRGB | Colorspace::RGB => {
                        out.push(u16_sample(samples[base], alpha, premultiplied));
                        out.push(u16_sample(samples[base + 1], alpha, premultiplied));
                        out.push(u16_sample(samples[base + 2], alpha, premultiplied));
                    }
                    other => return Err(CoderError::UnsupportedColorspace(other)),
                }
            }
        }
        RowRef::F32(samples) => {
            for x in 0..width {
                let base = x * channels;
                let alpha = alpha_offset.map(|offset| samples[base + offset]);
                match colorspace {
                    Colorspace::Gray | Colorspace::LinearGray => {
                        out.push(f32_sample(samples[base], alpha, premultiplied));
                    }
                    Colorspace::SRGB | Colorspace::RGB => {
                        out.push(f32_sample(samples[base], alpha, premultiplied));
                        out.push(f32_sample(samples[base + 1], alpha, premultiplied));
                        out.push(f32_sample(samples[base + 2], alpha, premultiplied));
                    }
                    other => return Err(CoderError::UnsupportedColorspace(other)),
                }
            }
        }
    }
    Ok(())
}

/// Encodes `image` as JPEG through the raw TurboJPEG 3 API (`tj3*`),
/// reproducing ImageMagick 7.1.2-38 `coders/jpeg.c` defaults byte-for-byte:
/// quality defaults to 92, 4:4:4 sampling for `quality >= 90` else 4:2:0,
/// `FASTDCT = 1` for `quality <= 90` else `0`, and `optimize = 1` always.
///
/// Inputs: `SRGB`/`RGB` (alpha dropped, premultiplied disassociated) encode as
/// RGB8 (`TJPF_RGB`); `Gray`/`LinearGray` as Gray8 (`TJPF_GRAY`); `CMYK` and
/// other spaces return [`CoderError::UnsupportedColorspace`]. U16 samples go
/// through `quantize::scale_quantum_to_char`, F32 through
/// `quantize::normalized_to_u8`. Quality outside `1..=100` returns
/// [`CoderError::InvalidQuality`]. Dimensions and the RGB8 buffer are checked
/// against the image's limits before allocation.
pub fn encode_jpeg(image: &Image, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError> {
    let quality = opts.quality.unwrap_or(92);
    if !(1..=100).contains(&quality) {
        return Err(CoderError::InvalidQuality { quality });
    }
    let colorspace = image.colorspace();
    let (pixel_format, out_channels) = match colorspace {
        Colorspace::Gray | Colorspace::LinearGray => (raw::TJPF_TJPF_GRAY, 1usize),
        Colorspace::SRGB | Colorspace::RGB => (raw::TJPF_TJPF_RGB, 3usize),
        other => return Err(CoderError::UnsupportedColorspace(other)),
    };
    let width = image.width() as usize;
    let height = image.height() as usize;
    let width_i32 = i32::try_from(width)
        .map_err(|_| invalid_jpeg(format!("width {width} exceeds the TurboJPEG range")))?;
    let height_i32 = i32::try_from(height)
        .map_err(|_| invalid_jpeg(format!("height {height} exceeds the TurboJPEG range")))?;
    let row_stride = width
        .checked_mul(out_channels)
        .and_then(|value| i32::try_from(value).ok())
        .ok_or_else(|| invalid_jpeg(format!("pitch overflow for {width}x{out_channels}")))?;

    let limits = image.limits();
    let overflow = || {
        CoderError::Limit(CoreError::AllocationLimitExceeded {
            required_bytes: u64::MAX,
            limit_bytes: limits.max_memory_bytes,
        })
    };
    let required_bytes = (width as u64)
        .checked_mul(height as u64)
        .and_then(|pixels| pixels.checked_mul(out_channels as u64))
        .ok_or_else(overflow)?;
    if required_bytes > limits.max_memory_bytes {
        return Err(CoderError::Limit(CoreError::AllocationLimitExceeded {
            required_bytes,
            limit_bytes: limits.max_memory_bytes,
        }));
    }
    let capacity = usize::try_from(required_bytes).map_err(|_| overflow())?;

    let mut data: Vec<u8> = Vec::with_capacity(capacity);
    let alpha_offset = image
        .channel_map()
        .offset(PixelChannel::Alpha)
        .map(usize::from);
    let mut row_error: Option<CoderError> = None;
    let walk = image.pixels().for_each_row(&mut |_y, row| {
        if row_error.is_some() {
            return Ok(());
        }
        match encode_row_into(
            row,
            colorspace,
            image.alpha_trait(),
            alpha_offset,
            width,
            &mut data,
        ) {
            Ok(()) => Ok(()),
            Err(error) => {
                row_error = Some(error);
                Err(CoreError::UnsupportedOperation("JPEG encode row"))
            }
        }
    });
    if let Some(error) = row_error {
        return Err(error);
    }
    walk.map_err(CoderError::Core)?;
    if data.len() != capacity {
        return Err(invalid_jpeg(format!(
            "encoded input buffer is {} bytes, expected {capacity}",
            data.len()
        )));
    }

    // SAFETY: `tj3Init(TJINIT_COMPRESS)` returns a new handle or NULL.
    let handle = TurboHandle(unsafe { raw::tj3Init(raw::TJINIT_TJINIT_COMPRESS as i32) });
    if handle.0.is_null() {
        return Err(CoderError::InvalidData {
            format: "JPEG",
            detail: "tj3Init(TJINIT_COMPRESS) failed".to_string(),
        });
    }
    let (mut subsamp, fastdct, optimize) = jpeg_params(quality);
    if pixel_format == raw::TJPF_TJPF_GRAY {
        // Grayscale JPEGs require TJSAMP_GRAY (chroma sampling is irrelevant).
        subsamp = raw::TJSAMP_TJSAMP_GRAY;
    }
    let params: [(u32, i32); 5] = [
        (raw::TJPARAM_TJPARAM_QUALITY, i32::from(quality)),
        (raw::TJPARAM_TJPARAM_SUBSAMP, subsamp),
        (raw::TJPARAM_TJPARAM_OPTIMIZE, optimize),
        (raw::TJPARAM_TJPARAM_FASTDCT, fastdct),
        (
            raw::TJPARAM_TJPARAM_PROGRESSIVE,
            i32::from(opts.progressive),
        ),
    ];
    for (param, value) in params {
        // SAFETY: `handle` is a live compressor handle; `TJPARAM_*` are u32 in
        // the bindings while `tj3Set` takes `i32`.
        let rc = unsafe { raw::tj3Set(handle.0, param as i32, value) };
        if rc != 0 {
            return Err(raw_jpeg_error(
                handle.0,
                &format!("tj3Set(TJPARAM {param}) failed"),
            ));
        }
    }

    let mut jpeg_buf: *mut u8 = ptr::null_mut();
    let mut jpeg_len: raw::size_t = 0;
    // SAFETY: `data` is an interleaved width*pitch/width... RGB8/Gray8 buffer of
    // `width * height * out_channels` bytes; `pitch = width * out_channels`.
    let rc = unsafe {
        raw::tj3Compress8(
            handle.0,
            data.as_ptr(),
            width_i32,
            row_stride,
            height_i32,
            pixel_format,
            &mut jpeg_buf,
            &mut jpeg_len,
        )
    };
    let jpeg_buffer = JpegBuffer(jpeg_buf);
    if rc != 0 {
        return Err(raw_jpeg_error(handle.0, "tj3Compress8 failed"));
    }
    if jpeg_buf.is_null() {
        return Err(invalid_jpeg("tj3Compress8 returned a null buffer"));
    }
    // SAFETY: on success TurboJPEG allocated `jpeg_len` bytes at `jpeg_buf`;
    // the guard frees it after the copy.
    let encoded = unsafe { core::slice::from_raw_parts(jpeg_buffer.0, jpeg_len as usize) };
    let result = encoded.to_vec();
    drop(jpeg_buffer);
    drop(handle);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_params_follow_im_coders_jpeg_defaults() {
        // quality >= 90: 4:4:4, ISLOW (fastdct=0), optimize=1.
        assert_eq!(jpeg_params(92), (raw::TJSAMP_TJSAMP_444, 0, 1), "q92");
        assert_eq!(jpeg_params(91), (raw::TJSAMP_TJSAMP_444, 0, 1), "q91");
        assert_eq!(jpeg_params(100), (raw::TJSAMP_TJSAMP_444, 0, 1), "q100");
        // quality == 90: 4:4:4 but FASTDCT=1 (IM `quality <= 90` rule).
        assert_eq!(jpeg_params(90), (raw::TJSAMP_TJSAMP_444, 1, 1), "q90");
        // quality <= 89: 4:2:0, FASTDCT=1, optimize=1.
        for q in [89u8, 75, 50, 1] {
            assert_eq!(jpeg_params(q), (raw::TJSAMP_TJSAMP_420, 1, 1), "q{q}");
        }
    }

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
