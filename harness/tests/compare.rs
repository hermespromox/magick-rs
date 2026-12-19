use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;

use magick_harness::case::*;
use magick_harness::compare::*;
use magick_harness::engine::EngineOutput;
use magick_harness::raster::*;
use sha2::{Digest, Sha256};

fn raster_rgb_u8(px: &[u8]) -> Raster {
    Raster {
        width: 2,
        height: 1,
        colorspace: Colorspace::RGB,
        storage: SampleStorage::U8(px.to_vec()),
    }
}

#[test]
fn process_compare_masks_only_whitelisted_noise() {
    let exp = RecordedOutput {
        stdout: b"ok".to_vec(),
        stderr: vec![],
        exit_code: 0,
        files: vec![],
    };
    let act = EngineOutput {
        stdout: b"ok".to_vec(),
        stderr: vec![],
        exit_code: 0,
        files: BTreeMap::new(),
        temp_roots: vec![],
    };
    assert!(compare_process(&exp, &act).is_empty());
    let mut bad = act.clone();
    bad.exit_code = 1;
    assert_eq!(compare_process(&exp, &bad).len(), 1);
    let exp_e = RecordedOutput {
        stderr: b"error writing /work/out.png at 0.12s".to_vec(),
        ..exp
    };
    let act_e = EngineOutput {
        stderr: b"error writing /tmp/abc/out.png at 3.4s".to_vec(),
        ..act.clone()
    };
    assert!(compare_process(&exp_e, &act_e).is_empty());
    let unmasked = EngineOutput {
        stderr: b"error writing file".to_vec(),
        ..act
    };
    assert!(!compare_process(&exp_e, &unmasked).is_empty());
}

#[test]
fn process_compare_masks_version_line_only() {
    let exp = RecordedOutput {
        stdout: vec![],
        stderr: b"Version: ImageMagick 7.1.2-38 Q16 x86_64 2025-01-01".to_vec(),
        exit_code: 0,
        files: vec![],
    };
    let act = EngineOutput {
        stdout: vec![],
        stderr: b"Version: ImageMagick 7.2.0-1 Q8 arm64 2026-02-02".to_vec(),
        exit_code: 0,
        files: BTreeMap::new(),
        temp_roots: vec![],
    };
    assert!(compare_process(&exp, &act).is_empty());
    let mut other = act;
    other.stderr = b"Version: ImageMagick 7.2.0-1 Q8 arm64 2026-02-02\nwarning: real".to_vec();
    assert!(!compare_process(&exp, &other).is_empty());
}

#[test]
fn stdout_uses_same_whitelisted_masking_as_stderr() {
    let base = |stdout: &[u8]| RecordedOutput {
        stdout: stdout.to_vec(),
        exit_code: 0,
        ..empty_output()
    };
    let act = |stdout: &[u8]| EngineOutput {
        stdout: stdout.to_vec(),
        exit_code: 0,
        files: BTreeMap::new(),
        stderr: vec![],
        temp_roots: vec![],
    };

    let expected_help =
        b"Version: ImageMagick 7.1.2-38 Q16 x86_64 2de4aad3f:20261213 https://imagemagick.org
Copyright: (C) 1999 ImageMagick Studio LLC
License: https://imagemagick.org/license/
Features: Cipher DPC 
Delegates (built-in): freetype jpeg png
Compiler: gcc (13.3)
Usage: magick tool [ {option} | {image} ... ] {output_image}
  -resize geometry    resize the image
trace /work/in/image.png at 0.12s
";
    let rebuilt_help = b"Version: ImageMagick 7.2.0-1 Q8 arm64 2026-02-02 https://imagemagick.org
Copyright: (C) 2026 ImageMagick Studio LLC
License: https://imagemagick.org/license/
Features: Cipher DPC HDRI 
Delegates (built-in): freetype lcms tiff
Compiler: clang (18.1)
Usage: magick tool [ {option} | {image} ... ] {output_image}
  -resize geometry    resize the image
trace /tmp/abc/out/image.png at 3.4s
";
    assert!(compare_process(&base(expected_help), &act(rebuilt_help)).is_empty());

    // A real content line differing in the help text still diverges.
    let changed = String::from_utf8(rebuilt_help.to_vec())
        .unwrap()
        .replace("resize the image", "crop the image");
    let diffs = compare_process(&base(expected_help), &act(changed.as_bytes()));
    assert_eq!(diffs.len(), 1);
    assert!(diffs[0].contains("stdout differs after masking"));

    // Identical stdout passes; stdout non-UTF-8 stays byte-safe.
    assert!(compare_process(&base(expected_help), &act(expected_help)).is_empty());
    let bad = compare_process(&base(&[b'a', 0xFF]), &act(&[b'a', 0xFE]));
    assert_eq!(bad.len(), 1);
    assert!(bad[0].contains("stdout differs after masking"));
}

#[test]
fn extra_and_missing_files_diverge() {
    let exp = vec![RecordedFile {
        name: "out.png".into(),
        sha256: "x".into(),
        bytes_path: "out.png".into(),
        comparison: ComparisonMode::PixelsExact,
    }];
    let mut actual = BTreeMap::new();
    actual.insert("out.png".to_string(), vec![1]);
    assert!(compare_file_sets(&exp, &actual).is_empty());
    actual.insert("extra.png".to_string(), vec![2]);
    assert!(!compare_file_sets(&exp, &actual).is_empty());
    actual.remove("out.png");
    assert!(!compare_file_sets(&exp, &actual).is_empty());
}

#[test]
fn raster_exact_and_tolerance() {
    let a = raster_rgb_u8(&[10, 20, 30, 40, 50, 60]);
    let b = raster_rgb_u8(&[10, 20, 30, 40, 50, 61]);
    assert!(compare_rasters(&a, &a, &ComparisonMode::PixelsExact).is_empty());
    assert!(!compare_rasters(&a, &b, &ComparisonMode::PixelsExact).is_empty());
    assert!(compare_rasters(
        &a,
        &b,
        &ComparisonMode::PixelsTol {
            max_abs_diff: 1.0,
            allow_out_of_range: false
        }
    )
    .is_empty());
    let wrong_shape = Raster {
        width: 1,
        height: 2,
        colorspace: Colorspace::RGB,
        storage: SampleStorage::U8(vec![0; 6]),
    };
    assert!(!compare_rasters(&a, &wrong_shape, &ComparisonMode::PixelsExact).is_empty());
}

#[test]
fn float_nan_inf_and_out_of_range() {
    let inf = f32::INFINITY;
    let a = Raster {
        width: 2,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![f32::NAN, 3.5]),
    };
    let same = a.clone();
    let diff = Raster {
        width: 2,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![1.0, 3.5]),
    };
    // Brief had `-2.0` here while asserting "out-of-range allowed, diff 0";
    // 3.5 vs -2.0 has abs diff 5.5, so the equal value `3.5` keeps the test
    // faithful to its stated intent (out-of-range tolerance, zero diff).
    let out = Raster {
        width: 2,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![f32::NAN, 3.5]),
    };
    let tol = ComparisonMode::PixelsTol {
        max_abs_diff: 0.0,
        allow_out_of_range: true,
    };
    assert!(compare_rasters(&a, &same, &tol).is_empty());
    assert!(!compare_rasters(&a, &diff, &tol).is_empty());
    assert!(compare_rasters(&a, &out, &tol).is_empty()); // out-of-range allowed, diff 0
    assert!(!compare_rasters(
        &a,
        &out,
        &ComparisonMode::PixelsTol {
            max_abs_diff: 0.0,
            allow_out_of_range: false
        }
    )
    .is_empty());
    let a_inf = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![inf]),
    };
    let neg_inf = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![-inf]),
    };
    assert!(!compare_rasters(&a_inf, &neg_inf, &tol).is_empty());
    assert!(compare_rasters(&a_inf, &a_inf, &tol).is_empty());
    // Out-of-range values are still compared over the full float range.
    let far = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![3.5]),
    };
    let far_other = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![-2.0]),
    };
    assert!(!compare_rasters(&far, &far_other, &tol).is_empty());
    assert!(compare_rasters(
        &far,
        &far_other,
        &ComparisonMode::PixelsTol {
            max_abs_diff: 5.5,
            allow_out_of_range: true,
        }
    )
    .is_empty());
}

#[test]
fn float_exact_bitwise_distinguishes_zero_sign_and_nan_payload() {
    let pos_zero = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![0.0]),
    };
    let neg_zero = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![-0.0]),
    };
    assert!(!compare_rasters(&pos_zero, &neg_zero, &ComparisonMode::PixelsExact).is_empty());
    let tol = ComparisonMode::PixelsTol {
        max_abs_diff: 0.0,
        allow_out_of_range: false,
    };
    assert!(compare_rasters(&pos_zero, &neg_zero, &tol).is_empty());
    let nan_a = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![f32::from_bits(0x7fc0_0001)]),
    };
    let nan_b = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![f32::from_bits(0x7fc0_0002)]),
    };
    assert!(!compare_rasters(&nan_a, &nan_b, &ComparisonMode::PixelsExact).is_empty());
    assert!(compare_rasters(&nan_a, &nan_b, &tol).is_empty());
}

#[test]
fn structured_ignores_listed_keys() {
    let a = r#"{"version":"7.1","geometry":"2x2","elapsed":"0.1"}"#;
    let b = r#"{"version":"7.1","geometry":"2x2","elapsed":"0.9"}"#;
    assert!(!compare_structured(a, b, &[]).is_empty());
    assert!(compare_structured(a, b, &["elapsed".into()]).is_empty());
}

#[test]
fn structured_reports_sorted_key_paths_and_nested_ignored_keys() {
    let a = r#"{"a":{"x":1,"elapsed":"0.1"},"b":[1,2],"missing":true}"#;
    let b = r#"{"a":{"x":2,"elapsed":"0.9"},"b":[1,2,3],"extra":true}"#;
    let diffs = compare_structured(a, b, &["elapsed".into()]);
    assert!(!diffs.is_empty());
    let mut sorted = diffs.clone();
    sorted.sort();
    assert_eq!(diffs, sorted);
    assert!(diffs.iter().any(|d| d.contains("a.x")));
    assert!(diffs.iter().any(|d| d.contains("b")));
    assert!(diffs.iter().any(|d| d.contains("missing")));
    assert!(!diffs.iter().any(|d| d.contains("elapsed")));
    assert!(!compare_structured("not json", "{}", &[]).is_empty());
}

#[test]
fn metadata_reports_missing_extra_and_differing_values() {
    let expected = BTreeMap::from([
        ("Geometry".to_string(), "2x2".to_string()),
        ("Colorspace".to_string(), "sRGB".to_string()),
        ("date:create".to_string(), "2026-01-01".to_string()),
    ]);
    let actual = BTreeMap::from([
        ("Geometry".to_string(), "2x2".to_string()),
        ("Colorspace".to_string(), "CMYK".to_string()),
        ("date:modify".to_string(), "2026-01-02".to_string()),
    ]);
    let diffs = compare_metadata(&expected, &actual, &[]);
    assert_eq!(diffs.len(), 3);
    assert!(diffs
        .iter()
        .any(|d| d.contains("missing metadata key: date:create")));
    assert!(diffs
        .iter()
        .any(|d| d.contains("extra metadata key: date:modify")));
    assert!(diffs.iter().any(|d| d.contains("Colorspace")));
    let ignored = compare_metadata(
        &expected,
        &actual,
        &[
            "date:create".to_string(),
            "date:modify".to_string(),
            "Colorspace".to_string(),
        ],
    );
    assert!(ignored.is_empty());
}

#[test]
fn default_mode_depends_on_config() {
    let case = |config: Config| Case {
        id: "c".into(),
        suite: "s".into(),
        config,
        command: None,
        inputs: vec![],
        operations: vec![],
        outputs: vec!["out.png".into()],
        expected_exit: 0,
        feature: None,
        variant: None,
    };
    assert_eq!(
        default_mode_for(&case(Config::Q8), "out.png"),
        ComparisonMode::PixelsExact
    );
    assert_eq!(
        default_mode_for(&case(Config::Q16), "out.png"),
        ComparisonMode::PixelsExact
    );
    assert_eq!(
        default_mode_for(&case(Config::Q16Hdri), "out.png"),
        ComparisonMode::PixelsTol {
            max_abs_diff: 0.0,
            allow_out_of_range: true,
        }
    );
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn png_bytes(pixel: [u8; 3]) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(2, 1, image::Rgb(pixel));
    let mut cursor = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .unwrap();
    cursor.into_inner()
}

fn empty_output() -> RecordedOutput {
    RecordedOutput {
        stdout: vec![],
        stderr: vec![],
        exit_code: 0,
        files: vec![],
    }
}

fn empty_engine_output() -> EngineOutput {
    EngineOutput {
        stdout: vec![],
        stderr: vec![],
        exit_code: 0,
        files: BTreeMap::new(),
        temp_roots: vec![],
    }
}

fn recorded_file(name: &str, bytes: &[u8], comparison: ComparisonMode) -> RecordedFile {
    RecordedFile {
        name: name.to_string(),
        sha256: sha256_hex(bytes),
        bytes_path: name.to_string(),
        comparison,
    }
}

#[test]
fn evaluate_passes_when_fixture_hash_and_raster_match() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = png_bytes([10, 20, 30]);
    fs::write(dir.path().join("out.png"), &bytes).unwrap();
    let recording = RecordedOutput {
        files: vec![recorded_file(
            "out.png",
            &bytes,
            ComparisonMode::PixelsExact,
        )],
        ..empty_output()
    };
    let actual = EngineOutput {
        files: BTreeMap::from([("out.png".to_string(), bytes)]),
        ..empty_engine_output()
    };
    assert_eq!(evaluate(&recording, dir.path(), &actual), Verdict::Pass);
    let mut different = actual;
    different
        .files
        .insert("out.png".to_string(), png_bytes([10, 20, 31]));
    assert!(matches!(
        evaluate(&recording, dir.path(), &different),
        Verdict::Divergence(_)
    ));
}

#[test]
fn evaluate_hash_mismatch_is_error_harness() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = png_bytes([10, 20, 30]);
    fs::write(dir.path().join("out.png"), b"tampered").unwrap();
    let recording = RecordedOutput {
        files: vec![recorded_file(
            "out.png",
            &bytes,
            ComparisonMode::PixelsExact,
        )],
        ..empty_output()
    };
    let actual = EngineOutput {
        files: BTreeMap::from([("out.png".to_string(), bytes)]),
        ..empty_engine_output()
    };
    assert_eq!(
        evaluate(&recording, dir.path(), &actual),
        Verdict::ErrorHarness("fixture hash mismatch: out.png".to_string())
    );
}

#[test]
fn evaluate_missing_and_extra_files_diverge() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = png_bytes([10, 20, 30]);
    fs::write(dir.path().join("out.png"), &bytes).unwrap();
    let recording = RecordedOutput {
        files: vec![recorded_file(
            "out.png",
            &bytes,
            ComparisonMode::PixelsExact,
        )],
        ..empty_output()
    };
    let missing = empty_engine_output();
    assert!(matches!(
        evaluate(&recording, dir.path(), &missing),
        Verdict::Divergence(detail) if detail.contains("missing output file: out.png")
    ));
    let extra = EngineOutput {
        files: BTreeMap::from([
            ("out.png".to_string(), bytes),
            ("extra.png".to_string(), vec![1, 2, 3]),
        ]),
        ..empty_engine_output()
    };
    assert!(matches!(
        evaluate(&recording, dir.path(), &extra),
        Verdict::Divergence(detail) if detail.contains("unexpected output file: extra.png")
    ));
}

#[test]
fn evaluate_json_uses_structured_comparison_and_ignore_keys() {
    let dir = tempfile::tempdir().unwrap();
    let expected = br#"{"version":"7.1","elapsed":"0.1"}"#;
    fs::write(dir.path().join("info.json"), expected.as_slice()).unwrap();
    let recording = RecordedOutput {
        files: vec![recorded_file(
            "info.json",
            expected,
            ComparisonMode::Structured {
                ignore_keys: vec!["elapsed".into()],
            },
        )],
        ..empty_output()
    };
    let actual = EngineOutput {
        files: BTreeMap::from([(
            "info.json".to_string(),
            br#"{"version":"7.1","elapsed":"0.9"}"#.to_vec(),
        )]),
        ..empty_engine_output()
    };
    assert_eq!(evaluate(&recording, dir.path(), &actual), Verdict::Pass);

    let strict = RecordedOutput {
        files: vec![recorded_file(
            "info.json",
            expected,
            ComparisonMode::Structured {
                ignore_keys: vec![],
            },
        )],
        ..empty_output()
    };
    assert!(matches!(
        evaluate(&strict, dir.path(), &actual),
        Verdict::Divergence(_)
    ));
}

#[test]
fn evaluate_undecodable_raster_is_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = b"not a png at all".to_vec();
    fs::write(dir.path().join("bad.png"), &bytes).unwrap();
    let recording = RecordedOutput {
        files: vec![recorded_file(
            "bad.png",
            &bytes,
            ComparisonMode::PixelsExact,
        )],
        ..empty_output()
    };
    let actual = EngineOutput {
        files: BTreeMap::from([("bad.png".to_string(), bytes)]),
        ..empty_engine_output()
    };
    assert!(matches!(
        evaluate(&recording, dir.path(), &actual),
        Verdict::Unsupported(_)
    ));
}

#[test]
fn evaluate_binary_fallback_compares_bytes_and_process_runs_first() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = b"\x00\x01\x02binary".to_vec();
    fs::write(dir.path().join("out.bin"), &bytes).unwrap();
    let recording = RecordedOutput {
        files: vec![recorded_file("out.bin", &bytes, ComparisonMode::Binary)],
        ..empty_output()
    };
    let actual = EngineOutput {
        files: BTreeMap::from([("out.bin".to_string(), bytes)]),
        ..empty_engine_output()
    };
    assert_eq!(evaluate(&recording, dir.path(), &actual), Verdict::Pass);
    let mut bad_stderr = actual.clone();
    bad_stderr.stderr = b"real warning".to_vec();
    assert!(matches!(
        evaluate(&recording, dir.path(), &bad_stderr),
        Verdict::Divergence(_)
    ));
}

#[test]
fn invalid_tolerance_is_rejected_not_passed() {
    let a = Raster {
        width: 2,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![0.0, 0.5]),
    };
    let b = Raster {
        width: 2,
        height: 1,
        colorspace: Colorspace::Gray,
        storage: SampleStorage::F32(vec![1.0, 0.5]),
    };
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
        let diffs = compare_rasters(
            &a,
            &b,
            &ComparisonMode::PixelsTol {
                max_abs_diff: bad,
                allow_out_of_range: true,
            },
        );
        assert!(
            diffs
                .iter()
                .any(|d| d.contains("invalid comparison tolerance")),
            "expected invalid tolerance rejection for {bad}, got {diffs:?}"
        );
    }
    // Even identical rasters must not pass with an invalid tolerance.
    assert!(!compare_rasters(
        &a,
        &a,
        &ComparisonMode::PixelsTol {
            max_abs_diff: f64::NAN,
            allow_out_of_range: true,
        }
    )
    .is_empty());
    // Valid zero tolerance still passes identical rasters.
    assert!(compare_rasters(
        &a,
        &a,
        &ComparisonMode::PixelsTol {
            max_abs_diff: 0.0,
            allow_out_of_range: true,
        }
    )
    .is_empty());

    // evaluate surfaces the invalid tolerance as a divergence, not Pass.
    let dir = tempfile::tempdir().unwrap();
    let bytes = png_bytes([1, 2, 3]);
    fs::write(dir.path().join("out.png"), &bytes).unwrap();
    let recording = RecordedOutput {
        files: vec![recorded_file(
            "out.png",
            &bytes,
            ComparisonMode::PixelsTol {
                max_abs_diff: f64::NAN,
                allow_out_of_range: true,
            },
        )],
        ..empty_output()
    };
    let actual = EngineOutput {
        files: BTreeMap::from([("out.png".to_string(), bytes)]),
        ..empty_engine_output()
    };
    assert!(matches!(
        evaluate(&recording, dir.path(), &actual),
        Verdict::Divergence(detail) if detail.contains("invalid comparison tolerance")
    ));
}

#[test]
fn stderr_non_utf8_bytes_never_collapse() {
    let exp = RecordedOutput {
        stdout: vec![],
        stderr: vec![0xFF],
        exit_code: 0,
        files: vec![],
    };
    let act = EngineOutput {
        stdout: vec![],
        stderr: vec![0xFE],
        exit_code: 0,
        files: BTreeMap::new(),
        temp_roots: vec![],
    };
    assert!(!compare_process(&exp, &act).is_empty());
    let same = EngineOutput {
        stdout: vec![],
        stderr: vec![0xFF],
        exit_code: 0,
        files: BTreeMap::new(),
        temp_roots: vec![],
    };
    assert!(compare_process(&exp, &same).is_empty());
    // Invalid bytes around masked noise still compare byte-exactly.
    let exp_mixed = RecordedOutput {
        stderr: vec![
            b'a', b' ', 0xFF, b' ', b'/', b'w', b'o', b'r', b'k', b'/', b'x',
        ],
        ..exp.clone()
    };
    let act_mixed_same = EngineOutput {
        stderr: vec![
            b'a', b' ', 0xFF, b' ', b'/', b't', b'm', b'p', b'/', b'a', b'b', b'/', b'x',
        ],
        ..same.clone()
    };
    assert!(compare_process(&exp_mixed, &act_mixed_same).is_empty());
    let act_mixed_other = EngineOutput {
        stderr: vec![
            b'a', b' ', 0xFE, b' ', b'/', b't', b'm', b'p', b'/', b'a', b'b', b'/', b'x',
        ],
        ..same
    };
    assert!(!compare_process(&exp_mixed, &act_mixed_other).is_empty());
}

#[test]
fn path_masking_requires_token_boundary() {
    let with_stderr = |stderr: &[u8]| RecordedOutput {
        stdout: vec![],
        stderr: stderr.to_vec(),
        exit_code: 0,
        files: vec![],
    };
    let act_with_stderr = |stderr: &[u8]| EngineOutput {
        stdout: vec![],
        stderr: stderr.to_vec(),
        exit_code: 0,
        files: BTreeMap::new(),
        temp_roots: vec![],
    };
    // Positive: real run-dir paths at boundaries are masked.
    for (expected, actual) in [
        ("/work/out.png", "/tmp/abc/out.png"),
        (
            "error writing /work/out.png",
            "error writing /tmp/abc/out.png",
        ),
        ("(/work/x.png)", "(/tmp/a/x.png)"),
        ("path=/work/x.png", "path=/tmp/a/x.png"),
        ("'/work/x.png'", "'/tmp/a/x.png'"),
        ("\"/work/x.png\"", "\"/tmp/a/x.png\""),
        ("`/work/x.png`", "`/tmp/a/x.png`"),
        ("[/work/x.png]", "[/tmp/a/x.png]"),
        ("x=/work/x.png,y", "x=/tmp/a/x.png,y"),
    ] {
        assert!(
            compare_process(
                &with_stderr(expected.as_bytes()),
                &act_with_stderr(actual.as_bytes())
            )
            .is_empty(),
            "expected masking to equalise {expected:?} and {actual:?}"
        );
    }
    // Negative: tokens not at a boundary are never rewritten.
    for (expected, actual) in [
        ("https://host/work/x", "https://host<work>/x"),
        ("/my/work/out.png", "/my<work>/out.png"),
        ("foo/tmp/abc/x", "foo<work>/x"),
    ] {
        assert!(
            !compare_process(
                &with_stderr(expected.as_bytes()),
                &act_with_stderr(actual.as_bytes())
            )
            .is_empty(),
            "expected no masking for {expected:?}"
        );
    }
}

#[test]
fn path_masking_handles_backtick_delimiters_and_candidate_temp_roots() {
    let expected = RecordedOutput {
        stdout: vec![],
        stderr: b"magick: unable to open image `/work/in/image.png': No such file or directory"
            .to_vec(),
        exit_code: 1,
        files: vec![],
    };
    let actual_with = |stderr: &[u8], roots: Vec<std::path::PathBuf>| EngineOutput {
        stdout: vec![],
        stderr: stderr.to_vec(),
        exit_code: 1,
        files: BTreeMap::new(),
        temp_roots: roots,
    };

    // Backtick is a token separator and /tmp/<dir>/ is masked.
    let tmp_actual = actual_with(
        b"magick: unable to open image `/tmp/abc/in/image.png': No such file or directory",
        vec![],
    );
    assert!(
        compare_process(&expected, &tmp_actual).is_empty(),
        "{:?}",
        compare_process(&expected, &tmp_actual)
    );

    // Candidate TempDir outside /tmp is masked via its reported temp root.
    let custom_actual = actual_with(
        b"magick: unable to open image `/some/tmp/xyz/in/image.png': No such file or directory",
        vec![std::path::PathBuf::from("/some/tmp/xyz")],
    );
    assert!(
        compare_process(&expected, &custom_actual).is_empty(),
        "{:?}",
        compare_process(&expected, &custom_actual)
    );

    // Real error-content differences still diverge.
    let wrong = actual_with(
        b"magick: unable to open image `/some/tmp/xyz/in/image.png': Permission denied",
        vec![std::path::PathBuf::from("/some/tmp/xyz")],
    );
    let diffs = compare_process(&expected, &wrong);
    assert_eq!(diffs.len(), 1);
    assert!(diffs[0].contains("stderr differs"), "{diffs:?}");
}

#[test]
fn evaluate_json_respects_recorded_mode_over_extension() {
    let dir = tempfile::tempdir().unwrap();
    let expected = br#"{"a":1}"#;
    fs::write(dir.path().join("info.json"), expected.as_slice()).unwrap();

    // Binary mode wins over the .json extension: formatting differences diverge.
    let binary_recording = RecordedOutput {
        files: vec![recorded_file("info.json", expected, ComparisonMode::Binary)],
        ..empty_output()
    };
    let same = EngineOutput {
        files: BTreeMap::from([("info.json".to_string(), expected.to_vec())]),
        ..empty_engine_output()
    };
    assert_eq!(
        evaluate(&binary_recording, dir.path(), &same),
        Verdict::Pass
    );
    let reformatted = EngineOutput {
        files: BTreeMap::from([("info.json".to_string(), br#"{ "a": 1 }"#.to_vec())]),
        ..empty_engine_output()
    };
    assert!(matches!(
        evaluate(&binary_recording, dir.path(), &reformatted),
        Verdict::Divergence(_)
    ));

    // Structured mode ignores listed keys even if the file is named elsewhere.
    let structured = RecordedOutput {
        files: vec![recorded_file(
            "other.txt",
            br#"{"a":1,"elapsed":"0.1"}"#,
            ComparisonMode::Structured {
                ignore_keys: vec!["elapsed".into()],
            },
        )],
        ..empty_output()
    };
    fs::write(dir.path().join("other.txt"), br#"{"a":1,"elapsed":"0.1"}"#).unwrap();
    let structured_actual = EngineOutput {
        files: BTreeMap::from([(
            "other.txt".to_string(),
            br#"{"a":1,"elapsed":"0.9"}"#.to_vec(),
        )]),
        ..empty_engine_output()
    };
    assert_eq!(
        evaluate(&structured, dir.path(), &structured_actual),
        Verdict::Pass
    );

    // Pixel modes are incompatible with .json.
    let pixel_recording = RecordedOutput {
        files: vec![recorded_file(
            "info.json",
            expected,
            ComparisonMode::PixelsExact,
        )],
        ..empty_output()
    };
    assert!(matches!(
        evaluate(&pixel_recording, dir.path(), &same),
        Verdict::Unsupported(_)
    ));
}

#[test]
fn evaluate_corrupt_candidate_raster_is_divergence() {
    let dir = tempfile::tempdir().unwrap();
    let valid = png_bytes([10, 20, 30]);
    fs::write(dir.path().join("out.png"), &valid).unwrap();
    let recording = RecordedOutput {
        files: vec![recorded_file(
            "out.png",
            &valid,
            ComparisonMode::PixelsExact,
        )],
        ..empty_output()
    };
    let corrupt = EngineOutput {
        files: BTreeMap::from([("out.png".to_string(), b"corrupted".to_vec())]),
        ..empty_engine_output()
    };
    assert!(matches!(
        evaluate(&recording, dir.path(), &corrupt),
        Verdict::Divergence(detail) if detail.contains("cannot decode candidate raster")
    ));
}
