use magick_harness::case::*;
use magick_harness::engine::*;
use magick_harness::suite::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct FakeEngine;
impl Engine for FakeEngine {
    fn name(&self) -> &str {
        "fake"
    }
    fn run(&self, _case: &Case, _limits: &Limits) -> anyhow::Result<EngineOutput> {
        Ok(EngineOutput {
            stdout: b"ok".to_vec(),
            stderr: vec![],
            exit_code: 0,
            files: BTreeMap::from([("out.png".to_string(), vec![1, 2, 3])]),
            temp_roots: vec![],
        })
    }
}

#[test]
fn config_roundtrips_lowercase() {
    assert_eq!(
        serde_json::to_string(&Config::Q16Hdri).unwrap(),
        "\"q16-hdri\""
    );
    assert_eq!(
        serde_json::from_str::<Config>("\"q8\"").unwrap(),
        Config::Q8
    );
    assert_eq!(Config::Q16Hdri.as_str(), "q16-hdri");
}

#[test]
fn config_as_str_matches_serde_names() {
    for config in [Config::Q8, Config::Q16, Config::Q16Hdri] {
        assert_eq!(
            serde_json::to_string(&config).unwrap(),
            format!("\"{}\"", config.as_str())
        );
    }
}

#[test]
fn record_writes_files_verifies_hash_and_uses_unique_dirs() {
    let corpus = tempfile::tempdir().unwrap();
    let c = Case {
        id: "demo@q16".into(),
        suite: "demo".into(),
        config: Config::Q16,
        command: None,
        inputs: vec![],
        operations: vec!["-resize".into(), "50%".into()],
        outputs: vec!["out.png".into()],
        expected_exit: 0,
        feature: None,
        variant: None,
    };
    let o1 = tempfile::tempdir().unwrap();
    let o2 = tempfile::tempdir().unwrap();
    let rec = record_case(
        &FakeEngine,
        &c,
        &Limits::default(),
        corpus.path(),
        o1.path(),
    )
    .unwrap();
    assert_eq!(rec.files.len(), 1);
    let sha = magick_harness::corpus::sha256_file(&o1.path().join("out.png"));
    assert_eq!(rec.files[0].sha256, sha);
    let rec2 = record_case(
        &FakeEngine,
        &c,
        &Limits::default(),
        corpus.path(),
        o2.path(),
    )
    .unwrap();
    assert_eq!(rec2.files[0].sha256, rec.files[0].sha256);
    assert!(fs::read_to_string(o1.path().join("recording.json"))
        .unwrap()
        .contains("\"suite\": \"demo\""));
}

#[test]
fn record_case_writes_streams_and_recording_metadata() {
    let corpus = tempfile::tempdir().unwrap();
    fs::write(corpus.path().join("in.ppm"), b"P2\n1 1\n255\n7\n").unwrap();
    let case = Case {
        id: "meta@q16".into(),
        suite: "demo".into(),
        config: Config::Q16,
        command: None,
        inputs: vec!["in.ppm".into()],
        operations: vec!["-resize".into(), "50%".into()],
        outputs: vec!["out.ppm".into()],
        expected_exit: 0,
        feature: None,
        variant: None,
    };
    let out = tempfile::tempdir().unwrap();
    let recorded = record_case(
        &FakeEngine,
        &case,
        &Limits::default(),
        corpus.path(),
        out.path(),
    )
    .unwrap();
    assert_eq!(recorded.files[0].bytes_path, "out.png");
    assert_eq!(recorded.files[0].comparison, ComparisonMode::PixelsExact);

    let rec: Recording =
        serde_json::from_str(&fs::read_to_string(out.path().join("recording.json")).unwrap())
            .unwrap();
    assert_eq!(rec.case, case);
    assert_eq!(rec.provenance.reference_version, "7.1.2-38");
    assert_eq!(rec.provenance.configs, vec!["q16".to_string()]);
    assert_eq!(rec.limits, Limits::default());
    assert_eq!(rec.recorded_output(), recorded);
    assert_eq!(fs::read(out.path().join("stdout")).unwrap(), b"ok");
    assert_eq!(fs::read(out.path().join("stderr")).unwrap(), b"");
    assert_eq!(rec.files[0].sha256, recorded.files[0].sha256);
}

#[test]
fn record_case_uses_hdri_tolerance_mode_for_rasters() {
    let corpus = tempfile::tempdir().unwrap();
    let case = Case {
        id: "hdri@q16-hdri".into(),
        suite: "demo".into(),
        config: Config::Q16Hdri,
        command: None,
        inputs: vec![],
        operations: vec![],
        outputs: vec!["out.png".into()],
        expected_exit: 0,
        feature: None,
        variant: None,
    };
    let out = tempfile::tempdir().unwrap();
    let recorded = record_case(
        &FakeEngine,
        &case,
        &Limits::default(),
        corpus.path(),
        out.path(),
    )
    .unwrap();
    assert_eq!(
        recorded.files[0].comparison,
        ComparisonMode::PixelsTol {
            max_abs_diff: 0.0,
            allow_out_of_range: true,
        }
    );
}

#[test]
fn record_case_resolves_inputs_from_corpus_dir() {
    let corpus = tempfile::tempdir().unwrap();
    fs::write(corpus.path().join("pic.ppm"), b"P2\n1 1\n255\n1 2 3\n").unwrap();
    struct CaptureEngine(Mutex<Vec<String>>);
    impl Engine for CaptureEngine {
        fn name(&self) -> &str {
            "capture"
        }
        fn run(&self, case: &Case, _limits: &Limits) -> anyhow::Result<EngineOutput> {
            *self.0.lock().unwrap() = case.inputs.clone();
            Ok(EngineOutput {
                stdout: vec![],
                stderr: vec![],
                exit_code: 0,
                files: BTreeMap::new(),
                temp_roots: vec![],
            })
        }
    }
    let engine = CaptureEngine(Mutex::new(Vec::new()));
    let case = Case {
        id: "cap@q16".into(),
        suite: "demo".into(),
        config: Config::Q16,
        command: None,
        inputs: vec!["pic.ppm".into()],
        operations: vec![],
        outputs: vec!["out.*".into()],
        expected_exit: 0,
        feature: None,
        variant: None,
    };
    let out = tempfile::tempdir().unwrap();
    record_case(
        &engine,
        &case,
        &Limits::default(),
        corpus.path(),
        out.path(),
    )
    .unwrap();
    let seen = engine.0.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(Path::new(&seen[0]).is_absolute());
    assert!(seen[0].ends_with("pic.ppm"));
    assert!(Path::new(&seen[0]).is_file());

    let missing = Case {
        id: "missing@q16".into(),
        inputs: vec!["nope.ppm".into()],
        ..case
    };
    let err = record_case(
        &engine,
        &missing,
        &Limits::default(),
        corpus.path(),
        out.path(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("input not found"));
}

#[test]
fn limit_error_markers_are_first_line() {
    assert_eq!(limit_marker(LimitKind::Timeout), "harness-limit: timeout");
    assert_eq!(limit_marker(LimitKind::Memory), "harness-limit: memory");
    assert_eq!(
        limit_marker(LimitKind::OutputSize),
        "harness-limit: output-size"
    );
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).unwrap();
    path
}

fn script_case() -> Case {
    Case {
        id: "script@q16".into(),
        suite: "demo".into(),
        config: Config::Q16,
        command: None,
        inputs: vec![],
        operations: vec![],
        outputs: vec!["out.ppm".into()],
        expected_exit: 0,
        feature: None,
        variant: None,
    }
}

#[test]
fn candidate_runs_in_unique_temp_dirs_and_collects_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let script = write_script(
        dir.path(),
        "ok.sh",
        "#!/bin/sh\npwd\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nexit 0\n",
    );
    let engine = CandidateEngine { binary: script };
    let case = script_case();
    let first = engine.run(&case, &Limits::default()).unwrap();
    let second = engine.run(&case, &Limits::default()).unwrap();
    assert_eq!(first.exit_code, 0);
    assert_eq!(
        first.files.get("out.ppm").map(Vec::as_slice),
        Some(b"P2\n1 1\n255\n7\n".as_slice())
    );
    assert_eq!(first.stderr, b"");
    assert_ne!(first.stdout, second.stdout, "temp dirs must be unique");
    assert_eq!(first.files, second.files);
    assert!(String::from_utf8(first.stdout).unwrap().contains("out"));
}

#[test]
fn candidate_reports_temp_roots_and_stderr_paths_mask_as_work() {
    let dir = tempfile::tempdir().unwrap();
    let script = write_script(
        dir.path(),
        "err.sh",
        "#!/bin/sh\nparent=$(dirname \"$(pwd)\")\nprintf 'magick: unable to open image ' >&2\nprintf '`%s/in/image.png' \"$parent\" >&2\nprintf \"'\" >&2\nprintf ': No such file or directory\\n' >&2\nexit 1\n",
    );
    let engine = CandidateEngine { binary: script };
    let output = engine.run(&script_case(), &Limits::default()).unwrap();
    assert_eq!(output.exit_code, 1);
    assert!(!output.temp_roots.is_empty());
    let root = output.temp_roots[0].to_string_lossy().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&root),
        "stderr {stderr:?} should contain {root:?}"
    );
    let expected = RecordedOutput {
        stdout: vec![],
        stderr: b"magick: unable to open image `/work/in/image.png': No such file or directory\n"
            .to_vec(),
        exit_code: 1,
        files: vec![],
    };
    let diffs = magick_harness::compare::compare_process(&expected, &output);
    assert!(diffs.is_empty(), "{diffs:?}");
}

#[test]
fn candidate_timeout_is_killed_and_marked() {
    let dir = tempfile::tempdir().unwrap();
    let script = write_script(dir.path(), "sleep.sh", "#!/bin/sh\nsleep 10\n");
    let engine = CandidateEngine { binary: script };
    let limits = Limits {
        timeout: Duration::from_millis(250),
        ..Limits::default()
    };
    let start = Instant::now();
    let err = engine.run(&script_case(), &limits).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(5));
    let text = err.to_string();
    assert_eq!(text.lines().next(), Some("harness-limit: timeout"));
}

#[test]
fn candidate_output_file_size_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let script = write_script(
        dir.path(),
        "big.sh",
        "#!/bin/sh\nprintf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' > out.ppm\n",
    );
    let engine = CandidateEngine { binary: script };
    let limits = Limits {
        max_file_bytes: 16,
        ..Limits::default()
    };
    let err = engine.run(&script_case(), &limits).unwrap_err();
    assert_eq!(
        err.to_string().lines().next(),
        Some("harness-limit: output-size")
    );
}

#[test]
fn candidate_stream_size_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let script = write_script(
        dir.path(),
        "loud.sh",
        "#!/bin/sh\nprintf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'\n",
    );
    let engine = CandidateEngine { binary: script };
    let limits = Limits {
        timeout: Duration::from_secs(10),
        max_file_bytes: 16,
        ..Limits::default()
    };
    let err = engine.run(&script_case(), &limits).unwrap_err();
    assert_eq!(
        err.to_string().lines().next(),
        Some("harness-limit: output-size")
    );
}

#[test]
fn candidate_memory_limit_is_enforced() {
    let python_ok = std::process::Command::new("python3")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if !python_ok {
        eprintln!("python3 unavailable; skipping memory limit test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = write_script(
        dir.path(),
        "mem.sh",
        "#!/bin/sh\nexec python3 -c 'import time; x = bytearray(96*1024*1024); x[::4096] = b\"x\" * len(x[::4096]); time.sleep(5)'\n",
    );
    let engine = CandidateEngine { binary: script };
    let limits = Limits {
        memory_bytes: 16 * 1024 * 1024,
        timeout: Duration::from_secs(10),
        ..Limits::default()
    };
    let err = engine.run(&script_case(), &limits).unwrap_err();
    assert_eq!(
        err.to_string().lines().next(),
        Some("harness-limit: memory")
    );
}

#[test]
fn suite_loads_validates_and_filters_configs() {
    let dir = tempfile::tempdir().unwrap();
    let suite_dir = dir.path().join("demo");
    fs::create_dir_all(&suite_dir).unwrap();
    let json = r#"{
        "name": "demo",
        "cases": [
            {"id": "a@q16", "suite": "demo", "config": "q16", "operations": ["-resize", "50%"], "outputs": ["out.png"]},
            {"id": "a@q8", "suite": "demo", "config": "q8", "operations": ["out.png"]}
        ]
    }"#;
    fs::write(suite_dir.join("suite.json"), json).unwrap();
    let suite = load_suite(&suite_dir).unwrap();
    assert_eq!(suite.name, "demo");
    assert_eq!(suite.cases.len(), 2);
    assert_eq!(suite.cases[1].outputs, vec!["out.*".to_string()]);
    assert_eq!(suite.cases[1].expected_exit, 0);
    assert!(suite.cases[1].inputs.is_empty());
    assert_eq!(suite.cases_for_config(Config::Q16).unwrap().len(), 1);
    assert!(suite.cases_for_config(Config::Q16Hdri).is_err());

    let dirs = list_suites(dir.path()).unwrap();
    assert_eq!(dirs, vec![suite_dir.clone()]);
}

#[test]
fn suite_rejects_duplicate_ids_and_mismatched_suite_names() {
    let dir = tempfile::tempdir().unwrap();
    let dup = r#"{
        "name": "demo",
        "cases": [
            {"id": "dup@q16", "suite": "demo", "config": "q16", "operations": ["out.png"]},
            {"id": "dup@q16", "suite": "demo", "config": "q8", "operations": ["out.png"]}
        ]
    }"#;
    fs::write(dir.path().join("suite.json"), dup).unwrap();
    let err = load_suite(dir.path()).unwrap_err();
    assert!(format!("{err:#}").contains("duplicate case id"));

    let mismatch = r#"{
        "name": "demo",
        "cases": [{"id": "c@q16", "suite": "other", "config": "q16"}]
    }"#;
    fs::write(dir.path().join("suite.json"), mismatch).unwrap();
    assert!(load_suite(dir.path()).is_err());

    let unsafe_id = r#"{
        "name": "demo",
        "cases": [{"id": "../c@q16", "suite": "demo", "config": "q16"}]
    }"#;
    fs::write(dir.path().join("suite.json"), unsafe_id).unwrap();
    assert!(load_suite(dir.path()).is_err());
}

#[test]
fn suite_validates_resolvable_output_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let glob_with_template = r#"{
        "name": "demo",
        "cases": [{
            "id": "gif@q16",
            "suite": "demo",
            "config": "q16",
            "operations": ["-resize", "50%", "out-%d.png"],
            "outputs": ["out-*.png"]
        }]
    }"#;
    fs::write(dir.path().join("suite.json"), glob_with_template).unwrap();
    let suite = load_suite(dir.path()).unwrap();
    assert_eq!(suite.cases[0].outputs, vec!["out-*.png".to_string()]);

    let glob_without_template = r#"{
        "name": "demo",
        "cases": [{
            "id": "gif@q16",
            "suite": "demo",
            "config": "q16",
            "operations": ["-resize", "50%"],
            "outputs": ["out-*.png"]
        }]
    }"#;
    fs::write(dir.path().join("suite.json"), glob_without_template).unwrap();
    let err = load_suite(dir.path()).unwrap_err();
    assert!(format!("{err:#}").contains("no resolvable output argument"));

    let literal_with_percent_op = r#"{
        "name": "demo",
        "cases": [{
            "id": "resize@q16",
            "suite": "demo",
            "config": "q16",
            "operations": ["-resize", "50%"],
            "outputs": ["out.png"]
        }]
    }"#;
    fs::write(dir.path().join("suite.json"), literal_with_percent_op).unwrap();
    load_suite(dir.path()).unwrap();
}

#[test]
fn suite_accepts_command_case_without_outputs_and_rejects_invalid_command() {
    let dir = tempfile::tempdir().unwrap();
    let identify = r#"{
        "name": "identify",
        "cases": [{
            "id": "identify-png@q16",
            "suite": "identify",
            "config": "q16",
            "command": "identify",
            "inputs": ["png-rgb@q16"],
            "operations": ["-format", "%m %wx%h"],
            "outputs": [],
            "expected_exit": 0
        }]
    }"#;
    fs::write(dir.path().join("suite.json"), identify).unwrap();
    let suite = load_suite(dir.path()).unwrap();
    assert_eq!(suite.cases[0].command.as_deref(), Some("identify"));
    assert!(suite.cases[0].outputs.is_empty());

    let bad = r#"{
        "name": "identify",
        "cases": [{
            "id": "bad@q16",
            "suite": "identify",
            "config": "q16",
            "command": "../identify",
            "outputs": []
        }]
    }"#;
    fs::write(dir.path().join("suite.json"), bad).unwrap();
    let err = load_suite(dir.path()).unwrap_err();
    assert!(format!("{err:#}").contains("invalid command"));

    // Without a command or non-zero exit, empty outputs remain invalid.
    let no_outputs = r#"{
        "name": "demo",
        "cases": [{
            "id": "c@q16",
            "suite": "demo",
            "config": "q16",
            "outputs": []
        }]
    }"#;
    fs::write(dir.path().join("suite.json"), no_outputs).unwrap();
    let err = load_suite(dir.path()).unwrap_err();
    assert!(format!("{err:#}").contains("no resolvable output argument"));
}

#[test]
fn record_provenance_includes_reference_digest_when_engine_provides_one() {
    struct DigestEngine;
    impl Engine for DigestEngine {
        fn name(&self) -> &str {
            "ref"
        }
        fn run(&self, _case: &Case, _limits: &Limits) -> anyhow::Result<EngineOutput> {
            Ok(EngineOutput {
                stdout: vec![],
                stderr: vec![],
                exit_code: 0,
                files: BTreeMap::new(),
                temp_roots: vec![],
            })
        }
        fn reference_digest(&self, _config: Config) -> Option<String> {
            Some("repo@sha256:deadbeef".to_string())
        }
    }
    let corpus = tempfile::tempdir().unwrap();
    let case = Case {
        id: "id@q16".into(),
        suite: "identify".into(),
        config: Config::Q16,
        command: Some("identify".into()),
        inputs: vec![],
        operations: vec![],
        outputs: vec![],
        expected_exit: 0,
        feature: None,
        variant: None,
    };
    let out = tempfile::tempdir().unwrap();
    record_case(
        &DigestEngine,
        &case,
        &Limits::default(),
        corpus.path(),
        out.path(),
    )
    .unwrap();
    let rec: Recording =
        serde_json::from_str(&fs::read_to_string(out.path().join("recording.json")).unwrap())
            .unwrap();
    assert_eq!(
        rec.provenance.reference_digest.as_deref(),
        Some("repo@sha256:deadbeef")
    );
}

#[test]
fn digests_file_loads_all_configs() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docker/pin/digests.txt");
    let digests = load_digests(&path).unwrap();
    for config in [Config::Q8, Config::Q16, Config::Q16Hdri] {
        let reference = digests.get(&config).unwrap();
        assert!(reference.starts_with("ghcr.io/hermespromox/magick-rs-ref@sha256:"));
    }
}

#[test]
fn record_engine_must_be_ref() {
    // The CLI rejects non-ref engines before touching docker; checked here
    // through the same guard message contract used by main.rs.
    let suite = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_mrs-harness"))
        .args([
            "record",
            "--suite",
            suite.path().to_str().unwrap(),
            "--config",
            "q16",
            "--engine",
            "candidate",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("requires --engine ref"));
}
