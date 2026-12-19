//! `-colorspace`: converts an image to a target colourspace (spec §4.9).
//!
//! No ICC profile handling exists in Phase 2: profiles are preserved as
//! opaque metadata and conversions are the linear model conversions from
//! `magick_core::convert` (Gray ↔ sRGB/RGB ↔ CMYK, alpha preserved through
//! the channel map). `PixelIntensityMethod::Undefined` for RGB→Gray uses the
//! single centralized rule in [`magick_core::rgb_to_gray`] (Rec.709 luma
//! coefficients pending Task 16 differential confirmation).

use magick_core::{Colorspace, Error, Image};

/// Returns a converted copy of `image` in `target` colourspace.
///
/// Metadata (profiles, properties, artifacts), alpha trait and header
/// descriptive fields are preserved. The input image is never mutated.
pub fn colorspace(image: &Image, target: Colorspace) -> Result<Image, Error> {
    let mut out = image.clone_image();
    out.transform_colorspace(target)?;
    Ok(out)
}
