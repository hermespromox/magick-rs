//! Colorspaces, alpha association state, intensity methods and shared CLI
//! value parsers.

use core::fmt;

use crate::channel::PixelChannel;
use crate::error::Error;

/// Colorspace of the pixel values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Colorspace {
    /// Unset colorspace.
    Undefined,
    /// sRGB (non-linear).
    SRGB,
    /// Linear RGB.
    RGB,
    /// Linear grey (one channel).
    Gray,
    /// Linear-light grey.
    LinearGray,
    /// CMYK (four channels; C/M/Y stored in the Red/Green/Blue slots).
    CMYK,
    /// CMY (reserved, unsupported in Phase 2).
    CMY,
    /// CIE L*a*b* (reserved, unsupported in Phase 2).
    Lab,
    /// CIE XYZ (reserved, unsupported in Phase 2).
    XYZ,
    /// HSB/HSV (reserved, unsupported in Phase 2).
    HSB,
    /// YCbCr (reserved, unsupported in Phase 2).
    YCbCr,
    /// Fully transparent (reserved).
    Transparent,
}

impl Colorspace {
    /// Number of color channels (excluding alpha).
    pub const fn color_channels(self) -> u8 {
        match self {
            Self::Undefined | Self::Transparent => 0,
            Self::Gray | Self::LinearGray => 1,
            Self::SRGB
            | Self::RGB
            | Self::CMY
            | Self::Lab
            | Self::XYZ
            | Self::HSB
            | Self::YCbCr => 3,
            Self::CMYK => 4,
        }
    }

    /// Base color channels in storage order; empty for unsupported spaces.
    pub const fn base_colors(self) -> &'static [PixelChannel] {
        match self {
            Self::Gray | Self::LinearGray => &[PixelChannel::Red],
            Self::SRGB | Self::RGB => &[PixelChannel::Red, PixelChannel::Green, PixelChannel::Blue],
            Self::CMYK => &[
                PixelChannel::Red,
                PixelChannel::Green,
                PixelChannel::Blue,
                PixelChannel::Black,
            ],
            _ => &[],
        }
    }

    /// Whether this colorspace is implemented in Phase 2.
    pub const fn is_supported_phase2(self) -> bool {
        matches!(
            self,
            Self::SRGB | Self::RGB | Self::Gray | Self::LinearGray | Self::CMYK
        )
    }
}

impl fmt::Display for Colorspace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Undefined => "Undefined",
            Self::SRGB => "SRGB",
            Self::RGB => "RGB",
            Self::Gray => "Gray",
            Self::LinearGray => "LinearGray",
            Self::CMYK => "CMYK",
            Self::CMY => "CMY",
            Self::Lab => "Lab",
            Self::XYZ => "XYZ",
            Self::HSB => "HSB",
            Self::YCbCr => "YCbCr",
            Self::Transparent => "Transparent",
        };
        f.write_str(name)
    }
}

/// Alpha association state. `None` ⇔ no alpha channel; `Straight` or
/// `Premultiplied` ⇔ exactly one alpha channel (0 = transparent, max = opaque).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AlphaTrait {
    /// No alpha channel.
    None,
    /// Unassociated (straight) alpha.
    Straight,
    /// Associated (premultiplied) alpha.
    Premultiplied,
}

/// Method used to reduce RGB to intensity/grey.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PixelIntensityMethod {
    /// Default method (pending differential confirmation).
    Undefined,
    /// Arithmetic average of channels.
    Average,
    /// HSB brightness (max channel).
    Brightness,
    /// HSL lightness ((max + min) / 2).
    Lightness,
    /// Mean square of channels.
    MS,
    /// Rec. 601 luma (non-linear coefficients).
    Rec601Luma,
    /// Rec. 601 luminance (linearised).
    Rec601Luminance,
    /// Rec. 709 luma (non-linear coefficients).
    Rec709Luma,
    /// Rec. 709 luminance (linearised).
    Rec709Luminance,
    /// Root mean square of channels.
    RMS,
}

/// Parses a `-colorspace` option value (case-insensitive).
///
/// Accepts: `gray`/`grey`, `lineargray`/`linear-gray`, `srgb`, `rgb`, `cmyk`.
pub fn parse_colorspace(name: &str) -> Result<Colorspace, Error> {
    match name.to_ascii_lowercase().as_str() {
        "gray" | "grey" => Ok(Colorspace::Gray),
        "lineargray" | "linear-gray" => Ok(Colorspace::LinearGray),
        "srgb" => Ok(Colorspace::SRGB),
        "rgb" => Ok(Colorspace::RGB),
        "cmyk" => Ok(Colorspace::CMYK),
        _ => Err(Error::InvalidOptionValue {
            option: "colorspace",
            value: name.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorspace_channel_counts_and_base_colors() {
        assert_eq!(Colorspace::Gray.color_channels(), 1);
        assert_eq!(Colorspace::LinearGray.color_channels(), 1);
        assert_eq!(Colorspace::SRGB.color_channels(), 3);
        assert_eq!(Colorspace::RGB.color_channels(), 3);
        assert_eq!(Colorspace::CMYK.color_channels(), 4);
        assert_eq!(Colorspace::Undefined.color_channels(), 0);
        assert_eq!(Colorspace::Gray.base_colors(), &[PixelChannel::Red]);
        assert_eq!(
            Colorspace::SRGB.base_colors(),
            &[PixelChannel::Red, PixelChannel::Green, PixelChannel::Blue]
        );
        assert_eq!(
            Colorspace::CMYK.base_colors(),
            &[
                PixelChannel::Red,
                PixelChannel::Green,
                PixelChannel::Blue,
                PixelChannel::Black
            ]
        );
        assert!(Colorspace::CMYK.is_supported_phase2());
        assert!(!Colorspace::Lab.is_supported_phase2());
        assert!(!Colorspace::Undefined.is_supported_phase2());
        assert!(Colorspace::SRGB.base_colors().len() == 3);
    }

    #[test]
    fn parse_colorspace_accepts_case_insensitive_aliases() {
        for (input, expected) in [
            ("Gray", Colorspace::Gray),
            ("gray", Colorspace::Gray),
            ("GREY", Colorspace::Gray),
            ("grey", Colorspace::Gray),
            ("sRGB", Colorspace::SRGB),
            ("RGB", Colorspace::RGB),
            ("CMYK", Colorspace::CMYK),
            ("LinearGray", Colorspace::LinearGray),
            ("linear-gray", Colorspace::LinearGray),
            ("lineargray", Colorspace::LinearGray),
        ] {
            assert_eq!(parse_colorspace(input).unwrap(), expected, "input {input}");
        }
    }

    #[test]
    fn parse_colorspace_rejects_unknown() {
        for input in ["bogus", "", "gray ", "s rgb", "rgba", "lab"] {
            let err = parse_colorspace(input).unwrap_err();
            assert!(
                matches!(
                    &err,
                    Error::InvalidOptionValue { option, value }
                        if *option == "colorspace" && value == input
                ),
                "input {input:?} produced {err:?}"
            );
        }
    }
}
