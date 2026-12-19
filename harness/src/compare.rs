//! Comparison verdict model shared by the harness modules, and the
//! comparators used to decide equivalence between a recorded reference run and
//! a candidate run.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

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

/// Mask the whitelisted run-to-run noise in a process stream (stdout and
/// stderr share this exact normalisation).
///
/// Only these transformations are allowed:
/// 1. absolute paths rooted at `/work/`, `/tmp/<dir>/` (with `<dir>` made of
///    `[A-Za-z0-9._-]`), or the candidate run's actual temporary directory
///    roots become `<work>/<basename>`, and only when the token is at the
///    start of a line or preceded by an allowed separator (whitespace, `` ` ``,
///    `'`, `"`, `(`, `)`, `[`, `]`, `,`, `;`, `:`, `=`, `<`, `>`) — so
///    `https://host/work/x` and `foo/tmp/abc/x` are never rewritten;
/// 2. whole build-identity lines become stable markers: a line
///    `Version: ImageMagick .*` → `<version-line>`, `Copyright: .*` →
///    `<copyright-line>`, `License: https://imagemagick.org*` →
///    `<license-line>`, `Features: .*` → `<features-line>`, `Delegates ...` →
///    `<delegates-line>`, `Compiler: .*` → `<compiler-line>`;
/// 3. timing tokens `\d+\.\d+s` become `<t>`.
///
/// Every other byte is kept verbatim (help text, error messages, real content
/// lines) and masking operates directly on bytes so invalid UTF-8 sequences
/// are preserved and two distinct invalid streams can never collapse.
fn mask_process_stream(bytes: &[u8]) -> Vec<u8> {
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
            out.extend_from_slice(&mask_timings_bytes(&mask_paths_bytes(line)));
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

fn is_tmp_dir_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

fn is_path_separator(byte: u8) -> bool {
    byte.is_ascii_whitespace()
        || matches!(
            byte,
            b'`' | b'\''
                | b'"'
                | b'('
                | b')'
                | b'['
                | b']'
                | b','
                | b';'
                | b':'
                | b'='
                | b'<'
                | b'>'
        )
}

fn is_path_terminator(byte: u8) -> bool {
    is_path_separator(byte)
}

fn mask_candidate_roots(bytes: &[u8], roots: &[PathBuf]) -> Vec<u8> {
    let mut prefixes: Vec<Vec<u8>> = roots
        .iter()
        .map(|root| root.to_string_lossy().into_owned().into_bytes())
        .filter(|prefix| !prefix.is_empty())
        .collect();
    // Replace longer roots first so a root that is a prefix of another is not
    // partially rewritten.
    prefixes.sort_by_key(|prefix| std::cmp::Reverse(prefix.len()));
    prefixes.dedup();
    let mut current = bytes.to_vec();
    for prefix in prefixes {
        current = replace_all_bytes(&current, &prefix, b"/work");
    }
    current
}

fn replace_all_bytes(haystack: &[u8], needle: &[u8], replacement: &[u8]) -> Vec<u8> {
    if needle.is_empty() {
        return haystack.to_vec();
    }
    let mut out = Vec::with_capacity(haystack.len());
    let mut i = 0;
    while i < haystack.len() {
        if haystack[i..].starts_with(needle) {
            out.extend_from_slice(replacement);
            i += needle.len();
        } else {
            out.push(haystack[i]);
            i += 1;
        }
    }
    out
}

fn mask_process_stream_with_roots(bytes: &[u8], roots: &[PathBuf]) -> Vec<u8> {
    if roots.is_empty() {
        mask_process_stream(bytes)
    } else {
        mask_process_stream(&mask_candidate_roots(bytes, roots))
    }
}

/// If a `/work/...` or `/tmp/<dir>/...` token starts at `i` at a token
/// boundary, return the index of the first byte of the path remainder.
fn work_path_capture_start(bytes: &[u8], i: usize) -> Option<usize> {
    const WORK: &[u8] = b"/work/";
    const TMP: &[u8] = b"/tmp/";
    if i > 0 && !is_path_separator(bytes[i - 1]) {
        return None;
    }
    if bytes[i..].starts_with(WORK) {
        return Some(i + WORK.len());
    }
    if bytes[i..].starts_with(TMP) {
        let mut j = i + TMP.len();
        let dir_start = j;
        while j < bytes.len() && is_tmp_dir_byte(bytes[j]) {
            j += 1;
        }
        if j > dir_start && j < bytes.len() && bytes[j] == b'/' {
            return Some(j + 1);
        }
    }
    None
}

fn mask_paths_bytes(line: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        if let Some(start) = work_path_capture_start(line, i) {
            let mut end = start;
            while end < line.len() && !is_path_terminator(line[end]) {
                end += 1;
            }
            let basename_start = line[start..end]
                .iter()
                .rposition(|&b| b == b'/')
                .map_or(start, |position| start + position + 1);
            if end > basename_start {
                out.extend_from_slice(b"<work>/");
                out.extend_from_slice(&line[basename_start..end]);
                i = end;
                continue;
            }
        }
        out.push(line[i]);
        i += 1;
    }
    out
}

fn mask_timings_bytes(line: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        if line[i].is_ascii_digit() {
            let mut j = i;
            while j < line.len() && line[j].is_ascii_digit() {
                j += 1;
            }
            if j < line.len() && line[j] == b'.' {
                let mut k = j + 1;
                while k < line.len() && line[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 && k < line.len() && line[k] == b's' {
                    out.extend_from_slice(b"<t>");
                    i = k + 1;
                    continue;
                }
            }
        }
        out.push(line[i]);
        i += 1;
    }
    out
}

/// Compare the process-level outputs: stdout and stderr after byte-safe
/// whitelisted-noise masking, plus the exit code.
pub fn compare_process(expected: &RecordedOutput, actual: &EngineOutput) -> Vec<String> {
    let mut diffs = Vec::new();
    let masked_stdout_expected = mask_process_stream(&expected.stdout);
    let masked_stdout_actual = mask_process_stream_with_roots(&actual.stdout, &actual.temp_roots);
    if masked_stdout_expected != masked_stdout_actual {
        diffs.push(format!(
            "stdout differs after masking: expected {} bytes, actual {} bytes",
            masked_stdout_expected.len(),
            masked_stdout_actual.len()
        ));
    }
    if expected.exit_code != actual.exit_code {
        diffs.push(format!(
            "exit code differs: expected {}, actual {}",
            expected.exit_code, actual.exit_code
        ));
    }
    let masked_expected = mask_process_stream(&expected.stderr);
    let masked_actual = mask_process_stream_with_roots(&actual.stderr, &actual.temp_roots);
    if masked_expected != masked_actual {
        diffs.push(format!(
            "stderr differs after masking: expected {:?}, actual {:?}",
            String::from_utf8_lossy(&masked_expected),
            String::from_utf8_lossy(&masked_actual)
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
            diffs.push(format!("unexpected output file: {name}"));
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
    if let ComparisonMode::PixelsTol { max_abs_diff, .. } = mode {
        if !max_abs_diff.is_finite() || *max_abs_diff < 0.0 {
            return vec![format!(
                "invalid comparison tolerance: max_abs_diff must be finite and non-negative, got {max_abs_diff}"
            )];
        }
    }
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

fn comparison_mode_name(mode: &ComparisonMode) -> &'static str {
    match mode {
        ComparisonMode::PixelsExact => "PixelsExact",
        ComparisonMode::PixelsTol { .. } => "PixelsTol",
        ComparisonMode::Metadata => "Metadata",
        ComparisonMode::Structured { .. } => "Structured",
        ComparisonMode::Binary => "Binary",
    }
}

fn compare_raster_files(
    name: &str,
    expected: &[u8],
    actual: &[u8],
    mode: &ComparisonMode,
) -> FileVerdict {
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
    FileVerdict::Diffs(compare_rasters(&expected_raster, &actual_raster, mode))
}

/// Compare one recorded file against the candidate bytes.
///
/// The recorded `file.comparison` mode takes precedence over the extension:
/// - `Structured { ignore_keys }` parses both sides as JSON and compares them
///   with the listed keys ignored (on a `.json` file or any other name);
/// - `Binary` compares raw bytes;
/// - `PixelsExact` / `PixelsTol` decode raster extensions and compare the
///   canonical rasters; on a `.json` file they are `Unsupported` (incompatible
///   mode), and on a non-raster extension they fall back to raw byte equality;
/// - `Metadata` is `Unsupported` (no metadata extractor in Phase 1).
///
/// Decoding distinction: an undecodable **recorded fixture** is `Unsupported`
/// (the harness cannot compare against it), while an undecodable **candidate
/// output** is a `Diffs`/divergence (corrupted candidate output).
fn compare_one_file(file: &RecordedFile, expected: &[u8], actual: &[u8]) -> FileVerdict {
    let name = &file.name;
    let is_json = extension_of(name).as_deref() == Some("json");
    match &file.comparison {
        ComparisonMode::Structured { ignore_keys } => {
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
            FileVerdict::Diffs(compare_structured(expected_text, actual_text, ignore_keys))
        }
        ComparisonMode::Binary => FileVerdict::Diffs(compare_bytes(expected, actual, name)),
        ComparisonMode::PixelsExact | ComparisonMode::PixelsTol { .. } => {
            if is_json {
                return FileVerdict::Unsupported(format!(
                    "comparison mode {} incompatible with JSON file {name}",
                    comparison_mode_name(&file.comparison)
                ));
            }
            if is_raster_extension(name) {
                compare_raster_files(name, expected, actual, &file.comparison)
            } else {
                FileVerdict::Diffs(compare_bytes(expected, actual, name))
            }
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
/// recorded `ComparisonMode` (which takes precedence over file extension, see
/// `compare_one_file`). A recorded fixture that cannot be decoded yields
/// `Unsupported`; a candidate output that cannot be decoded yields
/// `Divergence`. Recorded `PixelsTol` tolerances that are NaN, infinite or
/// negative are rejected as a `Divergence` by `compare_rasters`.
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
