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

fn parse_ascii_ppm(bytes: &[u8]) -> Result<Raster, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("decode error: {e}"))?;
    let mut tokens = text
        .lines()
        .map(|line| line.split('#').next().unwrap_or(""))
        .flat_map(|line| line.split_whitespace())
        .collect::<Vec<_>>()
        .into_iter();
    let magic = tokens.next().ok_or("decode error: empty PNM")?;
    if magic != "P2" && magic != "P3" {
        return Err("decode error: not an ASCII PPM".to_string());
    }
    let width: u32 = tokens
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or("decode error: bad PPM width")?;
    let height: u32 = tokens
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or("decode error: bad PPM height")?;
    let maxval: u32 = tokens
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or("decode error: bad PPM maxval")?;
    if maxval == 0 {
        return Err("decode error: PPM maxval must be non-zero".to_string());
    }
    let count = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(3))
        .ok_or("decode error: PPM dimensions overflow")?;
    let values: Vec<u32> = tokens
        .take(count)
        .map(|t| t.parse::<u32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("decode error: bad PPM sample: {e}"))?;
    if values.len() != count {
        return Err("decode error: truncated ASCII PPM".to_string());
    }
    let storage = if maxval <= 255 {
        let scaled = values
            .into_iter()
            .map(|v| ((u64::from(v) * 255 + u64::from(maxval) / 2) / u64::from(maxval)) as u8)
            .collect();
        SampleStorage::U8(scaled)
    } else {
        let scaled = values
            .into_iter()
            .map(|v| ((u64::from(v) * 65535 + u64::from(maxval) / 2) / u64::from(maxval)) as u16)
            .collect();
        SampleStorage::U16(scaled)
    };
    Ok(Raster {
        width,
        height,
        colorspace: Colorspace::RGB,
        storage,
    })
}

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
    if maxval == 0 || maxval > 65535 {
        return Err("decode error: unsupported PAM maxval".to_string());
    }
    let colorspace = match tupltype.as_deref() {
        Some("BLACKANDWHITE") | Some("GRAYSCALE") => Colorspace::Gray,
        Some("GRAYSCALE_ALPHA") => Colorspace::GrayAlpha,
        Some("RGB") => Colorspace::RGB,
        Some("RGB_ALPHA") => Colorspace::RGBA,
        Some("CMYK") => Colorspace::CMYK,
        Some("CMYK_ALPHA") => Colorspace::CMYKA,
        _ => match depth {
            1 => Colorspace::Gray,
            2 => Colorspace::GrayAlpha,
            3 => Colorspace::RGB,
            4 => Colorspace::RGBA,
            _ => Colorspace::Unknown,
        },
    };
    let mut data_start = end + b"ENDHDR".len();
    while data_start < bytes.len() && (bytes[data_start] == b'\n' || bytes[data_start] == b'\r') {
        data_start += 1;
    }
    let data = &bytes[data_start..];
    let sample_bytes = if maxval <= 255 { 1 } else { 2 };
    let samples = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(depth as usize))
        .ok_or("decode error: PAM dimensions overflow")?;
    let needed = samples
        .checked_mul(sample_bytes)
        .ok_or("decode error: PAM dimensions overflow")?;
    if data.len() < needed {
        return Err("decode error: truncated PAM data".to_string());
    }
    let storage = if sample_bytes == 1 {
        let scale = if maxval == 255 {
            1.0
        } else {
            255.0 / f64::from(maxval)
        };
        SampleStorage::U8(
            data[..needed]
                .iter()
                .map(|&b| (f64::from(b) * scale).round() as u8)
                .collect(),
        )
    } else {
        let scale = if maxval == 65535 {
            1.0
        } else {
            65535.0 / f64::from(maxval)
        };
        SampleStorage::U16(
            data[..needed]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| (f64::from(u16::from_be_bytes(*c)) * scale).round() as u16)
                .collect(),
        )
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
/// recorded as `RGB` in Phase 1. Two PNM cases that `image` cannot express are
/// parsed here: PAM headers (the `image` PNM decoder rejects RGBA/alpha and
/// CMYK tuples) and ASCII PPM bodies declared with the `ppm` hint.
pub fn decode_to_raster(bytes: &[u8], format_hint: &str) -> Result<Raster, String> {
    let hint = format_hint.trim().to_ascii_lowercase();
    if !supported_format(&hint) {
        return Err(format!("unsupported format: {format_hint}"));
    }
    if bytes.starts_with(b"P7") {
        return parse_pam(bytes);
    }
    if hint == "ppm" && (bytes.starts_with(b"P2") || bytes.starts_with(b"P3")) {
        return parse_ascii_ppm(bytes);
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
