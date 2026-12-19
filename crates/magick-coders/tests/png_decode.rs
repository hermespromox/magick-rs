//! Task 5 tests: PNG decode (synthetic inputs) + fixture parity against
//! recorded q16 passthrough outputs.

use std::path::PathBuf;

use magick_coders::{decode, detect_format, CoderError, DecodeOptions};
use magick_core::{
    quantize, AlphaTrait, Colorspace, Depth, Error, Image, Limits, RowMut, SampleFormat,
};

fn encode_png(
    width: u32,
    height: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    data: &[u8],
    palette: Option<&[u8]>,
    trns: Option<&[u8]>,
) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if let Some(palette) = palette {
            encoder.set_palette(palette.to_vec());
        }
        if let Some(trns) = trns {
            encoder.set_trns(trns.to_vec());
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
    }
    out
}

fn decode_single(bytes: &[u8]) -> Image {
    let sequence = decode(bytes, None, &DecodeOptions::default()).unwrap();
    assert_eq!(sequence.len(), 1);
    sequence.into_frames().into_iter().next().unwrap()
}

fn read_row_u16(image: &Image, y: u32) -> Vec<u16> {
    let mut row = vec![0u16; image.width() as usize * image.channels()];
    image.read_row(y, &mut RowMut::U16(&mut row)).unwrap();
    row
}

fn assert_all_rows(image: &Image, expected: &[u16]) {
    let row_len = image.width() as usize * image.channels();
    assert_eq!(expected.len(), row_len * image.height() as usize);
    for y in 0..image.height() {
        let actual = read_row_u16(image, y);
        let start = y as usize * row_len;
        let expected_row = &expected[start..start + row_len];
        assert_eq!(actual, expected_row, "row {y}");
    }
}

fn scaled(bytes: &[u8]) -> Vec<u16> {
    bytes.iter().map(|&v| quantize::u8_to_u16(v)).collect()
}

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

#[test]
fn rgba8_rgb8_gray8_grayalpha8_decode_exact() {
    let pixels: Vec<u8> = (1..=24).collect();

    // RGBA8 3x2.
    let rgba = encode_png(
        3,
        2,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &pixels,
        None,
        None,
    );
    let image = decode_single(&rgba);
    assert_eq!((image.width(), image.height()), (3, 2));
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(image.format(), SampleFormat::U16);
    assert_eq!(image.depth(), Depth::BITS_8);
    assert_eq!(image.header().magick.as_deref(), Some("PNG"));
    assert_eq!(image.channels(), 4);
    assert_all_rows(&image, &scaled(&pixels));

    // RGB8 3x2.
    let rgb_data: Vec<u8> = (1..=18).collect();
    let rgb = encode_png(
        3,
        2,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        &rgb_data,
        None,
        None,
    );
    let image = decode_single(&rgb);
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), AlphaTrait::None);
    assert_eq!(image.depth(), Depth::BITS_8);
    assert_eq!(image.channels(), 3);
    assert_all_rows(&image, &scaled(&rgb_data));

    // Gray8 3x2.
    let gray_data: Vec<u8> = vec![0, 1, 127, 128, 254, 255];
    let gray = encode_png(
        3,
        2,
        png::ColorType::Grayscale,
        png::BitDepth::Eight,
        &gray_data,
        None,
        None,
    );
    let image = decode_single(&gray);
    assert_eq!(image.colorspace(), Colorspace::Gray);
    assert_eq!(image.alpha_trait(), AlphaTrait::None);
    assert_eq!(image.depth(), Depth::BITS_8);
    assert_eq!(image.channels(), 1);
    assert_all_rows(&image, &scaled(&gray_data));

    // GrayAlpha8 3x2.
    let ga_data: Vec<u8> = vec![10, 0, 20, 128, 30, 255, 40, 1, 50, 2, 60, 3];
    let ga = encode_png(
        3,
        2,
        png::ColorType::GrayscaleAlpha,
        png::BitDepth::Eight,
        &ga_data,
        None,
        None,
    );
    let image = decode_single(&ga);
    assert_eq!(image.colorspace(), Colorspace::Gray);
    assert_eq!(image.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(image.depth(), Depth::BITS_8);
    assert_eq!(image.channels(), 2);
    assert_all_rows(&image, &scaled(&ga_data));
}

#[test]
fn rgb16_decode_preserves_big_endian_values() {
    let values: [u16; 18] = [
        0, 1, 256, 257, 32_768, 65_535, 1000, 2000, 3000, 4000, 5000, 6000, 7, 8, 9, 10, 11, 12,
    ];
    let mut data = Vec::with_capacity(values.len() * 2);
    for value in values {
        data.extend_from_slice(&value.to_be_bytes());
    }
    let png = encode_png(
        3,
        2,
        png::ColorType::Rgb,
        png::BitDepth::Sixteen,
        &data,
        None,
        None,
    );
    let image = decode_single(&png);
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), AlphaTrait::None);
    assert_eq!(image.depth(), Depth::BITS_16);
    assert_eq!(image.format(), SampleFormat::U16);
    assert_all_rows(&image, &values);
}

#[test]
fn gray1_and_gray4_expand_through_normalized_u16() {
    // 3x2 1-bit gray: rows 101 and 011.
    let png1 = encode_png(
        3,
        2,
        png::ColorType::Grayscale,
        png::BitDepth::One,
        &[0b1010_0000, 0b0110_0000],
        None,
        None,
    );
    let image = decode_single(&png1);
    assert_eq!(image.colorspace(), Colorspace::Gray);
    assert_eq!(image.alpha_trait(), AlphaTrait::None);
    assert_eq!(image.depth(), Depth::BITS_1);
    assert_eq!(image.format(), SampleFormat::U16);
    assert_all_rows(&image, &[65_535, 0, 65_535, 0, 65_535, 65_535]);

    // 3x2 4-bit gray: rows 0,F,8 and F,0,7.
    let png4 = encode_png(
        3,
        2,
        png::ColorType::Grayscale,
        png::BitDepth::Four,
        &[0x0F, 0x80, 0xF0, 0x70],
        None,
        None,
    );
    let image = decode_single(&png4);
    assert_eq!(image.depth(), Depth::BITS_4);
    let expected_u16 =
        |v: u32| quantize::normalized_to_u16(quantize::depth_to_normalized(v, Depth::BITS_4));
    assert_eq!(expected_u16(8), 34_952);
    assert_all_rows(
        &image,
        &[
            expected_u16(0),
            expected_u16(15),
            expected_u16(8),
            expected_u16(15),
            expected_u16(0),
            expected_u16(7),
        ],
    );
}

#[test]
fn indexed8_without_trns_expands_to_rgb() {
    let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255];
    let png = encode_png(
        3,
        1,
        png::ColorType::Indexed,
        png::BitDepth::Eight,
        &[0, 1, 2],
        Some(&palette),
        None,
    );
    let image = decode_single(&png);
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), AlphaTrait::None);
    assert_eq!(image.channels(), 3);
    assert_eq!(image.depth(), Depth::BITS_8);
    assert_all_rows(&image, &[65_535, 0, 0, 0, 65_535, 0, 0, 0, 65_535]);
}

#[test]
fn indexed8_with_trns_expands_to_rgba_and_defaults_opaque() {
    let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255];
    // Third entry has no tRNS byte -> opaque (255).
    let png = encode_png(
        3,
        1,
        png::ColorType::Indexed,
        png::BitDepth::Eight,
        &[0, 1, 2],
        Some(&palette),
        Some(&[0, 128]),
    );
    let image = decode_single(&png);
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(image.channels(), 4);
    assert_eq!(image.depth(), Depth::BITS_8);
    assert_all_rows(
        &image,
        &[
            65_535,
            0,
            0,
            0, // red, alpha 0
            0,
            65_535,
            0,
            128 * 257, // green, alpha 128*257
            0,
            0,
            65_535,
            65_535, // blue, default opaque
        ],
    );
}

#[test]
fn indexed4_with_palette_decodes_subbyte_indices() {
    let palette = [255, 0, 0, 0, 0, 255];
    // width 3, depth 4: indices 1,0,1 in row 0.
    let png = encode_png(
        3,
        1,
        png::ColorType::Indexed,
        png::BitDepth::Four,
        &[0x10, 0x10],
        Some(&palette),
        None,
    );
    let image = decode_single(&png);
    assert_eq!(image.depth(), Depth::BITS_4);
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_all_rows(&image, &[0, 0, 65_535, 65_535, 0, 0, 0, 0, 65_535]);
}

#[test]
fn grayscale_trns_expands_to_gray_alpha() {
    // 3x1 8-bit gray with transparent value 7; the encoder exposes set_trns
    // for grayscale as well (2-byte big-endian sample value).
    let data = [0u8, 7, 255];
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 3, 1);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_trns(vec![0u8, 7]);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
    }
    let image = decode_single(&out);
    assert_eq!(image.colorspace(), Colorspace::Gray);
    assert_eq!(image.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(image.channels(), 2);
    assert_all_rows(
        &image,
        &[
            0,
            65_535, // gray 0 opaque
            7 * 257,
            0, // gray 7 transparent
            65_535,
            65_535, // gray 255 opaque
        ],
    );
}

#[test]
fn rgb_trns_expands_to_rgba() {
    let data = [1u8, 2, 3, 4, 5, 6, 1, 2, 4];
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 3, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_trns(vec![0u8, 1, 0u8, 2, 0u8, 3]);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
    }
    let image = decode_single(&out);
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(image.channels(), 4);
    assert_all_rows(
        &image,
        &[
            257,
            2 * 257,
            3 * 257,
            0, // matches tRNS -> transparent
            4 * 257,
            5 * 257,
            6 * 257,
            65_535, // opaque
            257,
            2 * 257,
            4 * 257,
            65_535, // blue differs -> opaque
        ],
    );
}

#[test]
fn truncated_png_reports_truncated() {
    let data: Vec<u8> = (0..17 * 13 * 4).map(|i| i as u8).collect();
    let png = encode_png(
        17,
        13,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &data,
        None,
        None,
    );
    let truncated = &png[..48];
    let err = decode(truncated, None, &DecodeOptions::default()).unwrap_err();
    assert!(
        matches!(err, CoderError::Truncated { format: "PNG" }),
        "48-byte truncation -> {err:?}"
    );
    // Truncating elsewhere must never panic and must return an error.
    for cut in [9, 16, 33, 40, 47, png.len() - 1] {
        let result = decode(&png[..cut], None, &DecodeOptions::default());
        assert!(
            result.is_err(),
            "truncation at {cut} unexpectedly succeeded"
        );
    }
    match decode(&png[..png.len() - 1], None, &DecodeOptions::default()).unwrap_err() {
        CoderError::Truncated { format: "PNG" } | CoderError::InvalidData { format: "PNG", .. } => {
        }
        other => panic!("missing IEND classified as {other:?}"),
    }
}

#[test]
fn unknown_bytes_and_hints_report_unknown_format() {
    let junk = b"not-an-image";
    for hint in [None, Some("bin"), Some("image.bin"), Some("")] {
        let err = decode(junk, hint, &DecodeOptions::default()).unwrap_err();
        assert!(
            matches!(err, CoderError::UnknownFormat { .. }),
            "hint {hint:?} -> {err:?}"
        );
    }
    assert_eq!(detect_format(junk, None), None);
    assert_eq!(detect_format(junk, Some("bin")), None);
}

#[test]
fn detect_format_magic_takes_precedence_over_hint() {
    let data = [0u8; 3 * 2 * 4];
    let png = encode_png(
        3,
        2,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &data,
        None,
        None,
    );
    assert_eq!(detect_format(&png, Some("image.jpg")), Some("PNG"));
    assert_eq!(detect_format(b"", Some("photo.PNG")), Some("PNG"));
    assert_eq!(detect_format(b"", Some("/tmp/x/y.png")), Some("PNG"));
    assert_eq!(detect_format(b"", Some("x.jpeg")), Some("JPEG"));
    assert_eq!(
        detect_format(b"\xff\xd8\xff\xe0", Some("x.png")),
        Some("JPEG")
    );
    assert_eq!(detect_format(b"P6\n1 1\n255\n", None), Some("PPM"));
    assert_eq!(detect_format(b"P5\n1 1\n255\n", None), Some("PPM"));
    assert_eq!(detect_format(b"", Some("x.pnm")), Some("PPM"));
    assert_eq!(detect_format(b"", Some("x.ppm")), Some("PPM"));
    assert_eq!(detect_format(b"", Some("x.gif")), None);
}

#[test]
fn dimension_limit_is_enforced_before_allocation() {
    let data: Vec<u8> = (0..17 * 13 * 4).map(|i| i as u8).collect();
    let png = encode_png(
        17,
        13,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &data,
        None,
        None,
    );
    let opts = DecodeOptions {
        limits: Limits::with_dimensions(10, 10),
        ..DecodeOptions::default()
    };
    let err = decode(&png, None, &opts).unwrap_err();
    assert!(
        matches!(
            err,
            CoderError::Limit(Error::DimensionLimitExceeded {
                width: 17,
                height: 13,
                max_width: 10,
                max_height: 10
            })
        ),
        "unexpected error {err:?}"
    );
}

#[test]
fn allocation_limit_accounts_for_u16_storage() {
    let data: Vec<u8> = (0..17 * 13 * 4).map(|i| i as u8).collect();
    let png = encode_png(
        17,
        13,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &data,
        None,
        None,
    );

    // 17*13*4*2 = 1768 bytes of U16 storage; 1000 fits png's internal row
    // buffer (884 raw bytes) so our own pre-allocation check must reject it
    // with the exact required size.
    let opts = DecodeOptions {
        limits: Limits::with_memory(1000),
        ..DecodeOptions::default()
    };
    let err = decode(&png, None, &opts).unwrap_err();
    assert!(
        matches!(
            err,
            CoderError::Limit(Error::AllocationLimitExceeded {
                required_bytes: 1768,
                limit_bytes: 1000
            })
        ),
        "unexpected error {err:?}"
    );

    // The plan's 16-byte budget is rejected through the same Limit variant
    // (png::Limits trips first while reading the header, still a Limit).
    let opts = DecodeOptions {
        limits: Limits::with_memory(16),
        ..DecodeOptions::default()
    };
    let err = decode(&png, None, &opts).unwrap_err();
    assert!(
        matches!(
            err,
            CoderError::Limit(Error::AllocationLimitExceeded { .. })
        ),
        "unexpected error {err:?}"
    );
}

#[test]
fn malformed_sweep_never_panics() {
    const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as u32
    };
    let opts = DecodeOptions::default();
    for i in 0..100u32 {
        let len = (next() % 200) as usize;
        let body: Vec<u8> = (0..len).map(|_| (next() & 0xFF) as u8).collect();
        match i % 4 {
            0 => {
                let mut buffer = PNG_MAGIC.to_vec();
                buffer.extend_from_slice(&body);
                assert!(decode(&buffer, None, &opts).is_err(), "case {i}");
            }
            1 => {
                let mut buffer = PNG_MAGIC.to_vec();
                buffer.extend_from_slice(&body);
                assert!(decode(&buffer, Some("png"), &opts).is_err(), "case {i}");
            }
            2 => {
                assert!(decode(&body, Some("png"), &opts).is_err(), "case {i}");
                assert!(decode(&body, Some("image.png"), &opts).is_err(), "case {i}");
            }
            _ => {
                assert!(decode(&body, None, &opts).is_err(), "case {i}");
                assert!(decode(&body, Some("bin"), &opts).is_err(), "case {i}");
            }
        }
    }
}

fn assert_images_equal(left: &Image, right: &Image) {
    assert_eq!(left.width(), right.width());
    assert_eq!(left.height(), right.height());
    assert_eq!(left.colorspace(), right.colorspace());
    assert_eq!(left.alpha_trait(), right.alpha_trait());
    assert_eq!(left.channels(), right.channels());
    assert_eq!(left.format(), right.format());
    for y in 0..left.height() {
        assert_eq!(read_row_u16(left, y), read_row_u16(right, y), "row {y}");
    }
}

#[test]
fn fixture_parity_passthrough_q16() {
    for (corpus, recorded) in [
        (
            "corpus/synthetic/png-rgba@q16/image.png",
            "suites/png-basic/recorded/png-rgba-to-png@q16/out.png",
        ),
        (
            "corpus/synthetic/png-gray@q16/image.png",
            "suites/png-basic/recorded/png-gray-to-png@q16/out.png",
        ),
        (
            "corpus/synthetic/png-palette@q16/image.png",
            "suites/png-basic/recorded/png-palette-to-png@q16/out.png",
        ),
    ] {
        let input = std::fs::read(repo_path(corpus)).unwrap();
        let expected = std::fs::read(repo_path(recorded)).unwrap();
        let decoded = decode_single(&input);
        let reference = decode_single(&expected);
        assert_images_equal(&decoded, &reference);
    }
}

#[test]
fn fixture_parity_rgba_q16_shape_and_depth() {
    let input = std::fs::read(repo_path("corpus/synthetic/png-rgba@q16/image.png")).unwrap();
    let image = decode_single(&input);
    assert_eq!((image.width(), image.height()), (17, 13));
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(image.format(), SampleFormat::U16);
    assert_eq!(image.depth(), Depth::BITS_8);
}

#[test]
fn interlaced_png_decodes_to_full_canvas() {
    let input = std::fs::read(repo_path("corpus/synthetic/png-interlaced@q16/image.png")).unwrap();
    let image = decode_single(&input);
    assert_eq!((image.width(), image.height()), (17, 13));
    assert_eq!(image.format(), SampleFormat::U16);
    // Every row is readable and the image validates.
    for y in 0..image.height() {
        let row = read_row_u16(&image, y);
        assert_eq!(row.len(), 17 * image.channels());
    }
    image.validate().unwrap();
}
