//! Codec boundary for magick-rs (spec §6).
//!
//! Task 5 implements the PNG decoder (`png =0.18.1`) and the shared
//! `CoderError`/`DecodeOptions`/format-detection surface. JPEG and PPM
//! coders are wired in later tasks (7 and 6 respectively) and currently
//! report `CoderError::UnsupportedFormat` when dispatched.

mod error;
mod jpeg;
mod png;
mod ppm;

pub use error::CoderError;
pub use jpeg::cmyk_tj_to_srgb;

use magick_core::{CachePolicy, Limits, Sequence};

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

/// Decodes `bytes` into a single-frame [`Sequence`].
///
/// Format is detected from magic bytes, falling back to `hint` (extension or
/// format name). PNG is implemented in Phase 2 Task 5; JPEG/PPM dispatch
/// returns `CoderError::UnsupportedFormat` until Tasks 7/6.
pub fn decode(
    bytes: &[u8],
    hint: Option<&str>,
    opts: &DecodeOptions,
) -> Result<Sequence, CoderError> {
    match detect_format(bytes, hint) {
        Some("PNG") => png::decode_png(bytes, opts),
        Some("JPEG") => jpeg::decode_jpeg(bytes, opts)
            .and_then(|image| Sequence::from_frames(vec![image]).map_err(CoderError::Core)),
        Some("PPM") => Err(CoderError::UnsupportedFormat {
            format: "PPM".to_string(),
        }),
        _ => Err(CoderError::UnknownFormat {
            hint: hint.map(str::to_string),
        }),
    }
}
