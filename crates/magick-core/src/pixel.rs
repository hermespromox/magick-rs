//! Normalised pixel value and zero-copy line views.
//!
//! [`Pixel`] is the normalised (`0..=1`, or unclamped HDRI) value view used by
//! conversions, tests and scalar operations. Critical paths (decoders,
//! encoders, resize) work on typed rows via [`crate::cache::RowRef`] /
//! [`crate::cache::RowMut`] and never go through `Pixel`.

use crate::channel::{ChannelMap, PixelChannel};
use crate::colorspace::{AlphaTrait, Colorspace};
use crate::sample::Sample;

/// Normalised pixel value (one pixel, not tied to any storage format).
///
/// Fields are stored as `f64` normalised values. For CMYK colourspaces the
/// `red` / `green` / `blue` fields hold C / M / Y (matching the channel-map
/// slots) and `black` holds K. NaN, ±Inf and `-0.0` are preserved as-is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pixel {
    /// Colorspace the values are expressed in.
    pub colorspace: Colorspace,
    /// Alpha association (`None` means the pixel has no alpha channel).
    pub alpha_trait: AlphaTrait,
    /// Red / grey / C slot.
    pub red: f64,
    /// Green / M slot.
    pub green: f64,
    /// Blue / Y slot.
    pub blue: f64,
    /// Black (K) slot.
    pub black: f64,
    /// Alpha (0 = transparent, 1 = opaque).
    pub alpha: f64,
    /// Palette index.
    pub index: f64,
}

impl Pixel {
    /// Builds a pixel from normalised channel samples ordered by `map`.
    ///
    /// `colorspace` is left [`Colorspace::Undefined`] and `alpha_trait` is
    /// inferred from the presence of an alpha channel in `map`. Callers that
    /// know the image layout (e.g. `Image::pixel`) overwrite them.
    ///
    /// Samples not present in `map` keep their defaults: colour fields `0.0`,
    /// `index` `0.0`, and `alpha` `1.0` when the map has no alpha channel
    /// (0.0 when it has one and the sample is missing).
    pub fn from_samples(row: &[f64], map: &ChannelMap) -> Pixel {
        let has_alpha = map.has_alpha();
        let mut pixel = Pixel {
            colorspace: Colorspace::Undefined,
            alpha_trait: if has_alpha {
                AlphaTrait::Straight
            } else {
                AlphaTrait::None
            },
            red: 0.0,
            green: 0.0,
            blue: 0.0,
            black: 0.0,
            alpha: if has_alpha { 0.0 } else { 1.0 },
            index: 0.0,
        };
        for entry in map.entries() {
            let Some(value) = row.get(entry.offset as usize).copied() else {
                continue;
            };
            match entry.channel {
                PixelChannel::Red => pixel.red = value,
                PixelChannel::Green => pixel.green = value,
                PixelChannel::Blue => pixel.blue = value,
                PixelChannel::Black => pixel.black = value,
                PixelChannel::Alpha => pixel.alpha = value,
                PixelChannel::Index => pixel.index = value,
                _ => {}
            }
        }
        pixel
    }

    /// Returns the normalised values of the channels listed in `map`.
    ///
    /// The returned vector is indexed by channel offset (`map.len()` entries);
    /// channels absent from the map contribute `0.0`.
    pub fn to_samples(&self, map: &ChannelMap) -> Vec<f64> {
        let mut samples = vec![0.0; map.len()];
        for entry in map.entries() {
            if let Some(slot) = samples.get_mut(entry.offset as usize) {
                *slot = self.channel_value(entry.channel);
            }
        }
        samples
    }

    /// Builds a pixel from typed samples in `map` order.
    ///
    /// Uses [`Sample::to_normalized`], so integer samples become `v / MAX`.
    pub fn from_channel_map<S: Sample>(samples: &[S], map: &ChannelMap) -> Pixel {
        let mut pixel = Pixel::from_samples(&[], map);
        for entry in map.entries() {
            let Some(sample) = samples.get(entry.offset as usize).copied() else {
                continue;
            };
            let value = sample.to_normalized();
            match entry.channel {
                PixelChannel::Red => pixel.red = value,
                PixelChannel::Green => pixel.green = value,
                PixelChannel::Blue => pixel.blue = value,
                PixelChannel::Black => pixel.black = value,
                PixelChannel::Alpha => pixel.alpha = value,
                PixelChannel::Index => pixel.index = value,
                _ => {}
            }
        }
        pixel
    }

    /// Writes this pixel into `out` according to `map`.
    ///
    /// Uses [`Sample::from_normalized_raw`]: integer formats clamp and round
    /// through `quantize`, while F32 preserves NaN/±Inf/out-of-range/`-0.0`.
    /// Offsets beyond `out.len()` are ignored (callers pass a full pixel
    /// slice).
    pub fn write_to<S: Sample>(&self, out: &mut [S], map: &ChannelMap) {
        for entry in map.entries() {
            if let Some(slot) = out.get_mut(entry.offset as usize) {
                *slot = S::from_normalized_raw(self.channel_value(entry.channel));
            }
        }
    }

    fn channel_value(&self, channel: PixelChannel) -> f64 {
        match channel {
            PixelChannel::Red => self.red,
            PixelChannel::Green => self.green,
            PixelChannel::Blue => self.blue,
            PixelChannel::Black => self.black,
            PixelChannel::Alpha => self.alpha,
            PixelChannel::Index => self.index,
            _ => 0.0,
        }
    }
}

/// Zero-copy read view of pixel `x` inside a typed row.
#[derive(Debug)]
pub struct PixelRef<'a, S: Sample> {
    row: &'a [S],
    x: usize,
    map: &'a ChannelMap,
}

impl<'a, S: Sample> PixelRef<'a, S> {
    /// Creates a view of pixel `x` in `row`.
    ///
    /// Returns `None` when `map` is empty or the pixel slice
    /// `x * map.len() .. (x + 1) * map.len()` is out of bounds.
    pub fn new(row: &'a [S], x: usize, map: &'a ChannelMap) -> Option<Self> {
        let channels = map.len();
        if channels == 0 {
            return None;
        }
        let start = x.checked_mul(channels)?;
        let end = start.checked_add(channels)?;
        if end > row.len() {
            return None;
        }
        Some(Self { row, x, map })
    }

    /// Returns the normalised value of channel `ch`, if present in the map.
    pub fn channel(&self, ch: PixelChannel) -> Option<f64> {
        let offset = usize::from(self.map.offset(ch)?);
        let start = self.x * self.map.len();
        self.row.get(start + offset).map(|s| s.to_normalized())
    }

    /// Number of channels in the underlying map.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether the underlying map is empty (never true for a constructed view).
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Zero-copy mutable view of pixel `x` inside a typed row.
#[derive(Debug)]
pub struct PixelMut<'a, S: Sample> {
    row: &'a mut [S],
    x: usize,
    map: &'a ChannelMap,
}

impl<'a, S: Sample> PixelMut<'a, S> {
    /// Creates a mutable view of pixel `x` in `row`.
    ///
    /// Returns `None` when `map` is empty or the pixel slice is out of bounds.
    pub fn new(row: &'a mut [S], x: usize, map: &'a ChannelMap) -> Option<Self> {
        let channels = map.len();
        if channels == 0 {
            return None;
        }
        let start = x.checked_mul(channels)?;
        let end = start.checked_add(channels)?;
        if end > row.len() {
            return None;
        }
        Some(Self { row, x, map })
    }

    /// Returns the normalised value of channel `ch`, if present in the map.
    pub fn channel(&self, ch: PixelChannel) -> Option<f64> {
        let offset = usize::from(self.map.offset(ch)?);
        let start = self.x * self.map.len();
        self.row.get(start + offset).map(|s| s.to_normalized())
    }

    /// Returns a mutable reference to channel `ch`, if present in the map.
    pub fn channel_mut(&mut self, ch: PixelChannel) -> Option<&mut S> {
        let offset = usize::from(self.map.offset(ch)?);
        let start = self.x * self.map.len();
        self.row.get_mut(start + offset)
    }

    /// Number of channels in the underlying map.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether the underlying map is empty (never true for a constructed view).
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba_map() -> ChannelMap {
        ChannelMap::for_colorspace(Colorspace::SRGB, AlphaTrait::Straight).unwrap()
    }

    #[test]
    fn pixel_roundtrip_normalised_samples() {
        let map = rgba_map();
        let values = [0.25, 0.5, 0.75, 1.0];
        let mut pixel = Pixel::from_samples(&values, &map);
        assert_eq!(pixel.alpha_trait, AlphaTrait::Straight);
        assert_eq!(pixel.red, 0.25);
        assert_eq!(pixel.green, 0.5);
        assert_eq!(pixel.blue, 0.75);
        assert_eq!(pixel.alpha, 1.0);
        pixel.colorspace = Colorspace::SRGB;
        assert_eq!(pixel.to_samples(&map), values);
    }

    #[test]
    fn pixel_samples_defaults_for_missing_channels() {
        let gray = ChannelMap::for_colorspace(Colorspace::Gray, AlphaTrait::None).unwrap();
        let p = Pixel::from_samples(&[0.5], &gray);
        assert_eq!(p.alpha_trait, AlphaTrait::None);
        assert_eq!(p.red, 0.5);
        assert_eq!(p.alpha, 1.0);
        assert_eq!(p.index, 0.0);
    }

    #[test]
    fn pixel_channel_map_typed_roundtrip() {
        let map = rgba_map();
        let samples: [u16; 4] = [0, 32_768, 65_535, 32_768];
        let p = Pixel::from_channel_map(&samples, &map);
        assert_eq!(p.red, 0.0);
        assert_eq!(p.green, 32_768.0 / 65_535.0);
        assert_eq!(p.blue, 1.0);
        assert_eq!(p.alpha, 32_768.0 / 65_535.0);

        let mut out = [0u16; 4];
        p.write_to(&mut out, &map);
        assert_eq!(out[0], 0);
        assert_eq!(out[1], 32_768);
        assert_eq!(out[2], 65_535);
        assert_eq!(out[3], 32_768);
    }

    #[test]
    fn pixel_f32_write_preserves_special_values() {
        let gray = ChannelMap::for_colorspace(Colorspace::Gray, AlphaTrait::None).unwrap();
        let p = Pixel {
            colorspace: Colorspace::RGB,
            alpha_trait: AlphaTrait::None,
            red: f64::from(f32::NAN),
            green: 0.0,
            blue: 0.0,
            black: 0.0,
            alpha: 1.0,
            index: 0.0,
        };
        let mut out = [0.0f32; 1];
        p.write_to(&mut out, &gray);
        assert!(out[0].is_nan());

        let p = Pixel { red: -0.0, ..p };
        p.write_to(&mut out, &gray);
        assert!(out[0].is_sign_negative());
        assert_eq!(out[0].to_bits(), (-0.0f32).to_bits());

        let p = Pixel { red: 2.5, ..p };
        let mut out = [0.0f32; 1];
        p.write_to(&mut out, &gray);
        assert_eq!(out[0], 2.5);
    }

    #[test]
    fn pixel_u8_write_clamps() {
        let gray = ChannelMap::for_colorspace(Colorspace::Gray, AlphaTrait::None).unwrap();
        let p = Pixel {
            colorspace: Colorspace::RGB,
            alpha_trait: AlphaTrait::None,
            red: 2.5,
            green: 0.0,
            blue: 0.0,
            black: 0.0,
            alpha: 1.0,
            index: 0.0,
        };
        let mut out = [0u8; 1];
        p.write_to(&mut out, &gray);
        assert_eq!(out[0], 255);

        let p = Pixel { red: f64::NAN, ..p };
        p.write_to(&mut out, &gray);
        assert_eq!(out[0], 0);
    }

    #[test]
    fn pixel_ref_and_pixel_mut_views() {
        let map = rgba_map();
        // Two pixels in a row.
        let row = [10u8, 20, 30, 40, 50, 60, 70, 80];
        let r0 = PixelRef::new(&row, 0, &map).unwrap();
        assert_eq!(r0.channel(PixelChannel::Red), Some(10.0 / 255.0));
        assert_eq!(r0.channel(PixelChannel::Alpha), Some(40.0 / 255.0));
        assert_eq!(r0.channel(PixelChannel::Black), None);
        let r1 = PixelRef::new(&row, 1, &map).unwrap();
        assert_eq!(r1.channel(PixelChannel::Red), Some(50.0 / 255.0));
        assert!(PixelRef::new(&row, 2, &map).is_none());

        let mut row = row;
        {
            let mut p = PixelMut::new(&mut row, 1, &map).unwrap();
            assert_eq!(p.channel(PixelChannel::Green), Some(60.0 / 255.0));
            *p.channel_mut(PixelChannel::Blue).unwrap() = 200;
            assert!(p.channel_mut(PixelChannel::Black).is_none());
        }
        assert_eq!(row, [10, 20, 30, 40, 50, 60, 200, 80]);
        assert!(PixelMut::new(&mut row, 2, &map).is_none());
    }

    #[test]
    fn pixel_views_respect_map_length() {
        let map = ChannelMap::for_colorspace(Colorspace::SRGB, AlphaTrait::None).unwrap();
        let row = [0u8; 3];
        let view = PixelRef::new(&row, 0, &map).unwrap();
        assert_eq!(view.len(), 3);
        assert!(!view.is_empty());
    }
}
