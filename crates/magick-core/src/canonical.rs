//! Canonical projection between `magick-core` images and the frozen
//! `magick-canonical` comparison DTO (spec §5.2–5.3).
//!
//! [`Image::to_canonical`] is a faithful view with **no hidden storage
//! conversion**: the output [`SampleStorage`] variant is the image's native
//! [`SampleFormat`] unless the caller requests another format explicitly via
//! [`CanonicalOptions::format`]. F32 values are preserved bit for bit on the
//! identity path (NaN payload, ±Inf, out-of-range values, `-0.0`).
//!
//! Layout mapping:
//!
//! | `Colorspace` | `AlphaTrait` | `CanonicalColorspace` |
//! |---|---|---|
//! | `Gray` / `LinearGray` | `None` | `Gray` |
//! | `Gray` / `LinearGray` | `Straight` / `Premultiplied` | `GrayAlpha` |
//! | `SRGB` / `RGB` | `None` | `RGB` |
//! | `SRGB` / `RGB` | `Straight` / `Premultiplied` | `RGBA` |
//! | `CMYK` | `None` | `CMYK` |
//! | `CMYK` | `Straight` / `Premultiplied` | `CMYKA` |
//! | other (`Lab`, …) | — | `Error::UnsupportedLayout` |
//!
//! A `Premultiplied` image is disassociated before projection unless
//! `alpha: Some(AlphaTrait::Premultiplied)` is passed; `alpha: Some(AlphaTrait::None)`
//! drops the alpha channel. Non-layout channels (`Index`, `ReadMask`,
//! `WriteMask`, `Meta`) are never projected: they raise
//! `Error::UnsupportedLayout` when `fail_on_non_layout_channels` is true
//! (default) and are ignored otherwise.

use magick_canonical::{CanonicalColorspace, Raster, SampleStorage, MAX_DECODE_ALLOC_BYTES};

use crate::cache::{RowMut, RowRef};
use crate::channel::PixelChannel;
use crate::colorspace::{AlphaTrait, Colorspace};
use crate::error::Error;
use crate::geometry::Geometry;
use crate::image::{Image, ImageClass};
use crate::limits::Limits;
use crate::sample::{quantize, Depth, Sample, SampleFormat};
use crate::sequence::Sequence;

/// Options for [`Image::to_canonical_with`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanonicalOptions {
    /// Target storage format. `None` keeps the image's native format; `Some`
    /// performs an explicit conversion through the centralised `quantize`
    /// helpers (no implicit conversion is ever done without this option).
    pub format: Option<SampleFormat>,
    /// Target alpha association. `None` means `Straight` (a `Premultiplied`
    /// image is disassociated first); `Some(Premultiplied)` keeps or produces
    /// associated samples; `Some(None)` drops the alpha channel. Ignored for
    /// images without an alpha channel.
    pub alpha: Option<AlphaTrait>,
    /// When true (default), non-layout channels (`Index`, `ReadMask`,
    /// `WriteMask`, `Meta`) cause `Error::UnsupportedLayout`; when false they
    /// are ignored.
    pub fail_on_non_layout_channels: bool,
}

impl Default for CanonicalOptions {
    fn default() -> Self {
        Self {
            format: None,
            alpha: None,
            fail_on_non_layout_channels: true,
        }
    }
}

/// Checks that a canonical projection of `width × height × channels` samples
/// of `bytes_per_sample` bytes fits the canonical allocation limit
/// ([`MAX_DECODE_ALLOC_BYTES`], 256 MiB).
///
/// Uses checked arithmetic; an overflow or a size above the limit returns
/// [`Error::ImageTooLargeForCanonical`] (with `u64::MAX` as `required` on
/// arithmetic overflow). The projection materialises the whole image in a
/// `Vec`, so callers never reach this for images larger than the limit.
pub fn check_canonical_size(
    width: u32,
    height: u32,
    channels: usize,
    bytes_per_sample: usize,
) -> Result<u64, Error> {
    let required = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|v| u64::try_from(channels).ok().and_then(|c| v.checked_mul(c)))
        .and_then(|v| {
            u64::try_from(bytes_per_sample)
                .ok()
                .and_then(|b| v.checked_mul(b))
        })
        .ok_or(Error::ImageTooLargeForCanonical { required: u64::MAX })?;
    if required > MAX_DECODE_ALLOC_BYTES {
        return Err(Error::ImageTooLargeForCanonical { required });
    }
    Ok(required)
}

/// Typed row access shared by the three storage formats.
trait SampleRow: Sample {
    fn row_mut(buf: &mut [Self]) -> RowMut<'_>;
}

impl SampleRow for u8 {
    fn row_mut(buf: &mut [Self]) -> RowMut<'_> {
        RowMut::U8(buf)
    }
}

impl SampleRow for u16 {
    fn row_mut(buf: &mut [Self]) -> RowMut<'_> {
        RowMut::U16(buf)
    }
}

impl SampleRow for f32 {
    fn row_mut(buf: &mut [Self]) -> RowMut<'_> {
        RowMut::F32(buf)
    }
}

/// Alpha transformation applied to colour channels during projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AlphaTransform {
    None,
    Associate,
    Disassociate,
}

/// Resolved projection layout for one image.
#[derive(Clone, Debug)]
struct LayoutPlan {
    canonical: CanonicalColorspace,
    base_offsets: Vec<usize>,
    alpha_offset: Option<usize>,
    out_has_alpha: bool,
    transform: AlphaTransform,
}

fn base_channels(colorspace: Colorspace) -> Option<&'static [PixelChannel]> {
    match colorspace {
        Colorspace::Gray | Colorspace::LinearGray => Some(&[PixelChannel::Red]),
        Colorspace::SRGB | Colorspace::RGB => {
            Some(&[PixelChannel::Red, PixelChannel::Green, PixelChannel::Blue])
        }
        Colorspace::CMYK => Some(&[
            PixelChannel::Red,
            PixelChannel::Green,
            PixelChannel::Blue,
            PixelChannel::Black,
        ]),
        _ => None,
    }
}

fn plan_layout(image: &Image, opts: &CanonicalOptions) -> Result<LayoutPlan, Error> {
    // Palette expansion (PseudoClass) is not part of Phase 2 P0/P1; all
    // images produced by the model are Direct.
    if image.class() != ImageClass::Direct {
        return Err(Error::UnsupportedLayout);
    }
    let colorspace = image.colorspace();
    let base = base_channels(colorspace).ok_or(Error::UnsupportedLayout)?;
    let map = image.channel_map();

    let is_layout_channel =
        |channel: PixelChannel| channel == PixelChannel::Alpha || base.contains(&channel);
    if opts.fail_on_non_layout_channels
        && map
            .entries()
            .iter()
            .any(|entry| !is_layout_channel(entry.channel))
    {
        return Err(Error::UnsupportedLayout);
    }

    let base_offsets: Vec<usize> = base
        .iter()
        .map(|channel| map.offset(*channel).map(usize::from))
        .collect::<Option<Vec<_>>>()
        .ok_or(Error::UnsupportedLayout)?;
    let alpha_offset = map.offset(PixelChannel::Alpha).map(usize::from);

    let src_alpha_trait = image.alpha_trait();
    if alpha_offset.is_some() != (src_alpha_trait != AlphaTrait::None) {
        return Err(Error::UnsupportedLayout);
    }

    let out_alpha_trait = match (alpha_offset, opts.alpha) {
        (None, _) => AlphaTrait::None,
        (Some(_), None) => AlphaTrait::Straight,
        (Some(_), Some(trait_)) => trait_,
    };
    let out_has_alpha = out_alpha_trait != AlphaTrait::None;

    let transform = match (src_alpha_trait, out_alpha_trait) {
        (AlphaTrait::Straight, AlphaTrait::Premultiplied) => AlphaTransform::Associate,
        (AlphaTrait::Premultiplied, AlphaTrait::Straight)
        | (AlphaTrait::Premultiplied, AlphaTrait::None) => AlphaTransform::Disassociate,
        _ => AlphaTransform::None,
    };

    let canonical = match (colorspace, out_has_alpha) {
        (Colorspace::Gray | Colorspace::LinearGray, false) => CanonicalColorspace::Gray,
        (Colorspace::Gray | Colorspace::LinearGray, true) => CanonicalColorspace::GrayAlpha,
        (Colorspace::SRGB | Colorspace::RGB, false) => CanonicalColorspace::RGB,
        (Colorspace::SRGB | Colorspace::RGB, true) => CanonicalColorspace::RGBA,
        (Colorspace::CMYK, false) => CanonicalColorspace::CMYK,
        (Colorspace::CMYK, true) => CanonicalColorspace::CMYKA,
        _ => return Err(Error::UnsupportedLayout),
    };

    Ok(LayoutPlan {
        canonical,
        base_offsets,
        alpha_offset,
        out_has_alpha,
        transform,
    })
}

/// Identity projection: raw sample copies (bit-exact for F32).
fn project_raw<S: SampleRow>(
    image: &Image,
    width: usize,
    height: u32,
    src_channels: usize,
    plan: &LayoutPlan,
    capacity: usize,
) -> Result<Vec<S>, Error> {
    let row_len = width * src_channels;
    let mut row = vec![S::from_normalized_raw(0.0); row_len];
    let mut out = Vec::with_capacity(capacity);
    for y in 0..height {
        let mut row_mut = S::row_mut(&mut row);
        image.read_row(y, &mut row_mut)?;
        for x in 0..width {
            let base = x * src_channels;
            for &offset in &plan.base_offsets {
                out.push(row[base + offset]);
            }
            if plan.out_has_alpha {
                let offset = plan.alpha_offset.ok_or(Error::AlphaChannelMissing)?;
                out.push(row[base + offset]);
            }
        }
    }
    Ok(out)
}

/// Conversion path: normalised f64 intermediate (centralised `quantize`
/// rounding for integer targets, unclamped F32).
fn project_converted<S: SampleRow, T: Sample>(
    image: &Image,
    width: usize,
    height: u32,
    src_channels: usize,
    plan: &LayoutPlan,
    capacity: usize,
) -> Result<Vec<T>, Error> {
    let row_len = width * src_channels;
    let mut row = vec![S::from_normalized_raw(0.0); row_len];
    let mut out = Vec::with_capacity(capacity);
    for y in 0..height {
        let mut row_mut = S::row_mut(&mut row);
        image.read_row(y, &mut row_mut)?;
        for x in 0..width {
            let base = x * src_channels;
            let alpha = plan
                .alpha_offset
                .map(|offset| row[base + offset].to_normalized());
            for &offset in &plan.base_offsets {
                let mut value = row[base + offset].to_normalized();
                match plan.transform {
                    AlphaTransform::None => {}
                    AlphaTransform::Associate => {
                        let a = alpha.ok_or(Error::AlphaChannelMissing)?;
                        value *= a;
                    }
                    AlphaTransform::Disassociate => {
                        let a = alpha.ok_or(Error::AlphaChannelMissing)?;
                        value = if a > 0.0 { value / a } else { 0.0 };
                    }
                }
                out.push(T::from_normalized_raw(value));
            }
            if plan.out_has_alpha {
                let a = alpha.ok_or(Error::AlphaChannelMissing)?;
                out.push(T::from_normalized_raw(a));
            }
        }
    }
    Ok(out)
}

fn project_to_u8(
    image: &Image,
    width: usize,
    height: u32,
    src_channels: usize,
    plan: &LayoutPlan,
    capacity: usize,
) -> Result<Vec<u8>, Error> {
    match image.format() {
        SampleFormat::U8 => {
            if plan.transform == AlphaTransform::None {
                project_raw::<u8>(image, width, height, src_channels, plan, capacity)
            } else {
                project_converted::<u8, u8>(image, width, height, src_channels, plan, capacity)
            }
        }
        SampleFormat::U16 => {
            project_converted::<u16, u8>(image, width, height, src_channels, plan, capacity)
        }
        SampleFormat::F32 => {
            project_converted::<f32, u8>(image, width, height, src_channels, plan, capacity)
        }
    }
}

fn project_to_u16(
    image: &Image,
    width: usize,
    height: u32,
    src_channels: usize,
    plan: &LayoutPlan,
    capacity: usize,
) -> Result<Vec<u16>, Error> {
    match image.format() {
        SampleFormat::U8 => {
            project_converted::<u8, u16>(image, width, height, src_channels, plan, capacity)
        }
        SampleFormat::U16 => {
            if plan.transform == AlphaTransform::None {
                project_raw::<u16>(image, width, height, src_channels, plan, capacity)
            } else {
                project_converted::<u16, u16>(image, width, height, src_channels, plan, capacity)
            }
        }
        SampleFormat::F32 => {
            project_converted::<f32, u16>(image, width, height, src_channels, plan, capacity)
        }
    }
}

fn project_to_f32(
    image: &Image,
    width: usize,
    height: u32,
    src_channels: usize,
    plan: &LayoutPlan,
    capacity: usize,
) -> Result<Vec<f32>, Error> {
    match image.format() {
        SampleFormat::U8 => {
            project_converted::<u8, f32>(image, width, height, src_channels, plan, capacity)
        }
        SampleFormat::U16 => {
            project_converted::<u16, f32>(image, width, height, src_channels, plan, capacity)
        }
        SampleFormat::F32 => {
            if plan.transform == AlphaTransform::None {
                project_raw::<f32>(image, width, height, src_channels, plan, capacity)
            } else {
                project_converted::<f32, f32>(image, width, height, src_channels, plan, capacity)
            }
        }
    }
}

impl Image {
    /// Projects the image to the canonical comparison DTO with default
    /// [`CanonicalOptions`] (native storage format, straight alpha).
    pub fn to_canonical(&self) -> Result<Raster, Error> {
        self.to_canonical_with(&CanonicalOptions::default())
    }

    /// Projects the image to the canonical comparison DTO.
    ///
    /// See the [module documentation](self) for the layout mapping and
    /// conversion rules. The image is validated first; the allocation is
    /// checked against [`MAX_DECODE_ALLOC_BYTES`] before any `Vec` is
    /// allocated.
    pub fn to_canonical_with(&self, opts: &CanonicalOptions) -> Result<Raster, Error> {
        self.validate()?;
        let plan = plan_layout(self, opts)?;
        let width = self.width() as usize;
        let height = self.height();
        let src_channels = self.channels();
        let out_channels = plan.base_offsets.len() + usize::from(plan.out_has_alpha);
        let out_format = opts.format.unwrap_or_else(|| self.format());
        let required = check_canonical_size(
            self.width(),
            self.height(),
            out_channels,
            out_format.bytes(),
        )?;
        let capacity = usize::try_from(required / out_format.bytes() as u64).unwrap_or(usize::MAX);
        let storage = match out_format {
            SampleFormat::U8 => SampleStorage::U8(project_to_u8(
                self,
                width,
                height,
                src_channels,
                &plan,
                capacity,
            )?),
            SampleFormat::U16 => SampleStorage::U16(project_to_u16(
                self,
                width,
                height,
                src_channels,
                &plan,
                capacity,
            )?),
            SampleFormat::F32 => SampleStorage::F32(project_to_f32(
                self,
                width,
                height,
                src_channels,
                &plan,
                capacity,
            )?),
        };
        Ok(Raster {
            width: self.width(),
            height: self.height(),
            colorspace: plan.canonical,
            storage,
        })
    }

    /// Builds an image from a canonical [`Raster`] in the requested storage
    /// `format` and `depth`.
    ///
    /// The colorspace is inferred from the canonical layout (`Gray`/`GrayAlpha`
    /// → `Gray`, `RGB`/`RGBA` → `SRGB`, `CMYK`/`CMYKA` → `CMYK`; `Unknown`
    /// returns `Error::UnsupportedLayout`) and alpha is `Straight` when the
    /// layout has alpha, `None` otherwise. Storage conversion uses the
    /// centralised `quantize` helpers; same-format copies are bit-exact
    /// (including F32 NaN payloads and `-0.0`).
    pub fn from_canonical(
        raster: &Raster,
        format: SampleFormat,
        depth: Depth,
    ) -> Result<Self, Error> {
        let (colorspace, alpha_trait) = match raster.colorspace {
            CanonicalColorspace::Gray => (Colorspace::Gray, AlphaTrait::None),
            CanonicalColorspace::GrayAlpha => (Colorspace::Gray, AlphaTrait::Straight),
            CanonicalColorspace::RGB => (Colorspace::SRGB, AlphaTrait::None),
            CanonicalColorspace::RGBA => (Colorspace::SRGB, AlphaTrait::Straight),
            CanonicalColorspace::CMYK => (Colorspace::CMYK, AlphaTrait::None),
            CanonicalColorspace::CMYKA => (Colorspace::CMYK, AlphaTrait::Straight),
            CanonicalColorspace::Unknown => return Err(Error::UnsupportedLayout),
        };
        let geometry = Geometry::new(raster.width, raster.height)?;
        depth.validate_for(format)?;

        let channels =
            usize::try_from(raster.colorspace.channels()).map_err(|_| Error::UnsupportedLayout)?;
        let actual = storage_len(&raster.storage);
        let expected = u64::from(raster.width)
            .checked_mul(u64::from(raster.height))
            .and_then(|v| v.checked_mul(channels as u64));
        match expected {
            Some(expected) if expected == actual as u64 => {}
            Some(expected) => {
                return Err(Error::ChannelLayoutMismatch {
                    expected: usize::try_from(expected).unwrap_or(usize::MAX),
                    actual,
                });
            }
            None => {
                return Err(Error::ChannelLayoutMismatch {
                    expected: usize::MAX,
                    actual,
                });
            }
        }

        let width = raster.width as usize;
        let height = raster.height;
        let row_len = width * channels;
        let limits = Limits::default();
        let mut image = Image::new(geometry, colorspace, alpha_trait, format, depth, &limits)?;

        macro_rules! write_rows {
            ($src:expr, $variant:ident, $conv:expr) => {{
                for y in 0..height {
                    let start = y as usize * row_len;
                    let row: Vec<_> = $src[start..start + row_len]
                        .iter()
                        .map(|&value| $conv(value))
                        .collect();
                    image.write_row(y, RowRef::$variant(&row))?;
                }
            }};
        }

        match (&raster.storage, format) {
            (SampleStorage::U8(src), SampleFormat::U8) => {
                write_rows!(src, U8, |v: u8| v);
            }
            (SampleStorage::U8(src), SampleFormat::U16) => {
                write_rows!(src, U16, |v: u8| quantize::u8_to_u16(v));
            }
            (SampleStorage::U8(src), SampleFormat::F32) => {
                write_rows!(src, F32, |v: u8| f32::from_normalized_raw(
                    v.to_normalized()
                ));
            }
            (SampleStorage::U16(src), SampleFormat::U8) => {
                write_rows!(src, U8, |v: u16| quantize::u16_to_u8(v));
            }
            (SampleStorage::U16(src), SampleFormat::U16) => {
                write_rows!(src, U16, |v: u16| v);
            }
            (SampleStorage::U16(src), SampleFormat::F32) => {
                write_rows!(src, F32, |v: u16| f32::from_normalized_raw(
                    v.to_normalized()
                ));
            }
            (SampleStorage::F32(src), SampleFormat::U8) => {
                write_rows!(src, U8, |v: f32| quantize::normalized_to_u8(f64::from(v)));
            }
            (SampleStorage::F32(src), SampleFormat::U16) => {
                write_rows!(src, U16, |v: f32| quantize::normalized_to_u16(f64::from(v)));
            }
            (SampleStorage::F32(src), SampleFormat::F32) => {
                // Raw copy: preserves NaN payload, ±Inf, out-of-range and -0.0.
                write_rows!(src, F32, |v: f32| v);
            }
        }
        image.validate()?;
        Ok(image)
    }
}

impl Sequence {
    /// Projects every frame of the sequence to a canonical raster.
    ///
    /// The sequence must be non-empty and every frame valid; an empty
    /// sequence returns [`Error::SequenceEmpty`].
    pub fn to_canonical(&self) -> Result<Vec<Raster>, Error> {
        self.validate()?;
        self.frames().iter().map(Image::to_canonical).collect()
    }
}

fn storage_len(storage: &SampleStorage) -> usize {
    match storage {
        SampleStorage::U8(v) => v.len(),
        SampleStorage::U16(v) => v.len(),
        SampleStorage::F32(v) => v.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::{Cache, PixelGeometry, Storage};
    use crate::channel::{ChannelEntry, ChannelMap, PixelTrait};

    #[test]
    fn non_layout_channels_strict_vs_ignore() {
        let geometry = Geometry::new(1, 1).unwrap();
        let mut header = crate::image::ImageHeader::new(
            geometry,
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U8,
            Depth::BITS_8,
        )
        .unwrap();
        let color = PixelTrait::COPY | PixelTrait::UPDATE;
        let map = ChannelMap::with_entries_for_test(vec![
            ChannelEntry {
                channel: PixelChannel::Red,
                traits: color,
                offset: 0,
            },
            ChannelEntry {
                channel: PixelChannel::Green,
                traits: color,
                offset: 1,
            },
            ChannelEntry {
                channel: PixelChannel::Blue,
                traits: color,
                offset: 2,
            },
            ChannelEntry {
                channel: PixelChannel::Meta(0),
                traits: color,
                offset: 3,
            },
        ]);
        header.set_channel_map_for_test(map);
        let cache = Cache::new_memory(
            PixelGeometry {
                width: 1,
                height: 1,
                channels: 4,
            },
            0u8,
        )
        .unwrap();
        let mut image =
            Image::from_storage(header, Storage::U8(cache), &Limits::default()).unwrap();
        image.write_row(0, RowRef::U8(&[10, 20, 30, 99])).unwrap();

        // Default: strict, non-layout Meta channel rejects projection.
        let err = image.to_canonical().unwrap_err();
        assert!(matches!(err, Error::UnsupportedLayout));

        // Explicit ignore: base RGB channels are projected, Meta dropped.
        let opts = CanonicalOptions {
            fail_on_non_layout_channels: false,
            ..CanonicalOptions::default()
        };
        let raster = image.to_canonical_with(&opts).unwrap();
        assert_eq!(raster.colorspace, CanonicalColorspace::RGB);
        assert_eq!(raster.storage, SampleStorage::U8(vec![10, 20, 30]));
    }
}
