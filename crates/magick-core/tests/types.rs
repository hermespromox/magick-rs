//! Public-API integration tests for the Phase 2 Task 2 value layer.

use magick_core::{
    parse_colorspace, parse_depth, parse_quality, quantize, AlphaTrait, BoxMode, ChannelMap,
    ChannelMask, Colorspace, Depth, Error, Geometry, PageGeometry, PixelChannel, PixelGeometry,
    PixelIntensityMethod, PixelTrait, Region, ResizeGeometry, Resolution, ResolutionUnits, Sample,
    SampleFormat,
};

#[test]
fn geometry_and_region_public_api() {
    let geo = Geometry::new(17, 13).unwrap();
    assert_eq!(geo.pixel_count(), 221);
    assert!(matches!(
        Geometry::new(0, 13).unwrap_err(),
        Error::InvalidDimensions {
            width: 0,
            height: 13
        }
    ));

    let pgeo = PixelGeometry {
        width: 17,
        height: 13,
        channels: 4,
    };
    let region = Region {
        x: 2,
        y: 3,
        width: 5,
        height: 4,
    };
    region.checked_against(pgeo).unwrap();
    let overflow = Region {
        x: u32::MAX,
        y: 0,
        width: 1,
        height: 1,
    };
    assert!(matches!(
        overflow.checked_against(pgeo).unwrap_err(),
        Error::RegionOutOfBounds { .. }
    ));

    let page = PageGeometry {
        width: 100,
        height: 200,
        x: -5,
        y: 7,
    };
    assert_eq!(page.x, -5);
    let res = Resolution {
        x: 300.0,
        y: 300.0,
        units: ResolutionUnits::PixelsPerInch,
    };
    assert_eq!(res.units, ResolutionUnits::PixelsPerInch);
}

#[test]
fn resize_geometry_public_vectors() {
    let vectors = [
        ("50%", 9u32, 7u32),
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
        let geom: ResizeGeometry = arg.parse().unwrap();
        assert_eq!(geom.target_dimensions(17, 13).unwrap(), (w, h), "{arg}");
    }
    assert_eq!(
        "20x20^".parse::<ResizeGeometry>().unwrap(),
        ResizeGeometry::Box {
            width: Some(20),
            height: Some(20),
            mode: BoxMode::Fill,
        }
    );
    let err = "64x64>".parse::<ResizeGeometry>().unwrap_err();
    assert!(matches!(err, Error::UnsupportedOperation(_)));
    let err = "".parse::<ResizeGeometry>().unwrap_err();
    assert!(matches!(
        err,
        Error::InvalidOptionValue {
            option: "resize",
            ..
        }
    ));
}

#[test]
fn samples_depth_and_quantize_public_api() {
    assert_eq!(SampleFormat::U16.bits(), 16);
    assert_eq!(SampleFormat::U16.bytes(), 2);
    assert!(SampleFormat::F32.is_hdri());
    assert_eq!(Depth::new(16).unwrap(), Depth::BITS_16);
    assert!(matches!(
        Depth::new(17).unwrap_err(),
        Error::InvalidDepth { bits: 17 }
    ));
    assert!(matches!(
        Depth::BITS_16.validate_for(SampleFormat::U8).unwrap_err(),
        Error::DepthExceedsFormat { depth: 16, .. }
    ));

    assert_eq!(quantize::u8_to_u16(128), 32_896);
    assert_eq!(quantize::scale_quantum_to_char(65_535), 255);
    assert_eq!(quantize::normalized_to_u8(0.5), 128);
    assert_eq!(quantize::normalized_to_u8(f64::NAN), 0);
    assert_eq!(quantize::normalized_to_u16(1.0), 65_535);
    assert_eq!(quantize::round_half_away(0.5), 1.0);

    let minus_zero = <f32 as Sample>::from_normalized_raw(-0.0);
    assert!(minus_zero.is_sign_negative());
    assert!(<f32 as Sample>::from_normalized_raw(f64::NAN).is_nan());
    assert_eq!(
        <f32 as Sample>::from_normalized_raw(f64::INFINITY),
        f32::INFINITY
    );
    assert_eq!(<f32 as Sample>::from_normalized_raw(2.5), 2.5);
    assert_eq!(<f32 as Sample>::from_normalized_clamped(2.5), 1.0);
}

#[test]
fn channels_and_masks_public_api() {
    assert_eq!(PixelChannel::Red.im_value(), 0);
    assert_eq!(PixelChannel::Meta(3).im_value(), 11);
    assert!(PixelTrait::COPY.contains(PixelTrait::COPY));
    assert!(!PixelTrait::UPDATE.contains(PixelTrait::COPY));

    for cs in [
        Colorspace::Gray,
        Colorspace::LinearGray,
        Colorspace::SRGB,
        Colorspace::RGB,
        Colorspace::CMYK,
    ] {
        for alpha in [
            AlphaTrait::None,
            AlphaTrait::Straight,
            AlphaTrait::Premultiplied,
        ] {
            let map = ChannelMap::for_colorspace(cs, alpha).unwrap();
            let expected_len =
                usize::from(cs.color_channels()) + usize::from(alpha != AlphaTrait::None);
            assert_eq!(map.len(), expected_len, "{cs} {alpha:?}");
            assert_eq!(map.has_alpha(), alpha != AlphaTrait::None);
            assert_eq!(map.offset(PixelChannel::Red), Some(0));
            if alpha != AlphaTrait::None {
                assert_eq!(
                    map.offset(PixelChannel::Alpha),
                    Some(expected_len as u8 - 1)
                );
            } else {
                assert_eq!(map.offset(PixelChannel::Alpha), None);
            }
            map.validate(cs, alpha, SampleFormat::U16, Depth::BITS_16)
                .unwrap();
        }
    }

    // Alpha trait mismatch errors.
    let rgb = ChannelMap::for_colorspace(Colorspace::RGB, AlphaTrait::None).unwrap();
    let err = rgb
        .validate(
            Colorspace::RGB,
            AlphaTrait::Straight,
            SampleFormat::U16,
            Depth::BITS_8,
        )
        .unwrap_err();
    assert!(matches!(err, Error::AlphaChannelMissing));
    let rgba = ChannelMap::for_colorspace(Colorspace::RGB, AlphaTrait::Premultiplied).unwrap();
    let err = rgba
        .validate(
            Colorspace::RGB,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_8,
        )
        .unwrap_err();
    assert!(matches!(err, Error::AlphaChannelPresent));

    assert_eq!(ChannelMask::COMPOSITE.raw(), 31);
    assert_eq!(ChannelMask::ALL.raw(), 134_217_727);
    assert!(ChannelMask::ALL.contains(ChannelMask::INDEX));
    assert_eq!(
        ChannelMask::RED.union(ChannelMask::ALPHA).raw(),
        ChannelMask::RED.raw() | ChannelMask::ALPHA.raw()
    );
}

#[test]
fn colorspace_alpha_and_parsers_public_api() {
    assert!(Colorspace::SRGB.is_supported_phase2());
    assert!(!Colorspace::Undefined.is_supported_phase2());
    assert_eq!(Colorspace::CMYK.base_colors().len(), 4);
    let _ = PixelIntensityMethod::Rec709Luma;

    assert_eq!(parse_colorspace("grey").unwrap(), Colorspace::Gray);
    assert_eq!(parse_colorspace("sRGB").unwrap(), Colorspace::SRGB);
    assert_eq!(
        parse_colorspace("linear-gray").unwrap(),
        Colorspace::LinearGray
    );
    let err = parse_colorspace("bogus").unwrap_err();
    assert!(matches!(
        err,
        Error::InvalidOptionValue {
            option: "colorspace",
            ..
        }
    ));

    assert_eq!(parse_depth("8").unwrap(), Depth::BITS_8);
    assert_eq!(parse_depth("16").unwrap(), Depth::BITS_16);
    assert!(matches!(
        parse_depth("0").unwrap_err(),
        Error::InvalidOptionValue {
            option: "depth",
            ..
        }
    ));
    assert_eq!(parse_quality("80").unwrap(), 80);
    assert!(matches!(
        parse_quality("101").unwrap_err(),
        Error::InvalidOptionValue {
            option: "quality",
            ..
        }
    ));
}
