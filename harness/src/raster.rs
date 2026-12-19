//! Canonical raster representation shared by recording and comparison.
//!
//! Every raster output is decoded to a format-independent width/height,
//! colorspace and sample storage (`U8`, `U16` or `F32`) before comparison.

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
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Colorspace {
    Gray,
    GrayAlpha,
    RGB,
    RGBA,
    CMYK,
    CMYKA,
    Unknown,
}

impl Colorspace {
    /// Number of interleaved channels per pixel.
    pub fn channels(self) -> u32 {
        match self {
            Colorspace::Gray => 1,
            Colorspace::GrayAlpha => 2,
            Colorspace::RGB => 3,
            Colorspace::RGBA => 4,
            Colorspace::CMYK => 4,
            Colorspace::CMYKA => 5,
            Colorspace::Unknown => 0,
        }
    }
}

/// Canonical decoded image.
#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub colorspace: Colorspace,
    pub storage: SampleStorage,
}

/// Shape-only view used to report divergences.
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
pub struct RasterShape {
    pub width: u32,
    pub height: u32,
    pub colorspace: Colorspace,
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
            0 => Colorspace::Gray,
            1 => Colorspace::GrayAlpha,
            2 => Colorspace::RGB,
            3 => Colorspace::RGBA,
            4 => Colorspace::CMYK,
            5 => Colorspace::CMYKA,
            _ => Colorspace::Unknown,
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

fn supported_format(hint: &str) -> bool {
    matches!(
        hint,
        "png"
            | "jpeg"
            | "jpg"
            | "gif"
            | "tiff"
            | "tif"
            | "webp"
            | "bmp"
            | "pnm"
            | "ppm"
            | "pgm"
            | "pbm"
            | "pam"
    )
}

/// PAM (P7) fallback decoder.
///
/// The `image` crate's PNM decoder rejects alpha and CMYK PAM tuples, so P7
/// is parsed here. Header fields are validated for consistency: non-zero
/// dimensions, `MAXVAL` in `1..=65535`, and `DEPTH` matching `TUPLTYPE`.
/// CMYK and CMYKA samples are converted to RGB/RGBA so Phase 1 records them as
/// `RGB`/`RGBA`, using the standard normalized formula
/// `R = (1 - C) * (1 - K)`, `G = (1 - M) * (1 - K)`, `B = (1 - Y) * (1 - K)`
/// (alpha is copied unchanged).
fn parse_pam(bytes: &[u8]) -> Result<Raster, String> {
    let end = bytes
        .windows(b"ENDHDR".len())
        .position(|window| window == b"ENDHDR")
        .ok_or("decode error: PAM missing ENDHDR")?;
    let header = std::str::from_utf8(&bytes[..end]).map_err(|e| format!("decode error: {e}"))?;
    let mut width = None;
    let mut height = None;
    let mut depth = None;
    let mut maxval = None;
    let mut tupltype: Option<String> = None;
    for line in header.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("WIDTH") => width = parts.next().and_then(|v| v.parse::<u32>().ok()),
            Some("HEIGHT") => height = parts.next().and_then(|v| v.parse::<u32>().ok()),
            Some("DEPTH") => depth = parts.next().and_then(|v| v.parse::<u32>().ok()),
            Some("MAXVAL") => maxval = parts.next().and_then(|v| v.parse::<u32>().ok()),
            Some("TUPLTYPE") => tupltype = Some(parts.collect::<Vec<_>>().join("_")),
            _ => {}
        }
    }
    let (width, height, depth, maxval) = (
        width.ok_or("decode error: PAM missing WIDTH")?,
        height.ok_or("decode error: PAM missing HEIGHT")?,
        depth.ok_or("decode error: PAM missing DEPTH")?,
        maxval.ok_or("decode error: PAM missing MAXVAL")?,
    );
    if width == 0 || height == 0 {
        return Err("decode error: PAM dimensions must be non-zero".to_string());
    }
    if maxval == 0 || maxval > 65535 {
        return Err("decode error: PAM MAXVAL out of range".to_string());
    }

    #[derive(Clone, Copy)]
    enum Tuple {
        Gray,
        GrayAlpha,
        Rgb,
        Rgba,
        Cmyk,
        CmykAlpha,
    }
    impl Tuple {
        fn source_depth(self) -> u32 {
            match self {
                Tuple::Gray => 1,
                Tuple::GrayAlpha => 2,
                Tuple::Rgb => 3,
                Tuple::Rgba => 4,
                Tuple::Cmyk => 4,
                Tuple::CmykAlpha => 5,
            }
        }
        fn output_colorspace(self) -> Colorspace {
            match self {
                Tuple::Gray => Colorspace::Gray,
                Tuple::GrayAlpha => Colorspace::GrayAlpha,
                Tuple::Rgb | Tuple::Cmyk => Colorspace::RGB,
                Tuple::Rgba | Tuple::CmykAlpha => Colorspace::RGBA,
            }
        }
    }
    let tuple = match tupltype.as_deref() {
        Some("BLACKANDWHITE") | Some("GRAYSCALE") => Tuple::Gray,
        Some("GRAYSCALE_ALPHA") => Tuple::GrayAlpha,
        Some("RGB") => Tuple::Rgb,
        Some("RGB_ALPHA") => Tuple::Rgba,
        Some("CMYK") => Tuple::Cmyk,
        Some("CMYK_ALPHA") => Tuple::CmykAlpha,
        None => match depth {
            1 => Tuple::Gray,
            2 => Tuple::GrayAlpha,
            3 => Tuple::Rgb,
            4 => Tuple::Rgba,
            other => return Err(format!("decode error: unsupported PAM depth {other}")),
        },
        Some(other) => return Err(format!("decode error: unsupported PAM TUPLTYPE {other}")),
    };
    if depth != tuple.source_depth() {
        return Err(format!(
            "decode error: PAM DEPTH {depth} inconsistent with TUPLTYPE (expected {})",
            tuple.source_depth()
        ));
    }
    let colorspace = tuple.output_colorspace();
    let output_channels = colorspace.channels() as usize;

    let mut data_start = end + b"ENDHDR".len();
    // Consume exactly one line terminator; the first sample byte may be 0x0a/0x0d.
    if data_start < bytes.len() && bytes[data_start] == b'\r' {
        data_start += 1;
    }
    if data_start < bytes.len() && bytes[data_start] == b'\n' {
        data_start += 1;
    }
    let data = &bytes[data_start..];
    let sample_bytes = if maxval <= 255 { 1 } else { 2 };
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or("decode error: PAM dimensions overflow")?;
    let samples = pixel_count
        .checked_mul(depth as usize)
        .ok_or("decode error: PAM dimensions overflow")?;
    let needed = samples
        .checked_mul(sample_bytes)
        .ok_or("decode error: PAM dimensions overflow")?;
    if data.len() < needed {
        return Err("decode error: truncated PAM data".to_string());
    }

    let raw: Vec<u32> = if sample_bytes == 1 {
        data[..needed].iter().map(|&b| u32::from(b)).collect()
    } else {
        data[..needed]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u32::from(u16::from_be_bytes(*c)))
            .collect()
    };
    if let Some(&bad) = raw.iter().find(|&&value| value > maxval) {
        return Err(format!(
            "decode error: PAM sample {bad} exceeds MAXVAL {maxval}"
        ));
    }
    let out_max = if sample_bytes == 1 { 255.0 } else { 65535.0 };
    let scale = out_max / f64::from(maxval);
    let output: Vec<u32> = match tuple {
        Tuple::Cmyk | Tuple::CmykAlpha => {
            let step = tuple.source_depth() as usize;
            let with_alpha = matches!(tuple, Tuple::CmykAlpha);
            let max = f64::from(maxval);
            let to_out = |value: f64| (value * out_max).round().clamp(0.0, out_max) as u32;
            raw.chunks_exact(step)
                .flat_map(|pixel| {
                    let c = f64::from(pixel[0]) / max;
                    let m = f64::from(pixel[1]) / max;
                    let y = f64::from(pixel[2]) / max;
                    let k = f64::from(pixel[3]) / max;
                    // Normalized CMYK → RGB: R=(1-C)(1-K), G=(1-M)(1-K), B=(1-Y)(1-K).
                    let mut out = vec![
                        to_out((1.0 - c) * (1.0 - k)),
                        to_out((1.0 - m) * (1.0 - k)),
                        to_out((1.0 - y) * (1.0 - k)),
                    ];
                    if with_alpha {
                        out.push(to_out(f64::from(pixel[4]) / max));
                    }
                    out
                })
                .collect()
        }
        _ => raw
            .iter()
            .map(|&value| (f64::from(value) * scale).round() as u32)
            .collect(),
    };
    debug_assert_eq!(output.len(), pixel_count * output_channels);
    let storage = if sample_bytes == 1 {
        SampleStorage::U8(output.iter().map(|&v| v as u8).collect())
    } else {
        SampleStorage::U16(output.iter().map(|&v| v as u16).collect())
    };
    Ok(Raster {
        width,
        height,
        colorspace,
        storage,
    })
}

/// Decode encoded image bytes to a canonical raster.
///
/// `format_hint` only gates which formats the harness accepts; the actual
/// decoding uses the `image` crate's format detection. Animated images yield
/// their first frame. CMYK sources are converted to RGB by `image` and thus
/// recorded as `RGB` in Phase 1. PAM (`P7`) is parsed locally only because the
/// `image` PNM decoder rejects alpha and CMYK tuples; CMYK PAM is converted to
/// RGB with the formula documented on `parse_pam`.
pub fn decode_to_raster(bytes: &[u8], format_hint: &str) -> Result<Raster, String> {
    let hint = format_hint.trim().to_ascii_lowercase();
    if !supported_format(&hint) {
        return Err(format!("unsupported format: {format_hint}"));
    }
    if bytes.starts_with(b"P7") {
        return parse_pam(bytes);
    }
    let image = image::load_from_memory(bytes).map_err(|e| format!("decode error: {e}"))?;
    let (width, height) = (image.width(), image.height());
    let decoded = match image {
        image::DynamicImage::ImageLuma8(img) => {
            (Colorspace::Gray, SampleStorage::U8(img.into_raw()))
        }
        image::DynamicImage::ImageLumaA8(img) => {
            (Colorspace::GrayAlpha, SampleStorage::U8(img.into_raw()))
        }
        image::DynamicImage::ImageRgb8(img) => (Colorspace::RGB, SampleStorage::U8(img.into_raw())),
        image::DynamicImage::ImageRgba8(img) => {
            (Colorspace::RGBA, SampleStorage::U8(img.into_raw()))
        }
        image::DynamicImage::ImageLuma16(img) => {
            (Colorspace::Gray, SampleStorage::U16(img.into_raw()))
        }
        image::DynamicImage::ImageLumaA16(img) => {
            (Colorspace::GrayAlpha, SampleStorage::U16(img.into_raw()))
        }
        image::DynamicImage::ImageRgb16(img) => {
            (Colorspace::RGB, SampleStorage::U16(img.into_raw()))
        }
        image::DynamicImage::ImageRgba16(img) => {
            (Colorspace::RGBA, SampleStorage::U16(img.into_raw()))
        }
        image::DynamicImage::ImageRgb32F(img) => {
            (Colorspace::RGB, SampleStorage::F32(img.into_raw()))
        }
        image::DynamicImage::ImageRgba32F(img) => {
            (Colorspace::RGBA, SampleStorage::F32(img.into_raw()))
        }
        _ => return Err("decode error: unsupported sample layout".to_string()),
    };
    Ok(Raster {
        width,
        height,
        colorspace: decoded.0,
        storage: decoded.1,
    })
}
