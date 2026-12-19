//! Criterion benchmarks for product PNG/JPEG decode and encode (Task 15).
//!
//! Inputs are deterministic synthetic RGB images (LCG) at 1920x1080 and
//! 4000x4000. Encoded inputs are produced once before timing using our own
//! codecs: PNG via `encode_png` (default options) and JPEG via `encode_jpeg`
//! at quality 90. Outputs are fed through `black_box`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use magick_coders::{
    decode, encode_jpeg as coder_encode_jpeg, encode_png as coder_encode_png, DecodeOptions,
    EncodeOptions,
};
use magick_core::{AlphaTrait, Colorspace, Depth, Geometry, Image, Limits, RowRef, SampleFormat};

const SIZES: [(u32, u32); 2] = [(1920, 1080), (4000, 4000)];

fn next_lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state
}

/// Deterministic RGB U8 image filled with a 64-bit LCG byte stream.
fn lcg_rgb_u8(width: u32, height: u32, seed: u64) -> Image {
    let mut image = Image::new(
        Geometry { width, height },
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
        &Limits::default(),
    )
    .expect("synthetic RGB image within limits");
    let row_len = width as usize * 3;
    let mut row = vec![0u8; row_len];
    let mut state = seed;
    for y in 0..height {
        for byte in &mut row {
            *byte = (next_lcg(&mut state) >> 33) as u8;
        }
        image.write_row(y, RowRef::U8(&row)).expect("row write");
    }
    image
}

fn label(width: u32, height: u32) -> String {
    format!("{width}x{height}_rgb_u8")
}

fn decode_png(c: &mut Criterion) {
    let mut group = c.benchmark_group("decode_png");
    for (width, height) in SIZES {
        let image = lcg_rgb_u8(width, height, 0x5eed_0001);
        let bytes = coder_encode_png(&image, &EncodeOptions::default()).expect("encode png input");
        drop(image);
        group.bench_with_input(
            BenchmarkId::from_parameter(label(width, height)),
            &bytes,
            |b, bytes| {
                b.iter(|| {
                    let decoded = decode(black_box(bytes), Some("png"), &DecodeOptions::default())
                        .expect("decode png");
                    black_box(decoded);
                });
            },
        );
    }
    group.finish();
}

fn encode_png(c: &mut Criterion) {
    let mut group = c.benchmark_group("encode_png");
    for (width, height) in SIZES {
        let image = lcg_rgb_u8(width, height, 0x5eed_0002);
        group.bench_with_input(
            BenchmarkId::from_parameter(label(width, height)),
            &image,
            |b, image| {
                let opts = EncodeOptions::default();
                b.iter(|| {
                    let encoded = coder_encode_png(black_box(image), &opts).expect("encode png");
                    black_box(encoded);
                });
            },
        );
    }
    group.finish();
}

fn decode_jpeg(c: &mut Criterion) {
    let mut group = c.benchmark_group("decode_jpeg");
    for (width, height) in SIZES {
        let image = lcg_rgb_u8(width, height, 0x5eed_0003);
        let opts = EncodeOptions {
            quality: Some(90),
            ..EncodeOptions::default()
        };
        let bytes = coder_encode_jpeg(&image, &opts).expect("encode jpeg input");
        drop(image);
        group.bench_with_input(
            BenchmarkId::from_parameter(label(width, height)),
            &bytes,
            |b, bytes| {
                b.iter(|| {
                    let decoded = decode(black_box(bytes), Some("jpeg"), &DecodeOptions::default())
                        .expect("decode jpeg");
                    black_box(decoded);
                });
            },
        );
    }
    group.finish();
}

fn encode_jpeg(c: &mut Criterion) {
    let mut group = c.benchmark_group("encode_jpeg");
    for (width, height) in SIZES {
        let image = lcg_rgb_u8(width, height, 0x5eed_0004);
        group.bench_with_input(
            BenchmarkId::from_parameter(label(width, height)),
            &image,
            |b, image| {
                let opts = EncodeOptions::default();
                b.iter(|| {
                    let encoded = coder_encode_jpeg(black_box(image), &opts).expect("encode jpeg");
                    black_box(encoded);
                });
            },
        );
    }
    group.finish();
}

criterion_group!(
    decode_encode,
    decode_png,
    encode_png,
    decode_jpeg,
    encode_jpeg
);
criterion_main!(decode_encode);
