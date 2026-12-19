//! Codec boundary for magick-rs (spec §6).
//!
//! PNG decode/encode (`png =0.18.1`) and PPM/PGM (`P5`/`P6`) decode plus
//! binary PPM (`P6`, maxval 255) encode are implemented, along with the
//! shared `CoderError`/`DecodeOptions`/`EncodeOptions`/format-detection
//! value. JPEG decode/encode use `turbojpeg` (libjpeg-turbo 3.1.0).

mod error;
mod jpeg;
mod png;
mod ppm;
mod sample_convert;

pub use error::CoderError;
pub use jpeg::{cmyk_tj_to_srgb, encode_jpeg};

use magick_core::{CachePolicy, Error, Image, Limits, Sequence};

/// Options controlling decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Structural limits (dimensions and memory budget) enforced before
    /// allocation.
    pub limits: Limits,
    /// Pixel cache policy; Phase 2 supports [`CachePolicy::Memory`] only.
    pub cache: CachePolicy,
    /// Decode only the first frame of multi-frame inputs (default `true`).
    ///
    /// Phase 2 always produces a single-frame sequence; an APNG with several
    /// frames yields its first frame for either value of this flag.
    pub first_frame_only: bool,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            cache: CachePolicy::Memory,
            first_frame_only: true,
        }
    }
}

/// Detects the input format from magic bytes, then from the filename/format
/// hint. Returns `"PNG"`, `"JPEG"`, `"PPM"` or `None`.
pub fn detect_format(bytes: &[u8], hint: Option<&str>) -> Option<&'static str> {
    const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.starts_with(&PNG_MAGIC) {
        return Some("PNG");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("JPEG");
    }
    if bytes.starts_with(b"P5") || bytes.starts_with(b"P6") {
        return Some("PPM");
    }
    let hint = hint?;
    let lowered = hint.to_ascii_lowercase();
    let file_part = lowered.rsplit('/').next().unwrap_or(lowered.as_str());
    let extension = match file_part.rfind('.') {
        Some(index) => &file_part[index + 1..],
        None => file_part,
    };
    match extension {
        "png" => Some("PNG"),
        "jpg" | "jpeg" => Some("JPEG"),
        "ppm" | "pnm" => Some("PPM"),
        _ => None,
    }
}

/// Options controlling encode.
///
/// `Default` gives `quality: None`, `strip: false`, `progressive: false`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EncodeOptions {
    /// JPEG quality (`1..=100`, `None` = ImageMagick default 92); no effect
    /// on PNG/PPM in Phase 2.
    pub quality: Option<u8>,
    /// Metadata stripping was already applied upstream by `magick-ops`; the
    /// encoders in Phase 2 never emit metadata chunks.
    pub strip: bool,
    /// Progressive JPEG output (Phase 2 CLI never sets it); no effect on
    /// PNG/PPM.
    pub progressive: bool,
}

/// Decodes `bytes` into a single-frame [`Sequence`].
///
/// Format is detected from magic bytes, falling back to `hint` (extension or
/// format name). PNG and PPM/PGM (P5/P6) are implemented; JPEG dispatch
/// returns `CoderError::UnsupportedFormat` until Task 7.
pub fn decode(
    bytes: &[u8],
    hint: Option<&str>,
    opts: &DecodeOptions,
) -> Result<Sequence, CoderError> {
    match detect_format(bytes, hint) {
        Some("PNG") => png::decode_png(bytes, opts),
        Some("JPEG") => jpeg::decode_jpeg(bytes, opts)
            .and_then(|image| Sequence::from_frames(vec![image]).map_err(CoderError::Core)),
        Some("PPM") => ppm::decode_ppm(bytes, opts),
        _ => Err(CoderError::UnknownFormat {
            hint: hint.map(str::to_string),
        }),
    }
}

/// Encodes `image` to `format` (case-insensitive: `"png"`, `"ppm"`/`"pnm"`,
/// `"jpeg"`/`"jpg"`).
///
/// Any other format name returns
/// `CoderError::UnsupportedFormat { format }` carrying the caller's string.
pub fn encode(image: &Image, format: &str, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError> {
    match format.to_ascii_lowercase().as_str() {
        "png" => png::encode_png(image, opts),
        "ppm" | "pnm" => ppm::encode_ppm(image, opts),
        "jpeg" | "jpg" => jpeg::encode_jpeg(image, opts),
        _ => Err(CoderError::UnsupportedFormat {
            format: format.to_string(),
        }),
    }
}

/// Encodes `image` as PNG (see [`encode`] and spec §6.2).
pub fn encode_png(image: &Image, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError> {
    png::encode_png(image, opts)
}

/// Encodes `image` as binary PPM (`P6`, maxval 255).
pub fn encode_ppm(image: &Image, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError> {
    ppm::encode_ppm(image, opts)
}

/// Encodes a single-frame sequence to `format`.
///
/// Phase 2 accepts exactly one frame; an empty sequence reports
/// `CoderError::Core(Error::SequenceEmpty)` and a multi-frame sequence
/// `CoderError::Core(Error::UnsupportedOperation(..))`. Unknown formats
/// return `CoderError::UnsupportedFormat` before frame validation.
pub fn encode_sequence(
    seq: &Sequence,
    format: &str,
    opts: &EncodeOptions,
) -> Result<Vec<u8>, CoderError> {
    match format.to_ascii_lowercase().as_str() {
        "png" | "ppm" | "pnm" | "jpeg" | "jpg" => {}
        _ => {
            return Err(CoderError::UnsupportedFormat {
                format: format.to_string(),
            })
        }
    }
    if seq.is_empty() {
        return Err(CoderError::Core(Error::SequenceEmpty));
    }
    if seq.len() > 1 {
        return Err(CoderError::Core(Error::UnsupportedOperation(
            "multi-frame sequence encode",
        )));
    }
    encode(&seq.frames()[0], format, opts)
}
