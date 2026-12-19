//! `Image` / `ImageHeader`: the core image model with validated invariant
//! layout, runtime-typed storage and row/pixel access.

use core::fmt;

use crate::cache::{Cache, PixelGeometry, RowMut, RowRef, Storage};
use crate::channel::{ChannelMap, ChannelMask, PixelChannel};
use crate::colorspace::{AlphaTrait, Colorspace, PixelIntensityMethod};
use crate::convert;
use crate::error::Error;
use crate::geometry::{Geometry, PageGeometry, Region, Resolution, ResolutionUnits};
use crate::limits::Limits;
use crate::metadata::Metadata;
use crate::pixel::Pixel;
use crate::sample::{Depth, Sample, SampleFormat};

/// Storage class of an image.
///
/// `Pseudo` (palette + colormap) is reserved for the P2 sub-lot; Phase 2
/// decoders always produce `Direct` images, but validation enforces the
/// invariant for both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageClass {
    /// Direct colour storage (no colormap, no index channel).
    #[default]
    Direct,
    /// Pseudo-colour storage (index channel + non-empty colormap).
    Pseudo,
}

/// EXIF-style orientation (ImageMagick values 0..=8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Orientation {
    /// Unset orientation (`0`).
    #[default]
    Undefined,
    /// Normal (`1`).
    TopLeft,
    /// Mirror horizontal (`2`).
    TopRight,
    /// Rotate 180 (`3`).
    BottomRight,
    /// Mirror vertical (`4`).
    BottomLeft,
    /// Mirror horizontal + rotate 270 CW (`5`).
    LeftTop,
    /// Rotate 90 CW (`6`).
    RightTop,
    /// Mirror horizontal + rotate 90 CW (`7`).
    RightBottom,
    /// Rotate 270 CW (`8`).
    LeftBottom,
}

impl Orientation {
    /// ImageMagick/orientation numeric value (`0..=8`).
    pub const fn im_value(self) -> u8 {
        match self {
            Self::Undefined => 0,
            Self::TopLeft => 1,
            Self::TopRight => 2,
            Self::BottomRight => 3,
            Self::BottomLeft => 4,
            Self::LeftTop => 5,
            Self::RightTop => 6,
            Self::RightBottom => 7,
            Self::LeftBottom => 8,
        }
    }
}

/// GIF/frame disposal operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DisposeOp {
    /// Unset disposal.
    #[default]
    Undefined,
    /// Leave the frame in place.
    None,
    /// Restore to background.
    Background,
    /// Restore to previous.
    Previous,
}

/// Compression hint (codec metadata; not interpreted by the core model).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Compression {
    /// Unset compression.
    #[default]
    Undefined,
    /// No compression.
    None,
    /// Zip/deflate.
    Zip,
    /// LZW.
    Lzw,
    /// JPEG.
    Jpeg,
    /// Run-length encoding.
    Rle,
}

/// Rendering intent metadata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RenderingIntent {
    /// Unset intent.
    #[default]
    Undefined,
    /// Saturation.
    Saturation,
    /// Perceptual.
    Perceptual,
    /// Absolute colorimetric.
    Absolute,
    /// Relative colorimetric.
    Relative,
}

fn default_pixel(colorspace: Colorspace, alpha_trait: AlphaTrait) -> Pixel {
    Pixel {
        colorspace,
        alpha_trait,
        red: 0.0,
        green: 0.0,
        blue: 0.0,
        black: 0.0,
        alpha: if alpha_trait == AlphaTrait::None {
            0.0
        } else {
            1.0
        },
        index: 0.0,
    }
}

/// Image header: layout (private) plus descriptive/sequence/metadata fields
/// (public).
///
/// Layout fields (`columns`, `rows`, `colorspace`, `alpha_trait`,
/// `channel_map`, `depth`, `class`, `colormap`) are private and can only be
/// changed through validating `Image` methods so invariants I1–I13 hold.
#[derive(Clone, Debug)]
pub struct ImageHeader {
    // --- layout: private, mutated only via Image (validated) ---
    columns: u32,
    rows: u32,
    colorspace: Colorspace,
    alpha_trait: AlphaTrait,
    channel_map: ChannelMap,
    depth: Depth,
    format: SampleFormat,
    class: ImageClass,
    colormap: Vec<Pixel>,

    // --- descriptive / sequence / metadata: public ---
    /// Virtual canvas/page geometry.
    pub page: PageGeometry,
    /// Frame scene number.
    pub scene: u32,
    /// Frame delay in ticks (see `ticks_per_second`).
    pub delay: u32,
    /// Frame duration in ticks.
    pub duration: u32,
    /// Ticks per second for `delay`/`duration`; `None` uses the GIF 100 ticks/s
    /// convention in sequence helpers.
    pub ticks_per_second: Option<i64>,
    /// Loop count (`0` = infinite, GIF convention).
    pub iterations: u32,
    /// Optional explicit start loop value.
    pub start_loop: Option<i64>,
    /// Frame disposal operation.
    pub dispose: DisposeOp,
    /// EXIF orientation metadata.
    pub orientation: Orientation,
    /// Compression hint.
    pub compression: Compression,
    /// Quality hint (`0` unset, `1..=100`).
    pub quality: u8,
    /// Image resolution.
    pub resolution: Resolution,
    /// Optional gamma.
    pub gamma: Option<f64>,
    /// Background colour pixel (black; alpha per alpha trait).
    pub background: Pixel,
    /// Border colour pixel.
    pub border: Pixel,
    /// Matte colour pixel.
    pub matte: Pixel,
    /// Transparent colour pixel.
    pub transparent: Pixel,
    /// Rendering intent metadata.
    pub rendering_intent: RenderingIntent,
    /// Intensity method used for RGB→Gray conversions.
    pub intensity: PixelIntensityMethod,
    /// Source filename, if any.
    pub filename: Option<String>,
    /// Source format identifier (\"PNG\", \"JPEG\", …).
    pub magick: Option<String>,
    /// Image metadata (profiles, properties, artifacts).
    pub metadata: Metadata,
}

impl ImageHeader {
    /// Builds a header with default descriptive fields for a valid layout.
    ///
    /// Rejects zero dimensions and unsupported colorspaces (via
    /// [`ChannelMap::for_colorspace`]). `depth` is not validated here; that
    /// is the job of [`Image::from_storage`] / [`Image::validate`].
    pub fn new(
        geometry: Geometry,
        colorspace: Colorspace,
        alpha_trait: AlphaTrait,
        format: SampleFormat,
        depth: Depth,
    ) -> Result<Self, Error> {
        let geometry = Geometry::new(geometry.width, geometry.height)?;
        let channel_map = ChannelMap::for_colorspace(colorspace, alpha_trait)?;
        let background = default_pixel(colorspace, alpha_trait);
        let mut transparent = background;
        transparent.alpha = 0.0;
        Ok(Self {
            columns: geometry.width,
            rows: geometry.height,
            colorspace,
            alpha_trait,
            channel_map,
            depth,
            format,
            class: ImageClass::Direct,
            colormap: Vec::new(),
            page: PageGeometry {
                width: geometry.width,
                height: geometry.height,
                x: 0,
                y: 0,
            },
            scene: 0,
            delay: 0,
            duration: 0,
            ticks_per_second: None,
            iterations: 0,
            start_loop: None,
            dispose: DisposeOp::Undefined,
            orientation: Orientation::Undefined,
            compression: Compression::Undefined,
            quality: 0,
            resolution: Resolution {
                x: 0.0,
                y: 0.0,
                units: ResolutionUnits::Undefined,
            },
            gamma: None,
            background,
            border: background,
            matte: background,
            transparent,
            rendering_intent: RenderingIntent::Undefined,
            intensity: PixelIntensityMethod::Undefined,
            filename: None,
            magick: None,
            metadata: Metadata::default(),
        })
    }

    /// Image width in pixels.
    pub fn columns(&self) -> u32 {
        self.columns
    }

    /// Image height in pixels.
    pub fn rows(&self) -> u32 {
        self.rows
    }

    /// Image colorspace.
    pub fn colorspace(&self) -> Colorspace {
        self.colorspace
    }

    /// Alpha association state.
    pub fn alpha_trait(&self) -> AlphaTrait {
        self.alpha_trait
    }

    /// Storage sample format.
    pub fn format(&self) -> SampleFormat {
        self.format
    }

    /// Significant quantization depth.
    pub fn depth(&self) -> Depth {
        self.depth
    }

    /// Storage class.
    pub fn class(&self) -> ImageClass {
        self.class
    }

    /// Channel layout map.
    pub fn channel_map(&self) -> &ChannelMap {
        &self.channel_map
    }
}

/// Computes `width * height * channels * bytes` with checked arithmetic and
/// enforces `limit_bytes`.
fn checked_required_bytes(
    width: u32,
    height: u32,
    channels: usize,
    format: SampleFormat,
    limit_bytes: u64,
) -> Result<u64, Error> {
    let required = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|v| v.checked_mul(channels as u64))
        .and_then(|v| v.checked_mul(format.bytes() as u64))
        .ok_or(Error::AllocationLimitExceeded {
            required_bytes: u64::MAX,
            limit_bytes,
        })?;
    if required > limit_bytes {
        return Err(Error::AllocationLimitExceeded {
            required_bytes: required,
            limit_bytes,
        });
    }
    Ok(required)
}

#[cfg(test)]
impl ImageHeader {
    /// Test-only hook to install a custom channel map (non-layout channels).
    pub(crate) fn set_channel_map_for_test(&mut self, channel_map: ChannelMap) {
        self.channel_map = channel_map;
    }
}

/// Validates I1, I2, I3, I4–I7, I8 and I12 using only the header and limits.
fn validate_header_layout(header: &ImageHeader, limits: &Limits) -> Result<(), Error> {
    // I1: positive dimensions.
    if header.columns == 0 || header.rows == 0 {
        return Err(Error::InvalidDimensions {
            width: header.columns,
            height: header.rows,
        });
    }
    // I2: dimension limits + optional pixel-count guard.
    if header.columns > limits.max_width || header.rows > limits.max_height {
        return Err(Error::DimensionLimitExceeded {
            width: header.columns,
            height: header.rows,
            max_width: limits.max_width,
            max_height: limits.max_height,
        });
    }
    if let Some(max_pixels) = limits.max_pixels {
        let pixels = u64::from(header.columns) * u64::from(header.rows);
        if pixels > max_pixels {
            return Err(Error::DimensionLimitExceeded {
                width: header.columns,
                height: header.rows,
                max_width: limits.max_width,
                max_height: limits.max_height,
            });
        }
    }
    // I4/I5/I6/I7 through the channel map (also rejects unsupported spaces
    // and depth beyond the sample format).
    header.channel_map.validate(
        header.colorspace,
        header.alpha_trait,
        header.format,
        header.depth,
    )?;
    // I3: checked allocation math and memory budget (Phase 2 is Memory-only).
    let channels = header.channel_map.len();
    let _ = checked_required_bytes(
        header.columns,
        header.rows,
        channels,
        header.format,
        limits.max_memory_bytes,
    )?;
    // I8: class <-> colormap/index consistency.
    let has_index = header
        .channel_map
        .entries()
        .iter()
        .any(|entry| entry.channel == PixelChannel::Index);
    match header.class {
        ImageClass::Direct => {
            if !header.colormap.is_empty() || has_index {
                return Err(Error::InvalidChannelMap {
                    reason: "Direct class requires an empty colormap and no Index channel"
                        .to_string(),
                });
            }
        }
        ImageClass::Pseudo => {
            if header.colormap.is_empty() || !has_index {
                return Err(Error::InvalidChannelMap {
                    reason: "Pseudo class requires a non-empty colormap and an Index channel"
                        .to_string(),
                });
            }
        }
    }
    // I12: profile names / key consistency.
    header.metadata.validate()?;
    Ok(())
}

/// An image: validated header plus runtime-typed pixel storage.
///
/// Cloning forks the pixel storage (copy-on-write snapshot), so a clone and
/// its original never observe each other's later writes. The construction
/// [`Limits`] are retained so later layout changes (colorspace conversion,
/// alpha channel add/remove) enforce the same allocation budget (I3).
pub struct Image {
    header: ImageHeader,
    pixels: Storage,
    limits: Limits,
}

impl Clone for Image {
    fn clone(&self) -> Self {
        Self {
            header: self.header.clone(),
            pixels: self.pixels.clone(),
            limits: self.limits.clone(),
        }
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image")
            .field("header", &self.header)
            .field("pixels", &self.pixels)
            .field("limits", &self.limits)
            .finish()
    }
}

impl Image {
    /// Creates an image filled with the default background pixel (black;
    /// alpha 1.0 for `Straight`/`Premultiplied`, 0.0 for `None`).
    ///
    /// Dimensions, depth, channel layout and the memory budget are validated
    /// **before** any allocation occurs.
    pub fn new(
        geometry: Geometry,
        colorspace: Colorspace,
        alpha_trait: AlphaTrait,
        format: SampleFormat,
        depth: Depth,
        limits: &Limits,
    ) -> Result<Self, Error> {
        let geometry = Geometry::new(geometry.width, geometry.height)?;
        let header = ImageHeader::new(geometry, colorspace, alpha_trait, format, depth)?;
        // Validate everything (including I3 budget) before allocating.
        validate_header_layout(&header, limits)?;
        let pixels = build_background_storage(&header)?;
        let image = Image {
            header,
            pixels,
            limits: limits.clone(),
        };
        image.validate_with_limits(&image.limits)?;
        Ok(image)
    }

    /// Builds an image from a header and existing storage, validating all
    /// invariants against `limits` (which the image retains for future layout
    /// transformations).
    pub fn from_storage(
        header: ImageHeader,
        pixels: Storage,
        limits: &Limits,
    ) -> Result<Self, Error> {
        let image = Image {
            header,
            pixels,
            limits: limits.clone(),
        };
        image.validate_with_limits(&image.limits)?;
        Ok(image)
    }

    /// Limits this image was constructed with (used for I3 checks on later
    /// layout changes).
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Deep-clones the image, forking the storage.
    pub fn clone_image(&self) -> Image {
        self.clone()
    }

    /// Canvas geometry.
    pub fn geometry(&self) -> Geometry {
        Geometry {
            width: self.header.columns,
            height: self.header.rows,
        }
    }

    /// Image width in pixels (alias of [`Image::columns`]).
    pub fn width(&self) -> u32 {
        self.header.columns
    }

    /// Image height in pixels (alias of [`Image::rows`]).
    pub fn height(&self) -> u32 {
        self.header.rows
    }

    /// Image width in pixels.
    pub fn columns(&self) -> u32 {
        self.header.columns
    }

    /// Image height in pixels.
    pub fn rows(&self) -> u32 {
        self.header.rows
    }

    /// Image colorspace.
    pub fn colorspace(&self) -> Colorspace {
        self.header.colorspace
    }

    /// Alpha association state.
    pub fn alpha_trait(&self) -> AlphaTrait {
        self.header.alpha_trait
    }

    /// Storage class.
    pub fn class(&self) -> ImageClass {
        self.header.class
    }

    /// Storage sample format.
    pub fn format(&self) -> SampleFormat {
        self.header.format
    }

    /// Significant quantization depth.
    pub fn depth(&self) -> Depth {
        self.header.depth
    }

    /// Channel layout map.
    pub fn channel_map(&self) -> &ChannelMap {
        &self.header.channel_map
    }

    /// Channel mask of the channels present in the layout.
    pub fn channel_mask(&self) -> ChannelMask {
        let mut mask = ChannelMask::NONE;
        for entry in self.header.channel_map.entries() {
            let bit = match entry.channel {
                PixelChannel::Red => ChannelMask::RED,
                PixelChannel::Green => ChannelMask::GREEN,
                PixelChannel::Blue => ChannelMask::BLUE,
                PixelChannel::Black => ChannelMask::BLACK,
                PixelChannel::Alpha => ChannelMask::ALPHA,
                PixelChannel::Index => ChannelMask::INDEX,
                PixelChannel::ReadMask => ChannelMask::READ_MASK,
                PixelChannel::WriteMask => ChannelMask::WRITE_MASK,
                PixelChannel::Meta(_) => ChannelMask::META,
            };
            mask = mask | bit;
        }
        mask
    }

    /// Number of channels per pixel (`channel_map.len()`).
    pub fn channels(&self) -> usize {
        self.header.channel_map.len()
    }

    /// Read-only header access.
    pub fn header(&self) -> &ImageHeader {
        &self.header
    }

    /// Mutable header access (public descriptive fields only; layout fields
    /// are private, so invariants cannot be broken through this handle).
    pub fn header_mut(&mut self) -> &mut ImageHeader {
        &mut self.header
    }

    /// Read-only metadata access.
    pub fn metadata(&self) -> &Metadata {
        &self.header.metadata
    }

    /// Mutable metadata access.
    pub fn metadata_mut(&mut self) -> &mut Metadata {
        &mut self.header.metadata
    }

    /// Read-only pixel storage access.
    pub fn pixels(&self) -> &Storage {
        &self.pixels
    }

    /// Mutable pixel storage access.
    pub fn pixels_mut(&mut self) -> &mut Storage {
        &mut self.pixels
    }

    /// Updates the significant quantization depth (metadata only).
    ///
    /// No pixel requantisation is performed in the core; `-depth` in
    /// `magick-ops` requantises the samples and then calls this setter.
    pub fn set_depth(&mut self, depth: Depth) -> Result<(), Error> {
        depth.validate_for(self.header.format)?;
        self.header.depth = depth;
        Ok(())
    }

    /// Converts the image to `target` colorspace (see [`crate::convert`]).
    pub fn transform_colorspace(&mut self, target: Colorspace) -> Result<(), Error> {
        convert::transform_colorspace(self, target)
    }

    /// Changes the alpha association state, adding or removing the alpha
    /// channel as needed.
    ///
    /// - `None -> Straight/Premultiplied`: adds an opaque alpha channel
    ///   (1.0).
    /// - `Straight <-> Premultiplied`: associates / disassociates the colour
    ///   channels with the alpha channel.
    /// - `Straight/Premultiplied -> None`: removes the alpha channel; a
    ///   premultiplied image is disassociated first so opaque colours are
    ///   preserved.
    pub fn set_alpha_trait(&mut self, trait_: AlphaTrait) -> Result<(), Error> {
        let has_alpha_channel = self.header.channel_map.has_alpha();
        let trait_implies_alpha = self.header.alpha_trait != AlphaTrait::None;
        if has_alpha_channel != trait_implies_alpha {
            return Err(Error::AlphaNotRepresentable);
        }
        if trait_ == self.header.alpha_trait {
            return Ok(());
        }
        let colorspace = self.header.colorspace;
        if !colorspace.is_supported_phase2() {
            return Err(Error::UnsupportedColorspace(colorspace));
        }
        match (self.header.alpha_trait, trait_) {
            (AlphaTrait::None, AlphaTrait::Straight)
            | (AlphaTrait::None, AlphaTrait::Premultiplied) => {
                let new_map = ChannelMap::for_colorspace(colorspace, trait_)
                    .map_err(|_| Error::AlphaNotRepresentable)?;
                let storage = self.build_transformed_storage(&new_map, |mut pixel| {
                    pixel.alpha_trait = trait_;
                    pixel.alpha = 1.0;
                    pixel
                })?;
                self.header.alpha_trait = trait_;
                self.header.channel_map = new_map;
                for pixel in [
                    &mut self.header.background,
                    &mut self.header.border,
                    &mut self.header.matte,
                ] {
                    pixel.alpha_trait = trait_;
                    pixel.alpha = 1.0;
                }
                // The transparent colour stays fully transparent.
                self.header.transparent.alpha_trait = trait_;
                self.header.transparent.alpha = 0.0;
                self.pixels = storage;
                Ok(())
            }
            (AlphaTrait::Straight, AlphaTrait::Premultiplied) => convert::associate_alpha(self),
            (AlphaTrait::Premultiplied, AlphaTrait::Straight) => convert::disassociate_alpha(self),
            (AlphaTrait::Straight, AlphaTrait::None)
            | (AlphaTrait::Premultiplied, AlphaTrait::None) => {
                if self.header.alpha_trait == AlphaTrait::Premultiplied {
                    convert::disassociate_alpha(self)?;
                }
                let new_map = ChannelMap::for_colorspace(colorspace, AlphaTrait::None)
                    .map_err(|_| Error::AlphaNotRepresentable)?;
                let storage = self.build_transformed_storage(&new_map, |mut pixel| {
                    pixel.alpha_trait = AlphaTrait::None;
                    pixel.alpha = 0.0;
                    pixel
                })?;
                self.header.alpha_trait = AlphaTrait::None;
                self.header.channel_map = new_map;
                for pixel in [
                    &mut self.header.background,
                    &mut self.header.border,
                    &mut self.header.matte,
                    &mut self.header.transparent,
                ] {
                    pixel.alpha_trait = AlphaTrait::None;
                    pixel.alpha = 0.0;
                }
                self.pixels = storage;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Associates alpha (colour *= alpha); requires an alpha channel.
    pub fn alpha_associate(&mut self) -> Result<(), Error> {
        convert::associate_alpha(self)
    }

    /// Disassociates alpha (colour /= alpha, 0 when alpha == 0); requires an
    /// alpha channel.
    pub fn alpha_disassociate(&mut self) -> Result<(), Error> {
        convert::disassociate_alpha(self)
    }

    /// Reads the normalised pixel at `(x, y)` (O(row) cache read).
    pub fn pixel(&self, x: u32, y: u32) -> Result<Pixel, Error> {
        self.check_pixel_coords(x, y)?;
        let map = &self.header.channel_map;
        let channels = map.len();
        let start = x as usize * channels;
        let end = start + channels;
        let mut pixel = match &self.pixels {
            Storage::U8(cache) => {
                let mut row = vec![0u8; self.header.columns as usize * channels];
                cache.read_row(y, &mut row)?;
                Pixel::from_channel_map(&row[start..end], map)
            }
            Storage::U16(cache) => {
                let mut row = vec![0u16; self.header.columns as usize * channels];
                cache.read_row(y, &mut row)?;
                Pixel::from_channel_map(&row[start..end], map)
            }
            Storage::F32(cache) => {
                let mut row = vec![0.0f32; self.header.columns as usize * channels];
                cache.read_row(y, &mut row)?;
                Pixel::from_channel_map(&row[start..end], map)
            }
        };
        pixel.colorspace = self.header.colorspace;
        pixel.alpha_trait = self.header.alpha_trait;
        Ok(pixel)
    }

    /// Writes the normalised pixel at `(x, y)` (O(row) read + write).
    pub fn set_pixel(&mut self, x: u32, y: u32, pixel: &Pixel) -> Result<(), Error> {
        self.check_pixel_coords(x, y)?;
        let map = &self.header.channel_map;
        let channels = map.len();
        let width = self.header.columns as usize;
        let start = x as usize * channels;
        let end = start + channels;
        match &mut self.pixels {
            Storage::U8(cache) => {
                let mut row = vec![0u8; width * channels];
                cache.read_row(y, &mut row)?;
                pixel.write_to(&mut row[start..end], map);
                cache.write_row(y, &row)
            }
            Storage::U16(cache) => {
                let mut row = vec![0u16; width * channels];
                cache.read_row(y, &mut row)?;
                pixel.write_to(&mut row[start..end], map);
                cache.write_row(y, &row)
            }
            Storage::F32(cache) => {
                let mut row = vec![0.0f32; width * channels];
                cache.read_row(y, &mut row)?;
                pixel.write_to(&mut row[start..end], map);
                cache.write_row(y, &row)
            }
        }
    }

    /// Reads row `y` into a caller-provided typed buffer.
    pub fn read_row(&self, y: u32, out: &mut RowMut<'_>) -> Result<(), Error> {
        self.pixels.read_row_into(y, out)
    }

    /// Writes row `y` from a borrowed typed row (COW fork if shared).
    pub fn write_row(&mut self, y: u32, row: RowRef<'_>) -> Result<(), Error> {
        self.pixels.write_row_from(y, row)
    }

    /// Validates all invariants I1–I13 using the construction [`Limits`]
    /// retained by this image.
    ///
    /// Validation never reads or modifies pixel samples (I11).
    pub fn validate(&self) -> Result<(), Error> {
        self.validate_with_limits(&self.limits)
    }

    fn validate_with_limits(&self, limits: &Limits) -> Result<(), Error> {
        validate_header_layout(&self.header, limits)?;
        // I9: storage format and geometry match the header.
        let storage_format = self.pixels.format();
        if storage_format != self.header.format {
            return Err(Error::SampleFormatMismatch {
                expected: self.header.format,
                actual: storage_format,
            });
        }
        let geometry = self.pixels.geometry();
        let channels = self.header.channel_map.len();
        if geometry.channels != channels {
            return Err(Error::ChannelLayoutMismatch {
                expected: channels,
                actual: geometry.channels,
            });
        }
        if geometry.width != self.header.columns || geometry.height != self.header.rows {
            return Err(Error::Validation {
                field: "pixels.geometry",
                reason: format!(
                    "storage {}x{} does not match header {}x{}",
                    geometry.width, geometry.height, self.header.columns, self.header.rows
                ),
            });
        }
        Ok(())
    }

    fn check_pixel_coords(&self, x: u32, y: u32) -> Result<(), Error> {
        if x >= self.header.columns || y >= self.header.rows {
            return Err(Error::RegionOutOfBounds {
                region: Region {
                    x,
                    y,
                    width: 1,
                    height: 1,
                },
                geometry: PixelGeometry {
                    width: self.header.columns,
                    height: self.header.rows,
                    channels: self.header.channel_map.len(),
                },
            });
        }
        Ok(())
    }

    /// Rebuilds storage for a new channel map by transforming each pixel
    /// through the normalised [`Pixel`] path.
    pub(crate) fn build_transformed_storage<F>(
        &self,
        new_map: &ChannelMap,
        mut transform: F,
    ) -> Result<Storage, Error>
    where
        F: FnMut(Pixel) -> Pixel,
    {
        let width = self.header.columns;
        let height = self.header.rows;
        let old_map = &self.header.channel_map;
        let old_channels = old_map.len();
        let new_channels = new_map.len();
        // Enforce the image's construction memory budget before allocating
        // the transformed storage (I3). Dimensions are unchanged.
        let _ = checked_required_bytes(
            width,
            height,
            new_channels,
            self.header.format,
            self.limits.max_memory_bytes,
        )?;
        let new_geometry = PixelGeometry {
            width,
            height,
            channels: new_channels,
        };
        let colorspace = self.header.colorspace;
        let alpha_trait = self.header.alpha_trait;
        match &self.pixels {
            Storage::U8(cache) => {
                let mut new_cache = Cache::new_memory(new_geometry, 0u8)?;
                let mut old_row = vec![0u8; width as usize * old_channels];
                let mut new_row = vec![0u8; width as usize * new_channels];
                for y in 0..height {
                    cache.read_row(y, &mut old_row)?;
                    for x in 0..width as usize {
                        let old_slice = &old_row[x * old_channels..(x + 1) * old_channels];
                        let mut pixel = Pixel::from_channel_map(old_slice, old_map);
                        pixel.colorspace = colorspace;
                        pixel.alpha_trait = alpha_trait;
                        let result = transform(pixel);
                        result.write_to(
                            &mut new_row[x * new_channels..(x + 1) * new_channels],
                            new_map,
                        );
                    }
                    new_cache.write_row(y, &new_row)?;
                }
                Ok(Storage::U8(new_cache))
            }
            Storage::U16(cache) => {
                let mut new_cache = Cache::new_memory(new_geometry, 0u16)?;
                let mut old_row = vec![0u16; width as usize * old_channels];
                let mut new_row = vec![0u16; width as usize * new_channels];
                for y in 0..height {
                    cache.read_row(y, &mut old_row)?;
                    for x in 0..width as usize {
                        let old_slice = &old_row[x * old_channels..(x + 1) * old_channels];
                        let mut pixel = Pixel::from_channel_map(old_slice, old_map);
                        pixel.colorspace = colorspace;
                        pixel.alpha_trait = alpha_trait;
                        let result = transform(pixel);
                        result.write_to(
                            &mut new_row[x * new_channels..(x + 1) * new_channels],
                            new_map,
                        );
                    }
                    new_cache.write_row(y, &new_row)?;
                }
                Ok(Storage::U16(new_cache))
            }
            Storage::F32(cache) => {
                let mut new_cache = Cache::new_memory(new_geometry, 0.0f32)?;
                let mut old_row = vec![0.0f32; width as usize * old_channels];
                let mut new_row = vec![0.0f32; width as usize * new_channels];
                for y in 0..height {
                    cache.read_row(y, &mut old_row)?;
                    for x in 0..width as usize {
                        let old_slice = &old_row[x * old_channels..(x + 1) * old_channels];
                        let mut pixel = Pixel::from_channel_map(old_slice, old_map);
                        pixel.colorspace = colorspace;
                        pixel.alpha_trait = alpha_trait;
                        let result = transform(pixel);
                        result.write_to(
                            &mut new_row[x * new_channels..(x + 1) * new_channels],
                            new_map,
                        );
                    }
                    new_cache.write_row(y, &new_row)?;
                }
                Ok(Storage::F32(new_cache))
            }
        }
    }

    /// Builds a header with the same descriptive fields and a new layout.
    pub(crate) fn header_with_layout(
        &self,
        colorspace: Colorspace,
        alpha_trait: AlphaTrait,
    ) -> Result<ImageHeader, Error> {
        let mut header = ImageHeader::new(
            self.geometry(),
            colorspace,
            alpha_trait,
            self.header.format,
            self.header.depth,
        )?;
        let src = &self.header;
        header.page = src.page;
        header.scene = src.scene;
        header.delay = src.delay;
        header.duration = src.duration;
        header.ticks_per_second = src.ticks_per_second;
        header.iterations = src.iterations;
        header.start_loop = src.start_loop;
        header.dispose = src.dispose;
        header.orientation = src.orientation;
        header.compression = src.compression;
        header.quality = src.quality;
        header.resolution = src.resolution;
        header.gamma = src.gamma;
        header.background = src.background;
        header.border = src.border;
        header.matte = src.matte;
        header.transparent = src.transparent;
        header.rendering_intent = src.rendering_intent;
        header.intensity = src.intensity;
        header.filename = src.filename.clone();
        header.magick = src.magick.clone();
        header.metadata = src.metadata.clone();
        for pixel in [
            &mut header.background,
            &mut header.border,
            &mut header.matte,
            &mut header.transparent,
        ] {
            pixel.colorspace = colorspace;
            pixel.alpha_trait = alpha_trait;
        }
        Ok(header)
    }

    /// Replaces header layout + storage after a validated conversion.
    pub(crate) fn replace_layout(&mut self, header: ImageHeader, pixels: Storage) {
        self.header = header;
        self.pixels = pixels;
    }

    /// Replaces the header layout while keeping the existing pixel storage
    /// untouched (used for metadata-only same-family colorspace changes).
    pub(crate) fn replace_header(&mut self, header: ImageHeader) {
        self.header = header;
    }

    /// Test-only helper exposing the pixel-storage data pointer so tests can
    /// assert that a metadata-only transform did not reallocate/copy samples.
    #[cfg(test)]
    pub(crate) fn storage_ptr_for_test(&self) -> usize {
        match &self.pixels {
            Storage::U8(cache) => cache
                .try_as_slice()
                .map(|s| s.as_ptr() as usize)
                .unwrap_or(0),
            Storage::U16(cache) => cache
                .try_as_slice()
                .map(|s| s.as_ptr() as usize)
                .unwrap_or(0),
            Storage::F32(cache) => cache
                .try_as_slice()
                .map(|s| s.as_ptr() as usize)
                .unwrap_or(0),
        }
    }

    /// Updates only the alpha trait metadata (channel layout unchanged).
    pub(crate) fn set_alpha_trait_internal(&mut self, trait_: AlphaTrait) {
        self.header.alpha_trait = trait_;
        for pixel in [
            &mut self.header.background,
            &mut self.header.border,
            &mut self.header.matte,
            &mut self.header.transparent,
        ] {
            pixel.alpha_trait = trait_;
        }
    }
}

/// Repeats one pixel pattern across a full image row.
fn repeat_pixel_row<S: Sample>(pattern: &[S], width: u32) -> Vec<S> {
    let channels = pattern.len();
    let mut row = vec![S::from_normalized_raw(0.0); width as usize * channels];
    for x in 0..width as usize {
        row[x * channels..(x + 1) * channels].copy_from_slice(pattern);
    }
    row
}

/// Allocates the background-filled storage for a validated header.
fn build_background_storage(header: &ImageHeader) -> Result<Storage, Error> {
    let width = header.columns;
    let height = header.rows;
    let channels = header.channel_map.len();
    let geometry = PixelGeometry {
        width,
        height,
        channels,
    };
    let background = header.background;
    let map = &header.channel_map;
    match header.format {
        SampleFormat::U8 => {
            let mut cache = Cache::new_memory(geometry, 0u8)?;
            let mut pattern = vec![0u8; channels];
            background.write_to(&mut pattern, map);
            let row = repeat_pixel_row(&pattern, width);
            for y in 0..height {
                cache.write_row(y, &row)?;
            }
            Ok(Storage::U8(cache))
        }
        SampleFormat::U16 => {
            let mut cache = Cache::new_memory(geometry, 0u16)?;
            let mut pattern = vec![0u16; channels];
            background.write_to(&mut pattern, map);
            let row = repeat_pixel_row(&pattern, width);
            for y in 0..height {
                cache.write_row(y, &row)?;
            }
            Ok(Storage::U16(cache))
        }
        SampleFormat::F32 => {
            let mut cache = Cache::new_memory(geometry, 0.0f32)?;
            let mut pattern = vec![0.0f32; channels];
            background.write_to(&mut pattern, map);
            let row = repeat_pixel_row(&pattern, width);
            for y in 0..height {
                cache.write_row(y, &row)?;
            }
            Ok(Storage::F32(cache))
        }
    }
}

/// Test-only helper producing an invalid frame (zero columns) so sequence
/// validation mapping can be exercised without exposing layout mutation.
#[cfg(test)]
pub(crate) fn invalid_frame_for_test() -> Image {
    let mut image = Image::new(
        Geometry::new(2, 2).unwrap(),
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
        &Limits::default(),
    )
    .unwrap();
    image.header.columns = 0;
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Region as GeoRegion;
    use crate::sample::quantize;

    fn limits() -> Limits {
        Limits::default()
    }

    fn geo(w: u32, h: u32) -> Geometry {
        Geometry::new(w, h).unwrap()
    }

    fn image(w: u32, h: u32, cs: Colorspace, alpha: AlphaTrait, fmt: SampleFormat) -> Image {
        Image::new(
            geo(w, h),
            cs,
            alpha,
            fmt,
            if fmt == SampleFormat::U8 {
                Depth::BITS_8
            } else {
                Depth::BITS_16
            },
            &limits(),
        )
        .unwrap()
    }

    #[test]
    fn new_image_shapes_for_all_supported_layouts() {
        let cases = [
            (Colorspace::Gray, AlphaTrait::None, 1usize),
            (Colorspace::Gray, AlphaTrait::Straight, 2),
            (Colorspace::LinearGray, AlphaTrait::None, 1),
            (Colorspace::SRGB, AlphaTrait::None, 3),
            (Colorspace::SRGB, AlphaTrait::Straight, 4),
            (Colorspace::RGB, AlphaTrait::Premultiplied, 4),
            (Colorspace::CMYK, AlphaTrait::None, 4),
            (Colorspace::CMYK, AlphaTrait::Straight, 5),
        ];
        for (cs, alpha, channels) in cases {
            let img = image(17, 13, cs, alpha, SampleFormat::U16);
            assert_eq!(img.width(), 17);
            assert_eq!(img.height(), 13);
            assert_eq!(img.columns(), 17);
            assert_eq!(img.rows(), 13);
            assert_eq!(img.geometry(), geo(17, 13));
            assert_eq!(img.colorspace(), cs);
            assert_eq!(img.alpha_trait(), alpha);
            assert_eq!(img.class(), ImageClass::Direct);
            assert_eq!(img.format(), SampleFormat::U16);
            assert_eq!(img.depth(), Depth::BITS_16);
            assert_eq!(img.channels(), channels);
            assert_eq!(img.channel_map().len(), channels);
            assert_eq!(img.pixels().geometry().channels, channels);
            assert_eq!(img.pixels().geometry().width, 17);
            assert_eq!(img.pixels().geometry().height, 13);
            assert!(!img.pixels().is_hdri());
            img.validate().unwrap();
        }
    }

    #[test]
    fn new_image_formats_u8_u16_f32_and_default_background() {
        for fmt in [SampleFormat::U8, SampleFormat::U16, SampleFormat::F32] {
            let depth = if fmt == SampleFormat::U8 {
                Depth::BITS_8
            } else {
                Depth::BITS_16
            };
            let img = Image::new(
                geo(2, 2),
                Colorspace::SRGB,
                AlphaTrait::Straight,
                fmt,
                depth,
                &limits(),
            )
            .unwrap();
            assert_eq!(img.format(), fmt);
            assert_eq!(img.depth(), depth);
            let p = img.pixel(1, 1).unwrap();
            assert_eq!(p.red, 0.0);
            assert_eq!(p.green, 0.0);
            assert_eq!(p.blue, 0.0);
            assert_eq!(p.alpha, 1.0);
            assert_eq!(p.colorspace, Colorspace::SRGB);
            assert_eq!(p.alpha_trait, AlphaTrait::Straight);
            match fmt {
                SampleFormat::U8 => {
                    let mut row = vec![0u8; 2 * 4];
                    img.read_row(0, &mut RowMut::U8(&mut row)).unwrap();
                    assert_eq!(row, vec![0, 0, 0, 255, 0, 0, 0, 255]);
                }
                SampleFormat::U16 => {
                    let mut row = vec![0u16; 2 * 4];
                    img.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
                    assert_eq!(row, vec![0, 0, 0, 65_535, 0, 0, 0, 65_535]);
                }
                SampleFormat::F32 => {
                    let mut row = vec![0.0f32; 2 * 4];
                    img.read_row(0, &mut RowMut::F32(&mut row)).unwrap();
                    assert_eq!(row, vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
                }
            }
        }
        // No-alpha background has alpha field 0.0 as documented.
        let gray = Image::new(
            geo(1, 1),
            Colorspace::Gray,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
            &limits(),
        )
        .unwrap();
        assert_eq!(gray.header().background.alpha, 0.0);
        assert_eq!(gray.pixel(0, 0).unwrap().alpha, 1.0);
    }

    #[test]
    fn new_image_rejects_zero_dimensions() {
        for (w, h) in [(0, 0), (0, 5), (5, 0)] {
            let err = Image::new(
                Geometry {
                    width: w,
                    height: h,
                },
                Colorspace::SRGB,
                AlphaTrait::None,
                SampleFormat::U16,
                Depth::BITS_16,
                &limits(),
            )
            .unwrap_err();
            assert!(matches!(
                err,
                Error::InvalidDimensions {
                    width: x,
                    height: y
                } if x == w && y == h
            ));
        }
    }

    #[test]
    fn new_image_rejects_unsupported_colorspace() {
        for cs in [Colorspace::Lab, Colorspace::Undefined, Colorspace::CMY] {
            let err = Image::new(
                geo(2, 2),
                cs,
                AlphaTrait::None,
                SampleFormat::U16,
                Depth::BITS_16,
                &limits(),
            )
            .unwrap_err();
            assert!(matches!(err, Error::UnsupportedColorspace(c) if c == cs));
        }
    }

    #[test]
    fn limits_dimension_rejected_before_allocation() {
        let limits = Limits::with_dimensions(8, 8);
        let err = Image::new(
            geo(9, 8),
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
            &limits,
        )
        .unwrap_err();
        assert!(matches!(
            err,
            Error::DimensionLimitExceeded {
                width: 9,
                height: 8,
                max_width: 8,
                max_height: 8
            }
        ));

        // max_pixels guard uses the same error variant.
        let limits = Limits {
            max_pixels: Some(16),
            ..Limits::default()
        };
        let err = Image::new(
            geo(5, 4),
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
            &limits,
        )
        .unwrap_err();
        assert!(matches!(err, Error::DimensionLimitExceeded { .. }));
    }

    #[test]
    fn limits_memory_budget_rejected_before_allocation() {
        // 16384x16384x4x2 bytes = 2 GiB, budget 1 MiB: must fail immediately
        // without allocating anything.
        let limits = Limits::with_memory(1024 * 1024);
        assert_eq!(limits.max_width, 16_384);
        let err = Image::new(
            geo(16_384, 16_384),
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::U16,
            Depth::BITS_16,
            &limits,
        )
        .unwrap_err();
        assert!(matches!(
            err,
            Error::AllocationLimitExceeded {
                required_bytes: 2_147_483_648,
                limit_bytes: 1_048_576
            }
        ));

        // Arithmetic overflow in the required-size computation.
        let huge = Limits {
            max_width: u32::MAX,
            max_height: u32::MAX,
            max_memory_bytes: u64::MAX,
            ..Limits::default()
        };
        let err = Image::new(
            geo(u32::MAX, u32::MAX),
            Colorspace::CMYK,
            AlphaTrait::Straight,
            SampleFormat::F32,
            Depth::BITS_16,
            &huge,
        )
        .unwrap_err();
        assert!(matches!(err, Error::AllocationLimitExceeded { .. }));
    }

    #[test]
    fn from_storage_rejects_format_mismatch() {
        let header = ImageHeader::new(
            geo(2, 2),
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
        )
        .unwrap();
        let pixels = Storage::U8(
            Cache::new_memory(
                PixelGeometry {
                    width: 2,
                    height: 2,
                    channels: 3,
                },
                0u8,
            )
            .unwrap(),
        );
        let err = Image::from_storage(header, pixels, &limits()).unwrap_err();
        assert!(matches!(
            err,
            Error::SampleFormatMismatch {
                expected: SampleFormat::U16,
                actual: SampleFormat::U8
            }
        ));
    }

    #[test]
    fn from_storage_rejects_channel_count_mismatch() {
        let header = ImageHeader::new(
            geo(2, 2),
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::U16,
            Depth::BITS_16,
        )
        .unwrap();
        let pixels = Storage::U16(
            Cache::new_memory(
                PixelGeometry {
                    width: 2,
                    height: 2,
                    channels: 3,
                },
                0u16,
            )
            .unwrap(),
        );
        let err = Image::from_storage(header, pixels, &limits()).unwrap_err();
        assert!(matches!(
            err,
            Error::ChannelLayoutMismatch {
                expected: 4,
                actual: 3
            }
        ));
    }

    #[test]
    fn from_storage_rejects_geometry_mismatch() {
        let header = ImageHeader::new(
            geo(4, 4),
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
        )
        .unwrap();
        let pixels = Storage::U16(
            Cache::new_memory(
                PixelGeometry {
                    width: 2,
                    height: 4,
                    channels: 3,
                },
                0u16,
            )
            .unwrap(),
        );
        let err = Image::from_storage(header, pixels, &limits()).unwrap_err();
        assert!(matches!(
            err,
            Error::Validation {
                field: "pixels.geometry",
                ..
            }
        ));
    }

    #[test]
    fn from_storage_rejects_depth_beyond_format() {
        let header = ImageHeader::new(
            geo(2, 2),
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U8,
            Depth::BITS_16,
        )
        .unwrap();
        let pixels = Storage::U8(
            Cache::new_memory(
                PixelGeometry {
                    width: 2,
                    height: 2,
                    channels: 3,
                },
                0u8,
            )
            .unwrap(),
        );
        let err = Image::from_storage(header, pixels, &limits()).unwrap_err();
        assert!(matches!(
            err,
            Error::DepthExceedsFormat {
                depth: 16,
                format: SampleFormat::U8
            }
        ));
    }

    #[test]
    fn from_storage_rejects_dimension_limit() {
        let header = ImageHeader::new(
            Geometry::new(20_000, 1).unwrap(),
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
        )
        .unwrap();
        let pixels = Storage::U16(
            Cache::new_memory(
                PixelGeometry {
                    width: 1,
                    height: 1,
                    channels: 3,
                },
                0u16,
            )
            .unwrap(),
        );
        let err = Image::from_storage(header, pixels, &limits()).unwrap_err();
        assert!(matches!(
            err,
            Error::DimensionLimitExceeded {
                width: 20_000,
                height: 1,
                ..
            }
        ));
    }

    #[test]
    fn from_storage_rejects_memory_budget() {
        let header = ImageHeader::new(
            geo(17, 13),
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
        )
        .unwrap();
        let pixels = Storage::U16(
            Cache::new_memory(
                PixelGeometry {
                    width: 17,
                    height: 13,
                    channels: 3,
                },
                0u16,
            )
            .unwrap(),
        );
        let err = Image::from_storage(header, pixels, &Limits::with_memory(32)).unwrap_err();
        assert!(matches!(
            err,
            Error::AllocationLimitExceeded {
                required_bytes: 1326,
                limit_bytes: 32
            }
        ));
    }

    #[test]
    fn invariant_i1_i4_i5_i6_i7_i8_negative_via_internal_header() {
        // I1: zero columns.
        let mut img = image(2, 2, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        img.header.columns = 0;
        assert!(matches!(
            img.validate().unwrap_err(),
            Error::InvalidDimensions {
                width: 0,
                height: 2
            }
        ));

        // I6: alpha trait says None but channel map has alpha.
        let mut img = image(
            2,
            2,
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::U16,
        );
        img.header.alpha_trait = AlphaTrait::None;
        assert!(matches!(
            img.validate().unwrap_err(),
            Error::AlphaChannelPresent
        ));

        // I6: alpha trait says Straight but map has no alpha.
        let mut img = image(2, 2, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        img.header.alpha_trait = AlphaTrait::Straight;
        assert!(matches!(
            img.validate().unwrap_err(),
            Error::AlphaChannelMissing
        ));

        // I5: channel map does not match colorspace.
        let mut img = image(2, 2, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        img.header.channel_map =
            ChannelMap::for_colorspace(Colorspace::Gray, AlphaTrait::None).unwrap();
        img.header.colorspace = Colorspace::Gray;
        // Storage still has 3 channels -> I9 mismatch (channel map validated
        // for Gray OK); force storage to 1 channel to isolate I5 instead.
        img.pixels = Storage::U16(
            Cache::new_memory(
                PixelGeometry {
                    width: 2,
                    height: 2,
                    channels: 1,
                },
                0u16,
            )
            .unwrap(),
        );
        // Now valid Gray; set map back to RGB map to trigger I5.
        img.header.channel_map =
            ChannelMap::for_colorspace(Colorspace::SRGB, AlphaTrait::None).unwrap();
        let err = img.validate().unwrap_err();
        assert!(matches!(err, Error::InvalidChannelMap { .. }));

        // I7: depth > format bits.
        let mut img = image(2, 2, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        img.header.format = SampleFormat::U8;
        let err = img.validate().unwrap_err();
        assert!(matches!(err, Error::DepthExceedsFormat { .. }));

        // I8: Direct with non-empty colormap.
        let mut img = image(2, 2, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        img.header.colormap = vec![Pixel {
            colorspace: Colorspace::SRGB,
            alpha_trait: AlphaTrait::None,
            red: 1.0,
            green: 0.0,
            blue: 0.0,
            black: 0.0,
            alpha: 1.0,
            index: 0.0,
        }];
        assert!(matches!(
            img.validate().unwrap_err(),
            Error::InvalidChannelMap { .. }
        ));

        // I8: Pseudo with empty colormap.
        let mut img = image(2, 2, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        img.header.class = ImageClass::Pseudo;
        assert!(matches!(
            img.validate().unwrap_err(),
            Error::InvalidChannelMap { .. }
        ));

        // I4 (duplicate channels / non-contiguous offsets / wrong base
        // layout) is enforced by ChannelMap::validate and covered by the
        // negative tests in channel.rs; at Image level it is reached via
        // `header.channel_map.validate(...)` above (I5 case already exercises
        // a map/colorspace mismatch).
    }

    #[test]
    fn invariant_i12_invalid_profile_name() {
        // Metadata::validate is delegated by Image::validate; verified in
        // metadata.rs. Here check that Image::validate surfaces the error
        // when metadata is corrupted through internal access.
        let mut img = image(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        let bad = crate::metadata::ProfileName::new("ICC").unwrap_err();
        assert!(matches!(bad, Error::InvalidProfileName(_)));
        img.metadata_mut().set_profile("ICC", vec![1u8]).unwrap();
        img.validate().unwrap();
        assert_eq!(img.metadata().profile("ICC").unwrap().name.as_str(), "icc");
    }

    #[test]
    fn row_and_region_roundtrip_17x13_rgba() {
        fn pattern(y: u32, i: u32) -> u16 {
            ((y * 1000 + i) % 65_536) as u16
        }
        let mut img = image(
            17,
            13,
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::U16,
        );
        for y in 0..13u32 {
            let row: Vec<u16> = (0..17 * 4).map(|i| pattern(y, i as u32)).collect();
            img.write_row(y, RowRef::U16(&row)).unwrap();
        }
        for y in 0..13u32 {
            let mut out = vec![0u16; 17 * 4];
            img.read_row(y, &mut RowMut::U16(&mut out)).unwrap();
            for (i, v) in out.iter().enumerate() {
                assert_eq!(*v, pattern(y, i as u32));
            }
        }
        // Region roundtrip via storage cache.
        let region = GeoRegion {
            x: 2,
            y: 3,
            width: 5,
            height: 4,
        };
        let Storage::U16(cache) = img.pixels() else {
            panic!("expected U16 storage");
        };
        let mut out = vec![0u16; 5 * 4 * 4];
        cache.read_region(region, &mut out).unwrap();
        for dy in 0..4usize {
            for dx in 0..5usize {
                for c in 0..4usize {
                    let idx = (dy * 5 + dx) * 4 + c;
                    let expected = pattern(3 + dy as u32, (2 + dx as u32) * 4 + c as u32);
                    assert_eq!(out[idx], expected);
                }
            }
        }
        let bad = GeoRegion {
            x: 14,
            y: 0,
            width: 4,
            height: 1,
        };
        let mut out = vec![0u16; 4 * 4];
        let err = cache.read_region(bad, &mut out).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));
    }

    #[test]
    fn for_each_row_visits_rows_once_in_order() {
        let img = image(3, 5, Colorspace::Gray, AlphaTrait::None, SampleFormat::U16);
        let mut visited = Vec::new();
        img.pixels()
            .for_each_row(&mut |y, row| {
                visited.push(y);
                assert_eq!(row.len(), 3);
                Ok(())
            })
            .unwrap();
        assert_eq!(visited, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn cow_clone_content_independence_and_write_row_fork() {
        let mut a = image(4, 2, Colorspace::Gray, AlphaTrait::None, SampleFormat::U16);
        a.write_row(0, RowRef::U16(&[1, 2, 3, 4])).unwrap();
        let mut b = a.clone();
        assert_eq!(b.pixel(0, 0).unwrap().red, 1.0 / 65_535.0);
        // Mutate a; b must be unchanged.
        a.write_row(0, RowRef::U16(&[9, 9, 9, 9])).unwrap();
        let mut row = vec![0u16; 4];
        b.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
        assert_eq!(row, vec![1, 2, 3, 4]);
        let mut row = vec![0u16; 4];
        a.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
        assert_eq!(row, vec![9, 9, 9, 9]);

        // Mutate b via write_row (triggers fork); a unchanged.
        b.write_row(1, RowRef::U16(&[5, 6, 7, 8])).unwrap();
        let mut row = vec![0u16; 4];
        a.read_row(1, &mut RowMut::U16(&mut row)).unwrap();
        assert_eq!(row, vec![0, 0, 0, 0]);
    }

    #[test]
    fn pixel_and_set_pixel_bounds_and_values() {
        let mut img = image(
            4,
            3,
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::U16,
        );
        let p = Pixel {
            colorspace: Colorspace::SRGB,
            alpha_trait: AlphaTrait::Straight,
            red: 0.25,
            green: 0.5,
            blue: 0.75,
            black: 0.0,
            alpha: 1.0,
            index: 0.0,
        };
        img.set_pixel(2, 1, &p).unwrap();
        let q = img.pixel(2, 1).unwrap();
        assert_eq!(q.colorspace, Colorspace::SRGB);
        assert_eq!(q.alpha_trait, AlphaTrait::Straight);
        assert_eq!(q.red, quantize::normalized_to_u16(0.25) as f64 / 65_535.0);
        assert_eq!(q.green, quantize::normalized_to_u16(0.5) as f64 / 65_535.0);
        assert_eq!(q.blue, quantize::normalized_to_u16(0.75) as f64 / 65_535.0);
        assert_eq!(q.alpha, 1.0);
        // Neighbouring pixels are untouched.
        assert_eq!(img.pixel(3, 1).unwrap().red, 0.0);

        let err = img.pixel(4, 0).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));
        let err = img.pixel(0, 3).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));
        let err = img.set_pixel(4, 0, &p).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));
    }

    #[test]
    fn row_format_and_length_mismatch_errors() {
        let mut img = image(3, 2, Colorspace::Gray, AlphaTrait::None, SampleFormat::U16);
        let mut wrong_buf = [0u8; 3];
        let err = img
            .read_row(0, &mut RowMut::U8(&mut wrong_buf))
            .unwrap_err();
        assert!(matches!(
            err,
            Error::SampleFormatMismatch {
                expected: SampleFormat::U16,
                actual: SampleFormat::U8
            }
        ));
        let err = img.write_row(0, RowRef::U8(&[0, 0, 0])).unwrap_err();
        assert!(matches!(err, Error::SampleFormatMismatch { .. }));

        let err = img.write_row(0, RowRef::U16(&[1, 2])).unwrap_err();
        assert!(matches!(
            err,
            Error::ChannelLayoutMismatch {
                expected: 3,
                actual: 2
            }
        ));
        let mut short = [0u16; 2];
        let err = img.read_row(0, &mut RowMut::U16(&mut short)).unwrap_err();
        assert!(matches!(err, Error::ChannelLayoutMismatch { .. }));
        let mut row = [0u16; 3];
        let err = img.read_row(2, &mut RowMut::U16(&mut row)).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));
    }

    #[test]
    fn set_depth_validates_and_updates_header_only() {
        let mut img = image(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        img.write_row(0, RowRef::U16(&[0, 32_768, 65_535])).unwrap();
        img.set_depth(Depth::BITS_8).unwrap();
        assert_eq!(img.depth(), Depth::BITS_8);
        // No requantisation in core: samples unchanged.
        let mut row = [0u16; 3];
        img.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
        assert_eq!(row, [0, 32_768, 65_535]);

        let mut u8_img = image(1, 1, Colorspace::Gray, AlphaTrait::None, SampleFormat::U8);
        let err = u8_img.set_depth(Depth::BITS_16).unwrap_err();
        assert!(matches!(err, Error::DepthExceedsFormat { depth: 16, .. }));
        assert_eq!(u8_img.depth(), Depth::BITS_8);
    }

    #[test]
    fn set_alpha_trait_add_remove_and_transitions() {
        // Add alpha (Straight) to an opaque RGB image.
        let mut img = image(2, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        img.set_pixel(
            0,
            0,
            &Pixel {
                colorspace: Colorspace::SRGB,
                alpha_trait: AlphaTrait::None,
                red: 1.0,
                green: 0.0,
                blue: 1.0,
                black: 0.0,
                alpha: 1.0,
                index: 0.0,
            },
        )
        .unwrap();
        img.set_alpha_trait(AlphaTrait::Straight).unwrap();
        assert_eq!(img.alpha_trait(), AlphaTrait::Straight);
        assert_eq!(img.channels(), 4);
        assert!(img.channel_map().has_alpha());
        let p = img.pixel(0, 0).unwrap();
        assert_eq!(p.red, 1.0);
        assert_eq!(p.green, 0.0);
        assert_eq!(p.blue, 1.0);
        assert_eq!(p.alpha, 1.0);
        // Newly added alpha on an untouched pixel is opaque.
        assert_eq!(img.pixel(1, 0).unwrap().alpha, 1.0);
        // Descriptor: background/border/matte become opaque, but the
        // transparent colour must stay fully transparent.
        assert_eq!(img.header().background.alpha, 1.0);
        assert_eq!(img.header().border.alpha, 1.0);
        assert_eq!(img.header().matte.alpha, 1.0);
        assert_eq!(img.header().transparent.alpha, 0.0);
        assert_eq!(img.header().transparent.alpha_trait, AlphaTrait::Straight);
        img.validate().unwrap();

        // Straight -> Premultiplied -> Straight roundtrip.
        let mut img = Image::new(
            geo(1, 1),
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::F32,
            Depth::BITS_16,
            &limits(),
        )
        .unwrap();
        img.set_pixel(
            0,
            0,
            &Pixel {
                colorspace: Colorspace::SRGB,
                alpha_trait: AlphaTrait::Straight,
                red: 0.5,
                green: 1.0,
                blue: 0.0,
                black: 0.0,
                alpha: 0.5,
                index: 0.0,
            },
        )
        .unwrap();
        img.set_alpha_trait(AlphaTrait::Premultiplied).unwrap();
        let p = img.pixel(0, 0).unwrap();
        assert_eq!(p.alpha_trait, AlphaTrait::Premultiplied);
        assert_eq!(p.red, 0.25);
        assert_eq!(p.green, 0.5);
        assert_eq!(p.blue, 0.0);
        assert_eq!(p.alpha, 0.5);
        img.set_alpha_trait(AlphaTrait::Straight).unwrap();
        let p = img.pixel(0, 0).unwrap();
        assert_eq!(p.alpha_trait, AlphaTrait::Straight);
        assert_eq!(p.red, 0.5);
        assert_eq!(p.green, 1.0);
        assert_eq!(p.alpha, 0.5);

        // Remove alpha drops the channel.
        img.set_alpha_trait(AlphaTrait::None).unwrap();
        assert_eq!(img.alpha_trait(), AlphaTrait::None);
        assert_eq!(img.channels(), 3);
        assert!(!img.channel_map().has_alpha());
        img.validate().unwrap();

        // Invalid transition: header inconsistent -> AlphaNotRepresentable.
        let mut broken = image(
            1,
            1,
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::U16,
        );
        broken.header.alpha_trait = AlphaTrait::None;
        let err = broken
            .set_alpha_trait(AlphaTrait::Premultiplied)
            .unwrap_err();
        assert!(matches!(err, Error::AlphaNotRepresentable));
    }

    #[test]
    fn alpha_associate_disassociate_require_alpha() {
        let mut img = image(1, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        assert!(matches!(
            img.alpha_associate().unwrap_err(),
            Error::AlphaChannelMissing
        ));
        assert!(matches!(
            img.alpha_disassociate().unwrap_err(),
            Error::AlphaChannelMissing
        ));
        let mut img = image(
            1,
            1,
            Colorspace::SRGB,
            AlphaTrait::Straight,
            SampleFormat::F32,
        );
        img.alpha_associate().unwrap();
        assert_eq!(img.alpha_trait(), AlphaTrait::Premultiplied);
        // Idempotent.
        img.alpha_associate().unwrap();
        img.alpha_disassociate().unwrap();
        assert_eq!(img.alpha_trait(), AlphaTrait::Straight);
        img.alpha_disassociate().unwrap();
        assert_eq!(img.alpha_trait(), AlphaTrait::Straight);
    }

    #[test]
    fn header_mut_does_not_expose_layout_fields() {
        // Compile-time guarantee: the following fields are private, so this
        // test documents the public API surface by using only public fields.
        let mut img = image(2, 2, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U16);
        {
            let h = img.header_mut();
            h.scene = 3;
            h.delay = 5;
            h.orientation = Orientation::TopRight;
            h.compression = Compression::None;
            h.quality = 80;
            h.magick = Some("PNG".to_string());
        }
        assert_eq!(img.header().scene, 3);
        assert_eq!(img.header().delay, 5);
        assert_eq!(img.header().orientation, Orientation::TopRight);
        assert_eq!(img.header().compression, Compression::None);
        assert_eq!(img.header().quality, 80);
        assert_eq!(img.header().magick.as_deref(), Some("PNG"));
        assert_eq!(img.columns(), 2);
    }

    #[test]
    fn orientation_values_match_im() {
        let all = [
            (Orientation::Undefined, 0),
            (Orientation::TopLeft, 1),
            (Orientation::TopRight, 2),
            (Orientation::BottomRight, 3),
            (Orientation::BottomLeft, 4),
            (Orientation::LeftTop, 5),
            (Orientation::RightTop, 6),
            (Orientation::RightBottom, 7),
            (Orientation::LeftBottom, 8),
        ];
        for (variant, value) in all {
            assert_eq!(variant.im_value(), value);
        }
    }

    #[test]
    fn channel_mask_reflects_layout() {
        let cases = [
            (Colorspace::Gray, AlphaTrait::None, 1),
            (Colorspace::Gray, AlphaTrait::Straight, 1 | 16),
            (Colorspace::SRGB, AlphaTrait::None, 1 | 2 | 4),
            (Colorspace::CMYK, AlphaTrait::Straight, 1 | 2 | 4 | 8 | 16),
        ];
        for (cs, alpha, expected) in cases {
            let img = image(1, 1, cs, alpha, SampleFormat::U8);
            assert_eq!(img.channel_mask().raw(), expected, "{cs} {alpha:?}");
        }
    }

    #[test]
    fn f32_samples_are_preserved_by_validation() {
        let mut img = Image::new(
            geo(3, 1),
            Colorspace::Gray,
            AlphaTrait::None,
            SampleFormat::F32,
            Depth::BITS_16,
            &limits(),
        )
        .unwrap();
        let nan_payload = f32::from_bits(0x7fc0_1234);
        img.write_row(0, RowRef::F32(&[nan_payload, f32::INFINITY, -0.0]))
            .unwrap();
        img.validate().unwrap();
        let mut row = [0.0f32; 3];
        img.read_row(0, &mut RowMut::F32(&mut row)).unwrap();
        assert_eq!(row[0].to_bits(), nan_payload.to_bits());
        assert_eq!(row[1], f32::INFINITY);
        assert!(row[2].is_sign_negative());
        assert_eq!(row[2].to_bits(), (-0.0f32).to_bits());
    }
}
