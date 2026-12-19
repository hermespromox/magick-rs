//! Geometries: canvas, pixel layout, region, page, resolution and `-resize`.

use core::fmt;
use core::str::FromStr;

use crate::error::Error;

/// Image canvas geometry (`columns` × `rows`), both strictly positive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Geometry {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl Geometry {
    /// Builds a geometry, rejecting a zero width or height.
    pub fn new(width: u32, height: u32) -> Result<Self, Error> {
        if width == 0 || height == 0 {
            return Err(Error::InvalidDimensions { width, height });
        }
        Ok(Self { width, height })
    }

    /// Total number of pixels, computed in `u64` (never overflows `u32`).
    pub fn pixel_count(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// Full pixel-buffer geometry, including the channel count.
///
/// Defined here (not in `cache`) so every module can use it without a cache
/// dependency; `cache` imports/re-exports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelGeometry {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Number of interleaved channels per pixel.
    pub channels: usize,
}

impl fmt::Display for PixelGeometry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}x{}", self.width, self.height, self.channels)
    }
}

/// Sub-rectangle of a pixel buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Region {
    /// Left offset in pixels.
    pub x: u32,
    /// Top offset in pixels.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}+{}+{}", self.width, self.height, self.x, self.y)
    }
}

impl Region {
    /// Checks the region lies inside `geometry`, using `u64` arithmetic so
    /// `x + width` / `y + height` cannot wrap around.
    pub fn checked_against(self, geometry: PixelGeometry) -> Result<(), Error> {
        let x_end = u64::from(self.x) + u64::from(self.width);
        let y_end = u64::from(self.y) + u64::from(self.height);
        if x_end <= u64::from(geometry.width) && y_end <= u64::from(geometry.height) {
            Ok(())
        } else {
            Err(Error::RegionOutOfBounds {
                region: self,
                geometry,
            })
        }
    }
}

/// Page geometry (virtual canvas); offsets are signed and dimensions may
/// exceed the image (GIF/APNG frames, out-of-canvas composites).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageGeometry {
    /// Virtual canvas width.
    pub width: u32,
    /// Virtual canvas height.
    pub height: u32,
    /// Horizontal offset on the page.
    pub x: i32,
    /// Vertical offset on the page.
    pub y: i32,
}

/// A point in image space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// X coordinate.
    pub x: f64,
    /// Y coordinate.
    pub y: f64,
}

/// Resolved resolution with its unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolution {
    /// Horizontal resolution.
    pub x: f64,
    /// Vertical resolution.
    pub y: f64,
    /// Unit of the resolution values.
    pub units: ResolutionUnits,
}

/// Unit for [`Resolution`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolutionUnits {
    /// Unit unknown/unspecified.
    Undefined,
    /// Dots per inch.
    PixelsPerInch,
    /// Dots per centimetre.
    PixelsPerCentimeter,
}

/// How `WxH` fits the source: `WxH` (Fit), `WxH^` (Fill), `WxH!` (Force).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoxMode {
    /// Preserve aspect ratio, fit inside the box (`WxH`).
    Fit,
    /// Preserve aspect ratio, cover the box (`WxH^`).
    Fill,
    /// Force the exact box dimensions (`WxH!`).
    Force,
}

/// `-resize` geometry: `"50%"`, `"64x64"`, `"20x20^"`, `"64x64!"`, `"10x"`,
/// `"x10"`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResizeGeometry {
    /// Percentage scaling (`N%`), strictly positive finite number.
    Percent(f64),
    /// Pixel box with optional width/height and a [`BoxMode`].
    Box {
        /// Requested width, if any.
        width: Option<u32>,
        /// Requested height, if any.
        height: Option<u32>,
        /// Fit/fill/force semantics.
        mode: BoxMode,
    },
}

impl FromStr for ResizeGeometry {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        let invalid = || Error::InvalidOptionValue {
            option: "resize",
            value: s.to_string(),
        };
        if s.is_empty() {
            return Err(invalid());
        }
        // Flags outside Phase 2 scope are reported explicitly.
        if s.contains('>') || s.contains('<') || s.contains('@') {
            return Err(Error::UnsupportedOperation(
                "resize geometry flags >, < and @area are not supported",
            ));
        }
        if let Some(pct) = s.strip_suffix('%') {
            if pct.is_empty() {
                return Err(invalid());
            }
            let value: f64 = pct.parse().map_err(|_| invalid())?;
            if !value.is_finite() || value <= 0.0 {
                return Err(invalid());
            }
            return Ok(Self::Percent(value));
        }

        let (body, mode) = match s.as_bytes().last() {
            Some(b'^') => (&s[..s.len() - 1], BoxMode::Fill),
            Some(b'!') => (&s[..s.len() - 1], BoxMode::Force),
            _ => (s, BoxMode::Fit),
        };
        let Some((w_part, h_part)) = body.split_once('x') else {
            return Err(invalid());
        };
        if h_part.contains('x') {
            return Err(invalid());
        }
        let parse_dim = |part: &str| -> Result<Option<u32>, Error> {
            if part.is_empty() {
                return Ok(None);
            }
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid());
            }
            let value: u32 = part.parse().map_err(|_| invalid())?;
            if value == 0 {
                return Err(invalid());
            }
            Ok(Some(value))
        };
        let width = parse_dim(w_part)?;
        let height = parse_dim(h_part)?;
        if width.is_none() && height.is_none() {
            return Err(invalid());
        }
        Ok(Self::Box {
            width,
            height,
            mode,
        })
    }
}

impl ResizeGeometry {
    /// Resolves the target dimensions for a source of `width` × `height`.
    ///
    /// Exact ImageMagick rounding (spike `spike-resize.md` §1, `geometry.c`):
    /// - `Percent(p)`: `floor(p * dim / 100.0 + 0.5)` per axis with no `max(1)`;
    ///   a zero result is `InvalidDimensions`.
    /// - `Force`: `(W.unwrap_or(w), H.unwrap_or(h))`.
    /// - `Fit`/`Fill`: a single scale factor (`min`/`max` of `W/w`, `H/h`, or
    ///   the single provided ratio) then `max(floor(scale * dim + 0.5), 1)`.
    pub fn target_dimensions(self, width: u32, height: u32) -> Result<(u32, u32), Error> {
        if width == 0 || height == 0 {
            return Err(Error::InvalidDimensions { width, height });
        }
        let invalid = || Error::InvalidDimensions { width, height };
        let round_pct = |v: f64| -> Result<u32, Error> {
            let rounded = (v + 0.5).floor();
            if !rounded.is_finite() || rounded < 1.0 || rounded > f64::from(u32::MAX) {
                return Err(invalid());
            }
            Ok(rounded as u32)
        };
        let round_box = |v: f64| -> Result<u32, Error> {
            let rounded = (v + 0.5).floor();
            if !rounded.is_finite() || rounded > f64::from(u32::MAX) {
                return Err(invalid());
            }
            if rounded < 1.0 {
                Ok(1)
            } else {
                Ok(rounded as u32)
            }
        };

        match self {
            Self::Percent(pct) => {
                if !pct.is_finite() || pct <= 0.0 {
                    return Err(invalid());
                }
                let w = round_pct(pct * f64::from(width) / 100.0)?;
                let h = round_pct(pct * f64::from(height) / 100.0)?;
                Ok((w, h))
            }
            Self::Box {
                width: target_w,
                height: target_h,
                mode,
            } => {
                if mode == BoxMode::Force {
                    let w = target_w.unwrap_or(width);
                    let h = target_h.unwrap_or(height);
                    if w == 0 || h == 0 {
                        return Err(invalid());
                    }
                    return Ok((w, h));
                }
                let sx;
                let sy;
                let scale = match (target_w, target_h) {
                    (Some(tw), Some(th)) => {
                        sx = f64::from(tw) / f64::from(width);
                        sy = f64::from(th) / f64::from(height);
                        if mode == BoxMode::Fill {
                            sx.max(sy)
                        } else {
                            sx.min(sy)
                        }
                    }
                    (Some(tw), None) => f64::from(tw) / f64::from(width),
                    (None, Some(th)) => f64::from(th) / f64::from(height),
                    (None, None) => return Err(invalid()),
                };
                let w = round_box(scale * f64::from(width))?;
                let h = round_box(scale * f64::from(height))?;
                Ok((w, h))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> ResizeGeometry {
        s.parse::<ResizeGeometry>()
            .unwrap_or_else(|e| panic!("parse {s:?}: {e}"))
    }

    #[test]
    fn geometry_new_and_pixel_count() {
        let geo = Geometry::new(17, 13).unwrap();
        assert_eq!(geo.pixel_count(), 221);
        assert_eq!(
            Geometry::new(u32::MAX, 1).unwrap().pixel_count(),
            u64::from(u32::MAX)
        );
        assert!(matches!(
            Geometry::new(0, 5).unwrap_err(),
            Error::InvalidDimensions {
                width: 0,
                height: 5
            }
        ));
        assert!(matches!(
            Geometry::new(5, 0).unwrap_err(),
            Error::InvalidDimensions {
                width: 5,
                height: 0
            }
        ));
        assert!(matches!(
            Geometry::new(0, 0).unwrap_err(),
            Error::InvalidDimensions {
                width: 0,
                height: 0
            }
        ));
    }

    #[test]
    fn region_checked_against_bounds_and_overflow() {
        let geo = PixelGeometry {
            width: 17,
            height: 13,
            channels: 4,
        };
        let exact = Region {
            x: 10,
            y: 10,
            width: 7,
            height: 3,
        };
        exact.checked_against(geo).unwrap();
        let full = Region {
            x: 0,
            y: 0,
            width: 17,
            height: 13,
        };
        full.checked_against(geo).unwrap();

        for bad in [
            Region {
                x: 11,
                y: 0,
                width: 7,
                height: 1,
            },
            Region {
                x: 0,
                y: 11,
                width: 1,
                height: 3,
            },
            Region {
                x: 0,
                y: 0,
                width: 18,
                height: 1,
            },
            Region {
                x: u32::MAX,
                y: 0,
                width: 1,
                height: 1,
            },
            Region {
                x: 0,
                y: u32::MAX,
                width: 1,
                height: 1,
            },
            Region {
                x: u32::MAX,
                y: u32::MAX,
                width: u32::MAX,
                height: u32::MAX,
            },
        ] {
            let err = bad.checked_against(geo).unwrap_err();
            assert!(
                matches!(err, Error::RegionOutOfBounds { .. }),
                "{bad:?} -> {err:?}"
            );
        }
    }

    #[test]
    fn resize_geometry_nine_golden_vectors_17x13() {
        let vectors: [(&str, u32, u32); 9] = [
            ("50%", 9, 7),
            ("33%", 6, 4),
            ("110%", 19, 14),
            ("64x64", 64, 49),
            ("20x20", 20, 15),
            ("20x20^", 26, 20),
            ("64x64!", 64, 64),
            ("10x", 10, 8),
            ("x10", 13, 10),
        ];
        for (arg, w, h) in vectors {
            let geom = parse(arg);
            assert_eq!(
                geom.target_dimensions(17, 13).unwrap(),
                (w, h),
                "argument {arg}"
            );
        }
    }

    #[test]
    fn resize_geometry_parses_modes_and_single_dimensions() {
        assert_eq!(parse("50%"), ResizeGeometry::Percent(50.0));
        assert_eq!(parse("33.5%"), ResizeGeometry::Percent(33.5));
        assert_eq!(
            parse("64x64"),
            ResizeGeometry::Box {
                width: Some(64),
                height: Some(64),
                mode: BoxMode::Fit
            }
        );
        assert_eq!(
            parse("20x20^"),
            ResizeGeometry::Box {
                width: Some(20),
                height: Some(20),
                mode: BoxMode::Fill
            }
        );
        assert_eq!(
            parse("64x64!"),
            ResizeGeometry::Box {
                width: Some(64),
                height: Some(64),
                mode: BoxMode::Force
            }
        );
        assert_eq!(
            parse("10x"),
            ResizeGeometry::Box {
                width: Some(10),
                height: None,
                mode: BoxMode::Fit
            }
        );
        assert_eq!(
            parse("x10"),
            ResizeGeometry::Box {
                width: None,
                height: Some(10),
                mode: BoxMode::Fit
            }
        );
        // Force with a single dimension keeps the other source dimension.
        assert_eq!(parse("64x!").target_dimensions(17, 13).unwrap(), (64, 13));
        assert_eq!(parse("x10!").target_dimensions(17, 13).unwrap(), (17, 10));
        // Single-dimension Fill behaves like Fit in phase 2 scope.
        assert_eq!(parse("10x^").target_dimensions(17, 13).unwrap(), (10, 8));
        // Box Fit/Fill clamp a dimension to at least 1.
        assert_eq!(parse("1x1").target_dimensions(100, 3).unwrap(), (1, 1));
    }

    #[test]
    fn resize_geometry_rejects_invalid_inputs() {
        for bad in [
            "0%", "-5%", "0x10", "64x0", "abc", "", "x", "x^", "x!", "50", "%", "NaN%", "inf%",
            "64x64^!", "64x64x10", "+10x", "10.5x", " 64x64", "64x64 ", "64x64!!", "x0", "0x",
        ] {
            let err = bad.parse::<ResizeGeometry>().unwrap_err();
            assert!(
                matches!(
                    err,
                    Error::InvalidOptionValue {
                        option: "resize",
                        ..
                    }
                ),
                "input {bad:?} -> {err:?}"
            );
        }
    }

    #[test]
    fn resize_geometry_flags_out_of_scope_are_unsupported() {
        for bad in ["64x64>", "64x64<", "@100", "50%>", "100@"] {
            let err = bad.parse::<ResizeGeometry>().unwrap_err();
            assert!(
                matches!(err, Error::UnsupportedOperation(_)),
                "input {bad:?} -> {err:?}"
            );
        }
    }

    #[test]
    fn resize_target_dimensions_rejects_zero_and_non_finite() {
        for geom in [
            ResizeGeometry::Percent(0.0),
            ResizeGeometry::Percent(-10.0),
            ResizeGeometry::Percent(f64::NAN),
            ResizeGeometry::Percent(f64::INFINITY),
            ResizeGeometry::Percent(0.5), // 17 * 0.5% rounds to 0
            ResizeGeometry::Percent(1e30),
            ResizeGeometry::Box {
                width: None,
                height: None,
                mode: BoxMode::Fit,
            },
        ] {
            let err = geom.target_dimensions(17, 13).unwrap_err();
            assert!(
                matches!(err, Error::InvalidDimensions { .. }),
                "{geom:?} -> {err:?}"
            );
        }
        let geom = parse("50%");
        assert!(matches!(
            geom.target_dimensions(0, 13).unwrap_err(),
            Error::InvalidDimensions {
                width: 0,
                height: 13
            }
        ));
        assert!(matches!(
            geom.target_dimensions(17, 0).unwrap_err(),
            Error::InvalidDimensions {
                width: 17,
                height: 0
            }
        ));
    }

    #[test]
    fn page_geometry_allows_signed_offsets_and_oversize_canvas() {
        let page = PageGeometry {
            width: 1024,
            height: 768,
            x: -16,
            y: 32,
        };
        assert_eq!(page.x, -16);
        assert_eq!(
            Resolution {
                x: 72.0,
                y: 72.0,
                units: ResolutionUnits::PixelsPerInch
            },
            Resolution {
                x: 72.0,
                y: 72.0,
                units: ResolutionUnits::PixelsPerInch
            }
        );
        assert_ne!(
            ResolutionUnits::Undefined,
            ResolutionUnits::PixelsPerCentimeter
        );
        let _ = Point { x: 1.5, y: -2.5 };
    }
}
