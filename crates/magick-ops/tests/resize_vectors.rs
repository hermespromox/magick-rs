//! ImageMagick parity vector tests for `magick_ops::resize` (Task 9).
//!
//! Vectors are read-only recorded fixtures (ruling F: 0 differing samples, no
//! tolerance, no per-case override). Inputs and outputs are decoded through
//! `magick_coders::decode` (PNG / libjpeg-turbo JPEG), matching the Q16
//! pipeline.

use std::path::PathBuf;

use magick_coders::{decode, encode_png, DecodeOptions, EncodeOptions};
use magick_core::{AlphaTrait, Colorspace, Depth, SampleFormat};

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

/// Rounds an image through our PNG encoder + decoder, reproducing the
/// pipeline's 8-bit output conversion (`ScaleQuantumToChar`) before the
/// harness compares decoded pixels.
fn encode_decode_roundtrip(image: &magick_core::Image) -> magick_core::Image {
    let bytes = encode_png(image, &EncodeOptions::default()).expect("encode png");
    let sequence = decode(&bytes, Some("out.png"), &DecodeOptions::default()).expect("decode png");
    sequence.frames()[0].clone()
}

fn decode_single(path: &str) -> magick_core::Image {
    let bytes = std::fs::read(repo_path(path)).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let sequence = decode(&bytes, Some(path), &DecodeOptions::default())
        .unwrap_or_else(|e| panic!("decode {path}: {e:?}"));
    sequence.frames()[0].clone()
}

/// Compares every sample of two same-shape U16 images and returns
/// `(differing_samples, max_abs_diff)`.
fn diff_samples(actual: &magick_core::Image, expected: &magick_core::Image) -> (usize, u32) {
    assert_eq!(actual.width(), expected.width(), "width");
    assert_eq!(actual.height(), expected.height(), "height");
    assert_eq!(actual.channels(), expected.channels(), "channels");
    assert_eq!(actual.colorspace(), expected.colorspace(), "colorspace");
    assert_eq!(actual.alpha_trait(), expected.alpha_trait(), "alpha trait");
    assert_eq!(actual.format(), expected.format(), "sample format");
    assert_eq!(actual.depth(), expected.depth(), "depth");

    let width = actual.width() as usize;
    let channels = actual.channels();
    let mut actual_row = vec![0u16; width * channels];
    let mut expected_row = vec![0u16; width * channels];
    let mut diffs = 0usize;
    let mut max_diff = 0u32;
    for y in 0..actual.height() {
        actual
            .read_row(y, &mut magick_core::RowMut::U16(&mut actual_row))
            .unwrap();
        expected
            .read_row(y, &mut magick_core::RowMut::U16(&mut expected_row))
            .unwrap();
        for (x, (a, e)) in actual_row.iter().zip(expected_row.iter()).enumerate() {
            if a != e {
                diffs += 1;
                let d = u32::from(*a).abs_diff(u32::from(*e));
                max_diff = max_diff.max(d);
                if diffs <= 5 {
                    eprintln!(
                        "diff at y={y} sample={x} (x={}, c={}) actual={a} expected={e}",
                        x / channels,
                        x % channels
                    );
                }
            }
        }
    }
    (diffs, max_diff)
}

#[test]
fn parity_png_rgba_resize50_q16_exact() {
    let input = decode_single("corpus/synthetic/png-rgba@q16/image.png");
    assert_eq!((input.width(), input.height()), (17, 13));
    assert_eq!(input.colorspace(), Colorspace::SRGB);
    assert_eq!(input.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(input.format(), SampleFormat::U16);
    assert_eq!(input.depth(), Depth::BITS_8);

    let geometry = "50%".parse().unwrap();
    let out = magick_ops::resize(&input, geometry).unwrap();
    let expected = decode_single("suites/png-basic/recorded/png-rgba-resize50@q16/out.png");

    assert_eq!((out.width(), out.height()), (9, 7));
    assert_eq!(out.channels(), 4);
    assert_eq!(out.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(out.format(), SampleFormat::U16);

    let encoded = encode_decode_roundtrip(&out);
    let (diffs, max_diff) = diff_samples(&encoded, &expected);
    let total = 9 * 7 * 4;
    assert_eq!(total, 252);
    eprintln!("png-rgba-resize50@q16: {diffs}/{total} differing samples, max diff {max_diff}");
    assert_eq!(
        diffs, 0,
        "png-rgba-resize50@q16: {diffs}/{total} differing samples, max diff {max_diff}"
    );
}

#[test]
fn parity_jpeg_420_resize64_q16_exact() {
    let input = decode_single("corpus/synthetic/jpeg-420@q16/image.jpg");
    assert_eq!((input.width(), input.height()), (17, 13));
    assert_eq!(input.colorspace(), Colorspace::SRGB);
    assert_eq!(input.alpha_trait(), AlphaTrait::None);
    assert_eq!(input.format(), SampleFormat::U16);

    let geometry = "64x64".parse().unwrap();
    let out = magick_ops::resize(&input, geometry).unwrap();
    let expected = decode_single("suites/jpeg-basic/recorded/jpeg-420-resize64@q16/out.png");

    assert_eq!((out.width(), out.height()), (64, 49));
    assert_eq!(out.channels(), 3);
    assert_eq!(out.alpha_trait(), AlphaTrait::None);
    assert_eq!(out.format(), SampleFormat::U16);

    let encoded = encode_decode_roundtrip(&out);
    let (diffs, max_diff) = diff_samples(&encoded, &expected);
    let total = 64 * 49 * 3;
    assert_eq!(total, 9408);
    eprintln!("jpeg-420-resize64@q16: {diffs}/{total} differing samples, max diff {max_diff}");
    assert_eq!(
        diffs, 0,
        "jpeg-420-resize64@q16: {diffs}/{total} differing samples, max diff {max_diff}"
    );
}
