//! Phase 2 operations consumed by the CLI (spec §4.9, §7).
//!
//! Implemented surface: `-colorspace`, `-depth`, `-strip` and the `-quality`
//! header helper. Parsing of option values lives in `magick-core`
//! (`parse_colorspace`, `parse_depth`, `parse_quality`); this crate receives
//! already-parsed types. No codec dependency: `magick-ops` depends only on
//! `magick-core` (+ `thiserror`).
//!
//! Parity note: differential parity with ImageMagick for these operations is
//! **not** claimed until recorded cases exist (Task 16); unit tests validate
//! model semantics only.

pub mod colorspace;
pub mod depth;
pub mod resize;
pub mod strip;

pub use colorspace::colorspace;
pub use depth::depth;
pub use resize::resize;
pub use strip::strip;

use magick_core::{Error, Image};

/// Sets the image quality hint (`1..=100`) on a cloned image.
///
/// Encoders (JPEG) consume `header.quality`. Values outside `1..=100` return
/// [`Error::InvalidOptionValue`] with `option: "quality"` and never panic.
/// The input image is left untouched.
pub fn set_quality(image: &Image, quality: u8) -> Result<Image, Error> {
    if !(1..=100).contains(&quality) {
        return Err(Error::InvalidOptionValue {
            option: "quality",
            value: quality.to_string(),
        });
    }
    let mut out = image.clone_image();
    out.header_mut().quality = quality;
    Ok(out)
}
