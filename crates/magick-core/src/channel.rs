//! Pixel channels, traits, channel map and channel mask (ABI values preserved).

use core::ops::BitOr;

use crate::colorspace::{AlphaTrait, Colorspace};
use crate::error::Error;
use crate::sample::{Depth, SampleFormat};

/// Channel identifier; the numeric values match ImageMagick's ABI order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PixelChannel {
    /// Red; also the grey channel for Gray/LinearGray, and C for CMYK.
    Red,
    /// Green; also M for CMYK.
    Green,
    /// Blue; also Y for CMYK.
    Blue,
    /// CMYK black (K).
    Black,
    /// Alpha (0 = transparent, max = opaque).
    Alpha,
    /// Palette index.
    Index,
    /// Read mask channel.
    ReadMask,
    /// Write mask channel.
    WriteMask,
    /// Meta channel `i`.
    Meta(u16),
}

impl PixelChannel {
    /// ImageMagick ABI value: `Red=0`, `Green=1`, `Blue=2`, `Black=3`,
    /// `Alpha=4`, `Index=5`, `ReadMask=6`, `WriteMask=7`, `Meta(i)=8+i`.
    pub const fn im_value(self) -> u16 {
        match self {
            Self::Red => 0,
            Self::Green => 1,
            Self::Blue => 2,
            Self::Black => 3,
            Self::Alpha => 4,
            Self::Index => 5,
            Self::ReadMask => 6,
            Self::WriteMask => 7,
            Self::Meta(i) => 8u16.saturating_add(i),
        }
    }
}

/// Bitflags describing how an operation treats a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelTrait(u8);

impl PixelTrait {
    /// No trait defined (`0`).
    pub const UNDEFINED: Self = Self(0);
    /// Channel value is copied from the source (`1`).
    pub const COPY: Self = Self(1);
    /// Channel value is updated by the operation (`2`).
    pub const UPDATE: Self = Self(2);
    /// Channel contributes to alpha blending (`4`).
    pub const BLEND: Self = Self(4);

    /// Union of two trait sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Raw bit pattern (`UNDEFINED=0, COPY=1, UPDATE=2, BLEND=4`).
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Whether every flag in `other` is set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Whether no flag is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for PixelTrait {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

/// One entry of a [`ChannelMap`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChannelEntry {
    /// Channel identifier.
    pub channel: PixelChannel,
    /// Operation traits for this channel.
    pub traits: PixelTrait,
    /// Interleaved offset inside a pixel.
    pub offset: u8,
}

/// Ordered layout of channels in a pixel buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelMap {
    entries: Vec<ChannelEntry>,
}

#[cfg(test)]
impl ChannelMap {
    /// Test-only constructor allowing arbitrary entries (e.g. non-layout
    /// mask/meta channels, which Phase 2 has no public constructor for).
    pub(crate) fn with_entries_for_test(entries: Vec<ChannelEntry>) -> Self {
        Self { entries }
    }
}

impl ChannelMap {
    /// Builds the canonical layout for a colorspace and alpha trait.
    ///
    /// Layouts: Gray/LinearGray (+alpha) → `[Red]`/`[Red, Alpha]`;
    /// SRGB/RGB (+alpha) → `[Red, Green, Blue]` (+`Alpha`); CMYK (+alpha) →
    /// `[Red, Green, Blue, Black]` (+`Alpha`), where R/G/B slots hold C/M/Y.
    /// Offsets are consecutive from `0`; color traits are `COPY | UPDATE`,
    /// alpha traits are `COPY | UPDATE | BLEND`.
    pub fn for_colorspace(cs: Colorspace, alpha: AlphaTrait) -> Result<Self, Error> {
        if !cs.is_supported_phase2() {
            return Err(Error::UnsupportedColorspace(cs));
        }
        let mut entries = Vec::new();
        let color_traits = PixelTrait::COPY | PixelTrait::UPDATE;
        for channel in cs.base_colors() {
            entries.push(ChannelEntry {
                channel: *channel,
                traits: color_traits,
                offset: entries.len() as u8,
            });
        }
        if alpha != AlphaTrait::None {
            entries.push(ChannelEntry {
                channel: PixelChannel::Alpha,
                traits: color_traits | PixelTrait::BLEND,
                offset: entries.len() as u8,
            });
        }
        Ok(Self { entries })
    }

    /// Entries in storage order.
    pub fn entries(&self) -> &[ChannelEntry] {
        &self.entries
    }

    /// Number of channels.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the map has no channels.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Offset of a channel if present.
    pub fn offset(&self, ch: PixelChannel) -> Option<u8> {
        self.entries
            .iter()
            .find(|entry| entry.channel == ch)
            .map(|entry| entry.offset)
    }

    /// Whether the map contains an alpha channel.
    pub fn has_alpha(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.channel == PixelChannel::Alpha)
    }

    /// Validates the map against colorspace, alpha trait, sample format and depth.
    ///
    /// Rejects unsupported colorspaces, depth beyond the format, alpha
    /// presence mismatch (`AlphaChannelPresent`/`AlphaChannelMissing`),
    /// duplicate channels, non-contiguous/out-of-order offsets and a layout
    /// whose base color channels do not match the colorspace.
    pub fn validate(
        &self,
        cs: Colorspace,
        alpha: AlphaTrait,
        format: SampleFormat,
        depth: Depth,
    ) -> Result<(), Error> {
        if !cs.is_supported_phase2() {
            return Err(Error::UnsupportedColorspace(cs));
        }
        depth.validate_for(format)?;

        let alpha_count = self
            .entries
            .iter()
            .filter(|entry| entry.channel == PixelChannel::Alpha)
            .count();
        match alpha {
            AlphaTrait::None => {
                if alpha_count > 0 {
                    return Err(Error::AlphaChannelPresent);
                }
            }
            AlphaTrait::Straight | AlphaTrait::Premultiplied => {
                if alpha_count == 0 {
                    return Err(Error::AlphaChannelMissing);
                }
            }
        }

        for (idx, entry) in self.entries.iter().enumerate() {
            if entry.offset as usize != idx {
                return Err(Error::InvalidChannelMap {
                    reason: format!(
                        "entry {idx} ({:?}) has offset {}, expected {idx}",
                        entry.channel, entry.offset
                    ),
                });
            }
            if entry.channel != PixelChannel::Alpha
                && self.entries[..idx]
                    .iter()
                    .any(|prev| prev.channel == entry.channel)
            {
                return Err(Error::InvalidChannelMap {
                    reason: format!("duplicate channel {:?}", entry.channel),
                });
            }
        }
        if alpha_count > 1 {
            return Err(Error::InvalidChannelMap {
                reason: "duplicate channel Alpha".to_string(),
            });
        }

        let is_extra = |ch: PixelChannel| {
            matches!(
                ch,
                PixelChannel::Alpha
                    | PixelChannel::Index
                    | PixelChannel::ReadMask
                    | PixelChannel::WriteMask
                    | PixelChannel::Meta(_)
            )
        };
        let layout: Vec<PixelChannel> = self
            .entries
            .iter()
            .map(|entry| entry.channel)
            .filter(|ch| !is_extra(*ch))
            .collect();
        let expected = cs.base_colors();
        if layout.as_slice() != expected {
            return Err(Error::InvalidChannelMap {
                reason: format!(
                    "base color channels {:?} do not match colorspace {cs} (expected {:?})",
                    layout, expected
                ),
            });
        }
        Ok(())
    }
}

/// Bit mask selecting channels (ImageMagick values preserved).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChannelMask(u32);

impl ChannelMask {
    /// Empty mask (`0`).
    pub const NONE: Self = Self(0);
    /// Red channel (also grey).
    pub const RED: Self = Self(1);
    /// Alias of [`ChannelMask::RED`] for grey colorspaces.
    pub const GRAY: Self = Self::RED;
    /// Green channel.
    pub const GREEN: Self = Self(2);
    /// Blue channel.
    pub const BLUE: Self = Self(4);
    /// Black (K) channel.
    pub const BLACK: Self = Self(8);
    /// Alpha channel.
    pub const ALPHA: Self = Self(16);
    /// Palette index channel.
    pub const INDEX: Self = Self(32);
    /// Read mask channel.
    pub const READ_MASK: Self = Self(64);
    /// Write mask channel.
    pub const WRITE_MASK: Self = Self(128);
    /// Meta channel mask.
    pub const META: Self = Self(256);
    /// Composite mask flag.
    pub const COMPOSITE_MASK: Self = Self(512);
    /// Composite color channels (`RED | GREEN | BLUE | BLACK | ALPHA`).
    pub const COMPOSITE: Self = Self(31);
    /// All channels mask (`134_217_727`).
    pub const ALL: Self = Self(134_217_727);

    /// Whether every bit of `other` is set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Union of two masks.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Raw bit pattern.
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl BitOr for ChannelMask {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(channel: PixelChannel, offset: u8) -> ChannelEntry {
        ChannelEntry {
            channel,
            traits: PixelTrait::COPY | PixelTrait::UPDATE,
            offset,
        }
    }

    #[test]
    fn pixel_channel_im_values() {
        assert_eq!(PixelChannel::Red.im_value(), 0);
        assert_eq!(PixelChannel::Green.im_value(), 1);
        assert_eq!(PixelChannel::Blue.im_value(), 2);
        assert_eq!(PixelChannel::Black.im_value(), 3);
        assert_eq!(PixelChannel::Alpha.im_value(), 4);
        assert_eq!(PixelChannel::Index.im_value(), 5);
        assert_eq!(PixelChannel::ReadMask.im_value(), 6);
        assert_eq!(PixelChannel::WriteMask.im_value(), 7);
        assert_eq!(PixelChannel::Meta(0).im_value(), 8);
        assert_eq!(PixelChannel::Meta(7).im_value(), 15);
    }

    #[test]
    fn pixel_trait_bits() {
        assert_eq!(PixelTrait::UNDEFINED.raw(), 0);
        assert_eq!(PixelTrait::COPY.raw(), 1);
        assert_eq!(PixelTrait::UPDATE.raw(), 2);
        assert_eq!(PixelTrait::BLEND.raw(), 4);
        let traits = PixelTrait::COPY | PixelTrait::UPDATE | PixelTrait::BLEND;
        assert!(traits.contains(PixelTrait::COPY));
        assert!(traits.contains(PixelTrait::UPDATE));
        assert!(traits.contains(PixelTrait::BLEND));
        assert!(!PixelTrait::COPY.contains(PixelTrait::UPDATE));
        assert!(PixelTrait::UNDEFINED.is_empty());
        assert!(traits.contains(PixelTrait::COPY | PixelTrait::BLEND));
        assert!(!PixelTrait::COPY.contains(PixelTrait::COPY | PixelTrait::BLEND));
    }

    #[test]
    fn channel_map_layouts_all_supported_colorspaces() {
        let cases: [(Colorspace, AlphaTrait, &[PixelChannel]); 10] = [
            (Colorspace::Gray, AlphaTrait::None, &[PixelChannel::Red]),
            (
                Colorspace::Gray,
                AlphaTrait::Straight,
                &[PixelChannel::Red, PixelChannel::Alpha],
            ),
            (
                Colorspace::LinearGray,
                AlphaTrait::None,
                &[PixelChannel::Red],
            ),
            (
                Colorspace::LinearGray,
                AlphaTrait::Premultiplied,
                &[PixelChannel::Red, PixelChannel::Alpha],
            ),
            (
                Colorspace::SRGB,
                AlphaTrait::None,
                &[PixelChannel::Red, PixelChannel::Green, PixelChannel::Blue],
            ),
            (
                Colorspace::RGB,
                AlphaTrait::Straight,
                &[
                    PixelChannel::Red,
                    PixelChannel::Green,
                    PixelChannel::Blue,
                    PixelChannel::Alpha,
                ],
            ),
            (
                Colorspace::SRGB,
                AlphaTrait::Premultiplied,
                &[
                    PixelChannel::Red,
                    PixelChannel::Green,
                    PixelChannel::Blue,
                    PixelChannel::Alpha,
                ],
            ),
            (
                Colorspace::RGB,
                AlphaTrait::None,
                &[PixelChannel::Red, PixelChannel::Green, PixelChannel::Blue],
            ),
            (
                Colorspace::CMYK,
                AlphaTrait::None,
                &[
                    PixelChannel::Red,
                    PixelChannel::Green,
                    PixelChannel::Blue,
                    PixelChannel::Black,
                ],
            ),
            (
                Colorspace::CMYK,
                AlphaTrait::Straight,
                &[
                    PixelChannel::Red,
                    PixelChannel::Green,
                    PixelChannel::Blue,
                    PixelChannel::Black,
                    PixelChannel::Alpha,
                ],
            ),
        ];
        for (cs, alpha, expected) in cases {
            let map = ChannelMap::for_colorspace(cs, alpha).unwrap();
            let channels: Vec<PixelChannel> = map.entries().iter().map(|e| e.channel).collect();
            assert_eq!(channels, expected, "{cs} {alpha:?}");
            assert_eq!(map.len(), expected.len());
            assert_eq!(map.is_empty(), expected.is_empty());
            for (i, e) in map.entries().iter().enumerate() {
                assert_eq!(e.offset as usize, i);
                assert!(e.traits.contains(PixelTrait::COPY | PixelTrait::UPDATE));
            }
            let last = map.entries().last().unwrap();
            if last.channel == PixelChannel::Alpha {
                assert!(last.traits.contains(PixelTrait::BLEND));
            }
            assert_eq!(map.has_alpha(), alpha != AlphaTrait::None);
            for ch in expected {
                assert!(map.offset(*ch).is_some());
            }
            map.validate(cs, alpha, SampleFormat::U16, Depth::BITS_16)
                .unwrap();
        }
    }

    #[test]
    fn for_colorspace_rejects_unsupported() {
        for cs in [Colorspace::Undefined, Colorspace::Lab, Colorspace::CMY] {
            let err = ChannelMap::for_colorspace(cs, AlphaTrait::None).unwrap_err();
            assert!(matches!(err, Error::UnsupportedColorspace(c) if c == cs));
        }
    }

    #[test]
    fn validate_rejects_invalid_maps() {
        let map = ChannelMap::for_colorspace(Colorspace::SRGB, AlphaTrait::Straight).unwrap();
        // Missing alpha.
        let err = map
            .validate(
                Colorspace::SRGB,
                AlphaTrait::None,
                SampleFormat::U16,
                Depth::BITS_8,
            )
            .unwrap_err();
        assert!(matches!(err, Error::AlphaChannelPresent));
        let rgba_no_alpha = ChannelMap::for_colorspace(Colorspace::SRGB, AlphaTrait::None).unwrap();
        let err = rgba_no_alpha
            .validate(
                Colorspace::SRGB,
                AlphaTrait::Straight,
                SampleFormat::U16,
                Depth::BITS_8,
            )
            .unwrap_err();
        assert!(matches!(err, Error::AlphaChannelMissing));

        // Duplicate channel.
        let dup = ChannelMap {
            entries: vec![
                entry(PixelChannel::Red, 0),
                entry(PixelChannel::Red, 1),
                entry(PixelChannel::Blue, 2),
            ],
        };
        let err = dup
            .validate(
                Colorspace::SRGB,
                AlphaTrait::None,
                SampleFormat::U16,
                Depth::BITS_8,
            )
            .unwrap_err();
        assert!(matches!(err, Error::InvalidChannelMap { .. }));

        // Non-contiguous offsets.
        let gap = ChannelMap {
            entries: vec![
                entry(PixelChannel::Red, 0),
                entry(PixelChannel::Green, 2),
                entry(PixelChannel::Blue, 2),
            ],
        };
        let err = gap
            .validate(
                Colorspace::SRGB,
                AlphaTrait::None,
                SampleFormat::U16,
                Depth::BITS_8,
            )
            .unwrap_err();
        assert!(matches!(err, Error::InvalidChannelMap { .. }));

        // Wrong base count for colorspace.
        let rgb_map = ChannelMap::for_colorspace(Colorspace::SRGB, AlphaTrait::None).unwrap();
        let err = rgb_map
            .validate(
                Colorspace::Gray,
                AlphaTrait::None,
                SampleFormat::U16,
                Depth::BITS_8,
            )
            .unwrap_err();
        assert!(matches!(err, Error::InvalidChannelMap { .. }));

        // Depth exceeds format.
        let err = rgb_map
            .validate(
                Colorspace::SRGB,
                AlphaTrait::None,
                SampleFormat::U8,
                Depth::BITS_16,
            )
            .unwrap_err();
        assert!(matches!(
            err,
            Error::DepthExceedsFormat {
                depth: 16,
                format: SampleFormat::U8
            }
        ));
    }

    #[test]
    fn channel_mask_values_and_ops() {
        assert_eq!(ChannelMask::RED.raw(), 1);
        assert_eq!(ChannelMask::GRAY.raw(), 1);
        assert_eq!(ChannelMask::GREEN.raw(), 2);
        assert_eq!(ChannelMask::BLUE.raw(), 4);
        assert_eq!(ChannelMask::BLACK.raw(), 8);
        assert_eq!(ChannelMask::ALPHA.raw(), 16);
        assert_eq!(ChannelMask::INDEX.raw(), 32);
        assert_eq!(ChannelMask::READ_MASK.raw(), 64);
        assert_eq!(ChannelMask::WRITE_MASK.raw(), 128);
        assert_eq!(ChannelMask::META.raw(), 256);
        assert_eq!(ChannelMask::COMPOSITE_MASK.raw(), 512);
        assert_eq!(ChannelMask::COMPOSITE.raw(), 31);
        assert_eq!(ChannelMask::ALL.raw(), 134_217_727);
        assert!(ChannelMask::COMPOSITE.contains(ChannelMask::ALPHA));
        assert!(ChannelMask::COMPOSITE.contains(ChannelMask::RED | ChannelMask::BLUE));
        assert!(!ChannelMask::RED.contains(ChannelMask::GREEN));
        assert_eq!(
            ChannelMask::RED.union(ChannelMask::GREEN).raw(),
            ChannelMask::RED.raw() | ChannelMask::GREEN.raw()
        );
    }
}
