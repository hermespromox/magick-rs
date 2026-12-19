//! Image codecs for magick-rs.
//!
//! Phase 2 Task 7 (parallel slice): JPEG decode via `turbojpeg`
//! (libjpeg-turbo 3.1.0). The shared `DecodeOptions`/`CoderError`/`decode`/
//! `detect_format` surface follows the plan's Task 5 definitions; PNG/PPM
//! dispatch is wired by Tasks 5/6 in parallel and is not part of this slice.

pub mod error;
mod jpeg;

pub use error::CoderError;
pub use jpeg::cmyk_tj_to_srgb;

use magick_core::{CachePolicy, Limits, Sequence};

/// Options controlling decoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Structural limits (dimensions, memory budget) enforced before allocation.
    pub limits: Limits,
    /// Pixel-cache backend policy (Phase 2: memory only).
    pub cache: CachePolicy,
    /// Decode only the first frame of multi-frame formats.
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

/// Detects the image format from magic bytes, falling back to the hint.
///
/// Magic wins over the hint; the hint is matched case-insensitively as a
/// format name or file extension (`png`, `.jpg`, `jpeg`, `ppm`, `pnm`).
/// Returns `"PNG"`, `"JPEG"`, `"PPM"` or `None`.
pub fn detect_format(bytes: &[u8], hint: Option<&str>) -> Option<&'static str> {
    const PNG_MAGIC: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.starts_with(PNG_MAGIC) {
        return Some("PNG");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("JPEG");
    }
    if bytes.starts_with(b"P5") || bytes.starts_with(b"P6") {
        return Some("PPM");
    }
    hint.and_then(hint_to_format)
}

fn hint_to_format(hint: &str) -> Option<&'static str> {
    let lower = hint.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    let extension = match file_name.rfind('.') {
        Some(dot) => &file_name[dot + 1..],
        None => file_name,
    };
    match extension {
        "png" => Some("PNG"),
        "jpg" | "jpeg" => Some("JPEG"),
        "ppm" | "pnm" => Some("PPM"),
        _ => None,
    }
}

/// Decodes `bytes` into an image sequence.
///
/// JPEG is decoded via `turbojpeg` (Task 7). PNG/PPM dispatch is provided by
/// Tasks 5/6; in this parallel worktree those formats report
/// [`CoderError::UnsupportedFormat`].
pub fn decode(
    bytes: &[u8],
    hint: Option<&str>,
    opts: &DecodeOptions,
) -> Result<Sequence, CoderError> {
    match detect_format(bytes, hint) {
        Some("JPEG") => {
            let image = jpeg::decode_jpeg(bytes, opts)?;
            Sequence::from_frames(vec![image]).map_err(CoderError::Core)
        }
        Some(other) => Err(CoderError::UnsupportedFormat {
            format: other.to_string(),
        }),
        None => Err(CoderError::UnknownFormat {
            hint: hint.map(ToOwned::to_owned),
        }),
    }
}
