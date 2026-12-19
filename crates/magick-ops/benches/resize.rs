//! Criterion benchmarks for product operations: IM-exact 50% resize and
//! `-colorspace Gray` (Task 15).
//!
//! `resize_im_50pct` uses RGBA U16 inputs, where the IM filter selection picks
//! Mitchell (alpha present). `resize_im_50pct_rgb` uses RGB U16 inputs, where
//! IM picks Lanczos for downscaling. The name reflects the selection rule, not
//! a hardcoded kernel. Inputs are deterministic LCG patterns; one size is
//! alive at a time (4000x4000 RGBA U16 = 128 MB).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use magick_core::{
    AlphaTrait, Colorspace, Depth, Geometry, Image, Limits, ResizeGeometry, RowRef, SampleFormat,
};
use magick_ops::{colorspace, resize};

const SIZES: [(u32, u32); 2] = [(1920, 1080), (4000, 4000)];

fn next_lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state
}

/// Deterministic U16 RGB/RGBA image filled with a 64-bit LCG stream.
fn lcg_u16_image(width: u32, height: u32, alpha: AlphaTrait, seed: u64) -> Image {
    let channels = if alpha == AlphaTrait::None { 3 } else { 4 };
    let mut image = Image::new(
        Geometry { width, height },
        Colorspace::SRGB,
        alpha,
        SampleFormat::U16,
        Depth::BITS_16,
        &Limits::default(),
    )
    .expect("synthetic image within limits");
    let row_len = width as usize * channels;
    let mut row = vec![0u16; row_len];
    let mut state = seed;
    for y in 0..height {
        for sample in &mut row {
            *sample = (next_lcg(&mut state) >> 48) as u16;
        }
        image.write_row(y, RowRef::U16(&row)).expect("row write");
    }
    image
}

fn label(width: u32, height: u32, channels: &str) -> String {
    format!("{width}x{height}_{channels}_u16")
}

fn resize_im_50pct(c: &mut Criterion) {
    let mut group = c.benchmark_group("resize_im_50pct");
    let geometry: ResizeGeometry = "50%".parse().expect("50% geometry");
    for (width, height) in SIZES {
        let image = lcg_u16_image(width, height, AlphaTrait::Straight, 0x5eed_0010);
        group.bench_with_input(
            BenchmarkId::from_parameter(label(width, height, "rgba")),
            &image,
            |b, image| {
                b.iter(|| {
                    let out = resize(black_box(image), geometry).expect("resize rgba");
                    black_box(out);
                });
            },
        );
    }
    group.finish();
}

fn resize_im_50pct_rgb(c: &mut Criterion) {
    let mut group = c.benchmark_group("resize_im_50pct_rgb");
    let geometry: ResizeGeometry = "50%".parse().expect("50% geometry");
    for (width, height) in SIZES {
        let image = lcg_u16_image(width, height, AlphaTrait::None, 0x5eed_0011);
        group.bench_with_input(
            BenchmarkId::from_parameter(label(width, height, "rgb")),
            &image,
            |b, image| {
                b.iter(|| {
                    let out = resize(black_box(image), geometry).expect("resize rgb");
                    black_box(out);
                });
            },
        );
    }
    group.finish();
}

fn colorspace_gray(c: &mut Criterion) {
    let mut group = c.benchmark_group("colorspace_gray");
    let (width, height) = (1920u32, 1080u32);
    let image = lcg_u16_image(width, height, AlphaTrait::None, 0x5eed_0012);
    group.bench_with_input(
        BenchmarkId::from_parameter(label(width, height, "rgb")),
        &image,
        |b, image| {
            b.iter(|| {
                let out = colorspace(black_box(image), Colorspace::Gray).expect("colorspace gray");
                black_box(out);
            });
        },
    );
    group.finish();
}

criterion_group!(
    resize_benches,
    resize_im_50pct,
    resize_im_50pct_rgb,
    colorspace_gray
);
criterion_main!(resize_benches);
