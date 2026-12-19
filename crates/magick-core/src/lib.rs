//! Core image model types for magick-rs.
//!
//! Phase 2 Task 2 delivers the value layer: geometry and `-resize` geometry,
//! samples/depth/quantize, channels and masks, colorspaces/alpha, errors and
//! the shared CLI option parsers. Task 3 adds the image model: `Image` /
//! `ImageHeader`, `Metadata`, `Sequence`, the row/region `PixelCache` trait,
//! `MemoryCache`, COW `Cache`/`Storage`, `Limits`/`CachePolicy`, invariants
//! `validate()` and minimal colour/alpha conversions. Task 4 adds the
//! canonical projection: [`Image::to_canonical`], [`Image::from_canonical`]
//! and `Sequence::to_canonical` map the model to/from the frozen
//! `magick-canonical` DTO used by the differential harness.

pub mod cache;
pub mod canonical;
pub mod channel;
pub mod colorspace;
pub mod convert;
pub mod error;
pub mod geometry;
pub mod image;
pub mod limits;
pub mod metadata;
pub mod pixel;
pub mod sample;
pub mod sequence;

pub use cache::{
    Cache, FileBackend, MemoryCache, PixelCache, PixelGeometry, RowMut, RowRef, Storage, TiledCache,
};
pub use canonical::{check_canonical_size, CanonicalOptions};
pub use channel::{ChannelEntry, ChannelMap, ChannelMask, PixelChannel, PixelTrait};
pub use colorspace::{parse_colorspace, AlphaTrait, Colorspace, PixelIntensityMethod};
pub use convert::{
    associate_alpha, cmyk_to_rgb, disassociate_alpha, gray_to_rgb, rgb_to_cmyk, rgb_to_gray,
    transform_colorspace, ColorTransform,
};
pub use error::{Error, Result};
pub use geometry::{
    BoxMode, Geometry, PageGeometry, Point, Region, ResizeGeometry, Resolution, ResolutionUnits,
};
pub use image::{
    Compression, DisposeOp, Image, ImageClass, ImageHeader, Orientation, RenderingIntent,
};
pub use limits::{CachePolicy, Limits};
pub use metadata::{Metadata, Profile, ProfileName};
pub use pixel::{Pixel, PixelMut, PixelRef};
pub use sample::{parse_depth, parse_quality, quantize, Depth, Sample, SampleFormat};
pub use sequence::Sequence;
