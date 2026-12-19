//! Geometry, identity, filter-selection-adjacent and synthetic tests for
//! `magick_ops::resize` (Task 9).

use magick_core::{
    AlphaTrait, BoxMode, Colorspace, Depth, Error, Geometry, Image, ImageClass, Limits,
    ResizeGeometry, RowMut, RowRef, SampleFormat,
};

fn make_image(
    width: u32,
    height: u32,
    colorspace: Colorspace,
    alpha: AlphaTrait,
    format: SampleFormat,
    depth: Depth,
) -> Image {
    Image::new(
        Geometry::new(width, height).unwrap(),
        colorspace,
        alpha,
        format,
        depth,
        &Limits::default(),
    )
    .unwrap()
}

fn read_row_u16(image: &Image, y: u32) -> Vec<u16> {
    let mut row = vec![0u16; image.width() as usize * image.channels()];
    image.read_row(y, &mut RowMut::U16(&mut row)).unwrap();
    row
}

fn read_row_u8(image: &Image, y: u32) -> Vec<u8> {
    let mut row = vec![0u8; image.width() as usize * image.channels()];
    image.read_row(y, &mut RowMut::U8(&mut row)).unwrap();
    row
}

fn read_all_u16(image: &Image) -> Vec<u16> {
    let mut out = Vec::new();
    for y in 0..image.height() {
        out.extend(read_row_u16(image, y));
    }
    out
}

fn solid_rgb(w: u32, h: u32, value: [u16; 3]) -> Image {
    let mut image = make_image(
        w,
        h,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_8,
    );
    let mut row = Vec::with_capacity(w as usize * 3);
    for _ in 0..w {
        row.extend_from_slice(&value);
    }
    for y in 0..h {
        image.write_row(y, RowRef::U16(&row)).unwrap();
    }
    image
}

fn solid_rgba(w: u32, h: u32, value: [u16; 4]) -> Image {
    let mut image = make_image(
        w,
        h,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U16,
        Depth::BITS_8,
    );
    let mut row = Vec::with_capacity(w as usize * 4);
    for _ in 0..w {
        row.extend_from_slice(&value);
    }
    for y in 0..h {
        image.write_row(y, RowRef::U16(&row)).unwrap();
    }
    image
}

// ---------------------------------------------------------------------------
// Geometry: all 9 vectors from spec §4.1 / spike §1.3 (17x13 source)
// ---------------------------------------------------------------------------

#[test]
fn target_dimensions_vectors() {
    let parse = |s: &str| s.parse::<ResizeGeometry>().unwrap();
    let cases: &[(&str, (u32, u32))] = &[
        ("50%", (9, 7)),
        ("33%", (6, 4)),
        ("110%", (19, 14)),
        ("64x64", (64, 49)),
        ("20x20", (20, 15)),
        ("20x20^", (26, 20)),
        ("64x64!", (64, 64)),
        ("10x", (10, 8)),
        ("x10", (13, 10)),
    ];
    assert_eq!(cases.len(), 9);
    for (arg, expected) in cases {
        let geometry = parse(arg);
        assert_eq!(
            geometry.target_dimensions(17, 13).unwrap(),
            *expected,
            "{arg}"
        );
    }
}

#[test]
fn geometry_errors_do_not_panic() {
    for bad in ["", "0%", "-5%", "x", "0x10", "10x0", "abc"] {
        assert!(bad.parse::<ResizeGeometry>().is_err(), "{bad:?}");
    }
    // Out-of-range box: target dimensions exceed limits and must error
    // without panicking or allocating.
    let image = solid_rgb(2, 2, [0, 0, 0]);
    let geometry = ResizeGeometry::Box {
        width: Some(u32::MAX),
        height: Some(u32::MAX),
        mode: BoxMode::Force,
    };
    let err = magick_ops::resize(&image, geometry).unwrap_err();
    assert!(
        matches!(
            err,
            Error::InvalidDimensions { .. }
                | Error::DimensionLimitExceeded { .. }
                | Error::AllocationLimitExceeded { .. }
        ),
        "unexpected error: {err:?}"
    );
}

#[test]
fn resize_rejects_zero_and_missing_dimensions() {
    let image = solid_rgb(2, 2, [0, 0, 0]);
    let geometry = ResizeGeometry::Percent(1e-9);
    let err = magick_ops::resize(&image, geometry).unwrap_err();
    assert!(matches!(err, Error::InvalidDimensions { .. }), "{err:?}");
}

// ---------------------------------------------------------------------------
// Identity
// ---------------------------------------------------------------------------

#[test]
fn identity_returns_faithful_clone() {
    let mut image = solid_rgb(3, 2, [257, 32_768, 65_535]);
    image.header_mut().quality = 80;
    image.metadata_mut().set_property("comment", "kept");
    image.header_mut().scene = 7;
    let out = magick_ops::resize(&image, ResizeGeometry::Percent(100.0)).unwrap();
    assert_eq!(out.width(), image.width());
    assert_eq!(out.height(), image.height());
    assert_eq!(out.format(), image.format());
    assert_eq!(out.depth(), image.depth());
    assert_eq!(out.colorspace(), image.colorspace());
    assert_eq!(out.alpha_trait(), image.alpha_trait());
    assert_eq!(out.header().quality, 80);
    assert_eq!(out.header().scene, 7);
    assert_eq!(out.metadata(), image.metadata());
    assert_eq!(read_all_u16(&out), read_all_u16(&image));
    out.validate().unwrap();
}

// ---------------------------------------------------------------------------
// Synthetic resize behaviour
// ---------------------------------------------------------------------------

#[test]
fn two_by_two_to_one_by_one_averages_constant_and_gradients() {
    // Constant image stays constant through Mitchell/Lanczos upscale/downscale.
    let constant = solid_rgb(4, 3, [10_000, 20_000, 30_000]);
    let out = magick_ops::resize(&constant, ResizeGeometry::Percent(50.0)).unwrap();
    assert_eq!((out.width(), out.height()), (2, 2));
    for y in 0..2 {
        assert_eq!(read_row_u16(&out, y), [10_000u16, 20_000, 30_000].repeat(2));
    }

    // 2x2 -> 1x1: downscale average of the four pixels.
    let mut image = solid_rgb(2, 2, [0, 0, 0]);
    image
        .write_row(0, RowRef::U16(&[0, 0, 0, 65_535, 65_535, 65_535]))
        .unwrap();
    image
        .write_row(1, RowRef::U16(&[65_535, 65_535, 65_535, 0, 0, 0]))
        .unwrap();
    let out = magick_ops::resize(
        &image,
        ResizeGeometry::Box {
            width: Some(1),
            height: Some(1),
            mode: BoxMode::Force,
        },
    )
    .unwrap();
    assert_eq!((out.width(), out.height()), (1, 1));
    let row = read_row_u16(&out, 0);
    for (c, v) in row.iter().enumerate().take(3) {
        // Symmetric 2x2 average is ~half quantum (32767 or 32768).
        assert!((32_000..=33_600).contains(v), "channel {c} = {v}");
    }
}

#[test]
fn source_1x1_and_single_row_and_column_do_not_panic() {
    let one = solid_rgb(1, 1, [1234, 5678, 9012]);
    let up = magick_ops::resize(&one, ResizeGeometry::Percent(300.0)).unwrap();
    assert_eq!((up.width(), up.height()), (3, 3));
    for y in 0..3 {
        assert_eq!(read_row_u16(&up, y), [1234u16, 5678, 9012].repeat(3));
    }

    let row = solid_rgb(5, 1, [100, 200, 300]);
    let out = magick_ops::resize(&row, ResizeGeometry::Percent(50.0)).unwrap();
    assert_eq!((out.width(), out.height()), (3, 1));
    out.validate().unwrap();

    let col = solid_rgb(1, 5, [100, 200, 300]);
    let out = magick_ops::resize(&col, ResizeGeometry::Percent(50.0)).unwrap();
    assert_eq!((out.width(), out.height()), (1, 3));
    out.validate().unwrap();
}

#[test]
fn alpha_corner_cases_do_not_nan_or_panic() {
    // All transparent: colour gamma is 0 -> safe_reciprocal gives 1e12 and
    // num is 0, so colours stay 0 without NaN; alpha stays 0.
    let transparent = solid_rgba(4, 4, [12_345, 23_456, 34_567, 0]);
    let out = magick_ops::resize(&transparent, ResizeGeometry::Percent(50.0)).unwrap();
    for y in 0..out.height() {
        assert_eq!(read_row_u16(&out, y), vec![0u16; 2 * 4]);
    }

    // All opaque: behaves like plain RGB; colour preserved, alpha opaque.
    let opaque = solid_rgba(4, 4, [10_000, 20_000, 30_000, 65_535]);
    let out = magick_ops::resize(&opaque, ResizeGeometry::Percent(50.0)).unwrap();
    for y in 0..out.height() {
        assert_eq!(
            read_row_u16(&out, y),
            [10_000u16, 20_000, 30_000, 65_535].repeat(2)
        );
    }

    // Half-transparent: colour weighted only by opaque taps.
    let mut image = solid_rgba(4, 1, [0, 0, 0, 0]);
    // left 2 pixels opaque white, right 2 fully transparent black (no colour
    // contribution); alpha filtered separately.
    image
        .write_row(
            0,
            RowRef::U16(&[
                65_535, 65_535, 65_535, 65_535, 65_535, 65_535, 65_535, 65_535, 0, 0, 0, 0, 0, 0,
                0, 0,
            ]),
        )
        .unwrap();
    let out = magick_ops::resize(&image, ResizeGeometry::Percent(50.0)).unwrap();
    let row = read_row_u16(&out, 0);
    // Both outputs see mostly opaque white; colours must remain white (not
    // darkened by transparent black), alpha partial for the second pixel.
    assert_eq!(&row[0..3], &[65_535, 65_535, 65_535]);
    assert_eq!(&row[4..7], &[65_535, 65_535, 65_535]);
    assert!(row[3] > 32_000, "alpha {} should be high", row[3]);
    assert!(
        row[7] > 0 && row[7] < row[3],
        "alphas {} {}",
        row[3],
        row[7]
    );

    // Mixed alpha with all-transparent neighbourhood must not panic.
    let mut mixed = solid_rgba(3, 1, [40_000, 50_000, 60_000, 65_535]);
    mixed
        .write_row(
            0,
            RowRef::U16(&[40_000, 50_000, 60_000, 65_535, 100, 200, 300, 0, 0, 0, 0, 0]),
        )
        .unwrap();
    let out = magick_ops::resize(&mixed, ResizeGeometry::Percent(200.0)).unwrap();
    out.validate().unwrap();
}

#[test]
fn gray_alpha_resize_handles_single_colour_channel() {
    let mut image = make_image(
        4,
        1,
        Colorspace::Gray,
        AlphaTrait::Straight,
        SampleFormat::U16,
        Depth::BITS_8,
    );
    image
        .write_row(
            0,
            RowRef::U16(&[10_000, 65_535, 20_000, 0, 30_000, 32_768, 40_000, 65_535]),
        )
        .unwrap();
    let out = magick_ops::resize(&image, ResizeGeometry::Percent(50.0)).unwrap();
    assert_eq!(out.channels(), 2);
    assert_eq!(out.colorspace(), Colorspace::Gray);
    assert_eq!(out.alpha_trait(), AlphaTrait::Straight);
    out.validate().unwrap();
}

#[test]
fn upscale_uses_mitchell_and_varies_geometry() {
    let image = solid_rgb(17, 13, [1_000, 2_000, 3_000]);
    let geometry: ResizeGeometry = "64x64".parse().unwrap();
    let out = magick_ops::resize(&image, geometry).unwrap();
    assert_eq!((out.width(), out.height()), (64, 49));
    assert_eq!(out.format(), SampleFormat::U16);
    assert_eq!(out.channels(), 3);
    out.validate().unwrap();
}

#[test]
fn f32_hdri_returns_explicit_unsupported_operation() {
    let image = make_image(
        2,
        2,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    let err = magick_ops::resize(&image, ResizeGeometry::Percent(50.0)).unwrap_err();
    assert!(
        matches!(err, Error::UnsupportedOperation("resize F32 HDRI")),
        "{err:?}"
    );
    // Identity still returns the clone (no resize performed).
    let same = magick_ops::resize(&image, ResizeGeometry::Percent(100.0)).unwrap();
    assert_eq!(same.format(), SampleFormat::F32);
}

#[test]
fn premultiplied_alpha_returns_explicit_unsupported_operation() {
    let mut image = make_image(
        4,
        2,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::U16,
        Depth::BITS_8,
    );
    let row = [
        1000u16, 2000, 3000, 32_768, 4000, 5000, 6000, 16_384, 1000, 2000, 3000, 32_768, 4000,
        5000, 6000, 16_384,
    ];
    for y in 0..2 {
        image.write_row(y, RowRef::U16(&row)).unwrap();
    }
    let err = magick_ops::resize(&image, ResizeGeometry::Percent(50.0)).unwrap_err();
    assert!(
        matches!(
            err,
            Error::UnsupportedOperation("resize Premultiplied alpha")
        ),
        "{err:?}"
    );
    // Identity still returns a faithful clone (no resize performed).
    let same = magick_ops::resize(&image, ResizeGeometry::Percent(100.0)).unwrap();
    assert_eq!(same.alpha_trait(), AlphaTrait::Premultiplied);
    assert_eq!(read_all_u16(&same), read_all_u16(&image));

    // Straight and None remain supported and preserve their trait.
    let straight = solid_rgba(4, 2, [10_000, 20_000, 30_000, 65_535]);
    let out = magick_ops::resize(&straight, ResizeGeometry::Percent(50.0)).unwrap();
    assert_eq!(out.alpha_trait(), AlphaTrait::Straight);
    assert_eq!((out.width(), out.height()), (2, 1));
    out.validate().unwrap();

    let none = solid_rgb(4, 2, [10_000, 20_000, 30_000]);
    let out = magick_ops::resize(&none, ResizeGeometry::Percent(50.0)).unwrap();
    assert_eq!(out.alpha_trait(), AlphaTrait::None);
    assert_eq!((out.width(), out.height()), (2, 1));
    out.validate().unwrap();
}

#[test]
fn u8_storage_is_widened_and_narrowed_via_scale_quantum_to_char() {
    let mut image = make_image(
        4,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    image
        .write_row(
            0,
            RowRef::U8(&[10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120]),
        )
        .unwrap();
    let out = magick_ops::resize(&image, ResizeGeometry::Percent(50.0)).unwrap();
    assert_eq!(out.format(), SampleFormat::U8);
    assert_eq!((out.width(), out.height()), (2, 1));
    for y in 0..out.height() {
        let row = read_row_u8(&out, y);
        assert_eq!(row.len(), 2 * 3);
        // Smooth gradient: values stay within the source range.
        for v in row {
            assert!((10..=120).contains(&v), "value {v}");
        }
    }
    out.validate().unwrap();
}

#[test]
fn output_preserves_header_metadata_and_depth() {
    let mut image = solid_rgb(4, 4, [1_000, 2_000, 3_000]);
    image.metadata_mut().set_property("comment", "hello");
    image.header_mut().quality = 75;
    image.header_mut().gamma = Some(0.4545);
    let out = magick_ops::resize(&image, ResizeGeometry::Percent(50.0)).unwrap();
    assert_eq!(out.metadata(), image.metadata());
    assert_eq!(out.header().quality, 75);
    assert_eq!(out.header().gamma, Some(0.4545));
    assert_eq!(out.depth(), image.depth());
    assert_eq!(out.class(), ImageClass::Direct);
}

#[test]
fn extreme_geometry_aspect_ratio_triggers_horizontal_first_without_panic() {
    // x_factor > 1.15 * y_factor should take the horizontal-first branch.
    let image = solid_rgb(16, 2, [5_000, 6_000, 7_000]);
    let geometry = ResizeGeometry::Box {
        width: Some(4),
        height: Some(4),
        mode: BoxMode::Force,
    };
    let out = magick_ops::resize(&image, geometry).unwrap();
    assert_eq!((out.width(), out.height()), (4, 4));
    for y in 0..4 {
        assert_eq!(read_row_u16(&out, y), [5_000u16, 6_000, 7_000].repeat(4));
    }
}
