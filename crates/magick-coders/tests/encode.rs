//! Task 6 tests: PNG and PPM/PGM encoding, PPM/PGM decoding, options and
//! fixture parity against recorded ImageMagick outputs.

use std::path::PathBuf;

use magick_coders::{
    decode, encode, encode_png, encode_ppm, encode_sequence, CoderError, DecodeOptions,
    EncodeOptions,
};
use magick_core::{
    quantize, AlphaTrait, Colorspace, Depth, Error, Geometry, Image, Limits, RowMut, RowRef,
    SampleFormat, Sequence,
};

fn limits() -> Limits {
    Limits::default()
}

fn make_image(
    width: u32,
    height: u32,
    colorspace: Colorspace,
    alpha: AlphaTrait,
    format: SampleFormat,
    depth: Depth,
) -> Image {
    Image::new(
        Geometry { width, height },
        colorspace,
        alpha,
        format,
        depth,
        &limits(),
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

fn decode_single(bytes: &[u8], hint: Option<&str>) -> Image {
    let sequence = decode(bytes, hint, &DecodeOptions::default()).unwrap();
    assert_eq!(sequence.len(), 1);
    sequence.into_frames().into_iter().next().unwrap()
}

fn ihdr_bit_depth(bytes: &[u8]) -> u8 {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    bytes[24]
}

fn ihdr_color_type(bytes: &[u8]) -> u8 {
    assert_eq!(&bytes[12..16], b"IHDR");
    bytes[25]
}

fn assert_rows_u16_eq(image: &Image, y: u32, expected: &[u16]) {
    assert_eq!(read_row_u16(image, y), expected, "row {y}");
}

#[test]
fn png_encode_gray_rgb_rgba_grayalpha_8bit_roundtrip() {
    // RGBA 3x2 stays RGBA (color type 6).
    let rgba_data: Vec<u8> = (1..=24).collect();
    let mut rgba = make_image(
        3,
        2,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    rgba.write_row(0, RowRef::U8(&rgba_data[..12])).unwrap();
    rgba.write_row(1, RowRef::U8(&rgba_data[12..])).unwrap();
    let encoded = encode_png(&rgba, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_color_type(&encoded), 6);
    assert_eq!(ihdr_bit_depth(&encoded), 8);
    let decoded = decode_single(&encoded, None);
    assert_eq!((decoded.width(), decoded.height()), (3, 2));
    assert_eq!(decoded.colorspace(), Colorspace::SRGB);
    assert_eq!(decoded.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(decoded.channels(), 4);
    assert_eq!(decoded.depth(), Depth::BITS_8);
    for (y, row) in rgba_data.chunks(12).enumerate() {
        let expected: Vec<u16> = row.iter().map(|&v| quantize::u8_to_u16(v)).collect();
        assert_rows_u16_eq(&decoded, y as u32, &expected);
    }

    // RGB 3x2 stays RGB (color type 2).
    let rgb_data: Vec<u8> = (1..=18).collect();
    let mut rgb = make_image(
        3,
        2,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    rgb.write_row(0, RowRef::U8(&rgb_data[..9])).unwrap();
    rgb.write_row(1, RowRef::U8(&rgb_data[9..])).unwrap();
    let encoded = encode_png(&rgb, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_color_type(&encoded), 2);
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.colorspace(), Colorspace::SRGB);
    assert_eq!(decoded.alpha_trait(), AlphaTrait::None);
    assert_eq!(decoded.channels(), 3);
    let expected: Vec<u16> = rgb_data.iter().map(|&v| quantize::u8_to_u16(v)).collect();
    assert_eq!(read_row_u16(&decoded, 0), expected[..9]);
    assert_eq!(read_row_u16(&decoded, 1), expected[9..]);

    // Gray 3x2 stays Gray (color type 0).
    let gray_data: Vec<u8> = vec![0, 1, 127, 128, 254, 255];
    let mut gray = make_image(
        3,
        2,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    gray.write_row(0, RowRef::U8(&gray_data[..3])).unwrap();
    gray.write_row(1, RowRef::U8(&gray_data[3..])).unwrap();
    let encoded = encode_png(&gray, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_color_type(&encoded), 0);
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.colorspace(), Colorspace::Gray);
    assert_eq!(decoded.alpha_trait(), AlphaTrait::None);
    assert_eq!(decoded.channels(), 1);
    let expected: Vec<u16> = gray_data.iter().map(|&v| quantize::u8_to_u16(v)).collect();
    assert_eq!(read_row_u16(&decoded, 0), expected[..3]);
    assert_eq!(read_row_u16(&decoded, 1), expected[3..]);

    // GrayAlpha 3x2 stays GrayAlpha (color type 4).
    let ga_data: Vec<u8> = vec![10, 0, 20, 128, 30, 255, 40, 1, 50, 2, 60, 3];
    let mut ga = make_image(
        3,
        2,
        Colorspace::Gray,
        AlphaTrait::Straight,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    ga.write_row(0, RowRef::U8(&ga_data[..6])).unwrap();
    ga.write_row(1, RowRef::U8(&ga_data[6..])).unwrap();
    let encoded = encode_png(&ga, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_color_type(&encoded), 4);
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.colorspace(), Colorspace::Gray);
    assert_eq!(decoded.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(decoded.channels(), 2);
    let expected: Vec<u16> = ga_data.iter().map(|&v| quantize::u8_to_u16(v)).collect();
    assert_eq!(read_row_u16(&decoded, 0), expected[..6]);
    assert_eq!(read_row_u16(&decoded, 1), expected[6..]);
}

#[test]
fn png_encode_16bit_preserves_u16_big_endian_values() {
    let values: [u16; 18] = [
        0, 1, 256, 257, 32_768, 65_535, 1000, 2000, 3000, 4000, 5000, 6000, 7, 8, 9, 10, 11, 12,
    ];
    let mut rgb = make_image(
        3,
        2,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    rgb.write_row(0, RowRef::U16(&values[..9])).unwrap();
    rgb.write_row(1, RowRef::U16(&values[9..])).unwrap();
    let encoded = encode_png(&rgb, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_bit_depth(&encoded), 16);
    assert_eq!(ihdr_color_type(&encoded), 2);
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.depth(), Depth::BITS_16);
    assert_eq!(decoded.format(), SampleFormat::U16);
    assert_eq!(decoded.colorspace(), Colorspace::SRGB);
    assert_rows_u16_eq(&decoded, 0, &values[..9]);
    assert_rows_u16_eq(&decoded, 1, &values[9..]);

    // GrayAlpha 16-bit roundtrip.
    let ga_values: [u16; 8] = [0, 65_535, 257, 0, 12_345, 54_321, 65_535, 32_768];
    let mut ga = make_image(
        2,
        2,
        Colorspace::Gray,
        AlphaTrait::Straight,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    ga.write_row(0, RowRef::U16(&ga_values[..4])).unwrap();
    ga.write_row(1, RowRef::U16(&ga_values[4..])).unwrap();
    let encoded = encode_png(&ga, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_bit_depth(&encoded), 16);
    assert_eq!(ihdr_color_type(&encoded), 4);
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.depth(), Depth::BITS_16);
    assert_rows_u16_eq(&decoded, 0, &ga_values[..4]);
    assert_rows_u16_eq(&decoded, 1, &ga_values[4..]);
}

#[test]
fn png_encode_u16_storage_with_depth8_uses_scale_quantum_to_char() {
    let values: [u16; 6] = [0, 128, 129, 257, 32_896, 65_535];
    let mut rgb = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_8,
    );
    rgb.write_row(0, RowRef::U16(&values)).unwrap();
    let encoded = encode_png(&rgb, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_bit_depth(&encoded), 8);
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.depth(), Depth::BITS_8);
    let expected: Vec<u16> = values
        .iter()
        .map(|&v| quantize::u8_to_u16(quantize::u16_to_u8(v)))
        .collect();
    assert_rows_u16_eq(&decoded, 0, &expected);
    // Documented thresholds: 128 -> 0, 129 -> 1, 0x8080 -> 128, max -> 255.
    assert_eq!(quantize::u16_to_u8(128), 0);
    assert_eq!(quantize::u16_to_u8(129), 1);
    assert_eq!(quantize::u16_to_u8(32_896), 128);
    assert_eq!(quantize::u16_to_u8(65_535), 255);
}

#[test]
fn png_encode_f32_quantises_through_normalized() {
    // 8-bit output: 0.0 / 0.5 / 1.0 -> 0 / 128 / 255.
    let mut image = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_8,
    );
    image
        .write_row(0, RowRef::F32(&[0.0, 0.5, 1.0, -1.0, 2.0, f32::NAN]))
        .unwrap();
    let encoded = encode_png(&image, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_bit_depth(&encoded), 8);
    let decoded = decode_single(&encoded, None);
    assert_rows_u16_eq(&decoded, 0, &[0, 128 * 257, 65_535, 0, 65_535, 0]);

    // 16-bit output: 0.0 / 0.5 / 1.0 -> 0 / 32768 / 65535.
    let mut image = make_image(
        3,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    image.write_row(0, RowRef::F32(&[0.0, 0.5, 1.0])).unwrap();
    let encoded = encode_png(&image, &EncodeOptions::default()).unwrap();
    assert_eq!(ihdr_bit_depth(&encoded), 16);
    let decoded = decode_single(&encoded, None);
    assert_rows_u16_eq(&decoded, 0, &[0, 32_768, 65_535]);
}

#[test]
fn png_and_ppm_reject_cmyk() {
    let cmyk = make_image(
        2,
        1,
        Colorspace::CMYK,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    let err = encode_png(&cmyk, &EncodeOptions::default()).unwrap_err();
    assert!(
        matches!(err, CoderError::UnsupportedColorspace(Colorspace::CMYK)),
        "png cmyk -> {err:?}"
    );
    let err = encode_ppm(&cmyk, &EncodeOptions::default()).unwrap_err();
    assert!(
        matches!(err, CoderError::UnsupportedColorspace(Colorspace::CMYK)),
        "ppm cmyk -> {err:?}"
    );
    let err = encode(&cmyk, "png", &EncodeOptions::default()).unwrap_err();
    assert!(matches!(
        err,
        CoderError::UnsupportedColorspace(Colorspace::CMYK)
    ));
}

#[test]
fn ppm_header_is_exact_and_length_is_676_for_17x13() {
    // RGBA 17x13: alpha dropped, P6 8-bit.
    let width = 17u32;
    let height = 13u32;
    let mut rgba = make_image(
        width,
        height,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    let mut expected_rgb = Vec::new();
    for y in 0..height {
        let mut row = vec![0u8; width as usize * 4];
        for x in 0..width as usize {
            let r = ((y as usize * width as usize + x) % 251) as u8;
            let g = ((x * 7 + y as usize * 3) % 253) as u8;
            let b = ((x * 13 + y as usize * 5) % 255) as u8;
            let a = ((x + y as usize * 17) % 256) as u8;
            row[x * 4] = r;
            row[x * 4 + 1] = g;
            row[x * 4 + 2] = b;
            row[x * 4 + 3] = a;
            expected_rgb.extend_from_slice(&[r, g, b]);
        }
        rgba.write_row(y, RowRef::U8(&row)).unwrap();
    }
    let encoded = encode_ppm(&rgba, &EncodeOptions::default()).unwrap();
    assert_eq!(&encoded[..13], b"P6\n17 13\n255\n");
    assert_eq!(encoded.len(), 676);
    assert_eq!(&encoded[13..], expected_rgb.as_slice());
    let decoded = decode_single(&encoded, None);
    assert_eq!((decoded.width(), decoded.height()), (width, height));
    assert_eq!(decoded.colorspace(), Colorspace::SRGB);
    assert_eq!(decoded.alpha_trait(), AlphaTrait::None);
    assert_eq!(decoded.depth(), Depth::BITS_8);
    for y in 0..height {
        let expected: Vec<u16> = expected_rgb
            [y as usize * width as usize * 3..(y as usize + 1) * width as usize * 3]
            .iter()
            .map(|&v| quantize::u8_to_u16(v))
            .collect();
        assert_rows_u16_eq(&decoded, y, &expected);
    }

    // Gray 17x13: replicated to RGB, still exact 676-byte P6.
    let mut gray = make_image(
        width,
        height,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    for y in 0..height {
        let row: Vec<u8> = (0..width).map(|x| ((x * 3 + y) % 256) as u8).collect();
        gray.write_row(y, RowRef::U8(&row)).unwrap();
    }
    let encoded = encode_ppm(&gray, &EncodeOptions::default()).unwrap();
    assert_eq!(&encoded[..13], b"P6\n17 13\n255\n");
    assert_eq!(encoded.len(), 676);
    for (i, pixel) in encoded[13..].as_chunks::<3>().0.iter().enumerate() {
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
        let y = i / width as usize;
        let x = i % width as usize;
        assert_eq!(pixel[0], ((x * 3 + y) % 256) as u8);
    }
}

#[test]
fn ppm_always_uses_maxval_255_even_for_16bit_images() {
    let mut rgb = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    rgb.write_row(0, RowRef::U16(&[0, 128, 129, 257, 32_896, 65_535]))
        .unwrap();
    let encoded = encode_ppm(&rgb, &EncodeOptions::default()).unwrap();
    assert_eq!(&encoded[..11], b"P6\n2 1\n255\n");
    assert_eq!(encoded.len(), 11 + 6);
    assert_eq!(&encoded[11..], &[0, 0, 1, 1, 128, 255]);
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.depth(), Depth::BITS_8);
    assert_rows_u16_eq(&decoded, 0, &[0, 0, 257, 257, 128 * 257, 65_535]);
}

#[test]
fn ppm_drops_alpha_and_disassociates_premultiplied() {
    // Straight RGBA: alpha is dropped untouched.
    let mut straight = make_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    straight
        .write_row(0, RowRef::U8(&[10, 20, 30, 40]))
        .unwrap();
    let encoded = encode_ppm(&straight, &EncodeOptions::default()).unwrap();
    assert_eq!(&encoded[11..], &[10, 20, 30]);

    // Premultiplied RGBA: colour is divided by alpha before dropping.
    let mut premult = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    premult
        .write_row(0, RowRef::U8(&[64, 128, 0, 128, 255, 255, 255, 0]))
        .unwrap();
    let encoded = encode_ppm(&premult, &EncodeOptions::default()).unwrap();
    // 64/128 = 0.5 -> 128; 128/128 = 1 -> 255; 0 -> 0.
    // Alpha 0: disassociate yields 0 before dropping alpha.
    assert_eq!(&encoded[11..], &[128, 255, 0, 0, 0, 0]);

    // Premultiplied U16 storage mirrors convert::apply_alpha (requantise to
    // U16, then ScaleQuantumToChar).
    let mut premult16 = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    premult16
        .write_row(0, RowRef::U16(&[32_768, 0, 0, 32_768, 1, 2, 3, 0]))
        .unwrap();
    let encoded = encode_ppm(&premult16, &EncodeOptions::default()).unwrap();
    assert_eq!(&encoded[11..], &[255, 0, 0, 0, 0, 0]);

    // Premultiplied F32 storage (unclamped division preserved by core).
    let mut premult_f32 = make_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    premult_f32
        .write_row(0, RowRef::F32(&[0.25, 0.5, 0.0, 0.5]))
        .unwrap();
    let encoded = encode_ppm(&premult_f32, &EncodeOptions::default()).unwrap();
    assert_eq!(&encoded[11..], &[128, 255, 0]);
}

#[test]
fn ppm_decode_roundtrip_p5_p6_comments_and_16bit() {
    // P6 with comments between header tokens.
    let mut p6 = b"P6\n# first comment\n2 1\n# second\n255\n".to_vec();
    p6.extend_from_slice(&[1, 2, 3, 250, 251, 252]);
    let image = decode_single(&p6, Some("ppm"));
    assert_eq!((image.width(), image.height()), (2, 1));
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), AlphaTrait::None);
    assert_eq!(image.depth(), Depth::BITS_8);
    assert_eq!(image.header().magick.as_deref(), Some("PPM"));
    assert_rows_u16_eq(
        &image,
        0,
        &[257, 2 * 257, 3 * 257, 250 * 257, 251 * 257, 252 * 257],
    );

    // P5 16-bit big-endian maxval 65535.
    let mut p5 = b"P5\n2 1\n65535\n".to_vec();
    p5.extend_from_slice(&1u16.to_be_bytes());
    p5.extend_from_slice(&50_000u16.to_be_bytes());
    let image = decode_single(&p5, None);
    assert_eq!(image.colorspace(), Colorspace::Gray);
    assert_eq!(image.depth(), Depth::BITS_16);
    assert_eq!(image.channels(), 1);
    assert_rows_u16_eq(&image, 0, &[1, 50_000]);

    // P6 16-bit.
    let mut p6_16 = b"P6\n1 1\n65535\n".to_vec();
    for value in [257u16, 32_768, 65_535] {
        p6_16.extend_from_slice(&value.to_be_bytes());
    }
    let image = decode_single(&p6_16, None);
    assert_eq!(image.colorspace(), Colorspace::SRGB);
    assert_eq!(image.depth(), Depth::BITS_16);
    assert_rows_u16_eq(&image, 0, &[257, 32_768, 65_535]);

    // P5 with maxval 7 scales through normalised values.
    let p5_small = b"P5\n3 1\n7\n\x00\x03\x07";
    let image = decode_single(p5_small, None);
    assert_eq!(image.depth(), Depth::BITS_8);
    assert_rows_u16_eq(
        &image,
        0,
        &[0, quantize::normalized_to_u16(3.0 / 7.0), 65_535],
    );

    // CRLF terminator after maxval is accepted as a single separator.
    let crlf = b"P5\r\n1 1\r\n255\r\n\x80";
    let image = decode_single(crlf, None);
    assert_rows_u16_eq(&image, 0, &[128 * 257]);

    // decode() dispatches PPM magic as PPM.
    let sequence = decode(&p6, None, &DecodeOptions::default()).unwrap();
    assert_eq!(sequence.len(), 1);
}

#[test]
fn ppm_decode_rejects_malformed_headers_and_truncation() {
    let opts = DecodeOptions::default();

    // Missing maxval.
    let err = decode(b"P6\n2 1\n", Some("ppm"), &opts).unwrap_err();
    assert!(
        matches!(err, CoderError::Truncated { format: "PPM" }),
        "{err:?}"
    );

    // Missing height/maxval tokens.
    for bytes in [&b"P6\n"[..], &b"P6\n2"[..], &b"P6\n2 1"[..]] {
        let err = decode(bytes, Some("ppm"), &opts).unwrap_err();
        assert!(
            matches!(
                err,
                CoderError::Truncated { format: "PPM" }
                    | CoderError::InvalidData { format: "PPM", .. }
            ),
            "{bytes:?} -> {err:?}"
        );
    }

    // Truncated payload.
    let mut short = b"P6\n2 1\n255\n".to_vec();
    short.extend_from_slice(&[1, 2, 3, 4, 5]);
    let err = decode(&short, None, &opts).unwrap_err();
    assert!(
        matches!(err, CoderError::Truncated { format: "PPM" }),
        "{err:?}"
    );

    // Zero dimensions.
    for bytes in [&b"P6\n0 1\n255\n"[..], &b"P5\n1 0\n255\n"[..]] {
        let err = decode(bytes, Some("ppm"), &opts).unwrap_err();
        assert!(
            matches!(err, CoderError::InvalidData { format: "PPM", .. }),
            "{bytes:?} -> {err:?}"
        );
    }

    // Invalid maxval.
    for bytes in [
        &b"P6\n1 1\n0\n"[..],
        &b"P6\n1 1\n65536\n"[..],
        &b"P6\n1 1\n70000\n"[..],
    ] {
        let err = decode(bytes, Some("ppm"), &opts).unwrap_err();
        assert!(
            matches!(err, CoderError::InvalidData { format: "PPM", .. }),
            "{bytes:?} -> {err:?}"
        );
    }

    // Sample exceeds maxval.
    let err = decode(b"P5\n1 1\n7\n\x09", Some("ppm"), &opts).unwrap_err();
    assert!(
        matches!(err, CoderError::InvalidData { format: "PPM", .. }),
        "{err:?}"
    );

    // Non-numeric header token.
    let err = decode(b"P6\nabc 1\n255\n", Some("ppm"), &opts).unwrap_err();
    assert!(
        matches!(err, CoderError::InvalidData { format: "PPM", .. }),
        "{err:?}"
    );

    // Non-whitespace separator after maxval is malformed (not a payload byte).
    let err = decode(b"P6\n1 1\n255x\x00\x00\x00", Some("ppm"), &opts).unwrap_err();
    assert!(
        matches!(err, CoderError::InvalidData { format: "PPM", .. }),
        "{err:?}"
    );
}

#[test]
fn ppm_decode_enforces_limits_before_allocation() {
    let ppm = b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06";
    let opts = DecodeOptions {
        limits: Limits::with_dimensions(1, 1),
        ..DecodeOptions::default()
    };
    let err = decode(ppm, None, &opts).unwrap_err();
    assert!(
        matches!(err, CoderError::Limit(Error::DimensionLimitExceeded { .. })),
        "{err:?}"
    );

    // U16 storage for 2x1 RGB P6 = 2*1*3*2 = 12 bytes > 10.
    let opts = DecodeOptions {
        limits: Limits::with_memory(10),
        ..DecodeOptions::default()
    };
    let err = decode(ppm, None, &opts).unwrap_err();
    assert!(
        matches!(
            err,
            CoderError::Limit(Error::AllocationLimitExceeded {
                required_bytes: 12,
                limit_bytes: 10
            })
        ),
        "{err:?}"
    );
}

#[test]
fn encode_format_dispatch_is_case_insensitive_and_rejects_unknown() {
    let image = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    let opts = EncodeOptions::default();
    let png = encode(&image, "png", &opts).unwrap();
    assert_eq!(encode(&image, "PNG", &opts).unwrap(), png);
    assert_eq!(encode(&image, "Png", &opts).unwrap(), png);
    assert_eq!(encode_png(&image, &opts).unwrap(), png);

    let ppm = encode(&image, "ppm", &opts).unwrap();
    assert_eq!(encode(&image, "PPM", &opts).unwrap(), ppm);
    assert_eq!(encode(&image, "pnm", &opts).unwrap(), ppm);
    assert_eq!(encode(&image, "PNM", &opts).unwrap(), ppm);
    assert_eq!(encode_ppm(&image, &opts).unwrap(), ppm);

    for bad in ["gif", "GIF", "bmp", "jpegx", "", "png "] {
        let err = encode(&image, bad, &opts).unwrap_err();
        assert!(
            matches!(&err, CoderError::UnsupportedFormat { format } if format == bad),
            "format {bad:?} -> {err:?}"
        );
    }
}

#[test]
fn encode_options_default_and_ignored_by_png_ppm() {
    let default = EncodeOptions::default();
    assert_eq!(default.quality, None);
    assert!(!default.strip);
    assert!(!default.progressive);

    let mut image = make_image(
        2,
        2,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    image
        .write_row(0, RowRef::U8(&[1, 2, 3, 4, 5, 6, 7, 8]))
        .unwrap();
    image
        .write_row(1, RowRef::U8(&[9, 10, 11, 12, 13, 14, 15, 16]))
        .unwrap();

    let noisy = EncodeOptions {
        quality: Some(50),
        strip: true,
        progressive: true,
    };
    assert_eq!(
        encode_png(&image, &noisy).unwrap(),
        encode_png(&image, &default).unwrap()
    );
    assert_eq!(
        encode_ppm(&image, &noisy).unwrap(),
        encode_ppm(&image, &default).unwrap()
    );
    // Unusual quality values do not panic or affect PNG/PPM.
    let edge = EncodeOptions {
        quality: Some(0),
        strip: false,
        progressive: false,
    };
    assert_eq!(
        encode_png(&image, &edge).unwrap(),
        encode_png(&image, &default).unwrap()
    );
}

#[test]
fn encoding_is_deterministic() {
    let mut image = make_image(
        5,
        3,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U16,
        Depth::BITS_8,
    );
    for y in 0..3 {
        let row: Vec<u16> = (0..5 * 4).map(|i| ((y * 100 + i) * 257) as u16).collect();
        image.write_row(y, RowRef::U16(&row)).unwrap();
    }
    let opts = EncodeOptions::default();
    assert_eq!(
        encode_png(&image, &opts).unwrap(),
        encode_png(&image, &opts).unwrap()
    );
    assert_eq!(
        encode_ppm(&image, &opts).unwrap(),
        encode_ppm(&image, &opts).unwrap()
    );
}

#[test]
fn encode_sequence_single_frame_and_errors() {
    let mut image = make_image(
        2,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    image.write_row(0, RowRef::U8(&[10, 200])).unwrap();
    let opts = EncodeOptions::default();
    let single = Sequence::from_frames(vec![image.clone()]).unwrap();
    assert_eq!(
        encode_sequence(&single, "png", &opts).unwrap(),
        encode_png(&image, &opts).unwrap()
    );
    assert_eq!(
        encode_sequence(&single, "PPM", &opts).unwrap(),
        encode_ppm(&image, &opts).unwrap()
    );

    let multi = Sequence::from_frames(vec![image.clone(), image]).unwrap();
    let err = encode_sequence(&multi, "png", &opts).unwrap_err();
    assert!(
        matches!(err, CoderError::Core(Error::UnsupportedOperation(_))),
        "{err:?}"
    );

    // An empty Sequence cannot be constructed anymore (`Sequence::from_frames`
    // rejects an empty list with `SequenceEmpty`), so `encode_sequence` never
    // sees one; verify the constructor guard instead.
    let err = Sequence::from_frames(Vec::new()).unwrap_err();
    assert!(matches!(err, Error::SequenceEmpty), "{err:?}");

    let err = encode_sequence(&single, "gif", &opts).unwrap_err();
    assert!(
        matches!(&err, CoderError::UnsupportedFormat { format } if format == "gif"),
        "{err:?}"
    );
}

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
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
fn fixture_parity_encode_png_and_ppm_against_recorded_im_outputs() {
    let opts = EncodeOptions::default();
    let png_cases = [
        ("png-rgba", "png-rgba-to-png", 6u8),
        ("png-gray", "png-gray-to-png", 0u8),
        ("png-palette", "png-palette-to-png", 2u8),
    ];
    for config in ["q8", "q16", "q16-hdri"] {
        for (input, case, expected_color_type) in png_cases {
            let input_bytes = std::fs::read(repo_path(&format!(
                "corpus/synthetic/{input}@{config}/image.png"
            )))
            .unwrap();
            let recorded = std::fs::read(repo_path(&format!(
                "suites/png-basic/recorded/{case}@{config}/out.png"
            )))
            .unwrap();
            let image = decode_single(&input_bytes, None);
            let encoded = encode_png(&image, &opts).unwrap();
            assert_eq!(
                ihdr_color_type(&encoded),
                expected_color_type,
                "{case}@{config} color type"
            );
            assert_eq!(ihdr_bit_depth(&encoded), 8, "{case}@{config} bit depth");
            let ours = decode_single(&encoded, None);
            let reference = decode_single(&recorded, None);
            assert_images_equal(&ours, &reference);
        }

        // PPM output for the RGBA fixture (alpha dropped, maxval 255).
        let input_bytes = std::fs::read(repo_path(&format!(
            "corpus/synthetic/png-rgba@{config}/image.png"
        )))
        .unwrap();
        let recorded_ppm = std::fs::read(repo_path(&format!(
            "suites/png-basic/recorded/png-rgba-to-ppm@{config}/out.ppm"
        )))
        .unwrap();
        let image = decode_single(&input_bytes, None);
        let encoded = encode_ppm(&image, &opts).unwrap();
        assert_eq!(encoded.len(), 676, "png-rgba-to-ppm@{config} length");
        let ours = decode_single(&encoded, None);
        let reference = decode_single(&recorded_ppm, None);
        assert_images_equal(&ours, &reference);
    }
}

#[test]
fn pnm_corpus_roundtrips_through_ppm_encoder() {
    let opts = EncodeOptions::default();

    // RGB8 P6 input: our encode_ppm reproduces the corpus file byte-for-byte.
    let input = std::fs::read(repo_path("corpus/synthetic/pnm-rgb-u8/image.ppm")).unwrap();
    let image = decode_single(&input, None);
    let encoded = encode_ppm(&image, &opts).unwrap();
    assert_eq!(encoded.len(), 676);
    assert_eq!(encoded, input);

    // Gray8 P5 input: encoded as P6 with replicated channels.
    let gray_input = std::fs::read(repo_path("corpus/synthetic/pnm-gray-u8/image.pgm")).unwrap();
    let gray = decode_single(&gray_input, None);
    assert_eq!(gray.colorspace(), Colorspace::Gray);
    let encoded = encode_ppm(&gray, &opts).unwrap();
    assert_eq!(&encoded[..13], b"P6\n17 13\n255\n");
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.colorspace(), Colorspace::SRGB);
    for y in 0..gray.height() {
        let gray_row = read_row_u16(&gray, y);
        let rgb_row = read_row_u16(&decoded, y);
        for (x, &value) in gray_row.iter().enumerate() {
            assert_eq!(rgb_row[x * 3], value, "y={y} x={x} R");
            assert_eq!(rgb_row[x * 3 + 1], value, "y={y} x={x} G");
            assert_eq!(rgb_row[x * 3 + 2], value, "y={y} x={x} B");
        }
    }

    // RGB16 P6 input: decoded as 16-bit, encoded as maxval-255 P6 with IM
    // ScaleQuantumToChar values, then roundtripped.
    let rgb16_input = std::fs::read(repo_path("corpus/synthetic/pnm-rgb-u16/image.ppm")).unwrap();
    let rgb16 = decode_single(&rgb16_input, None);
    assert_eq!(rgb16.depth(), Depth::BITS_16);
    let encoded = encode_ppm(&rgb16, &opts).unwrap();
    assert_eq!(&encoded[..13], b"P6\n17 13\n255\n");
    let decoded = decode_single(&encoded, None);
    assert_eq!(decoded.depth(), Depth::BITS_8);
    for y in 0..rgb16.height() {
        let expected: Vec<u16> = read_row_u16(&rgb16, y)
            .iter()
            .map(|&v| quantize::u8_to_u16(quantize::u16_to_u8(v)))
            .collect();
        assert_eq!(read_row_u16(&decoded, y), expected, "row {y}");
    }
}

#[test]
fn ppm_encoder_handles_read_row_consistency_on_rgba_u8_image() {
    // Sanity check that the image storage is readable both as U8 and via
    // conversion paths used by the encoder (no hidden mutation).
    let mut image = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    image
        .write_row(0, RowRef::U8(&[1, 2, 3, 4, 5, 6, 7, 8]))
        .unwrap();
    assert_eq!(read_row_u8(&image, 0), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    let encoded = encode_ppm(&image, &EncodeOptions::default()).unwrap();
    assert_eq!(&encoded[..11], b"P6\n2 1\n255\n");
    assert_eq!(&encoded[11..], &[1, 2, 3, 5, 6, 7]);
}
