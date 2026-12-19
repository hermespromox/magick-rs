//! `-strip`: removes profiles and properties, retaining transient artifacts
//! and all pixel data (spec §7.2, plan Task 10).

use magick_core::Image;

/// Returns a stripped copy of `image`.
///
/// Profiles and properties are cleared by [`magick_core::Metadata::strip`];
/// artifacts, pixels, depth and all other header fields are unchanged. The
/// input image is never mutated.
pub fn strip(image: &Image) -> Image {
    let mut out = image.clone_image();
    out.metadata_mut().strip();
    out
}
