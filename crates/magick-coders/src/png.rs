//! PNG decoder built on `png =0.18.1` (spec §6.2).
//!
//! Decoding runs with `Transformations::IDENTITY`: the crate exposes the
//! file's raw color type, bit depth, palette indices and packed sub-byte
//! samples, and this module performs palette/tRNS expansion and scaling
//! itself. Output is always `SampleFormat::U16` (Q16 semantics) with
//! `ImageHeader::depth` set to the source bit depth (1/2/4/8/16).
//!
//! All dimensions and the output allocation are validated against
//! `DecodeOptions::limits` before the `Image` is allocated. `png::Limits` is
//! raised from its 64 MiB default to the same memory budget so the crate's
//! own intermediate allocations are bounded too.
//!
//! Phase 2 decodes only the first frame. For APNG inputs with multiple
//! frames, the first frame is returned whether `first_frame_only` is `true`
//! or `false` (a single-frame `Sequence`); APNG sub-frame compositing is
//! documented as out of scope for the vertical slice.

use std::io::Cursor;

use magick_core::{
    quantize, AlphaTrait, CachePolicy, Colorspace, Compression, Depth, Error, Geometry, Image,
    Limits, Metadata, RowRef, SampleFormat, Sequence,
};
use png::{ColorType, DecodingError, Transformations};

use crate::error::CoderError;
use crate::DecodeOptions;

/// How raw PNG samples are expanded into direct `U16` channels.
enum Kind {
    Gray {
        /// Raw sample value (source bit depth units) treated as transparent.
        transparent: Option<u32>,
    },
    GrayAlpha,
    Rgb {
        /// Raw 16-bit channel values treated as transparent.
        transparent: Option<[u16; 3]>,
    },
    Rgba,
    Indexed {
        /// Raw PLTE bytes (3 per entry).
        palette: Vec<u8>,
        /// Raw tRNS alpha bytes (1 per palette entry), if present.
        trns: Option<Vec<u8>>,
    },
}

struct Layout {
    colorspace: Colorspace,
    alpha_trait: AlphaTrait,
    out_channels: usize,
    kind: Kind,
}

fn invalid(detail: impl Into<String>) -> CoderError {
    CoderError::InvalidData {
        format: "PNG",
        detail: detail.into(),
    }
}

fn limit_or_core(error: Error) -> CoderError {
    match error {
        Error::DimensionLimitExceeded { .. } | Error::AllocationLimitExceeded { .. } => {
            CoderError::Limit(error)
        }
        other => CoderError::Core(other),
    }
}

fn classify_png_error(error: DecodingError, limits: &Limits) -> CoderError {
    match error {
        DecodingError::LimitsExceeded => CoderError::Limit(Error::AllocationLimitExceeded {
            required_bytes: limits.max_memory_bytes.saturating_add(1),
            limit_bytes: limits.max_memory_bytes,
        }),
        DecodingError::IoError(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            CoderError::Truncated { format: "PNG" }
        }
        DecodingError::IoError(error) => invalid(error.to_string()),
        DecodingError::Format(error) => {
            let message = error.to_string();
            // Conditions produced by a file cut short: missing chunk bytes,
            // missing IDAT/IEND, or a zlib stream that ends prematurely.
            let truncated = message.contains("does not have enough data")
                || message.contains("IDAT or fdAT chunk is missing")
                || message.contains("Chunk length wrong")
                || message.contains("Corrupt deflate stream");
            if truncated {
                CoderError::Truncated { format: "PNG" }
            } else {
                invalid(message)
            }
        }
        DecodingError::Parameter(error) => invalid(error.to_string()),
    }
}

fn validate_dimensions(width: u32, height: u32, limits: &Limits) -> Result<(), CoderError> {
    if width == 0 || height == 0 {
        return Err(invalid(format!("invalid dimensions {width}x{height}")));
    }
    let dimension_error = || {
        CoderError::Limit(Error::DimensionLimitExceeded {
            width,
            height,
            max_width: limits.max_width,
            max_height: limits.max_height,
        })
    };
    if width > limits.max_width || height > limits.max_height {
        return Err(dimension_error());
    }
    if let Some(max_pixels) = limits.max_pixels {
        if u64::from(width) * u64::from(height) > max_pixels {
            return Err(dimension_error());
        }
    }
    Ok(())
}

fn validate_allocation(
    width: u32,
    height: u32,
    channels: usize,
    budget: u64,
) -> Result<(), CoderError> {
    let required = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|v| v.checked_mul(channels as u64))
        .and_then(|v| v.checked_mul(SampleFormat::U16.bytes() as u64))
        .ok_or(CoderError::Limit(Error::AllocationLimitExceeded {
            required_bytes: u64::MAX,
            limit_bytes: budget,
        }))?;
    if required > budget {
        return Err(CoderError::Limit(Error::AllocationLimitExceeded {
            required_bytes: required,
            limit_bytes: budget,
        }));
    }
    Ok(())
}

/// `png 0.18` already normalises grayscale `tRNS`: for bit depths `< 16` it
/// keeps a single byte (the raw sample value), for 16-bit a big-endian
/// 2-byte value.
fn parse_trns_gray(trns: &[u8], depth: u8) -> Result<u32, CoderError> {
    if depth == 16 {
        if trns.len() != 2 {
            return Err(invalid(format!(
                "tRNS chunk for 16-bit grayscale must be 2 bytes, got {}",
                trns.len()
            )));
        }
        Ok(u32::from(u16::from_be_bytes([trns[0], trns[1]])))
    } else {
        if trns.len() != 1 {
            return Err(invalid(format!(
                "tRNS chunk for sub-16-bit grayscale must be 1 byte, got {}",
                trns.len()
            )));
        }
        Ok(u32::from(trns[0]))
    }
}

/// `png 0.18` normalises RGB `tRNS`: three raw bytes for bit depths `< 16`,
/// three big-endian `u16` values for 16-bit images.
fn parse_trns_rgb(trns: &[u8], depth: u8) -> Result<[u16; 3], CoderError> {
    if depth == 16 {
        if trns.len() != 6 {
            return Err(invalid(format!(
                "tRNS chunk for 16-bit RGB must be 6 bytes, got {}",
                trns.len()
            )));
        }
        Ok([
            u16::from_be_bytes([trns[0], trns[1]]),
            u16::from_be_bytes([trns[2], trns[3]]),
            u16::from_be_bytes([trns[4], trns[5]]),
        ])
    } else {
        if trns.len() != 3 {
            return Err(invalid(format!(
                "tRNS chunk for sub-16-bit RGB must be 3 bytes, got {}",
                trns.len()
            )));
        }
        Ok([u16::from(trns[0]), u16::from(trns[1]), u16::from(trns[2])])
    }
}

fn determine_layout(
    color_type: ColorType,
    depth: u8,
    trns: Option<&[u8]>,
    palette: Option<&[u8]>,
) -> Result<Layout, CoderError> {
    match color_type {
        ColorType::Grayscale => match trns {
            Some(trns) => Ok(Layout {
                colorspace: Colorspace::Gray,
                alpha_trait: AlphaTrait::Straight,
                out_channels: 2,
                kind: Kind::Gray {
                    transparent: Some(parse_trns_gray(trns, depth)?),
                },
            }),
            None => Ok(Layout {
                colorspace: Colorspace::Gray,
                alpha_trait: AlphaTrait::None,
                out_channels: 1,
                kind: Kind::Gray { transparent: None },
            }),
        },
        ColorType::GrayscaleAlpha => Ok(Layout {
            colorspace: Colorspace::Gray,
            alpha_trait: AlphaTrait::Straight,
            out_channels: 2,
            kind: Kind::GrayAlpha,
        }),
        ColorType::Rgb => match trns {
            Some(trns) => Ok(Layout {
                colorspace: Colorspace::SRGB,
                alpha_trait: AlphaTrait::Straight,
                out_channels: 4,
                kind: Kind::Rgb {
                    transparent: Some(parse_trns_rgb(trns, depth)?),
                },
            }),
            None => Ok(Layout {
                colorspace: Colorspace::SRGB,
                alpha_trait: AlphaTrait::None,
                out_channels: 3,
                kind: Kind::Rgb { transparent: None },
            }),
        },
        ColorType::Rgba => Ok(Layout {
            colorspace: Colorspace::SRGB,
            alpha_trait: AlphaTrait::Straight,
            out_channels: 4,
            kind: Kind::Rgba,
        }),
        ColorType::Indexed => {
            let palette = palette.ok_or_else(|| invalid("indexed PNG is missing PLTE"))?;
            if palette.is_empty() || palette.len() % 3 != 0 {
                return Err(invalid(format!(
                    "invalid PLTE length {} (must be a non-zero multiple of 3)",
                    palette.len()
                )));
            }
            let has_trns = trns.is_some();
            Ok(Layout {
                colorspace: Colorspace::SRGB,
                alpha_trait: if has_trns {
                    AlphaTrait::Straight
                } else {
                    AlphaTrait::None
                },
                out_channels: if has_trns { 4 } else { 3 },
                kind: Kind::Indexed {
                    palette: palette.to_vec(),
                    trns: trns.map(<[u8]>::to_vec),
                },
            })
        }
    }
}

/// Reads raw samples out of one de-filtered scan line.
struct RowReader<'a> {
    line: &'a [u8],
    src_channels: usize,
    depth: u8,
}

impl RowReader<'_> {
    /// Raw sample at pixel `x`, source channel `c`, in source bit-depth units.
    fn raw(&self, x: usize, c: usize) -> u32 {
        match self.depth {
            16 => {
                let i = (x * self.src_channels + c) * 2;
                u32::from(u16::from_be_bytes([self.line[i], self.line[i + 1]]))
            }
            8 => u32::from(self.line[x * self.src_channels + c]),
            d => {
                // Sub-byte depths only exist for single-channel (Gray/Indexed).
                let d = d as usize;
                let bit_index = x * d;
                let byte = self.line[bit_index / 8];
                let shift = 8 - d - (bit_index % 8);
                u32::from((byte >> shift) & ((1u8 << d) - 1))
            }
        }
    }
}

fn to_u16(raw: u32, depth: u8, depth_meta: Depth) -> u16 {
    match depth {
        16 => raw as u16,
        8 => quantize::u8_to_u16(raw as u8),
        _ => {
            let normalized = quantize::depth_to_normalized(raw, depth_meta);
            quantize::normalized_to_u16(normalized)
        }
    }
}

fn decode_row(
    line: &[u8],
    width: usize,
    src_channels: usize,
    depth: u8,
    depth_meta: Depth,
    layout: &Layout,
) -> Result<Vec<u16>, CoderError> {
    let needed = match depth {
        16 => width
            .checked_mul(src_channels)
            .and_then(|v| v.checked_mul(2))
            .ok_or_else(|| invalid("row size overflow"))?,
        8 => width
            .checked_mul(src_channels)
            .ok_or_else(|| invalid("row size overflow"))?,
        d => {
            let bits = width
                .checked_mul(d as usize)
                .ok_or_else(|| invalid("row size overflow"))?;
            bits.div_ceil(8)
        }
    };
    if line.len() < needed {
        return Err(invalid(format!(
            "scan line too short: expected at least {needed} bytes, got {}",
            line.len()
        )));
    }
    let reader = RowReader {
        line,
        src_channels,
        depth,
    };
    let out_channels = layout.out_channels;
    let mut out = vec![0u16; width * out_channels];
    match &layout.kind {
        Kind::Gray { transparent } => {
            for x in 0..width {
                let raw = reader.raw(x, 0);
                let gray = to_u16(raw, depth, depth_meta);
                match transparent {
                    Some(transparent) => {
                        let alpha = if raw == *transparent { 0 } else { 65_535 };
                        out[x * 2] = gray;
                        out[x * 2 + 1] = alpha;
                    }
                    None => out[x] = gray,
                }
            }
        }
        Kind::GrayAlpha => {
            for x in 0..width {
                out[x * 2] = to_u16(reader.raw(x, 0), depth, depth_meta);
                out[x * 2 + 1] = to_u16(reader.raw(x, 1), depth, depth_meta);
            }
        }
        Kind::Rgb { transparent } => {
            for x in 0..width {
                let r = reader.raw(x, 0);
                let g = reader.raw(x, 1);
                let b = reader.raw(x, 2);
                let base = x * out_channels;
                out[base] = to_u16(r, depth, depth_meta);
                out[base + 1] = to_u16(g, depth, depth_meta);
                out[base + 2] = to_u16(b, depth, depth_meta);
                if let Some([tr, tg, tb]) = transparent {
                    let alpha = if r == u32::from(*tr) && g == u32::from(*tg) && b == u32::from(*tb)
                    {
                        0
                    } else {
                        65_535
                    };
                    out[base + 3] = alpha;
                }
            }
        }
        Kind::Rgba => {
            for x in 0..width {
                let base = x * 4;
                for c in 0..4 {
                    out[base + c] = to_u16(reader.raw(x, c), depth, depth_meta);
                }
            }
        }
        Kind::Indexed { palette, trns } => {
            for x in 0..width {
                let index = reader.raw(x, 0) as usize;
                let palette_offset = index * 3;
                if palette_offset + 3 > palette.len() {
                    return Err(invalid(format!(
                        "palette index {index} out of range ({} entries)",
                        palette.len() / 3
                    )));
                }
                let r = palette[palette_offset];
                let g = palette[palette_offset + 1];
                let b = palette[palette_offset + 2];
                let base = x * out_channels;
                out[base] = quantize::u8_to_u16(r);
                out[base + 1] = quantize::u8_to_u16(g);
                out[base + 2] = quantize::u8_to_u16(b);
                if let Some(trns) = trns {
                    let alpha = trns.get(index).copied().unwrap_or(255);
                    out[base + 3] = quantize::u8_to_u16(alpha);
                }
            }
        }
    }
    Ok(out)
}

fn collect_metadata(info: &png::Info<'static>) -> Metadata {
    let mut metadata = Metadata::default();
    if let Some(icc) = &info.icc_profile {
        let _ = metadata.set_profile("icc", icc.as_ref().to_vec());
    }
    if let Some(exif) = &info.exif_metadata {
        let _ = metadata.set_profile("exif", exif.as_ref().to_vec());
    }
    for chunk in &info.uncompressed_latin1_text {
        let key = chunk.keyword.to_ascii_lowercase();
        metadata.set_property(&key, chunk.text.clone());
    }
    for chunk in &info.compressed_latin1_text {
        if let Ok(text) = chunk.get_text() {
            let key = chunk.keyword.to_ascii_lowercase();
            metadata.set_property(&key, text);
        }
    }
    for chunk in &info.utf8_text {
        if chunk.keyword.eq_ignore_ascii_case("XML:com.adobe.xmp") {
            if let Ok(text) = chunk.get_text() {
                let _ = metadata.set_profile("xmp", text.into_bytes());
            }
        } else if let Ok(text) = chunk.get_text() {
            let key = chunk.keyword.to_ascii_lowercase();
            metadata.set_property(&key, text);
        }
    }
    metadata
}

struct PngPlan {
    color: ColorType,
    channels: usize,
    sixteen_bit: bool,
}

fn encode_plan(image: &Image) -> Result<PngPlan, CoderError> {
    let colorspace = image.colorspace();
    let alpha = image.alpha_trait();
    let (color, channels) = match colorspace {
        Colorspace::Gray | Colorspace::LinearGray => match alpha {
            AlphaTrait::None => (ColorType::Grayscale, 1),
            _ => (ColorType::GrayscaleAlpha, 2),
        },
        Colorspace::SRGB | Colorspace::RGB => match alpha {
            AlphaTrait::None => (ColorType::Rgb, 3),
            _ => (ColorType::Rgba, 4),
        },
        other => return Err(CoderError::UnsupportedColorspace(other)),
    };
    Ok(PngPlan {
        color,
        channels,
        sixteen_bit: image.depth().bits() > 8,
    })
}

fn encode_error(error: png::EncodingError) -> CoderError {
    invalid(error.to_string())
}

fn append_row(
    row: RowRef<'_>,
    plan: &PngPlan,
    width: usize,
    out: &mut Vec<u8>,
) -> Result<(), CoderError> {
    let expected = width * plan.channels;
    if row.len() != expected {
        return Err(invalid(format!(
            "row length {} does not match {width}x{}",
            row.len(),
            plan.channels
        )));
    }
    match row {
        RowRef::U8(samples) => {
            if plan.sixteen_bit {
                for &sample in samples {
                    out.extend_from_slice(&quantize::u8_to_u16(sample).to_be_bytes());
                }
            } else {
                out.extend_from_slice(samples);
            }
        }
        RowRef::U16(samples) => {
            if plan.sixteen_bit {
                for &sample in samples {
                    out.extend_from_slice(&sample.to_be_bytes());
                }
            } else {
                for &sample in samples {
                    out.push(quantize::u16_to_u8(sample));
                }
            }
        }
        RowRef::F32(samples) => {
            if plan.sixteen_bit {
                for &sample in samples {
                    let value = quantize::normalized_to_u16(f64::from(sample));
                    out.extend_from_slice(&value.to_be_bytes());
                }
            } else {
                for &sample in samples {
                    out.push(quantize::normalized_to_u8(f64::from(sample)));
                }
            }
        }
    }
    Ok(())
}

/// Encodes `image` as PNG.
///
/// The color type is derived from the model's colorspace and alpha trait
/// (`Gray`/`LinearGray` → Grayscale/GrayscaleAlpha, `SRGB`/`RGB` →
/// RGB/RGBA); `CMYK` and other spaces are rejected with
/// `CoderError::UnsupportedColorspace`. The bit depth is 8 when
/// `image.depth() <= 8`, otherwise 16. `EncodeOptions` (`quality`, `strip`,
/// `progressive`) have no effect on PNG in Phase 2: no metadata chunks are
/// emitted and the output is deterministic.
pub(crate) fn encode_png(
    image: &Image,
    _opts: &crate::EncodeOptions,
) -> Result<Vec<u8>, CoderError> {
    let plan = encode_plan(image)?;
    let width = image.width();
    let height = image.height();
    let mut data = Vec::with_capacity(
        width as usize * height as usize * plan.channels * if plan.sixteen_bit { 2 } else { 1 },
    );
    let mut row_error: Option<CoderError> = None;
    let walk = image.pixels().for_each_row(&mut |_y, row| {
        if row_error.is_some() {
            return Ok(());
        }
        match append_row(row, &plan, width as usize, &mut data) {
            Ok(()) => Ok(()),
            Err(error) => {
                row_error = Some(error);
                Err(Error::UnsupportedOperation("PNG encode row"))
            }
        }
    });
    if let Some(error) = row_error {
        return Err(error);
    }
    walk.map_err(CoderError::Core)?;

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(plan.color);
        encoder.set_depth(if plan.sixteen_bit {
            png::BitDepth::Sixteen
        } else {
            png::BitDepth::Eight
        });
        encoder.set_compression(png::Compression::Balanced);
        let mut writer = encoder.write_header().map_err(encode_error)?;
        writer.write_image_data(&data).map_err(encode_error)?;
        writer.finish().map_err(encode_error)?;
    }
    Ok(out)
}

pub(crate) fn decode_png(bytes: &[u8], opts: &DecodeOptions) -> Result<Sequence, CoderError> {
    if opts.cache != CachePolicy::Memory {
        return Err(CoderError::Core(Error::UnsupportedOperation(
            "non-memory cache policy",
        )));
    }
    let limits = &opts.limits;
    let png_budget = usize::try_from(limits.max_memory_bytes).unwrap_or(usize::MAX);
    let mut decoder =
        png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: png_budget });
    decoder.set_transformations(Transformations::IDENTITY);

    // Validate dimensions as soon as IHDR is parsed, before `read_info`
    // allocates the crate's internal unfiltering buffers.
    let (header_width, header_height) = {
        let header = decoder
            .read_header_info()
            .map_err(|error| classify_png_error(error, limits))?;
        (header.width, header.height)
    };
    validate_dimensions(header_width, header_height, limits)?;

    let mut reader = decoder
        .read_info()
        .map_err(|error| classify_png_error(error, limits))?;
    let info = reader.info().clone();
    let width = info.width;
    let height = info.height;
    validate_dimensions(width, height, limits)?;

    let depth_bits = info.bit_depth as u8;
    let depth_meta = Depth::new(depth_bits).map_err(CoderError::Core)?;
    let layout = determine_layout(
        info.color_type,
        depth_bits,
        info.trns.as_deref(),
        info.palette.as_deref(),
    )?;
    validate_allocation(width, height, layout.out_channels, limits.max_memory_bytes)?;

    let output_size =
        reader
            .output_buffer_size()
            .ok_or(CoderError::Limit(Error::AllocationLimitExceeded {
                required_bytes: u64::MAX,
                limit_bytes: limits.max_memory_bytes,
            }))?;
    if output_size as u64 > limits.max_memory_bytes {
        return Err(CoderError::Limit(Error::AllocationLimitExceeded {
            required_bytes: output_size as u64,
            limit_bytes: limits.max_memory_bytes,
        }));
    }

    let mut raw = vec![0u8; output_size];
    let frame = reader
        .next_frame(&mut raw)
        .map_err(|error| classify_png_error(error, limits))?;
    if frame.width != width
        || frame.height != height
        || frame.color_type != info.color_type
        || frame.bit_depth != info.bit_depth
    {
        return Err(invalid(
            "animated PNG sub-frames are not supported in Phase 2",
        ));
    }
    // Read through to IEND so a file truncated after its pixel data is
    // reported as truncated instead of silently accepted.
    reader
        .finish()
        .map_err(|error| classify_png_error(error, limits))?;

    let mut image = Image::new(
        Geometry { width, height },
        layout.colorspace,
        layout.alpha_trait,
        SampleFormat::U16,
        depth_meta,
        limits,
    )
    .map_err(limit_or_core)?;
    {
        let header = image.header_mut();
        header.magick = Some("PNG".to_string());
        header.compression = Compression::Zip;
        header.metadata = collect_metadata(&info);
    }

    let src_channels = info.color_type.samples();
    let line_size = frame.line_size;
    for y in 0..height {
        let start = y as usize * line_size;
        let end = start + line_size;
        let line = raw
            .get(start..end)
            .ok_or_else(|| invalid("decoded frame buffer shorter than declared"))?;
        let out_row = decode_row(
            line,
            width as usize,
            src_channels,
            depth_bits,
            depth_meta,
            &layout,
        )?;
        image
            .write_row(y, RowRef::U16(&out_row))
            .map_err(CoderError::Core)?;
    }

    Sequence::from_frames(vec![image]).map_err(CoderError::Core)
}
