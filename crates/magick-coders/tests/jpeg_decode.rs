//! JPEG decode tests (Task 7).
//!
//! Fixture parity is checked sample-for-sample against the recorded reference
//! outputs in `suites/jpeg-basic/recorded/...@q16`:
//! - `jpeg-q95-to-ppm@q16/out.ppm`: parsed by a minimal local P6 reader (Task
//!   6's `ppm::decode` is not part of this parallel worktree; once it lands
//!   the reference can also be decoded via `magick_coders::decode`);
//! - `jpeg-progressive-to-png@q16/out.png`: decoded by the `png` crate
//!   directly (Task 5's PNG decoder is not part of this parallel worktree;
//!   once it lands the reference can also be decoded via `decode`).
//!
//! Known divergence (spec §11): IM accepts a truncated baseline JPEG with
//! `exit 0` + warnings; the product is strict and rejects every truncated
//! JPEG. Never add a baseline-truncated `expected_exit: 0` fixture.

use std::fs;
use std::path::PathBuf;

use magick_coders::{cmyk_tj_to_srgb, decode, detect_format, CoderError, DecodeOptions};
use magick_core::{
    quantize, AlphaTrait, Colorspace, Depth, Error as CoreError, Image, Limits, RowMut,
    SampleFormat,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture(relative: &str) -> Vec<u8> {
    let path = repo_root().join(relative);
    fs::read(&path).unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()))
}

fn decode_first(bytes: &[u8], opts: &DecodeOptions) -> Image {
    let sequence = decode(bytes, None, opts).expect("JPEG decode must succeed");
    assert_eq!(sequence.len(), 1);
    sequence.frame(0).unwrap().clone()
}

/// Returns the U8 sample bytes reconstructed from a decoded Q16 U16 image.
///
/// For JPEG the decoder stores `u8 * 257`, so `quantize::u16_to_u8` recovers
/// the exact 8-bit decoded sample.
fn decoded_u8(img: &Image) -> Vec<u8> {
    assert_eq!(img.format(), SampleFormat::U16);
    let width = img.width() as usize;
    let channels = img.channels();
    let mut out = Vec::with_capacity(width * img.height() as usize * channels);
    let mut row = vec![0u16; width * channels];
    for y in 0..img.height() {
        img.read_row(y, &mut RowMut::U16(&mut row)).unwrap();
        out.extend(row.iter().map(|&value| quantize::u16_to_u8(value)));
    }
    out
}

fn assert_u16_samples_are_scaled_u8(img: &Image) {
    let width = img.width() as usize;
    let channels = img.channels();
    let mut row = vec![0u16; width * channels];
    for y in 0..img.height() {
        img.read_row(y, &mut RowMut::U16(&mut row)).unwrap();
        for (i, &value) in row.iter().enumerate() {
            assert_eq!(
                value % 257,
                0,
                "sample {y}/{i} = {value} is not a multiple of 257"
            );
        }
    }
}

/// Minimal P6 (binary RGB, maxval 255) reader local to these tests.
/// Handles whitespace and `#` comments between header tokens.
fn parse_ppm_p6(data: &[u8]) -> (usize, usize, Vec<u8>) {
    fn next_token<'a>(data: &'a [u8], cursor: &mut usize) -> &'a [u8] {
        loop {
            while *cursor < data.len() && data[*cursor].is_ascii_whitespace() {
                *cursor += 1;
            }
            if *cursor < data.len() && data[*cursor] == b'#' {
                while *cursor < data.len() && data[*cursor] != b'\n' {
                    *cursor += 1;
                }
                continue;
            }
            break;
        }
        let start = *cursor;
        while *cursor < data.len() && !data[*cursor].is_ascii_whitespace() {
            *cursor += 1;
        }
        &data[start..*cursor]
    }

    let mut cursor = 0usize;
    assert_eq!(next_token(data, &mut cursor), b"P6");
    let width: usize = std::str::from_utf8(next_token(data, &mut cursor))
        .unwrap()
        .parse()
        .unwrap();
    let height: usize = std::str::from_utf8(next_token(data, &mut cursor))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(next_token(data, &mut cursor), b"255");
    // Exactly one whitespace byte separates maxval from the binary payload.
    assert!(data[cursor].is_ascii_whitespace());
    cursor += 1;
    let payload = &data[cursor..];
    assert_eq!(payload.len(), width * height * 3, "PPM payload length");
    (width, height, payload.to_vec())
}

/// Decodes the recorded reference PNG to RGB8 using the `png` crate directly
/// (T5's PNG decoder is not present in this parallel worktree).
fn decode_reference_png_rgb8(data: &[u8]) -> (usize, usize, Vec<u8>) {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().expect("reference PNG header");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("PNG output size")];
    let info = reader.next_frame(&mut buf).expect("reference PNG frame");
    let raw = &buf[..info.buffer_size()];
    let (width, height) = (info.width as usize, info.height as usize);
    let rgb = match info.color_type {
        png::ColorType::Rgb => {
            assert_eq!(raw.len(), width * height * 3);
            raw.to_vec()
        }
        png::ColorType::Rgba => {
            assert_eq!(raw.len(), width * height * 4);
            let mut rgb = Vec::with_capacity(width * height * 3);
            for px in raw.as_chunks::<4>().0 {
                assert_eq!(px[3], 0xff, "reference PNG must be opaque");
                rgb.extend_from_slice(&px[..3]);
            }
            rgb
        }
        png::ColorType::Grayscale => {
            assert_eq!(raw.len(), width * height);
            let mut rgb = Vec::with_capacity(width * height * 3);
            for &gray in raw {
                rgb.extend_from_slice(&[gray, gray, gray]);
            }
            rgb
        }
        other => panic!("unexpected reference PNG color type: {other:?}"),
    };
    (width, height, rgb)
}

fn encode_rgb_jpeg(rgb: &[u8], width: usize, height: usize, quality: i32) -> Vec<u8> {
    let mut compressor = turbojpeg::Compressor::new().expect("compressor");
    compressor.set_quality(quality).unwrap();
    compressor.set_subsamp(turbojpeg::Subsamp::None).unwrap();
    compressor
        .compress_to_vec(turbojpeg::Image {
            pixels: rgb,
            width,
            pitch: width * 3,
            height,
            format: turbojpeg::PixelFormat::RGB,
        })
        .expect("compress rgb")
}

fn synthetic_rgb_17x13() -> Vec<u8> {
    let (width, height) = (17usize, 13usize);
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            rgb.push(((x * 13 + y * 7) % 256) as u8);
            rgb.push(((x * 5 + y * 17 + 40) % 256) as u8);
            rgb.push(((x * 11 + y * 3 + 90) % 256) as u8);
        }
    }
    rgb
}

#[test]
fn synthetic_rgb_roundtrip_decodes_to_q16_srgb() {
    let rgb = synthetic_rgb_17x13();
    let jpeg = encode_rgb_jpeg(&rgb, 17, 13, 90);
    assert_eq!(detect_format(&jpeg, None), Some("JPEG"));
    let img = decode_first(&jpeg, &DecodeOptions::default());
    assert_eq!((img.width(), img.height()), (17, 13));
    assert_eq!(img.colorspace(), Colorspace::SRGB);
    assert_eq!(img.alpha_trait(), AlphaTrait::None);
    assert_eq!(img.format(), SampleFormat::U16);
    assert_eq!(img.depth(), Depth::BITS_8);
    assert_eq!(img.channels(), 3);
    assert_eq!(img.header().magick.as_deref(), Some("JPEG"));
    assert_u16_samples_are_scaled_u8(&img);
}

#[test]
fn grayscale_jpeg_decodes_to_gray_q16() {
    let (width, height) = (17usize, 13usize);
    let gray: Vec<u8> = (0..width * height)
        .map(|i| ((i * 37 + 11) % 256) as u8)
        .collect();
    let mut compressor = turbojpeg::Compressor::new().expect("compressor");
    compressor.set_quality(90).unwrap();
    compressor.set_subsamp(turbojpeg::Subsamp::Gray).unwrap();
    let jpeg = compressor
        .compress_to_vec(turbojpeg::Image {
            pixels: &gray,
            width,
            pitch: width,
            height,
            format: turbojpeg::PixelFormat::GRAY,
        })
        .expect("compress gray");
    let img = decode_first(&jpeg, &DecodeOptions::default());
    assert_eq!((img.width(), img.height()), (17, 13));
    assert_eq!(img.colorspace(), Colorspace::Gray);
    assert_eq!(img.alpha_trait(), AlphaTrait::None);
    assert_eq!(img.format(), SampleFormat::U16);
    assert_eq!(img.depth(), Depth::BITS_8);
    assert_eq!(img.channels(), 1);
    assert_eq!(img.header().magick.as_deref(), Some("JPEG"));
}

#[test]
fn parity_jpeg_q95_matches_recorded_ppm_q16() {
    let jpeg = fixture("corpus/synthetic/jpeg-q95@q16/image.jpg");
    let img = decode_first(&jpeg, &DecodeOptions::default());
    assert_eq!(img.header().magick.as_deref(), Some("JPEG"));
    assert_eq!(img.colorspace(), Colorspace::SRGB);
    assert_eq!(img.alpha_trait(), AlphaTrait::None);
    assert_eq!(img.format(), SampleFormat::U16);
    assert_eq!(img.depth(), Depth::BITS_8);
    assert_eq!(img.channels(), 3);
    assert_eq!((img.width(), img.height()), (17, 13));
    assert_u16_samples_are_scaled_u8(&img);

    let reference = fixture("suites/jpeg-basic/recorded/jpeg-q95-to-ppm@q16/out.ppm");
    let (width, height, rgb) = parse_ppm_p6(&reference);
    assert_eq!((width, height), (17, 13));
    let actual = decoded_u8(&img);
    assert_eq!(actual.len(), 663);
    let differing = actual
        .iter()
        .zip(rgb.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing, 0,
        "jpeg-q95-to-ppm@q16: expected 0 differing samples, got {differing}"
    );
    assert_eq!(actual, rgb);
}

#[test]
fn parity_jpeg_progressive_matches_recorded_png_q16() {
    let jpeg = fixture("corpus/synthetic/jpeg-progressive@q16/image.jpg");
    let img = decode_first(&jpeg, &DecodeOptions::default());
    assert_eq!(img.header().magick.as_deref(), Some("JPEG"));
    assert_eq!(img.colorspace(), Colorspace::SRGB);
    assert_eq!(img.alpha_trait(), AlphaTrait::None);
    assert_eq!(img.format(), SampleFormat::U16);
    assert_eq!(img.depth(), Depth::BITS_8);
    assert_eq!(img.channels(), 3);
    assert_eq!((img.width(), img.height()), (17, 13));
    assert_u16_samples_are_scaled_u8(&img);

    let reference = fixture("suites/jpeg-basic/recorded/jpeg-progressive-to-png@q16/out.png");
    let (width, height, rgb) = decode_reference_png_rgb8(&reference);
    assert_eq!((width, height), (17, 13));
    let actual = decoded_u8(&img);
    assert_eq!(actual.len(), 663);
    let differing = actual
        .iter()
        .zip(rgb.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing, 0,
        "jpeg-progressive-to-png@q16: expected 0 differing samples, got {differing}"
    );
    assert_eq!(actual, rgb);
}

#[test]
fn jpeg_420_decodes_and_reports_4_2_0_subsamp() {
    let jpeg = fixture("corpus/synthetic/jpeg-420@q16/image.jpg");
    let header = turbojpeg::read_header(&jpeg).expect("header");
    assert_eq!((header.width, header.height), (17, 13));
    assert_eq!(header.subsamp, turbojpeg::Subsamp::Sub2x2);
    assert_eq!(header.colorspace, turbojpeg::Colorspace::YCbCr);
    assert!(!header.is_progressive);

    let img = decode_first(&jpeg, &DecodeOptions::default());
    assert_eq!((img.width(), img.height()), (17, 13));
    assert_eq!(img.colorspace(), Colorspace::SRGB);
    assert_eq!(img.alpha_trait(), AlphaTrait::None);
    assert_eq!(img.format(), SampleFormat::U16);
    assert_eq!(img.depth(), Depth::BITS_8);
    assert_eq!(img.channels(), 3);
    assert_eq!(img.header().magick.as_deref(), Some("JPEG"));
    assert_u16_samples_are_scaled_u8(&img);
    assert_eq!(decoded_u8(&img).len(), 663);
    // No direct recorded PPM exists for jpeg-420@q16 (plan T7 minimum: decode
    // succeeds + 4:2:0 header). Could add the direct PPM parity path once such
    // a recording exists; deterministic output is asserted by decoding twice.
    let again = decode_first(&jpeg, &DecodeOptions::default());
    assert_eq!(decoded_u8(&img), decoded_u8(&again));
}

#[test]
fn cmyk_tj_to_srgb_plan_vectors_and_rounding() {
    // TurboJPEG convention: 255 = no ink (white).
    assert_eq!(cmyk_tj_to_srgb(255, 255, 255, 255), [255, 255, 255]);
    assert_eq!(cmyk_tj_to_srgb(0, 0, 0, 0), [0, 0, 0]);
    // round(1 * 128 / 255) = 1; floor(128 / 255) = 0.
    assert_eq!(cmyk_tj_to_srgb(1, 1, 1, 128), [1, 1, 1]);
    // R <- C, G <- M, B <- Y.
    assert_eq!(cmyk_tj_to_srgb(0, 255, 255, 255), [0, 255, 255]);
}

#[test]
fn ycck_jpeg_decodes_to_cmyk_with_im_channel_inversion() {
    let (width, height) = (17usize, 13usize);
    let mut cmyk = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            cmyk.push(((x * 9 + y * 5) % 256) as u8);
            cmyk.push(((x * 3 + y * 11 + 30) % 256) as u8);
            cmyk.push(((x * 7 + y * 13 + 60) % 256) as u8);
            cmyk.push(((x * 5 + y * 7) % 256) as u8);
        }
    }
    let mut compressor = turbojpeg::Compressor::new().expect("compressor");
    compressor.set_quality(95).unwrap();
    let jpeg = compressor
        .compress_to_vec(turbojpeg::Image {
            pixels: &cmyk,
            width,
            pitch: width * 4,
            height,
            format: turbojpeg::PixelFormat::CMYK,
        })
        .expect("compress cmyk (YCCK)");

    let header = turbojpeg::read_header(&jpeg).expect("header");
    assert!(matches!(
        header.colorspace,
        turbojpeg::Colorspace::YCCK | turbojpeg::Colorspace::CMYK
    ));

    // Reference TurboJPEG decode in its own CMYK convention.
    let reference =
        turbojpeg::decompress(&jpeg, turbojpeg::PixelFormat::CMYK).expect("tj cmyk decode");
    assert_eq!((reference.width, reference.height), (width, height));

    let img = decode_first(&jpeg, &DecodeOptions::default());
    assert_eq!(img.colorspace(), Colorspace::CMYK);
    assert_eq!(img.alpha_trait(), AlphaTrait::None);
    assert_eq!(img.format(), SampleFormat::U16);
    assert_eq!(img.depth(), Depth::BITS_8);
    assert_eq!(img.channels(), 4);
    assert_eq!(
        (img.width() as usize, img.height() as usize),
        (width, height)
    );
    assert_eq!(img.header().magick.as_deref(), Some("JPEG"));

    let mut row = vec![0u16; width * 4];
    for y in 0..height {
        img.read_row(y as u32, &mut RowMut::U16(&mut row)).unwrap();
        for i in 0..width * 4 {
            let tj_value = reference.pixels[y * reference.pitch + i];
            let expected = quantize::u8_to_u16(255 - tj_value);
            assert_eq!(
                row[i], expected,
                "CMYK inversion mismatch at row {y} sample {i}"
            );
        }
    }
}

#[test]
fn truncated_baseline_jpeg_is_rejected_strictly() {
    let jpeg = fixture("corpus/synthetic/jpeg-q95@q16/image.jpg");
    let truncated = &jpeg[..jpeg.len() / 2];
    let error = decode(truncated, None, &DecodeOptions::default()).unwrap_err();
    assert!(
        matches!(error, CoderError::Truncated { format: "JPEG" }),
        "expected Truncated, got {error:?}"
    );
}

#[test]
fn truncated_progressive_jpeg_is_rejected_strictly() {
    let jpeg = fixture("corpus/synthetic/jpeg-progressive@q16/image.jpg");
    for percent in [50usize, 90usize] {
        let truncated = &jpeg[..jpeg.len() * percent / 100];
        let error = decode(truncated, None, &DecodeOptions::default()).unwrap_err();
        assert!(
            matches!(error, CoderError::Truncated { format: "JPEG" }),
            "cut at {percent}%: expected Truncated, got {error:?}"
        );
    }
}

#[test]
fn random_bytes_with_jpeg_magic_are_rejected() {
    let mut data = vec![0xFF, 0xD8, 0xFF, 0xE0];
    data.extend((0..64u32).map(|i| ((i * 37) % 251) as u8));
    let error = decode(&data, None, &DecodeOptions::default()).unwrap_err();
    assert!(
        matches!(
            error,
            CoderError::InvalidData { format: "JPEG", .. }
                | CoderError::Truncated { format: "JPEG" }
        ),
        "got {error:?}"
    );
}

#[test]
fn jpeg_dimension_limit_is_checked_before_allocation() {
    let jpeg = fixture("corpus/synthetic/jpeg-q95@q16/image.jpg");
    let opts = DecodeOptions {
        limits: Limits::with_dimensions(8, 8),
        ..DecodeOptions::default()
    };
    let error = decode(&jpeg, None, &opts).unwrap_err();
    assert!(
        matches!(
            error,
            CoderError::Limit(CoreError::DimensionLimitExceeded {
                width: 17,
                height: 13,
                max_width: 8,
                max_height: 8,
            })
        ),
        "got {error:?}"
    );
}

#[test]
fn jpeg_memory_limit_is_checked_before_allocation() {
    let jpeg = fixture("corpus/synthetic/jpeg-q95@q16/image.jpg");
    let opts = DecodeOptions {
        limits: Limits::with_memory(32),
        ..DecodeOptions::default()
    };
    let error = decode(&jpeg, None, &opts).unwrap_err();
    assert!(
        matches!(
            error,
            CoderError::Limit(CoreError::AllocationLimitExceeded {
                required_bytes: 663,
                limit_bytes: 32,
            })
        ),
        "got {error:?}"
    );
}

#[test]
fn malformed_jpeg_sweep_never_panics() {
    let mut state: u64 = 0x1234_5678_9abc_def0;
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as u8
    };
    for case in 0..100u32 {
        let len = (next() as usize) % 400;
        let mut buf = vec![0xFF, 0xD8, 0xFF];
        for _ in 0..len {
            buf.push(next());
        }
        let result = decode(&buf, Some("jpg"), &DecodeOptions::default());
        assert!(
            result.is_err(),
            "malformed case {case} decoded successfully"
        );
    }
}

#[test]
fn detect_format_magic_wins_over_hint() {
    assert_eq!(detect_format(&[0xFF, 0xD8, 0xFF, 0xE0], None), Some("JPEG"));
    assert_eq!(detect_format(b"P6\n1 1\n255\n\0\0\0", None), Some("PPM"));
    assert_eq!(
        detect_format(b"\x89PNG\r\n\x1a\n\x00\x00", None),
        Some("PNG")
    );
    assert_eq!(
        detect_format(b"\x89PNG\r\n\x1a\n\x00\x00", Some("jpg")),
        Some("PNG")
    );
    assert_eq!(detect_format(b"nope", Some(".JPG")), Some("JPEG"));
    assert_eq!(detect_format(b"nope", Some("jpeg")), Some("JPEG"));
    assert_eq!(detect_format(b"nope", Some("photo.jpg")), Some("JPEG"));
    assert_eq!(detect_format(b"nope", Some("bin")), None);
    assert_eq!(detect_format(b"nope", None), None);
}

#[test]
fn unknown_format_and_unsupported_dispatch_errors() {
    let error = decode(b"not-an-image", None, &DecodeOptions::default()).unwrap_err();
    assert!(matches!(error, CoderError::UnknownFormat { hint: None }));
    let error = decode(b"not-an-image", Some("bin"), &DecodeOptions::default()).unwrap_err();
    assert!(matches!(
        error,
        CoderError::UnknownFormat { hint: Some(ref hint) } if hint == "bin"
    ));
    // PNG dispatch is wired (Task 5 merged): magic-only PNG is truncated data.
    let error = decode(b"\x89PNG\r\n\x1a\n", None, &DecodeOptions::default()).unwrap_err();
    assert!(matches!(
        error,
        CoderError::Truncated { format: "PNG" } | CoderError::InvalidData { format: "PNG", .. }
    ));
}
