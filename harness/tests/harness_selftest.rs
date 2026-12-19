use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use magick_harness::case::*;
use magick_harness::compare::Verdict;
use magick_harness::engine::*;
use magick_harness::report::*;
use magick_harness::suite::{load_suite, Suite};

const PPM_OK: &[u8] = b"P2\n1 1\n255\n7\n";

struct ScriptedEngine {
    files: BTreeMap<String, Vec<u8>>,
}

impl Engine for ScriptedEngine {
    fn name(&self) -> &str {
        "scripted"
    }

    fn run(&self, _case: &Case, _limits: &Limits) -> anyhow::Result<EngineOutput> {
        Ok(EngineOutput {
            stdout: vec![],
            stderr: vec![],
            exit_code: 0,
            files: self.files.clone(),
            temp_roots: vec![],
        })
    }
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

fn make_case(suite: &str, id: &str, feature: Option<&str>, variant: Option<&str>) -> Case {
    Case {
        id: id.to_string(),
        suite: suite.to_string(),
        config: Config::Q16,
        command: None,
        inputs: vec![],
        operations: vec!["out.ppm".to_string()],
        outputs: vec!["out.*".to_string()],
        expected_exit: 0,
        feature: feature.map(str::to_string),
        variant: variant.map(str::to_string),
    }
}

fn write_suite_json(dir: &Path, suite: &Suite) {
    fs::create_dir_all(dir).unwrap();
    let text = serde_json::to_string_pretty(suite).unwrap();
    fs::write(dir.join("suite.json"), format!("{text}\n")).unwrap();
}

fn make_suite_with(
    dir: &Path,
    outputs: &[(&str, &[u8])],
    feature: Option<&str>,
    variant: Option<&str>,
) -> PathBuf {
    let suite_dir = dir.join("suite");
    let suite = Suite {
        name: "selftest".to_string(),
        feature: None,
        variant: None,
        cases: vec![make_case("selftest", "case@q16", feature, variant)],
    };
    write_suite_json(&suite_dir, &suite);
    let engine = ScriptedEngine {
        files: outputs
            .iter()
            .map(|(name, bytes)| (name.to_string(), bytes.to_vec()))
            .collect(),
    };
    let recorded_dir = suite_dir.join("recorded").join("case@q16");
    record_case(
        &engine,
        &suite.cases[0],
        &Limits::default(),
        dir,
        &recorded_dir,
    )
    .unwrap();
    suite_dir
}

fn make_suite(dir: &Path, outputs: &[(&str, &[u8])]) -> PathBuf {
    make_suite_with(dir, outputs, Some("PNM*"), Some("decode"))
}

fn make_unrecorded_suite(dir: &Path) -> PathBuf {
    let suite_dir = dir.join("suite");
    let suite = Suite {
        name: "selftest".to_string(),
        feature: None,
        variant: None,
        cases: vec![make_case(
            "selftest",
            "missing@q16",
            Some("PNM*"),
            Some("decode"),
        )],
    };
    write_suite_json(&suite_dir, &suite);
    suite_dir
}

#[test]
fn harness_selftest_scenarios() {
    let d = tempfile::tempdir().unwrap();
    let suite = make_suite(d.path(), &[("out.ppm", PPM_OK)]);
    let limits = Limits {
        timeout: Duration::from_secs(5),
        ..Limits::default()
    };

    // (1) identical -> Pass, exit classification 0.
    let ok = write_script(
        d.path(),
        "ok.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nexit 0\n",
    );
    let r = run_suite(&suite, Config::Q16, &ok, &limits, None);
    assert!(matches!(r.cases[0].verdict, Verdict::Pass), "{r:?}");
    assert_eq!(r.passed, 1);
    assert_eq!(exit_code_for(&r), 0);
    let results = results_for_coverage(&r, true);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].feature, "PNM*");
    assert_eq!(results[0].variant, "decode");
    assert_eq!(results[0].fixture_id, "case@q16");
    assert_eq!(results[0].verdict, Verdict::Pass);
    assert!(results[0].sha256_checked);

    // (2) different bytes -> Divergence + Open regression fixture.
    let bad = write_script(
        d.path(),
        "bad.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n8\\n' > out.ppm\nexit 0\n",
    );
    let r = run_suite(&suite, Config::Q16, &bad, &limits, None);
    match &r.cases[0].verdict {
        Verdict::Divergence(detail) => assert!(detail.contains("pixel mismatch"), "{detail}"),
        other => panic!("expected divergence, got {other:?}"),
    }
    assert_eq!(exit_code_for(&r), 1);
    let fixtures: Vec<FixtureRecord> =
        serde_json::from_str(&fs::read_to_string(suite.join("fixtures.json")).unwrap()).unwrap();
    let entry = fixtures
        .iter()
        .find(|fixture| fixture.case_id == "case@q16")
        .expect("fixture entry for diverging case");
    assert_eq!(entry.status, FixtureStatus::Open);
    assert_eq!(entry.kind, "divergence");

    // (3) missing output -> Divergence mentioning "missing output".
    let missing = write_script(d.path(), "missing.sh", "#!/bin/sh\nexit 0\n");
    let r = run_suite(&suite, Config::Q16, &missing, &limits, None);
    match &r.cases[0].verdict {
        Verdict::Divergence(detail) if detail.contains("missing output") => {}
        other => panic!("expected missing-output divergence, got {other:?}"),
    }

    // (4) extra output -> Divergence mentioning "unexpected output".
    let extra = write_script(
        d.path(),
        "extra.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nprintf 'extra' > out.png\nexit 0\n",
    );
    let r = run_suite(&suite, Config::Q16, &extra, &limits, None);
    match &r.cases[0].verdict {
        Verdict::Divergence(detail) if detail.contains("unexpected output") => {}
        other => panic!("expected unexpected-output divergence, got {other:?}"),
    }

    // (4b) extra output outside the declared glob -> Divergence, never Pass.
    let extra_outside_glob = write_script(
        d.path(),
        "extra-outside.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nprintf 'extra' > extra.png\nexit 0\n",
    );
    let r = run_suite(&suite, Config::Q16, &extra_outside_glob, &limits, None);
    match &r.cases[0].verdict {
        Verdict::Divergence(detail) if detail.contains("unexpected output file: extra.png") => {}
        other => panic!(
            "expected unexpected-output divergence for extra.png outside glob, got {other:?}"
        ),
    }
    assert_eq!(exit_code_for(&r), 1);

    // (5) crash exit 101 for expected_exit 0 -> Divergence on exit code.
    let crash = write_script(
        d.path(),
        "crash.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nexit 101\n",
    );
    let r = run_suite(&suite, Config::Q16, &crash, &limits, None);
    match &r.cases[0].verdict {
        Verdict::Divergence(detail)
            if detail.contains("exit code differs") && detail.contains("101") => {}
        other => panic!("expected exit-code divergence, got {other:?}"),
    }

    // (6) timeout -> ErrorHarness with harness-limit: timeout.
    let slow = write_script(d.path(), "slow.sh", "#!/bin/sh\nsleep 5\nexit 0\n");
    let timeout_limits = Limits {
        timeout: Duration::from_secs(1),
        ..Limits::default()
    };
    let r = run_suite(&suite, Config::Q16, &slow, &timeout_limits, None);
    match &r.cases[0].verdict {
        Verdict::ErrorHarness(detail) if detail.contains("harness-limit: timeout") => {}
        other => panic!("expected timeout error-harness, got {other:?}"),
    }
    assert_eq!(r.errors, 1);
    assert_eq!(exit_code_for(&r), 1);

    // (7) huge output -> ErrorHarness with harness-limit: output-size.
    let huge = write_script(
        d.path(),
        "huge.sh",
        "#!/bin/sh\nprintf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' > out.ppm\nexit 0\n",
    );
    let small_limits = Limits {
        max_file_bytes: 16,
        ..Limits::default()
    };
    let r = run_suite(&suite, Config::Q16, &huge, &small_limits, None);
    match &r.cases[0].verdict {
        Verdict::ErrorHarness(detail) if detail.contains("harness-limit: output-size") => {}
        other => panic!("expected output-size error-harness, got {other:?}"),
    }

    // (8) tampered fixture -> ErrorHarness with fixture hash mismatch.
    let d2 = tempfile::tempdir().unwrap();
    let tampered_suite = make_suite(d2.path(), &[("out.ppm", PPM_OK)]);
    let tampered_ok = write_script(
        d2.path(),
        "ok.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nexit 0\n",
    );
    fs::write(
        tampered_suite
            .join("recorded")
            .join("case@q16")
            .join("out.ppm"),
        b"P2\n1 1\n255\n8\n",
    )
    .unwrap();
    let r = run_suite(&tampered_suite, Config::Q16, &tampered_ok, &limits, None);
    match &r.cases[0].verdict {
        Verdict::ErrorHarness(detail) if detail.contains("fixture hash mismatch") => {}
        other => panic!("expected fixture-hash error-harness, got {other:?}"),
    }
}

#[test]
fn descendant_holding_pipes_after_direct_exit_does_not_block() {
    let d = tempfile::tempdir().unwrap();
    let suite = make_suite(d.path(), &[("out.ppm", PPM_OK)]);
    let script = write_script(d.path(), "descendant.sh", "#!/bin/sh\nsleep 5 &\nexit 1\n");
    let limits = Limits {
        timeout: Duration::from_secs(1),
        ..Limits::default()
    };
    let start = Instant::now();
    let report = run_suite(&suite, Config::Q16, &script, &limits, None);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(3),
        "run_suite blocked on descendant for {elapsed:?}"
    );
    match &report.cases[0].verdict {
        Verdict::Divergence(detail) if detail.contains("exit code differs") => {}
        Verdict::ErrorHarness(detail) if detail.contains("harness-limit: timeout") => {}
        other => panic!("expected divergence or timeout error-harness, got {other:?}"),
    }
}

#[test]
fn suite_accepts_error_case_without_outputs_and_feature_overrides() {
    let d = tempfile::tempdir().unwrap();
    let suite_dir = d.path().join("errors");
    fs::create_dir_all(&suite_dir).unwrap();
    let json = r#"{
        "name": "errors",
        "feature": "PNG*",
        "variant": "decode",
        "cases": [
            {
                "id": "missing@q16",
                "suite": "errors",
                "config": "q16",
                "operations": ["-bogus"],
                "outputs": [],
                "expected_exit": 1
            },
            {
                "id": "override@q16",
                "suite": "errors",
                "config": "q16",
                "operations": ["out.png"],
                "outputs": ["out.*"],
                "expected_exit": 0,
                "feature": "identify",
                "variant": "invoke"
            }
        ]
    }"#;
    fs::write(suite_dir.join("suite.json"), json).unwrap();
    let suite = load_suite(&suite_dir).unwrap();
    assert_eq!(suite.feature.as_deref(), Some("PNG*"));
    assert_eq!(suite.variant.as_deref(), Some("decode"));
    assert!(suite.cases[0].outputs.is_empty());
    assert_eq!(suite.cases[0].expected_exit, 1);
    assert_eq!(suite.cases[1].feature.as_deref(), Some("identify"));
    assert_eq!(suite.cases[1].variant.as_deref(), Some("invoke"));
}

#[test]
fn results_for_coverage_requires_feature_mapping() {
    let d = tempfile::tempdir().unwrap();
    let suite = make_suite_with(d.path(), &[("out.ppm", PPM_OK)], None, None);
    let ok = write_script(
        d.path(),
        "ok.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nexit 0\n",
    );
    let limits = Limits {
        timeout: Duration::from_secs(5),
        ..Limits::default()
    };
    let r = run_suite(&suite, Config::Q16, &ok, &limits, None);
    assert!(matches!(r.cases[0].verdict, Verdict::Pass));
    assert!(results_for_coverage(&r, true).is_empty());
    assert!(r
        .notes
        .iter()
        .any(|note| note.contains("no feature mapping")));
}

#[test]
fn exit_code_classification_covers_zero_one_two() {
    let case = |verdict: Verdict| CaseReport {
        id: "c".into(),
        verdict,
        details: None,
        feature: None,
        variant: None,
        config: None,
    };
    let report = |cases: Vec<CaseReport>,
                  passed: usize,
                  divergences: usize,
                  unsupported: usize,
                  errors: usize| SuiteReport {
        suite: "s".into(),
        config: "q16".into(),
        cases,
        passed,
        divergences,
        unsupported,
        errors,
        notes: vec![],
    };
    assert_eq!(
        exit_code_for(&report(vec![case(Verdict::Pass)], 1, 0, 0, 0)),
        0
    );
    assert_eq!(
        exit_code_for(&report(
            vec![case(Verdict::Divergence("x".into()))],
            0,
            1,
            0,
            0
        )),
        1
    );
    assert_eq!(
        exit_code_for(&report(
            vec![case(Verdict::ErrorHarness("x".into()))],
            0,
            0,
            0,
            1
        )),
        1
    );
    assert_eq!(
        exit_code_for(&report(
            vec![case(Verdict::Unsupported("not recorded".into()))],
            0,
            0,
            1,
            0
        )),
        2
    );
    assert_eq!(
        exit_code_for(&report(
            vec![
                case(Verdict::Pass),
                case(Verdict::Unsupported("not recorded".into()))
            ],
            1,
            0,
            1,
            0
        )),
        2
    );
    assert_eq!(exit_code_for(&report(vec![], 0, 0, 0, 0)), 0);
}

#[test]
fn cli_compare_exit_codes_report_and_not_recorded() {
    let d = tempfile::tempdir().unwrap();
    let suite = make_suite(d.path(), &[("out.ppm", PPM_OK)]);
    let ok = write_script(
        d.path(),
        "ok.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nexit 0\n",
    );
    let bad = write_script(
        d.path(),
        "bad.sh",
        "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n8\\n' > out.ppm\nexit 0\n",
    );
    let report_path = d.path().join("report.json");
    let bin = env!("CARGO_BIN_EXE_mrs-harness");

    let output = Command::new(bin)
        .args([
            "compare",
            "--suite",
            suite.to_str().unwrap(),
            "--config",
            "q16",
            "--candidate",
            ok.to_str().unwrap(),
            "--report",
            report_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: SuiteReport =
        serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(report.passed, 1);
    assert_eq!(report.divergences, 0);
    assert_eq!(report.errors, 0);
    assert_eq!(report.unsupported, 0);
    let json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(json["cases"][0]["id"], "case@q16");
    assert!(json["cases"][0].get("details").is_some());
    assert_eq!(json["cases"][0]["verdict"]["type"], "pass");

    let summary = Command::new(bin)
        .args(["report", "--json", report_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(summary.status.success());
    let summary_text = String::from_utf8_lossy(&summary.stdout);
    assert!(summary_text.contains("passed: 1"), "{summary_text}");

    let output = Command::new(bin)
        .args([
            "compare",
            "--suite",
            suite.to_str().unwrap(),
            "--config",
            "q16",
            "--candidate",
            bad.to_str().unwrap(),
            "--report",
            report_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let report: SuiteReport =
        serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(report.divergences, 1);

    let d2 = tempfile::tempdir().unwrap();
    let missing_suite = make_unrecorded_suite(d2.path());
    let output = Command::new(bin)
        .args([
            "compare",
            "--suite",
            missing_suite.to_str().unwrap(),
            "--config",
            "q16",
            "--candidate",
            ok.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(2),
        "stdout: {} stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("not recorded"));
}

fn record_case_files(dir: &Path, case: &Case, outputs: &[(&str, &[u8])]) {
    let engine = ScriptedEngine {
        files: outputs
            .iter()
            .map(|(name, bytes)| (name.to_string(), bytes.to_vec()))
            .collect(),
    };
    record_case(
        &engine,
        case,
        &Limits::default(),
        dir,
        &dir.join("suite").join("recorded").join(&case.id),
    )
    .unwrap();
}

fn write_initial_coverage(path: &Path, feature: &str, variant: &str) {
    use magick_harness::coverage::{
        write_coverage, ConfigCoverage, CoverageEntry, CoverageFile, FeatureKind, Status,
        ALL_CONFIGS,
    };
    use magick_harness::inventory::Provenance;
    let file = CoverageFile {
        provenance: Provenance {
            reference_version: REFERENCE_VERSION.to_string(),
            commit_sha: COMMIT_SHA.to_string(),
            configs: ALL_CONFIGS
                .iter()
                .map(|config| config.as_str().to_string())
                .collect(),
            command: "harness-selftest".to_string(),
            reference_digest: None,
        },
        entries: vec![CoverageEntry {
            feature: feature.to_string(),
            kind: FeatureKind::Format,
            variants: vec![variant.to_string()],
            status: Status::NotImplemented,
            configs: ALL_CONFIGS
                .iter()
                .map(|&config| (config, ConfigCoverage::default()))
                .collect(),
        }],
    };
    write_coverage(path, &file).unwrap();
}

fn run_compare_update(
    suite: &Path,
    candidate: &Path,
    coverage: &Path,
    report: &Path,
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_mrs-harness"))
        .args([
            "compare",
            "--suite",
            suite.to_str().unwrap(),
            "--config",
            "q16",
            "--candidate",
            candidate.to_str().unwrap(),
            "--report",
            report.to_str().unwrap(),
            "--update-coverage",
            "--coverage",
            coverage.to_str().unwrap(),
        ])
        .output()
        .unwrap()
}

#[test]
fn cli_compare_update_coverage_requires_verified_recordings() {
    use magick_harness::coverage::{read_coverage, Status};

    let bin_ok_body = "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nexit 0\n";

    // (a) Healthy suite: sha256 verified -> fixture id recorded, Partial.
    let d = tempfile::tempdir().unwrap();
    let healthy_suite = make_suite(d.path(), &[("out.ppm", PPM_OK)]);
    let ok = write_script(d.path(), "ok.sh", bin_ok_body);
    let coverage = d.path().join("coverage.json");
    let report = d.path().join("report.json");
    write_initial_coverage(&coverage, "PNM*", "decode");
    let output = run_compare_update(&healthy_suite, &ok, &coverage, &report);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {} stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let file = read_coverage(&coverage).unwrap();
    assert_eq!(file.entries[0].status, Status::Partial);
    assert_eq!(
        file.entries[0]
            .configs
            .get(&Config::Q16)
            .unwrap()
            .fixture_ids,
        vec!["case@q16".to_string()]
    );

    // (b) Healthy case + tampered fixture: recordings_sha_ok must be false, so
    // the healthy Pass is not recorded and nothing is promoted.
    let d2 = tempfile::tempdir().unwrap();
    let suite_dir = d2.path().join("suite");
    let healthy = make_case("selftest", "healthy@q16", Some("PNM*"), Some("decode"));
    let tampered = make_case("selftest", "tampered@q16", Some("PNM*"), Some("decode"));
    let suite = Suite {
        name: "selftest".to_string(),
        feature: None,
        variant: None,
        cases: vec![healthy.clone(), tampered.clone()],
    };
    write_suite_json(&suite_dir, &suite);
    record_case_files(d2.path(), &healthy, &[("out.ppm", PPM_OK)]);
    record_case_files(d2.path(), &tampered, &[("out.ppm", PPM_OK)]);
    fs::write(
        suite_dir
            .join("recorded")
            .join("tampered@q16")
            .join("out.ppm"),
        b"P2\n1 1\n255\n8\n",
    )
    .unwrap();
    let ok2 = write_script(d2.path(), "ok.sh", bin_ok_body);
    let coverage2 = d2.path().join("coverage.json");
    let report2 = d2.path().join("report.json");
    write_initial_coverage(&coverage2, "PNM*", "decode");
    let output = run_compare_update(&suite_dir, &ok2, &coverage2, &report2);
    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&report2).unwrap()).unwrap();
    assert_eq!(json["passed"], 1);
    assert_eq!(json["errors"], 1);
    let file = read_coverage(&coverage2).unwrap();
    assert_eq!(file.entries[0].status, Status::NotImplemented);
    assert!(file.entries[0]
        .configs
        .get(&Config::Q16)
        .unwrap()
        .fixture_ids
        .is_empty());

    // (c) Healthy case + missing recording: the unreadable recording must make
    // recordings_sha_ok false instead of being skipped, so no promotion.
    let d3 = tempfile::tempdir().unwrap();
    let suite_dir3 = d3.path().join("suite");
    let healthy3 = make_case("selftest", "healthy@q16", Some("PNM*"), Some("decode"));
    let missing = make_case("selftest", "missing@q16", Some("PNM*"), Some("decode"));
    let suite3 = Suite {
        name: "selftest".to_string(),
        feature: None,
        variant: None,
        cases: vec![healthy3.clone(), missing],
    };
    write_suite_json(&suite_dir3, &suite3);
    record_case_files(d3.path(), &healthy3, &[("out.ppm", PPM_OK)]);
    let ok3 = write_script(d3.path(), "ok.sh", bin_ok_body);
    let coverage3 = d3.path().join("coverage.json");
    let report3 = d3.path().join("report.json");
    write_initial_coverage(&coverage3, "PNM*", "decode");
    let output = run_compare_update(&suite_dir3, &ok3, &coverage3, &report3);
    assert_eq!(output.status.code(), Some(2));
    let file = read_coverage(&coverage3).unwrap();
    assert_eq!(file.entries[0].status, Status::NotImplemented);
    assert!(file.entries[0]
        .configs
        .get(&Config::Q16)
        .unwrap()
        .fixture_ids
        .is_empty());
}
