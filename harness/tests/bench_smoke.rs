//! Cheap CI smoke test for the code exercised by the criterion benchmarks.

use std::io::Write;

use magick_harness::case::ComparisonMode;
use magick_harness::compare::compare_rasters;
use magick_harness::corpus::sha256_file;
use magick_harness::raster::{Colorspace, Raster, SampleStorage};
use sha2::{Digest, Sha256};

const SIZE: u32 = 64;

fn rgb_u8_rasters() -> (Raster, Raster) {
    let samples = (SIZE as usize) * (SIZE as usize) * 3;
    let base: Vec<u8> = (0..samples).map(|i| (i % 251) as u8).collect();
    let mut perturbed = base.clone();
    perturbed[0] = perturbed[0].wrapping_add(1);
    let expected = Raster {
        width: SIZE,
        height: SIZE,
        colorspace: Colorspace::RGB,
        storage: SampleStorage::U8(base),
    };
    let actual = Raster {
        width: SIZE,
        height: SIZE,
        colorspace: Colorspace::RGB,
        storage: SampleStorage::U8(perturbed),
    };
    (expected, actual)
}

fn gray_f32_rasters() -> (Raster, Raster) {
    let samples = (SIZE as usize) * (SIZE as usize);
    let mut base: Vec<f32> = (0..samples).map(|i| (i % 1000) as f32 / 1000.0).collect();
    base[0] = f32::NAN;
    base[1] = f32::INFINITY;
    base[2] = f32::NEG_INFINITY;
    base[3] = 12.5;
    let mut perturbed = base.clone();
    for (index, value) in perturbed.iter_mut().enumerate() {
        if index > 3 && index % 2 == 0 {
            *value = (*value + 0.001).min(1.0);
        }
    }
    let expected = Raster {
        width: SIZE,
        height: SIZE,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(base),
    };
    let actual = Raster {
        width: SIZE,
        height: SIZE,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(perturbed),
    };
    (expected, actual)
}

#[test]
fn exact_u8_64x64_passes_identical_and_reports_perturbation() {
    let (expected, perturbed) = rgb_u8_rasters();
    let mode = ComparisonMode::PixelsExact;
    assert!(compare_rasters(&expected, &expected, &mode).is_empty());
    let divergences = compare_rasters(&expected, &perturbed, &mode);
    assert_eq!(divergences.len(), 1);
    assert!(divergences[0].contains("pixel mismatch (exact)"));
}

#[test]
fn tol_f32_64x64_handles_nan_inf_out_of_range_and_tolerance() {
    let (expected, actual) = gray_f32_rasters();
    let mode = ComparisonMode::PixelsTol {
        max_abs_diff: 0.01,
        allow_out_of_range: true,
    };
    assert!(compare_rasters(&expected, &actual, &mode).is_empty());
    assert!(compare_rasters(&expected, &expected, &mode).is_empty());

    // NaN only compares equal to NaN at the same position.
    let mut nan_changed = expected.clone();
    if let SampleStorage::F32(samples) = &mut nan_changed.storage {
        samples[0] = 0.5;
    }
    assert!(!compare_rasters(&expected, &nan_changed, &mode).is_empty());

    // Infinities compare equal only with the same sign.
    let mut inf_changed = expected.clone();
    if let SampleStorage::F32(samples) = &mut inf_changed.storage {
        samples[1] = f32::NEG_INFINITY;
    }
    assert!(!compare_rasters(&expected, &inf_changed, &mode).is_empty());

    // Finite differences above the tolerance are reported.
    let mut out_of_tolerance = expected.clone();
    if let SampleStorage::F32(samples) = &mut out_of_tolerance.storage {
        samples[4] = (samples[4] + 0.5).min(1.0);
    }
    assert!(!compare_rasters(&expected, &out_of_tolerance, &mode).is_empty());
}

#[test]
fn invalid_tolerance_is_reported_without_panicking() {
    let (expected, actual) = rgb_u8_rasters();
    for max_abs_diff in [f64::NAN, -1.0, f64::INFINITY] {
        let mode = ComparisonMode::PixelsTol {
            max_abs_diff,
            allow_out_of_range: false,
        };
        let divergences = compare_rasters(&expected, &actual, &mode);
        assert_eq!(divergences.len(), 1);
        assert!(divergences[0].contains("invalid comparison tolerance"));
    }
}

#[test]
fn sha256_file_64k_matches_sha2_reference() {
    let mut file = tempfile::NamedTempFile::new().expect("create temp file");
    let bytes: Vec<u8> = (0..65_536u32).map(|i| (i % 251) as u8).collect();
    file.write_all(&bytes).expect("write fixture");
    file.flush().expect("flush fixture");

    let digest = Sha256::digest(&bytes);
    let mut expected = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(expected, "{byte:02x}");
    }
    assert_eq!(expected.len(), 64);
    assert_eq!(sha256_file(file.path()), expected);
}
