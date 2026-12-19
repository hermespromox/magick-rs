//! Criterion benchmarks for the canonical raster comparator on 1920x1080 rasters.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use magick_harness::case::ComparisonMode;
use magick_harness::compare::compare_rasters;
use magick_harness::raster::{Colorspace, Raster, SampleStorage};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;

fn lcg_u32(len: usize, seed: u64, modulus: u32) -> Vec<u32> {
    let mut state = seed;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        out.push(((state >> 33) as u32) % modulus);
    }
    out
}

/// 1920x1080 RGB U8 pair where roughly one sample in 4096 differs by one level.
fn rgb_u8_pair() -> (Raster, Raster) {
    let samples = (WIDTH as usize) * (HEIGHT as usize) * 3;
    let base: Vec<u8> = lcg_u32(samples, 0x5eed_1234, 256)
        .into_iter()
        .map(|value| value as u8)
        .collect();
    let mut perturbed = base.clone();
    let mut index = 0usize;
    while index < perturbed.len() {
        perturbed[index] = perturbed[index].wrapping_add(1);
        index += 4096;
    }
    let expected = Raster {
        width: WIDTH,
        height: HEIGHT,
        colorspace: Colorspace::RGB,
        storage: SampleStorage::U8(base),
    };
    let actual = Raster {
        width: WIDTH,
        height: HEIGHT,
        colorspace: Colorspace::RGB,
        storage: SampleStorage::U8(perturbed),
    };
    (expected, actual)
}

/// 1920x1080 Gray F32 pair containing NaN, +/-Inf and HDRI out-of-range values.
/// Finite perturbations stay within the benchmark's tolerance (0.01).
fn gray_f32_pair() -> (Raster, Raster) {
    let samples = (WIDTH as usize) * (HEIGHT as usize);
    let mut expected: Vec<f32> = lcg_u32(samples, 0xf32_0000, 65_536)
        .into_iter()
        .map(|value| value as f32 / 65_536.0)
        .collect();
    let mut index = 0usize;
    let mut phase = 0u8;
    while index < expected.len() {
        match phase {
            0 => expected[index] = f32::NAN,
            1 => expected[index] = f32::INFINITY,
            2 => expected[index] = f32::NEG_INFINITY,
            _ => expected[index] = 12.5,
        }
        phase = (phase + 1) % 4;
        index += 7919;
    }
    let mut actual = expected.clone();
    let mut index = 0usize;
    while index < actual.len() {
        if actual[index].is_finite() && (0.0..=1.0).contains(&actual[index]) {
            actual[index] = (actual[index] + 0.001).min(1.0);
        }
        index += 7919;
    }
    let expected = Raster {
        width: WIDTH,
        height: HEIGHT,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(expected),
    };
    let actual = Raster {
        width: WIDTH,
        height: HEIGHT,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(actual),
    };
    (expected, actual)
}

fn compare_rasters_exact_u8(c: &mut Criterion) {
    let (expected, actual) = rgb_u8_pair();
    let mode = ComparisonMode::PixelsExact;
    c.bench_function("compare_rasters_exact_u8/1920x1080_rgb", |b| {
        b.iter(|| {
            black_box(compare_rasters(
                black_box(&expected),
                black_box(&actual),
                black_box(&mode),
            ))
        });
    });
}

fn compare_rasters_tol_f32(c: &mut Criterion) {
    let (expected, actual) = gray_f32_pair();
    let mode = ComparisonMode::PixelsTol {
        max_abs_diff: 0.01,
        allow_out_of_range: true,
    };
    c.bench_function("compare_rasters_tol_f32/1920x1080_gray", |b| {
        b.iter(|| {
            black_box(compare_rasters(
                black_box(&expected),
                black_box(&actual),
                black_box(&mode),
            ))
        });
    });
}

criterion_group!(benches, compare_rasters_exact_u8, compare_rasters_tol_f32);
criterion_main!(benches);
