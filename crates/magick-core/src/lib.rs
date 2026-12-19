//! Core image model types for magick-rs.
//!
//! Phase 2 Task 2 delivers the value layer: geometry and `-resize` geometry,
//! samples/depth/quantize, channels and masks, colorspaces/alpha, errors and
//! the shared CLI option parsers. Higher-level model objects (`Image`,
//! `ImageHeader`, caches, metadata) are added in later tasks.

pub mod channel;
pub mod colorspace;
pub mod error;
pub mod geometry;
pub mod sample;

pub use channel::{ChannelEntry, ChannelMap, ChannelMask, PixelChannel, PixelTrait};
pub use colorspace::{parse_colorspace, AlphaTrait, Colorspace, PixelIntensityMethod};
pub use error::{Error, Result};
pub use geometry::{
    BoxMode, Geometry, PageGeometry, PixelGeometry, Point, Region, ResizeGeometry, Resolution,
    ResolutionUnits,
};
pub use sample::{parse_depth, parse_quality, quantize, Depth, Sample, SampleFormat};
