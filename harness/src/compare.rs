//! Comparison verdict model shared by the harness modules, and the
//! comparators used to decide equivalence between a recorded reference run and
//! a candidate run.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::case::{Case, ComparisonMode, Config, RecordedFile, RecordedOutput};
use crate::engine::EngineOutput;
use crate::raster::{decode_to_raster, Raster, SampleStorage};

/// Result of comparing a candidate run against a recorded reference.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
#[serde(tag = "type", content = "detail", rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    Divergence(String),
    Unsupported(String),
    #[serde(rename = "error-harness")]
    ErrorHarness(String),
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Mask the whitelisted run-to-run noise in a stderr stream.
///
/// Only three transformations are allowed:
/// 1. absolute paths rooted at `/work/` or `/tmp/<dir>/` (with `<dir>` made of
///    `[A-Za-z0-9._-]`) become `<work>/<remainder>`;
/// 2. a line `Version: ImageMagick .*` becomes `<version-line>`;
/// 3. timing tokens `\d+\.\d+s` become `<t>`.
///
/// Everything else is preserved verbatim so real differences surface.
fn mask_stderr(text: &str) -> String {
    let masked_lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            if line.starts_with("Version: ImageMagick ") {
                "<version-line>".to_string()
            } else {
                mask_timings(&mask_paths(line))
            }
        })
        .collect();
    masked_lines.join("\n")
}

fn is_tmp_dir_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// If a `/work/...` or `/tmp/<dir>/...` token starts at `i`, return the index
/// of the first character of the path remainder.
fn work_path_capture_start(chars: &[char], i: usize) -> Option<usize> {
    const WORK: [char; 6] = ['/', 'w', 'o', 'r', 'k', '/'];
    const TMP: [char; 5] = ['/', 't', 'm', 'p', '/'];
    if chars[i..].starts_with(&WORK) {
        return Some(i + WORK.len());
    }
    if chars[i..].starts_with(&TMP) {
        let mut j = i + TMP.len();
        let dir_start = j;
        while j < chars.len() && is_tmp_dir_char(chars[j]) {
            j += 1;
        }
        if j > dir_start && j < chars.len() && chars[j] == '/' {
            return Some(j + 1);
        }
    }
    None
}

fn mask_paths(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(start) = work_path_capture_start(&chars, i) {
            let mut end = start;
            while end < chars.len()
                && !chars[end].is_whitespace()
                && !matches!(chars[end], ':' | '\'' | '"')
            {
                end += 1;
            }
            if end > start {
                out.push_str("<work>/");
                out.extend(&chars[start..end]);
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn mask_timings(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j < chars.len() && chars[j] == '.' {
                let mut k = j + 1;
                while k < chars.len() && chars[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 && k < chars.len() && chars[k] == 's' {
                    out.push_str("<t>");
                    i = k + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Compare the process-level outputs: stdout bytes, exit code and stderr after
/// whitelisted-noise masking.
pub fn compare_process(expected: &RecordedOutput, actual: &EngineOutput) -> Vec<String> {
    let mut diffs = Vec::new();
    if expected.stdout != actual.stdout {
        diffs.push(format!(
            "stdout differs: expected {} bytes, actual {} bytes",
            expected.stdout.len(),
            actual.stdout.len()
        ));
    }
    if expected.exit_code != actual.exit_code {
        diffs.push(format!(
            "exit code differs: expected {}, actual {}",
            expected.exit_code, actual.exit_code
        ));
    }
    let expected_err = String::from_utf8_lossy(&expected.stderr);
    let actual_err = String::from_utf8_lossy(&actual.stderr);
    let masked_expected = mask_stderr(&expected_err);
    let masked_actual = mask_stderr(&actual_err);
    if masked_expected != masked_actual {
        diffs.push(format!(
            "stderr differs after masking: expected {masked_expected:?}, actual {masked_actual:?}"
        ));
    }
    diffs
}

/// Compare the recorded output file set against the produced files. Missing
/// files and unexpected extra files are both divergences.
pub fn compare_file_sets(
    expected: &[RecordedFile],
    actual: &BTreeMap<String, Vec<u8>>,
) -> Vec<String> {
    let expected_names: BTreeSet<&str> = expected.iter().map(|file| file.name.as_str()).collect();
    let mut diffs = Vec::new();
    for name in &expected_names {
        if !actual.contains_key(*name) {
            diffs.push(format!("missing output file: {name}"));
        }
    }
    for name in actual.keys() {
        if !expected_names.contains(name.as_str()) {
            diffs.push(format!("unexpected extra output file: {name}"));
        }
    }
    diffs
}

fn sample_type(storage: &SampleStorage) -> &'static str {
    match storage {
        SampleStorage::U8(_) => "U8",
        SampleStorage::U16(_) => "U16",
        SampleStorage::F32(_) => "F32",
    }
}

fn same_sample_type(expected: &SampleStorage, actual: &SampleStorage) -> bool {
    matches!(
        (expected, actual),
        (SampleStorage::U8(_), SampleStorage::U8(_))
            | (SampleStorage::U16(_), SampleStorage::U16(_))
            | (SampleStorage::F32(_), SampleStorage::F32(_))
    )
}

fn shape_description(raster: &Raster) -> String {
    format!(
        "{}x{} {:?} ({} channels, {})",
        raster.width,
        raster.height,
        raster.colorspace,
        raster.channels(),
        sample_type(&raster.storage)
    )
}

fn expected_sample_count(raster: &Raster) -> Option<usize> {
    let pixels = (raster.width as usize).checked_mul(raster.height as usize)?;
    pixels.checked_mul(raster.channels() as usize)
}

fn sample_count(storage: &SampleStorage) -> usize {
    match storage {
        SampleStorage::U8(v) => v.len(),
        SampleStorage::U16(v) => v.len(),
        SampleStorage::F32(v) => v.len(),
    }
}

/// Compare two canonical rasters according to `mode`.
pub fn compare_rasters(expected: &Raster, actual: &Raster, mode: &ComparisonMode) -> Vec<String> {
    if expected.width != actual.width
        || expected.height != actual.height
        || expected.colorspace != actual.colorspace
        || !same_sample_type(&expected.storage, &actual.storage)
    {
        return vec![format!(
            "raster shape mismatch: expected {}, actual {}",
            shape_description(expected),
            shape_description(actual)
        )];
    }
    let channels = expected.channels() as usize;
    let expected_len = expected_sample_count(expected);
    let actual_len = expected_sample_count(actual);
    if expected_len.is_none() || expected_len != actual_len {
        return vec![format!(
            "raster sample count overflow: expected {}, actual {}",
            shape_description(expected),
            shape_description(actual)
        )];
    }
    let required = expected_len.unwrap_or(0);
    if sample_count(&expected.storage) != required || sample_count(&actual.storage) != required {
        return vec![format!(
            "raster sample count mismatch: expected {} samples in {}, actual {} samples in {}",
            sample_count(&expected.storage),
            shape_description(expected),
            sample_count(&actual.storage),
            shape_description(actual)
        )];
    }
    match mode {
        ComparisonMode::PixelsExact => compare_rasters_exact(expected, actual, channels),
        ComparisonMode::PixelsTol {
            max_abs_diff,
            allow_out_of_range,
        } => compare_rasters_tol(
            expected,
            actual,
            channels,
            *max_abs_diff,
            *allow_out_of_range,
        ),
        other => vec![format!("unsupported raster comparison mode: {other:?}")],
    }
}

fn describe_sample_u8(value: u8) -> String {
    format!("{value}")
}

fn describe_sample_u16(value: u16) -> String {
    format!("{value}")
}

fn describe_sample_f32(value: f32) -> String {
    format!("{value} (bits {:#010x})", value.to_bits())
}

fn compare_rasters_exact(expected: &Raster, actual: &Raster, channels: usize) -> Vec<String> {
    let mut diff_count = 0usize;
    let mut first: Option<(usize, String, String)> = None;
    let mut record = |index: usize, exp: String, act: String| {
        diff_count += 1;
        if first.is_none() {
            first = Some((index, exp, act));
        }
    };
    match (&expected.storage, &actual.storage) {
        (SampleStorage::U8(ev), SampleStorage::U8(av)) => {
            for (index, (&e, &a)) in ev.iter().zip(av.iter()).enumerate() {
                if e != a {
                    record(index, describe_sample_u8(e), describe_sample_u8(a));
                }
            }
        }
        (SampleStorage::U16(ev), SampleStorage::U16(av)) => {
            for (index, (&e, &a)) in ev.iter().zip(av.iter()).enumerate() {
                if e != a {
                    record(index, describe_sample_u16(e), describe_sample_u16(a));
                }
            }
        }
        (SampleStorage::F32(ev), SampleStorage::F32(av)) => {
            for (index, (&e, &a)) in ev.iter().zip(av.iter()).enumerate() {
                if e.to_bits() != a.to_bits() {
                    record(index, describe_sample_f32(e), describe_sample_f32(a));
                }
            }
        }
        _ => unreachable!("sample types were checked before exact comparison"),
    }
    match first {
        None => Vec::new(),
        Some((index, exp, act)) => {
            let pixel = index / channels.max(1);
            let channel = index % channels.max(1);
            vec![format!(
                "pixel mismatch (exact): {diff_count} differing sample(s); first at pixel {pixel} channel {channel}: expected {exp}, actual {act}"
            )]
        }
    }
}

fn compare_rasters_tol(
    expected: &Raster,
    actual: &Raster,
    channels: usize,
    max_abs_diff: f64,
    allow_out_of_range: bool,
) -> Vec<String> {
    let mut diff_count = 0usize;
    let mut out_of_range_count = 0usize;
    let mut max_observed = 0.0f64;
    let mut first: Option<(usize, String)> = None;

    let mut note_diff = |index: usize, detail: String| {
        diff_count += 1;
        if first.is_none() {
            first = Some((index, detail));
        }
    };

    match (&expected.storage, &actual.storage) {
        (SampleStorage::U8(ev), SampleStorage::U8(av)) => {
            for (index, (&e, &a)) in ev.iter().zip(av.iter()).enumerate() {
                let diff = (f64::from(e) - f64::from(a)).abs();
                max_observed = max_observed.max(diff);
                if diff > max_abs_diff {
                    note_diff(index, format!("expected {e}, actual {a} (abs diff {diff})"));
                }
            }
        }
        (SampleStorage::U16(ev), SampleStorage::U16(av)) => {
            for (index, (&e, &a)) in ev.iter().zip(av.iter()).enumerate() {
                let diff = (f64::from(e) - f64::from(a)).abs();
                max_observed = max_observed.max(diff);
                if diff > max_abs_diff {
                    note_diff(index, format!("expected {e}, actual {a} (abs diff {diff})"));
                }
            }
        }
        (SampleStorage::F32(ev), SampleStorage::F32(av)) => {
            for (index, (&e, &a)) in ev.iter().zip(av.iter()).enumerate() {
                // Non-finite values: NaN equals NaN at the same position only;
                // infinities equal only the same-signed infinity.
                if e.is_nan() || a.is_nan() {
                    if !(e.is_nan() && a.is_nan()) {
                        note_diff(index, format!("expected {e}, actual {a} (NaN mismatch)"));
                    }
                    continue;
                }
                if e.is_infinite() || a.is_infinite() {
                    if e != a {
                        note_diff(
                            index,
                            format!("expected {e}, actual {a} (infinite mismatch)"),
                        );
                    }
                    continue;
                }
                if !allow_out_of_range && (!(0.0..=1.0).contains(&e) || !(0.0..=1.0).contains(&a)) {
                    out_of_range_count += 1;
                    note_diff(
                        index,
                        format!("expected {e}, actual {a} (out of [0,1] range)"),
                    );
                    continue;
                }
                let diff = (f64::from(e) - f64::from(a)).abs();
                max_observed = max_observed.max(diff);
                if diff > max_abs_diff {
                    note_diff(index, format!("expected {e}, actual {a} (abs diff {diff})"));
                }
            }
        }
        _ => unreachable!("sample types were checked before tolerance comparison"),
    }

    if diff_count == 0 {
        return Vec::new();
    }
    let (index, detail) = first.unwrap_or((0, String::new()));
    let pixel = index / channels.max(1);
    let channel = index % channels.max(1);
    vec![format!(
        "pixel mismatch (tolerance {max_abs_diff}): {diff_count} differing sample(s) ({out_of_range_count} out of range), max abs diff {max_observed}; first at pixel {pixel} channel {channel}: {detail}"
    )]
}

/// Compare two metadata maps, reporting missing keys, unexpected extra keys
/// (unless listed in `ignore_keys`) and differing values.
pub fn compare_metadata(
    expected: &BTreeMap<String, String>,
    actual: &BTreeMap<String, String>,
    ignore_keys: &[String],
) -> Vec<String> {
    let ignored: BTreeSet<&str> = ignore_keys.iter().map(String::as_str).collect();
    let mut diffs = Vec::new();
    for (key, expected_value) in expected {
        if ignored.contains(key.as_str()) {
            continue;
        }
        match actual.get(key) {
            None => diffs.push(format!("missing metadata key: {key}")),
            Some(actual_value) if actual_value != expected_value => diffs.push(format!(
                "metadata key {key} differs: expected {expected_value:?}, actual {actual_value:?}"
            )),
            Some(_) => {}
        }
    }
    for key in actual.keys() {
        if ignored.contains(key.as_str()) {
            continue;
        }
        if !expected.contains_key(key) {
            diffs.push(format!("extra metadata key: {key}"));
        }
    }
    diffs
}

fn strip_ignored_keys(value: &mut serde_json::Value, ignore_keys: &BTreeSet<&str>) {
    match value {
        serde_json::Value::Object(map) => {
            map.retain(|key, _| !ignore_keys.contains(key.as_str()));
            for child in map.values_mut() {
                strip_ignored_keys(child, ignore_keys);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                strip_ignored_keys(item, ignore_keys);
            }
        }
        _ => {}
    }
}

fn join_path(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn collect_structured_diffs(
    expected: &serde_json::Value,
    actual: &serde_json::Value,
    path: &str,
    diffs: &mut Vec<String>,
) {
    if expected == actual {
        return;
    }
    let display = if path.is_empty() { "$" } else { path };
    match (expected, actual) {
        (serde_json::Value::Object(expected_map), serde_json::Value::Object(actual_map)) => {
            let keys: BTreeSet<&String> = expected_map.keys().chain(actual_map.keys()).collect();
            for key in keys {
                let child_path = join_path(path, key);
                match (expected_map.get(key), actual_map.get(key)) {
                    (Some(e), Some(a)) => collect_structured_diffs(e, a, &child_path, diffs),
                    (Some(_), None) => diffs.push(format!("key missing: {child_path}")),
                    (None, Some(_)) => diffs.push(format!("unexpected extra key: {child_path}")),
                    (None, None) => {}
                }
            }
        }
        (serde_json::Value::Array(expected_items), serde_json::Value::Array(actual_items)) => {
            if expected_items.len() != actual_items.len() {
                diffs.push(format!(
                    "{display}: array length differs: expected {}, actual {}",
                    expected_items.len(),
                    actual_items.len()
                ));
            }
            for (index, (e, a)) in expected_items.iter().zip(actual_items.iter()).enumerate() {
                let child_path = format!("{display}[{index}]");
                collect_structured_diffs(e, a, &child_path, diffs);
            }
        }
        _ => diffs.push(format!(
            "{display} differs: expected {expected}, actual {actual}"
        )),
    }
}

/// Compare two JSON documents. Keys listed in `ignore_keys` are removed
/// recursively from objects before comparison; differences are reported as
/// sorted key paths.
pub fn compare_structured(
    expected_json: &str,
    actual_json: &str,
    ignore_keys: &[String],
) -> Vec<String> {
    let mut expected: serde_json::Value = match serde_json::from_str(expected_json) {
        Ok(value) => value,
        Err(error) => return vec![format!("invalid expected JSON: {error}")],
    };
    let mut actual: serde_json::Value = match serde_json::from_str(actual_json) {
        Ok(value) => value,
        Err(error) => return vec![format!("invalid actual JSON: {error}")],
    };
    let ignored: BTreeSet<&str> = ignore_keys.iter().map(String::as_str).collect();
    if !ignored.is_empty() {
        strip_ignored_keys(&mut expected, &ignored);
        strip_ignored_keys(&mut actual, &ignored);
    }
    let mut diffs = Vec::new();
    collect_structured_diffs(&expected, &actual, "", &mut diffs);
    diffs.sort();
    diffs
}

/// Default comparison mode for an output file of `case`.
///
/// Q8/Q16 outputs are compared bit-exactly; Q16-HDRI outputs use zero
/// tolerance but permit values outside `[0, 1]`. Suites may override this with
/// the recorded `ComparisonMode`.
pub fn default_mode_for(case: &Case, _name: &str) -> ComparisonMode {
    match case.config {
        Config::Q16Hdri => ComparisonMode::PixelsTol {
            max_abs_diff: 0.0,
            allow_out_of_range: true,
        },
        Config::Q8 | Config::Q16 => ComparisonMode::PixelsExact,
    }
}

fn extension_of(name: &str) -> Option<String> {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
}

fn is_raster_extension(name: &str) -> bool {
    matches!(
        extension_of(name).as_deref(),
        Some(
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "tiff"
                | "tif"
                | "webp"
                | "bmp"
                | "pnm"
                | "ppm"
                | "pgm"
                | "pbm"
                | "pam"
        )
    )
}

enum FileVerdict {
    Diffs(Vec<String>),
    Unsupported(String),
}

fn compare_bytes(expected: &[u8], actual: &[u8], name: &str) -> Vec<String> {
    if expected == actual {
        Vec::new()
    } else {
        vec![format!(
            "binary output differs for {name}: expected {} bytes, actual {} bytes",
            expected.len(),
            actual.len()
        )]
    }
}

fn compare_one_file(file: &RecordedFile, expected: &[u8], actual: &[u8]) -> FileVerdict {
    let name = &file.name;
    if extension_of(name).as_deref() == Some("json") {
        let expected_text = match std::str::from_utf8(expected) {
            Ok(text) => text,
            Err(error) => {
                return FileVerdict::Unsupported(format!(
                    "recorded JSON fixture {name} is not UTF-8: {error}"
                ))
            }
        };
        let actual_text = match std::str::from_utf8(actual) {
            Ok(text) => text,
            Err(error) => {
                return FileVerdict::Diffs(vec![format!(
                    "candidate JSON output {name} is not UTF-8: {error}"
                )])
            }
        };
        let ignore_keys: &[String] = match &file.comparison {
            ComparisonMode::Structured { ignore_keys } => ignore_keys,
            _ => &[],
        };
        return FileVerdict::Diffs(compare_structured(expected_text, actual_text, ignore_keys));
    }
    if is_raster_extension(name) {
        let hint = extension_of(name).unwrap_or_default();
        let expected_raster = match decode_to_raster(expected, &hint) {
            Ok(raster) => raster,
            Err(error) => {
                return FileVerdict::Unsupported(format!(
                    "cannot decode recorded raster {name}: {error}"
                ))
            }
        };
        let actual_raster = match decode_to_raster(actual, &hint) {
            Ok(raster) => raster,
            Err(error) => {
                return FileVerdict::Diffs(vec![format!(
                    "cannot decode candidate raster {name}: {error}"
                )])
            }
        };
        return match &file.comparison {
            ComparisonMode::PixelsExact | ComparisonMode::PixelsTol { .. } => FileVerdict::Diffs(
                compare_rasters(&expected_raster, &actual_raster, &file.comparison),
            ),
            ComparisonMode::Binary => FileVerdict::Diffs(compare_bytes(expected, actual, name)),
            ComparisonMode::Metadata => FileVerdict::Unsupported(format!(
                "metadata comparison is not available for raster {name}"
            )),
            ComparisonMode::Structured { .. } => FileVerdict::Unsupported(format!(
                "structured comparison is not available for raster {name}"
            )),
        };
    }
    match &file.comparison {
        ComparisonMode::Binary | ComparisonMode::PixelsExact | ComparisonMode::PixelsTol { .. } => {
            FileVerdict::Diffs(compare_bytes(expected, actual, name))
        }
        ComparisonMode::Structured { ignore_keys } => {
            let expected_text = match std::str::from_utf8(expected) {
                Ok(text) => text,
                Err(error) => {
                    return FileVerdict::Unsupported(format!(
                        "recorded fixture {name} is not UTF-8: {error}"
                    ))
                }
            };
            let actual_text = match std::str::from_utf8(actual) {
                Ok(text) => text,
                Err(error) => {
                    return FileVerdict::Diffs(vec![format!(
                        "candidate output {name} is not UTF-8: {error}"
                    )])
                }
            };
            FileVerdict::Diffs(compare_structured(expected_text, actual_text, ignore_keys))
        }
        ComparisonMode::Metadata => {
            FileVerdict::Unsupported(format!("metadata comparison is not available for {name}"))
        }
    }
}

/// Full comparison of a candidate run against a recorded reference run.
///
/// Fixture hashes are verified before anything else; then process streams and
/// exit code, then the output file set, then each file according to its
/// extension and recorded comparison mode.
pub fn evaluate(recording: &RecordedOutput, recorded_dir: &Path, actual: &EngineOutput) -> Verdict {
    let mut expected_files: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    for file in &recording.files {
        let path = recorded_dir.join(&file.bytes_path);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Verdict::ErrorHarness(format!(
                    "fixture unreadable: {} ({}): {error}",
                    file.name,
                    path.display()
                ))
            }
        };
        if sha256_hex(&bytes) != file.sha256 {
            return Verdict::ErrorHarness(format!("fixture hash mismatch: {}", file.name));
        }
        expected_files.insert(file.name.as_str(), bytes);
    }

    let process_diffs = compare_process(recording, actual);
    if !process_diffs.is_empty() {
        return Verdict::Divergence(process_diffs.join("; "));
    }

    let file_set_diffs = compare_file_sets(&recording.files, &actual.files);
    if !file_set_diffs.is_empty() {
        return Verdict::Divergence(file_set_diffs.join("; "));
    }

    let mut divergences = Vec::new();
    let mut unsupported = Vec::new();
    for file in &recording.files {
        let expected = match expected_files.get(file.name.as_str()) {
            Some(bytes) => bytes,
            None => continue,
        };
        let actual_bytes = match actual.files.get(&file.name) {
            Some(bytes) => bytes,
            None => continue,
        };
        match compare_one_file(file, expected, actual_bytes) {
            FileVerdict::Diffs(diffs) => {
                for diff in diffs {
                    divergences.push(format!("{}: {diff}", file.name));
                }
            }
            FileVerdict::Unsupported(detail) => {
                unsupported.push(format!("{}: {detail}", file.name))
            }
        }
    }
    if !unsupported.is_empty() {
        return Verdict::Unsupported(unsupported.join("; "));
    }
    if !divergences.is_empty() {
        return Verdict::Divergence(divergences.join("; "));
    }
    Verdict::Pass
}
