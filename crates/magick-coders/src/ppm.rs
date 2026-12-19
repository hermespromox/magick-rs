//! PPM/PGM internal codec (spec §6).
//!
//! Encoding is a deterministic 8-bit binary PPM (`P6`, maxval 255) with the
//! exact header `P6\n<w> <h>\n255\n`: Gray is replicated to RGB, alpha is
//! dropped (a premultiplied image is disassociated first), and CMYK is
//! rejected with `CoderError::UnsupportedColorspace`.
//!
//! Decoding accepts binary `P5` (gray) and `P6` (RGB), with `#` comments
//! between header tokens, maxval `1..=65535`, and maps the samples into Q16
//! `U16` storage via the centralised `quantize` helpers. Dimensions and the
//! payload size are validated before the `Image` is allocated.

use magick_core::{
    quantize, AlphaTrait, CachePolicy, Colorspace, Compression, Depth, Error, Geometry, Image,
    Limits, RowRef, SampleFormat, Sequence,
};

use crate::error::CoderError;
use crate::DecodeOptions;

fn unsupported(colorspace: Colorspace) -> CoderError {
    CoderError::UnsupportedColorspace(colorspace)
}

fn invalid(detail: impl Into<String>) -> CoderError {
    CoderError::InvalidData {
        format: "PPM",
        detail: detail.into(),
    }
}

fn truncated() -> CoderError {
    CoderError::Truncated { format: "PPM" }
}

fn limit_or_core(error: Error) -> CoderError {
    match error {
        Error::DimensionLimitExceeded { .. } | Error::AllocationLimitExceeded { .. } => {
            CoderError::Limit(error)
        }
        other => CoderError::Core(other),
    }
}

/// Disassociates a normalised colour sample from a normalised alpha sample.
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
            // Mirror `convert::apply_alpha`: compute in f64, store back as
            // f32 (`from_normalized_raw`), then quantise to 8 bits.
            let color = f64::from(value);
            let alpha = f64::from(alpha);
            let requantised = disassociate(color, alpha) as f32;
            quantize::normalized_to_u8(f64::from(requantised))
        }
        _ => quantize::normalized_to_u8(f64::from(value)),
    }
}

/// Accumulates one row of RGB8 samples, dropping alpha and replicating Gray.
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
        return Err(invalid(format!(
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
                        let gray = u8_sample(samples[base], alpha, premultiplied);
                        out.extend_from_slice(&[gray, gray, gray]);
                    }
                    Colorspace::SRGB | Colorspace::RGB => {
                        out.push(u8_sample(samples[base], alpha, premultiplied));
                        out.push(u8_sample(samples[base + 1], alpha, premultiplied));
                        out.push(u8_sample(samples[base + 2], alpha, premultiplied));
                    }
                    other => return Err(unsupported(other)),
                }
            }
        }
        RowRef::U16(samples) => {
            for x in 0..width {
                let base = x * channels;
                let alpha = alpha_offset.map(|offset| samples[base + offset]);
                match colorspace {
                    Colorspace::Gray | Colorspace::LinearGray => {
                        let gray = u16_sample(samples[base], alpha, premultiplied);
                        out.extend_from_slice(&[gray, gray, gray]);
                    }
                    Colorspace::SRGB | Colorspace::RGB => {
                        out.push(u16_sample(samples[base], alpha, premultiplied));
                        out.push(u16_sample(samples[base + 1], alpha, premultiplied));
                        out.push(u16_sample(samples[base + 2], alpha, premultiplied));
                    }
                    other => return Err(unsupported(other)),
                }
            }
        }
        RowRef::F32(samples) => {
            for x in 0..width {
                let base = x * channels;
                let alpha = alpha_offset.map(|offset| samples[base + offset]);
                match colorspace {
                    Colorspace::Gray | Colorspace::LinearGray => {
                        let gray = f32_sample(samples[base], alpha, premultiplied);
                        out.extend_from_slice(&[gray, gray, gray]);
                    }
                    Colorspace::SRGB | Colorspace::RGB => {
                        out.push(f32_sample(samples[base], alpha, premultiplied));
                        out.push(f32_sample(samples[base + 1], alpha, premultiplied));
                        out.push(f32_sample(samples[base + 2], alpha, premultiplied));
                    }
                    other => return Err(unsupported(other)),
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn encode_ppm(
    image: &Image,
    _opts: &crate::EncodeOptions,
) -> Result<Vec<u8>, CoderError> {
    let colorspace = image.colorspace();
    match colorspace {
        Colorspace::Gray | Colorspace::LinearGray | Colorspace::SRGB | Colorspace::RGB => {}
        other => return Err(unsupported(other)),
    }
    let width = image.width();
    let height = image.height();
    let mut out = Vec::with_capacity(13 + width as usize * height as usize * 3);
    out.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
    let alpha_offset = image
        .channel_map()
        .offset(magick_core::PixelChannel::Alpha)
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
            width as usize,
            &mut out,
        ) {
            Ok(()) => Ok(()),
            Err(error) => {
                row_error = Some(error);
                Err(Error::UnsupportedOperation("PPM encode row"))
            }
        }
    });
    if let Some(error) = row_error {
        return Err(error);
    }
    walk.map_err(CoderError::Core)?;
    Ok(out)
}

fn skip_space_comments(bytes: &[u8], pos: &mut usize) {
    loop {
        while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        if *pos < bytes.len() && bytes[*pos] == b'#' {
            while *pos < bytes.len() && bytes[*pos] != b'\n' && bytes[*pos] != b'\r' {
                *pos += 1;
            }
        } else {
            break;
        }
    }
}

fn parse_uint(bytes: &[u8], pos: &mut usize) -> Result<u32, CoderError> {
    skip_space_comments(bytes, pos);
    let start = *pos;
    while *pos < bytes.len() && bytes[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if *pos == start {
        if *pos >= bytes.len() {
            return Err(truncated());
        }
        return Err(invalid(format!(
            "expected an integer header token at byte {start}"
        )));
    }
    if *pos < bytes.len() && !bytes[*pos].is_ascii_whitespace() && bytes[*pos] != b'#' {
        return Err(invalid(format!(
            "invalid character in integer header token at byte {}",
            *pos
        )));
    }
    let text = std::str::from_utf8(&bytes[start..*pos])
        .map_err(|_| invalid("non-ASCII integer header token"))?;
    text.parse::<u32>()
        .map_err(|_| invalid(format!("header integer out of range: {text}")))
}

struct Header {
    magic: u8,
    width: u32,
    height: u32,
    maxval: u32,
    payload_offset: usize,
}

fn parse_header(bytes: &[u8]) -> Result<Header, CoderError> {
    if bytes.len() < 2 {
        return Err(truncated());
    }
    let magic = match &bytes[..2] {
        b"P5" => b'5',
        b"P6" => b'6',
        _ => return Err(invalid("unsupported PNM magic (expected P5 or P6)")),
    };
    let mut pos = 2;
    let width = parse_uint(bytes, &mut pos)?;
    let height = parse_uint(bytes, &mut pos)?;
    let maxval = parse_uint(bytes, &mut pos)?;
    if width == 0 || height == 0 {
        return Err(invalid(format!("invalid dimensions {width}x{height}")));
    }
    if !(1..=65_535).contains(&maxval) {
        return Err(invalid(format!("maxval {maxval} outside 1..=65535")));
    }
    // A single whitespace byte terminates the maxval token and starts the
    // raster; tolerate CRLF as one terminator.
    if pos >= bytes.len() {
        return Err(truncated());
    }
    if !bytes[pos].is_ascii_whitespace() {
        return Err(invalid(format!(
            "expected whitespace after maxval at byte {pos}"
        )));
    }
    let terminator = bytes[pos];
    pos += 1;
    if terminator == b'\r' && pos < bytes.len() && bytes[pos] == b'\n' {
        pos += 1;
    }
    Ok(Header {
        magic,
        width,
        height,
        maxval,
        payload_offset: pos,
    })
}

pub(crate) fn decode_ppm(bytes: &[u8], opts: &DecodeOptions) -> Result<Sequence, CoderError> {
    if opts.cache != CachePolicy::Memory {
        return Err(CoderError::Core(Error::UnsupportedOperation(
            "non-memory cache policy",
        )));
    }
    let header = parse_header(bytes)?;
    let channels: usize = if header.magic == b'5' { 1 } else { 3 };
    let sample_bytes: u64 = if header.maxval <= 255 { 1 } else { 2 };
    let required = u64::from(header.width)
        .checked_mul(u64::from(header.height))
        .and_then(|v| v.checked_mul(channels as u64))
        .and_then(|v| v.checked_mul(sample_bytes))
        .ok_or_else(|| invalid("image dimensions overflow"))?;
    let available = (bytes.len() - header.payload_offset) as u64;
    if required > available {
        return Err(truncated());
    }

    let depth = if header.maxval <= 255 {
        Depth::BITS_8
    } else {
        Depth::BITS_16
    };
    let colorspace = if header.magic == b'5' {
        Colorspace::Gray
    } else {
        Colorspace::SRGB
    };
    let limits: &Limits = &opts.limits;
    let mut image = Image::new(
        Geometry {
            width: header.width,
            height: header.height,
        },
        colorspace,
        AlphaTrait::None,
        SampleFormat::U16,
        depth,
        limits,
    )
    .map_err(limit_or_core)?;
    {
        let image_header = image.header_mut();
        image_header.magick = Some("PPM".to_string());
        image_header.compression = Compression::None;
    }

    let payload = &bytes[header.payload_offset..];
    let width = header.width as usize;
    let maxval = f64::from(header.maxval);
    let row_len = width * channels;
    let mut row = vec![0u16; row_len];
    let mut cursor = 0usize;
    for y in 0..header.height {
        for value in &mut row {
            let raw = if sample_bytes == 1 {
                let raw = u32::from(payload[cursor]);
                cursor += 1;
                raw
            } else {
                let raw = u32::from(u16::from_be_bytes([payload[cursor], payload[cursor + 1]]));
                cursor += 2;
                raw
            };
            if raw > header.maxval {
                return Err(invalid(format!(
                    "sample value {raw} exceeds maxval {} at row {y}",
                    header.maxval
                )));
            }
            *value = quantize::normalized_to_u16(f64::from(raw) / maxval);
        }
        image
            .write_row(y, RowRef::U16(&row))
            .map_err(CoderError::Core)?;
    }
    Sequence::from_frames(vec![image]).map_err(CoderError::Core)
}
