//! Task 8 tests: JPEG encoding via raw TurboJPEG (`turbojpeg::raw`) with
//! ImageMagick 7.1.2-38 `coders/jpeg.c` defaults.
//!
//! Byte-parity evidence:
//! - exact output lengths from the spike for q92/q95/q91/q90/q50/q75/q85/q89
//!   and progressive q92 (847/919/831/815/450/506/554/570/1114);
//! - byte-identical comparison against the ImageMagick-derived corpus files
//!   committed in `corpus/synthetic/jpeg-*@q16/image.jpg` (q95, q50, q90
//!   default 4:4:4 with FASTDCT, and q90 progressive);
//! - SOF marker/sampling header checks (4:4:4 for q >= 90, 4:2:0 for q <= 89,
//!   SOF2 for progressive).

use std::path::PathBuf;

use magick_coders::{
    decode, encode, encode_jpeg, encode_sequence, CoderError, DecodeOptions, EncodeOptions,
};
use magick_core::{
    quantize, AlphaTrait, Colorspace, Depth, Geometry, Image, Limits, RowMut, RowRef, SampleFormat,
    Sequence,
};

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn read_fixture(relative: &str) -> Vec<u8> {
    let path = repo_path(relative);
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()))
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
        &Limits::default(),
    )
    .unwrap()
}

fn decode_image(bytes: &[u8]) -> Image {
    let sequence = decode(bytes, None, &DecodeOptions::default()).unwrap();
    assert_eq!(sequence.len(), 1);
    sequence.into_frames().into_iter().next().unwrap()
}

fn read_row_u16(image: &Image, y: u32) -> Vec<u16> {
    let mut row = vec![0u16; image.width() as usize * image.channels()];
    image.read_row(y, &mut RowMut::U16(&mut row)).unwrap();
    row
}

/// Minimal JPEG marker walker returning `(SOF marker, component sampling
/// factors)` for the first frame header found (`FFC0`/`FFC2`).
fn sof_info(bytes: &[u8]) -> (u8, Vec<(u8, u8)>) {
    assert!(bytes.len() > 4);
    assert_eq!(&bytes[..2], &[0xFF, 0xD8], "SOI");
    let mut i = 2usize;
    while i + 1 < bytes.len() {
        assert_eq!(bytes[i], 0xFF, "marker prefix at byte {i}");
        let marker = bytes[i + 1];
        i += 2;
        match marker {
            0xD8 | 0xD9 | 0x01 | 0xD0..=0xD7 | 0xFF => continue,
            _ => {}
        }
        assert!(i + 2 <= bytes.len(), "truncated marker length");
        let length = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        assert!(length >= 2 && i + length <= bytes.len());
        let payload = &bytes[i + 2..i + length];
        if matches!(marker, 0xC0..=0xC3) {
            let components = usize::from(payload[5]);
            let mut sampling = Vec::with_capacity(components);
            for c in 0..components {
                let factor = payload[6 + c * 3 + 1];
                sampling.push((factor >> 4, factor & 0x0F));
            }
            return (marker, sampling);
        }
        i += length;
    }
    panic!("no SOF marker found");
}

fn pnm_rgb_u8_image() -> Image {
    let bytes = read_fixture("corpus/synthetic/pnm-rgb-u8/image.ppm");
    decode_image(&bytes)
}

fn opts_quality(quality: u8) -> EncodeOptions {
    EncodeOptions {
        quality: Some(quality),
        ..EncodeOptions::default()
    }
}

#[test]
fn roundtrip_rgb_17x13_quality_92() {
    let image = pnm_rgb_u8_image();
    assert_eq!((image.width(), image.height()), (17, 13));
    let encoded = encode_jpeg(&image, &opts_quality(92)).unwrap();
    assert!(encoded.starts_with(&[0xFF, 0xD8, 0xFF]), "JPEG SOI");
    assert!(encoded.ends_with(&[0xFF, 0xD9]), "JPEG EOI");
    let decoded = decode_image(&encoded);
    assert_eq!((decoded.width(), decoded.height()), (17, 13));
    assert_eq!(decoded.colorspace(), Colorspace::SRGB);
    assert_eq!(decoded.alpha_trait(), AlphaTrait::None);
    assert_eq!(decoded.channels(), 3);
    assert_eq!(decoded.format(), SampleFormat::U16);
    assert_eq!(decoded.depth(), Depth::BITS_8);
}

#[test]
fn default_quality_is_92() {
    let image = pnm_rgb_u8_image();
    let default = encode_jpeg(&image, &EncodeOptions::default()).unwrap();
    let explicit = encode_jpeg(&image, &opts_quality(92)).unwrap();
    assert_eq!(default, explicit);
    assert_eq!(default.len(), 847);
}

#[test]
fn im_parity_exact_lengths_for_quality_ladder() {
    let image = pnm_rgb_u8_image();
    // Spike-measured byte-identical lengths against
    // `magick in.ppm -strip -quality Q out.jpg`.
    let cases: [(u8, usize, u8, u8); 8] = [
        // (quality, expected length, expected SOF marker, expected sampling byte)
        (92, 847, 0xC0, 0x11),
        (95, 919, 0xC0, 0x11),
        (91, 831, 0xC0, 0x11),
        (90, 815, 0xC0, 0x11),
        (50, 450, 0xC0, 0x22),
        (75, 506, 0xC0, 0x22),
        (85, 554, 0xC0, 0x22),
        (89, 570, 0xC0, 0x22),
    ];
    for (quality, expected_len, marker, sampling_byte) in cases {
        let encoded = encode_jpeg(&image, &opts_quality(quality)).unwrap();
        assert_eq!(encoded.len(), expected_len, "q{quality} length");
        let (sof, sampling) = sof_info(&encoded);
        assert_eq!(sof, marker, "q{quality} SOF marker");
        // Luma sampling determines the JPEG subsampling mode; chroma
        // components keep their libjpeg defaults (1x1).
        assert_eq!(
            sampling[0],
            (sampling_byte >> 4, sampling_byte & 0x0F),
            "q{quality} luma sampling {sampling:?}"
        );
        if quality >= 90 {
            assert!(
                sampling.iter().all(|&factor| factor == (1, 1)),
                "q{quality} must be 4:4:4: {sampling:?}"
            );
        } else {
            assert_eq!(sampling[0], (2, 2), "q{quality} must be 4:2:0");
        }
        let decoded = decode_image(&encoded);
        assert_eq!((decoded.width(), decoded.height()), (17, 13));
        assert_eq!(decoded.colorspace(), Colorspace::SRGB);
    }
}

#[test]
fn im_parity_byte_identical_against_corpus_reference_jpegs() {
    let image = pnm_rgb_u8_image();

    // `magick pnm-rgb-u8/image.ppm -strip -quality 95` (919 B).
    let reference_q95 = read_fixture("corpus/synthetic/jpeg-q95@q16/image.jpg");
    assert_eq!(reference_q95.len(), 919);
    assert_eq!(
        encode_jpeg(&image, &opts_quality(95)).unwrap(),
        reference_q95,
        "q95 byte parity"
    );

    // `magick ... -strip -quality 50` (450 B, 4:2:0 + FASTDCT).
    let reference_q50 = read_fixture("corpus/synthetic/jpeg-q50@q16/image.jpg");
    assert_eq!(reference_q50.len(), 450);
    assert_eq!(
        encode_jpeg(&image, &opts_quality(50)).unwrap(),
        reference_q50,
        "q50 byte parity"
    );

    // `magick ... -strip -sampling-factor 4:4:4 -quality 90` (815 B): same
    // parameters as IM's automatic default for quality 90 (4:4:4 + FASTDCT).
    let reference_q90 = read_fixture("corpus/synthetic/jpeg-444@q16/image.jpg");
    assert_eq!(reference_q90.len(), 815);
    assert_eq!(
        encode_jpeg(&image, &opts_quality(90)).unwrap(),
        reference_q90,
        "q90 byte parity"
    );

    // `magick ... -strip -interlace JPEG -quality 90` (1079 B).
    let reference_progressive = read_fixture("corpus/synthetic/jpeg-progressive@q16/image.jpg");
    assert_eq!(reference_progressive.len(), 1079);
    let progressive_opts = EncodeOptions {
        quality: Some(90),
        strip: false,
        progressive: true,
    };
    let encoded_progressive = encode_jpeg(&image, &progressive_opts).unwrap();
    assert_eq!(
        encoded_progressive, reference_progressive,
        "progressive q90 byte parity"
    );
    let (sof, sampling) = sof_info(&encoded_progressive);
    assert_eq!(sof, 0xC2, "progressive SOF2 marker");
    assert!(sampling.iter().all(|&(h, v)| (h, v) == (1, 1)));
    assert_eq!(&encoded_progressive[..3], &[0xFF, 0xD8, 0xFF]);
    assert_eq!(
        &encoded_progressive[encoded_progressive.len() - 2..],
        &[0xFF, 0xD9]
    );
}

#[test]
fn progressive_q92_length_is_1114_and_decodes() {
    let image = pnm_rgb_u8_image();
    let opts = EncodeOptions {
        quality: Some(92),
        progressive: true,
        ..EncodeOptions::default()
    };
    let encoded = encode_jpeg(&image, &opts).unwrap();
    assert_eq!(encoded.len(), 1114);
    let (sof, sampling) = sof_info(&encoded);
    assert_eq!(sof, 0xC2);
    assert!(sampling.iter().all(|&(h, v)| (h, v) == (1, 1)));
    let decoded = decode_image(&encoded);
    assert_eq!((decoded.width(), decoded.height()), (17, 13));
    assert_eq!(decoded.colorspace(), Colorspace::SRGB);
}

#[test]
fn quality_effect_low_versus_high_differ_and_both_decode() {
    let image = pnm_rgb_u8_image();
    let low = encode_jpeg(&image, &opts_quality(50)).unwrap();
    let high = encode_jpeg(&image, &opts_quality(95)).unwrap();
    assert_ne!(low, high);
    assert_eq!(decode_image(&low).colorspace(), Colorspace::SRGB);
    assert_eq!(decode_image(&high).colorspace(), Colorspace::SRGB);
}

#[test]
fn rgba_drops_alpha_and_disassociates_premultiplied() {
    // Straight RGBA 4x4: alpha is dropped untouched.
    let mut straight = make_image(
        4,
        4,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    // Premultiplied RGBA 4x4: color is divided by alpha before encoding.
    let mut premult = make_image(
        4,
        4,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    for y in 0..4u32 {
        let mut straight_row = vec![0u8; 4 * 4];
        let mut premult_row = vec![0u8; 4 * 4];
        for x in 0..4usize {
            // Straight colour (128, 255, 0) with arbitrary alpha.
            let r = 128u8;
            let g = 255u8;
            let b = 0u8;
            straight_row[x * 4] = r;
            straight_row[x * 4 + 1] = g;
            straight_row[x * 4 + 2] = b;
            straight_row[x * 4 + 3] = (x * 37 + y as usize * 11) as u8;
            // Premultiplied [64, 128, 0, 128] disassociates to [128, 255, 0].
            premult_row[x * 4] = 64;
            premult_row[x * 4 + 1] = 128;
            premult_row[x * 4 + 2] = 0;
            premult_row[x * 4 + 3] = 128;
        }
        straight.write_row(y, RowRef::U8(&straight_row)).unwrap();
        premult.write_row(y, RowRef::U8(&premult_row)).unwrap();
    }
    let straight_jpeg = encode_jpeg(&straight, &opts_quality(92)).unwrap();
    let premult_jpeg = encode_jpeg(&premult, &opts_quality(92)).unwrap();
    assert_eq!(
        premult_jpeg, straight_jpeg,
        "premultiplied RGBA must encode identically to its disassociated RGB"
    );
    let decoded = decode_image(&straight_jpeg);
    assert_eq!(decoded.colorspace(), Colorspace::SRGB);
    assert_eq!(decoded.alpha_trait(), AlphaTrait::None);
    assert_eq!(decoded.channels(), 3);
    assert_eq!((decoded.width(), decoded.height()), (4, 4));

    // Alpha 0 disassociates to black (0) rather than leaving premult garbage.
    let mut transparent = make_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    transparent
        .write_row(0, RowRef::U8(&[255, 255, 255, 0]))
        .unwrap();
    let mut black = make_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    black.write_row(0, RowRef::U8(&[0, 0, 0])).unwrap();
    assert_eq!(
        encode_jpeg(&transparent, &opts_quality(92)).unwrap(),
        encode_jpeg(&black, &opts_quality(92)).unwrap()
    );
}

#[test]
fn gray_input_encodes_grayscale_jpeg() {
    let mut gray = make_image(
        17,
        13,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    for y in 0..13u32 {
        let row: Vec<u8> = (0..17usize)
            .map(|x| ((x * 13 + y as usize * 7) % 256) as u8)
            .collect();
        gray.write_row(y, RowRef::U8(&row)).unwrap();
    }
    let encoded = encode_jpeg(&gray, &opts_quality(92)).unwrap();
    assert!(encoded.starts_with(&[0xFF, 0xD8, 0xFF]));
    let (sof, _sampling) = sof_info(&encoded);
    assert_eq!(sof, 0xC0);
    let decoded = decode_image(&encoded);
    assert_eq!(decoded.colorspace(), Colorspace::Gray);
    assert_eq!(decoded.channels(), 1);
    assert_eq!(decoded.alpha_trait(), AlphaTrait::None);
    assert_eq!((decoded.width(), decoded.height()), (17, 13));
    assert_eq!(decoded.depth(), Depth::BITS_8);
}

#[test]
fn encoding_is_deterministic() {
    let image = pnm_rgb_u8_image();
    let opts = opts_quality(92);
    assert_eq!(
        encode_jpeg(&image, &opts).unwrap(),
        encode_jpeg(&image, &opts).unwrap()
    );
    let opts = ENCODE_PROGRESSIVE_50;
    assert_eq!(
        encode_jpeg(&image, &opts).unwrap(),
        encode_jpeg(&image, &opts).unwrap()
    );
}

const ENCODE_PROGRESSIVE_50: EncodeOptions = EncodeOptions {
    quality: Some(50),
    strip: true,
    progressive: true,
};

#[test]
fn cmyk_is_rejected_with_unsupported_colorspace() {
    let cmyk = make_image(
        2,
        1,
        Colorspace::CMYK,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    let err = encode_jpeg(&cmyk, &EncodeOptions::default()).unwrap_err();
    assert!(
        matches!(err, CoderError::UnsupportedColorspace(Colorspace::CMYK)),
        "{err:?}"
    );
    let err = encode(&cmyk, "jpeg", &EncodeOptions::default()).unwrap_err();
    assert!(matches!(
        err,
        CoderError::UnsupportedColorspace(Colorspace::CMYK)
    ));
}

#[test]
fn invalid_quality_returns_error_not_panic() {
    let image = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    for quality in [0u8, 101, 255] {
        let err = encode_jpeg(&image, &opts_quality(quality)).unwrap_err();
        assert!(
            matches!(err, CoderError::InvalidQuality { quality: q } if q == quality),
            "quality {quality} -> {err:?}"
        );
    }
    // Boundaries are accepted.
    assert!(encode_jpeg(&image, &opts_quality(1)).is_ok());
    assert!(encode_jpeg(&image, &opts_quality(100)).is_ok());
}

#[test]
fn u16_q16_quantises_like_u8_without_drift() {
    // IM ScaleQuantumToChar thresholds.
    assert_eq!(quantize::scale_quantum_to_char(128), 0);
    assert_eq!(quantize::scale_quantum_to_char(129), 1);
    assert_eq!(quantize::scale_quantum_to_char(32_896), 128);
    assert_eq!(quantize::scale_quantum_to_char(65_535), 255);

    // U16 values `v * 257` must produce the exact same JPEG bytes as U8 `v`.
    let u8_values: [u8; 18] = [
        0, 1, 128, 255, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140,
    ];
    let u16_values: Vec<u16> = u8_values.iter().map(|&v| quantize::u8_to_u16(v)).collect();

    let mut rgb8 = make_image(
        6,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    rgb8.write_row(0, RowRef::U8(&u8_values)).unwrap();
    let mut rgb16 = make_image(
        6,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    rgb16.write_row(0, RowRef::U16(&u16_values)).unwrap();
    assert_eq!(
        encode_jpeg(&rgb16, &opts_quality(92)).unwrap(),
        encode_jpeg(&rgb8, &opts_quality(92)).unwrap()
    );

    // Threshold values in an actual image: 128 -> 0, 129 -> 1, 32896 -> 128,
    // 65535 -> 255.
    let threshold_u16: [u16; 12] = [
        128, 129, 32_896, 65_535, 128, 129, 32_896, 65_535, 128, 129, 32_896, 65_535,
    ];
    let threshold_u8: [u8; 12] = [0, 1, 128, 255, 0, 1, 128, 255, 0, 1, 128, 255];
    let mut img16 = make_image(
        4,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    img16.write_row(0, RowRef::U16(&threshold_u16)).unwrap();
    let mut img8 = make_image(
        4,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    img8.write_row(0, RowRef::U8(&threshold_u8)).unwrap();
    assert_eq!(
        encode_jpeg(&img16, &opts_quality(92)).unwrap(),
        encode_jpeg(&img8, &opts_quality(92)).unwrap()
    );
}

#[test]
fn f32_quantises_through_normalized_to_u8() {
    assert_eq!(quantize::normalized_to_u8(0.5), 128);
    let mut f32_image = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    f32_image
        .write_row(0, RowRef::F32(&[0.0, 0.5, 1.0, -1.0, 2.0, f32::NAN]))
        .unwrap();
    let mut u8_image = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    u8_image
        .write_row(0, RowRef::U8(&[0, 128, 255, 0, 255, 0]))
        .unwrap();
    assert_eq!(
        encode_jpeg(&f32_image, &opts_quality(92)).unwrap(),
        encode_jpeg(&u8_image, &opts_quality(92)).unwrap()
    );
}

#[test]
fn encode_dispatch_accepts_jpeg_and_jpg_and_rejects_unknown() {
    let image = pnm_rgb_u8_image();
    let opts = opts_quality(92);
    let direct = encode_jpeg(&image, &opts).unwrap();
    assert_eq!(encode(&image, "jpeg", &opts).unwrap(), direct);
    assert_eq!(encode(&image, "JPG", &opts).unwrap(), direct);
    assert_eq!(encode(&image, "Jpeg", &opts).unwrap(), direct);

    let single = Sequence::from_frames(vec![image.clone()]).unwrap();
    assert_eq!(encode_sequence(&single, "jpg", &opts).unwrap(), direct);
    assert_eq!(encode_sequence(&single, "jpeg", &opts).unwrap(), direct);

    let err = encode(&image, "jpegx", &opts).unwrap_err();
    assert!(
        matches!(&err, CoderError::UnsupportedFormat { format } if format == "jpegx"),
        "{err:?}"
    );
}

#[test]
fn roundtrip_lossy_is_stable_and_reads_back_rgb_samples() {
    // A mid-grey 8x8 image survives quality 95 closely; verify the decoded
    // image is readable through the U8 view and deterministic between runs.
    let mut image = make_image(
        8,
        8,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    for y in 0..8u32 {
        let row: Vec<u8> = (0..8 * 3).map(|i| (200 - i * 5) as u8).collect();
        image.write_row(y, RowRef::U8(&row)).unwrap();
    }
    let encoded = encode_jpeg(&image, &opts_quality(95)).unwrap();
    let decoded = decode_image(&encoded);
    assert_eq!(decoded.format(), SampleFormat::U16);
    for y in 0..8u32 {
        let row = read_row_u16(&decoded, y);
        assert_eq!(row.len(), 8 * 3);
        for &sample in &row {
            assert_eq!(sample % 257, 0, "decoded U16 sample must be u8 * 257");
        }
    }
    let decoded_again = decode_image(&encoded);
    for y in 0..8u32 {
        assert_eq!(read_row_u16(&decoded, y), read_row_u16(&decoded_again, y));
    }
}
