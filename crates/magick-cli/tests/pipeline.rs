//! Task 12 pipeline tests: real argv derived from `suites/*/suite.json`
//! compared against recordings for both binaries, plus CLI contract cases
//! (format expansion, operation order, exit codes, no stray files).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use magick_coders::{DecodeOptions, EncodeOptions};
use magick_core::{Image, RowMut, SampleFormat};
use serde_json::Value;
use tempfile::TempDir;

const MAGICK: &str = env!("CARGO_BIN_EXE_magick");
const MAGICK_RS: &str = env!("CARGO_BIN_EXE_magick-rs");

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn corpus_file(id: &str) -> PathBuf {
    let corpus = repo_root().join("corpus");
    // Primary resolution: corpus manifest id -> relative path.
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(corpus.join("manifest.json")).expect("read corpus manifest"),
    )
    .expect("parse corpus manifest");
    if let Some(path) = manifest["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["id"].as_str() == Some(id))
        .and_then(|entry| entry["path"].as_str())
    {
        let candidate = corpus.join(path);
        if candidate.exists() {
            return candidate;
        }
    }
    for base in [
        corpus.join(id),
        corpus.join("synthetic").join(id),
        corpus.join("errors").join(id),
    ] {
        let mut found: Vec<PathBuf> = std::fs::read_dir(&base)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("image."))
            })
            .collect();
        found.sort();
        if let Some(path) = found.into_iter().next() {
            return path;
        }
    }
    panic!("corpus entry {id} not found");
}

fn reading_suite(name: &str) -> Value {
    let path = repo_root().join("suites").join(name).join("suite.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).expect("suite.json parses")
}

fn recorded_dir(suite: &str, case_id: &str) -> PathBuf {
    repo_root()
        .join("suites")
        .join(suite)
        .join("recorded")
        .join(case_id)
}

/// Replicates the harness identity-line mask (see tests/args.rs).
fn mask_identity_lines(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut start = 0;
    loop {
        let end = match bytes[start..].iter().position(|&b| b == b'\n') {
            Some(position) => start + position,
            None => bytes.len(),
        };
        let line = &bytes[start..end];
        if line.starts_with(b"Version: ImageMagick ") {
            out.extend_from_slice(b"<version-line>");
        } else if line.starts_with(b"Copyright: ") {
            out.extend_from_slice(b"<copyright-line>");
        } else if line.starts_with(b"License: https://imagemagick.org") {
            out.extend_from_slice(b"<license-line>");
        } else if line.starts_with(b"Features: ") {
            out.extend_from_slice(b"<features-line>");
        } else if line.starts_with(b"Delegates ") || line.starts_with(b"Delegates:") {
            out.extend_from_slice(b"<delegates-line>");
        } else if line.starts_with(b"Compiler: ") {
            out.extend_from_slice(b"<compiler-line>");
        } else {
            out.extend_from_slice(line);
        }
        if end < bytes.len() {
            out.push(b'\n');
            start = end + 1;
        } else {
            break;
        }
    }
    out
}

fn replace_root(bytes: &[u8], root: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes);
    text.replace(root, "/work").into_bytes()
}

struct PreparedCase {
    temp: TempDir,
    argv: Vec<OsString>,
}

fn prepare_case(case: &Value) -> PreparedCase {
    let temp = TempDir::new().expect("tempdir");
    let in_dir = temp.path().join("in");
    let out_dir = temp.path().join("out");
    std::fs::create_dir_all(&in_dir).expect("mkdir in");
    std::fs::create_dir_all(&out_dir).expect("mkdir out");

    let mut input_args: Vec<OsString> = Vec::new();
    for input in case["inputs"].as_array().into_iter().flatten() {
        let id = input.as_str().expect("input id string");
        let source = corpus_file(id);
        let file_name = source.file_name().expect("input filename");
        let destination = in_dir.join(file_name);
        std::fs::copy(&source, &destination).expect("copy input");
        input_args.push(destination.into_os_string());
    }

    let mut argv: Vec<OsString> = Vec::new();
    if let Some(command) = case["command"].as_str() {
        argv.push(OsString::from(command));
    }
    let operations: Vec<OsString> = case["operations"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|value| OsString::from(value.as_str().expect("operation string")))
        .collect();
    // Glob outputs (`out-*.png`) are expectations, not argv literals; the
    // harness passes only literal output names (see research-harness §2).
    let outputs: Vec<OsString> = case["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|value| value.as_str().expect("output string"))
        .filter(|name| !name.contains('*'))
        .map(OsString::from)
        .collect();

    if case["command"].as_str() == Some("identify") {
        argv.extend(operations);
        argv.extend(input_args);
        argv.extend(outputs);
    } else {
        argv.extend(input_args);
        argv.extend(operations);
        argv.extend(outputs);
    }

    PreparedCase { temp, argv }
}

fn run_candidate(binary: &str, prepared: &PreparedCase) -> Output {
    Command::new(binary)
        .args(&prepared.argv)
        .current_dir(prepared.temp.path().join("out"))
        .output()
        .expect("spawn candidate")
}

fn output_dir_entries(prepared: &PreparedCase) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(prepared.temp.path().join("out"))
        .expect("read out dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn row_bytes(image: &Image, y: u32) -> Vec<u8> {
    let len = image.width() as usize * image.channels();
    match image.format() {
        SampleFormat::U8 => {
            let mut row = vec![0u8; len];
            image
                .read_row(y, &mut RowMut::U8(&mut row))
                .expect("read u8 row");
            row
        }
        SampleFormat::U16 => {
            let mut row = vec![0u16; len];
            image
                .read_row(y, &mut RowMut::U16(&mut row))
                .expect("read u16 row");
            row.into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<u8>>()
        }
        SampleFormat::F32 => {
            let mut row = vec![0.0f32; len];
            image
                .read_row(y, &mut RowMut::F32(&mut row))
                .expect("read f32 row");
            row.into_iter()
                .flat_map(|value| value.to_bits().to_le_bytes())
                .collect::<Vec<u8>>()
        }
        other => panic!("unsupported sample format in test: {other}"),
    }
}

fn assert_images_equal(candidate_bytes: &[u8], recorded_bytes: &[u8], label: &str) {
    let options = DecodeOptions::default();
    let candidate = magick_coders::decode(candidate_bytes, None, &options)
        .unwrap_or_else(|error| panic!("{label}: decode candidate: {error}"));
    let recorded = magick_coders::decode(recorded_bytes, None, &options)
        .unwrap_or_else(|error| panic!("{label}: decode recorded: {error}"));
    assert_eq!(candidate.len(), 1, "{label}: candidate frames");
    assert_eq!(recorded.len(), 1, "{label}: recorded frames");
    let candidate = &candidate.frames()[0];
    let recorded = &recorded.frames()[0];
    assert_eq!(candidate.width(), recorded.width(), "{label}: width");
    assert_eq!(candidate.height(), recorded.height(), "{label}: height");
    assert_eq!(
        candidate.colorspace(),
        recorded.colorspace(),
        "{label}: colorspace"
    );
    assert_eq!(
        candidate.alpha_trait(),
        recorded.alpha_trait(),
        "{label}: alpha trait"
    );
    assert_eq!(
        candidate.format(),
        recorded.format(),
        "{label}: sample format"
    );
    // Decoded raster comparison: geometry, colorspace, alpha, sample format
    // and every sample value (PNG palette bit-depth metadata is not part of
    // the decoded raster shape that the harness compares).
    for y in 0..candidate.height() {
        assert_eq!(
            row_bytes(candidate, y),
            row_bytes(recorded, y),
            "{label}: row {y} differs"
        );
    }
}

fn check_suite_case(binary: &str, suite: &str, case: &Value) {
    let case_id = case["id"].as_str().expect("case id");
    let expected_exit = case["expected_exit"].as_i64().expect("expected_exit") as i32;
    let prepared = prepare_case(case);
    let output = run_candidate(binary, &prepared);
    let label = format!("{suite}/{case_id} ({})", Path::new(binary).display());
    let root = prepared.temp.path().to_string_lossy().into_owned();

    let recorded = recorded_dir(suite, case_id);
    let recorded_stdout = std::fs::read(recorded.join("stdout")).expect("recorded stdout");
    let recorded_stderr = std::fs::read(recorded.join("stderr")).expect("recorded stderr");

    assert_eq!(
        output.status.code(),
        Some(expected_exit),
        "{label}: exit code; stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );

    let actual_stdout = replace_root(&output.stdout, &root);
    let expected_stdout = recorded_stdout.clone();
    if expected_stdout.starts_with(b"Version: ImageMagick ") {
        assert_eq!(
            mask_identity_lines(&actual_stdout),
            mask_identity_lines(&expected_stdout),
            "{label}: masked stdout"
        );
    } else {
        assert_eq!(
            actual_stdout,
            expected_stdout,
            "{label}: stdout\nexpected: {:?}\nactual:   {:?}",
            String::from_utf8_lossy(&expected_stdout),
            String::from_utf8_lossy(&actual_stdout)
        );
    }

    let actual_stderr = replace_root(&output.stderr, &root);
    assert_eq!(
        actual_stderr,
        recorded_stderr,
        "{label}: stderr\nexpected: {:?}\nactual:   {:?}",
        String::from_utf8_lossy(&recorded_stderr),
        String::from_utf8_lossy(&actual_stderr)
    );

    let expected_outputs: Vec<String> = case["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|value| value.as_str().expect("output string").to_string())
        .filter(|name| !name.contains('*'))
        .collect();

    if expected_exit == 0 {
        assert_eq!(
            output_dir_entries(&prepared),
            expected_outputs,
            "{label}: produced files"
        );
        for name in &expected_outputs {
            let produced = prepared.temp.path().join("out").join(name);
            let reference = recorded.join(name);
            let produced_bytes = std::fs::read(&produced)
                .unwrap_or_else(|error| panic!("{label}: read {}: {error}", produced.display()));
            let reference_bytes = std::fs::read(&reference)
                .unwrap_or_else(|error| panic!("{label}: read {}: {error}", reference.display()));
            if name.ends_with(".ppm") {
                assert_eq!(
                    produced_bytes, reference_bytes,
                    "{label}: PPM bytes differ for {name}"
                );
            } else {
                assert_images_equal(
                    &produced_bytes,
                    &reference_bytes,
                    &format!("{label}/{name}"),
                );
            }
        }
    } else {
        assert!(
            output_dir_entries(&prepared).is_empty(),
            "{label}: error must not create files: {:?}",
            output_dir_entries(&prepared)
        );
    }
}

#[test]
fn blocking_q16_suites_match_recordings_for_both_binaries() {
    let expectations = [
        ("png-basic", 5usize),
        ("jpeg-basic", 3),
        ("identify", 1),
        ("errors", 4),
    ];
    for (suite, expected_cases) in expectations {
        let json = reading_suite(suite);
        let cases: Vec<&Value> = json["cases"]
            .as_array()
            .expect("cases")
            .iter()
            .filter(|case| case["config"] == "q16")
            .collect();
        assert_eq!(cases.len(), expected_cases, "{suite}: q16 case count");
        for case in cases {
            check_suite_case(MAGICK_RS, suite, case);
            check_suite_case(MAGICK, suite, case);
        }
    }
}

#[test]
fn gif_basic_is_reported_as_unsupported_without_output() {
    let json = reading_suite("gif-basic");
    let cases: Vec<&Value> = json["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter(|case| case["config"] == "q16")
        .collect();
    assert_eq!(cases.len(), 2, "gif q16 case count");
    for case in cases {
        let prepared = prepare_case(case);
        let output = run_candidate(MAGICK_RS, &prepared);
        let root = prepared.temp.path().to_string_lossy().into_owned();
        let stderr = String::from_utf8_lossy(&replace_root(&output.stderr, &root)).into_owned();
        assert_eq!(output.status.code(), Some(1), "gif exit: {stderr}");
        assert!(output.stdout.is_empty(), "gif stdout must be empty");
        assert!(
            stderr.starts_with("magick: no decode delegate for this image format `"),
            "gif stderr: {stderr}"
        );
        assert!(
            output_dir_entries(&prepared).is_empty(),
            "gif created files"
        );
    }
}

fn corpus_input_path(id: &str) -> PathBuf {
    corpus_file(id)
}

fn run_convert(binary: &str, temp: &TempDir, args: &[&str]) -> Output {
    Command::new(binary)
        .args(args)
        .current_dir(temp.path())
        .output()
        .expect("spawn candidate")
}

#[test]
fn explicit_cli_contract_cases() {
    let png_rgba = corpus_input_path("png-rgba@q16");
    let png_rgb_q8 = corpus_input_path("png-rgb@q8");
    let png_rgb_q16 = corpus_input_path("png-rgb@q16");
    let png_rgb_hdri = corpus_input_path("png-rgb@q16-hdri");

    for binary in [MAGICK, MAGICK_RS] {
        // png-rgba -> out.ppm: exact P6 header and 676 bytes.
        let temp = TempDir::new().unwrap();
        let out = run_convert(binary, &temp, &[png_rgba.to_str().unwrap(), "out.ppm"]);
        assert_eq!(out.status.code(), Some(0), "ppm convert");
        assert!(out.stdout.is_empty() && out.stderr.is_empty());
        let bytes = std::fs::read(temp.path().join("out.ppm")).unwrap();
        assert!(bytes.starts_with(b"P6\n17 13\n255\n"), "ppm header");
        assert_eq!(bytes.len(), 676, "ppm length");
        assert_eq!(list_dir(temp.path()), vec!["out.ppm".to_string()]);

        // -resize 50% -> out.png only.
        let temp = TempDir::new().unwrap();
        let out = run_convert(
            binary,
            &temp,
            &[png_rgba.to_str().unwrap(), "-resize", "50%", "out.png"],
        );
        assert_eq!(out.status.code(), Some(0), "resize convert");
        assert!(out.stdout.is_empty() && out.stderr.is_empty());
        assert_eq!(list_dir(temp.path()), vec!["out.png".to_string()]);
        let bytes = std::fs::read(temp.path().join("out.png")).unwrap();
        let decoded = magick_coders::decode(&bytes, None, &DecodeOptions::default()).unwrap();
        assert_eq!(
            (decoded.frames()[0].width(), decoded.frames()[0].height()),
            (9, 7)
        );

        // identify exact outputs with no trailing newline.
        for (input, expected) in [
            (&png_rgb_q8, "PNG 17x13 sRGB 8"),
            (&png_rgb_q16, "PNG 17x13 sRGB 16"),
            (&png_rgb_hdri, "PNG 17x13 sRGB 16"),
        ] {
            let temp = TempDir::new().unwrap();
            let out = run_convert(
                binary,
                &temp,
                &[
                    "identify",
                    "-format",
                    "%m %wx%h %[colorspace] %z",
                    input.to_str().unwrap(),
                ],
            );
            assert_eq!(out.status.code(), Some(0), "identify exit");
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                expected,
                "identify stdout"
            );
            assert_eq!(out.stdout.len(), expected.len(), "identify bytes");
            assert!(out.stderr.is_empty(), "identify stderr");
            assert!(list_dir(temp.path()).is_empty(), "identify created files");
        }

        // Unknown output extension: exit 1, no files.
        let temp = TempDir::new().unwrap();
        let out = run_convert(binary, &temp, &[png_rgba.to_str().unwrap(), "out.xyz"]);
        assert_eq!(out.status.code(), Some(1), "xyz extension");
        assert!(out.stdout.is_empty(), "xyz stdout");
        assert!(!out.stderr.is_empty(), "xyz stderr");
        assert!(list_dir(temp.path()).is_empty(), "xyz created files");

        // -resize without value: exit 1, no files.
        let temp = TempDir::new().unwrap();
        let out = run_convert(binary, &temp, &[png_rgba.to_str().unwrap(), "-resize"]);
        assert_eq!(out.status.code(), Some(1), "missing resize value");
        assert!(out.stdout.is_empty(), "missing resize stdout");
        assert!(!out.stderr.is_empty(), "missing resize stderr");
        assert!(
            list_dir(temp.path()).is_empty(),
            "missing resize created files"
        );
    }
}

#[test]
fn errors_have_exact_messages_and_exit_codes() {
    // missing-input
    let temp = TempDir::new().unwrap();
    let out = run_convert(MAGICK_RS, &temp, &["missing.png", "out.png"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "magick: unable to open image 'missing.png': No such file or directory @ error/blob.c/OpenBlob/3759.\n"
    );
    assert!(list_dir(temp.path()).is_empty());

    // unknown-option: help on stdout, message on stderr.
    let temp = TempDir::new().unwrap();
    let out = run_convert(MAGICK_RS, &temp, &["-bogus"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "magick: invalid argument for option -bogus @ error/magick-cli.c/MagickImageCommand/1420.\n"
    );
    let body =
        std::fs::read(repo_root().join("crates/magick-cli/tests/data/help_masked.txt")).unwrap();
    assert_eq!(mask_identity_lines(&out.stdout), body);
    assert!(list_dir(temp.path()).is_empty());

    // truncated PNG exact message with path as received.
    let truncated = corpus_input_path("errors/truncated@q16");
    let temp = TempDir::new().unwrap();
    let out = run_convert(MAGICK_RS, &temp, &[truncated.to_str().unwrap(), "out.png"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!(
            "magick: insufficient image data in file `{}' @ error/png.c/ReadPNGImage/3998.\n",
            truncated.display()
        )
    );
    assert!(
        list_dir(temp.path()).is_empty(),
        "truncated created out.png"
    );

    // non-image exact message with path as received.
    let not_image = corpus_input_path("errors/not-an-image@q16");
    let temp = TempDir::new().unwrap();
    let out = run_convert(MAGICK_RS, &temp, &[not_image.to_str().unwrap(), "out.png"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!(
            "magick: no decode delegate for this image format `{}' @ error/constitute.c/ReadImageInternal/776.\n",
            not_image.display()
        )
    );
    assert!(
        list_dir(temp.path()).is_empty(),
        "not-an-image created out.png"
    );
}

#[test]
fn operations_order_is_preserved_by_pipeline() {
    // Two -quality options: the last one wins (ordered application).
    let input = corpus_input_path("png-rgb@q16");
    let temp = TempDir::new().unwrap();
    let out = run_convert(
        MAGICK_RS,
        &temp,
        &[
            input.to_str().unwrap(),
            "-quality",
            "20",
            "-quality",
            "90",
            "double.jpg",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out2 = run_convert(
        MAGICK_RS,
        &temp,
        &[input.to_str().unwrap(), "-quality", "90", "single.jpg"],
    );
    assert_eq!(out2.status.code(), Some(0));
    let double = std::fs::read(temp.path().join("double.jpg")).unwrap();
    let single = std::fs::read(temp.path().join("single.jpg")).unwrap();
    assert_eq!(double, single, "last -quality must win");

    // -depth then -colorspace, applied in order, both succeed.
    let temp = TempDir::new().unwrap();
    let out = run_convert(
        MAGICK_RS,
        &temp,
        &[
            input.to_str().unwrap(),
            "-depth",
            "8",
            "-colorspace",
            "Gray",
            "-strip",
            "ordered.png",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(temp.path().join("ordered.png")).unwrap();
    let decoded = magick_coders::decode(&bytes, None, &DecodeOptions::default()).unwrap();
    let image = &decoded.frames()[0];
    assert_eq!(image.depth().bits(), 8);
    assert_eq!(image.colorspace(), magick_core::Colorspace::Gray);

    // JPEG encode with set quality produces bytes; sanity check encode API too.
    let encode_opts = EncodeOptions {
        quality: Some(90),
        ..Default::default()
    };
    let raw = std::fs::read(&input).unwrap();
    let decoded = magick_coders::decode(&raw, None, &DecodeOptions::default()).unwrap();
    assert!(magick_coders::encode(&decoded.frames()[0], "jpeg", &encode_opts).is_ok());
}

fn list_dir(path: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(path)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
