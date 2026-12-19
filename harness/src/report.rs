//! Suite runner, machine-readable reports, regression fixtures and
//! VerifiedResult extraction for coverage.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::case::{Case, Config, Limits, Recording};
use crate::compare::{evaluate, Verdict};
use crate::coverage::VerifiedResult;
use crate::engine::{CandidateEngine, Engine};
use crate::suite::{load_suite, Suite};

/// Lifecycle status of a committed regression fixture.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum FixtureStatus {
    Open,
    Fixed,
    Wontfix,
}

/// One entry of `suites/<suite>/fixtures.json`.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct FixtureRecord {
    pub case_id: String,
    pub kind: String,
    pub reference: String,
    pub actual_summary: String,
    pub status: FixtureStatus,
    pub rationale: Option<String>,
}

/// Append a regression fixture to `<suite_dir>/fixtures.json`, ignoring a
/// duplicate `case_id` and keeping entries sorted by `case_id`.
pub fn write_fixture(suite_dir: &Path, fixture: &FixtureRecord) -> io::Result<()> {
    let path = suite_dir.join("fixtures.json");
    let mut records: Vec<FixtureRecord> = match fs::read(&path) {
        Ok(bytes) => {
            if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
                Vec::new()
            } else {
                serde_json::from_slice(&bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    if !records
        .iter()
        .any(|record| record.case_id == fixture.case_id)
    {
        records.push(fixture.clone());
    }
    records.sort_by(|left, right| left.case_id.cmp(&right.case_id));
    let text = serde_json::to_string_pretty(&records).map_err(io::Error::other)?;
    fs::write(&path, format!("{text}\n"))
}

/// One case result inside a `SuiteReport`.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct CaseReport {
    pub id: String,
    pub verdict: Verdict,
    #[serde(default)]
    pub details: Option<String>,
    /// Coverage metadata derived from the suite file; not serialised.
    #[serde(skip)]
    pub feature: Option<String>,
    #[serde(skip)]
    pub variant: Option<String>,
    #[serde(skip)]
    pub config: Option<Config>,
}

/// Machine-readable result of running one suite for one configuration.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct SuiteReport {
    pub suite: String,
    pub config: String,
    pub cases: Vec<CaseReport>,
    pub passed: usize,
    pub divergences: usize,
    pub unsupported: usize,
    pub errors: usize,
    /// Human-oriented warnings (e.g. missing feature mapping, skipped cases).
    #[serde(skip)]
    pub notes: Vec<String>,
}

fn verdict_detail(verdict: &Verdict) -> Option<String> {
    match verdict {
        Verdict::Pass => None,
        Verdict::Divergence(detail)
        | Verdict::Unsupported(detail)
        | Verdict::ErrorHarness(detail) => Some(detail.clone()),
    }
}

fn fixture_reference(recording: &Recording) -> String {
    format!(
        "recorded reference exit {} with {} file(s)",
        recording.exit_code,
        recording.files.len()
    )
}

fn evaluate_case(
    case: &Case,
    recorded_dir: &Path,
    candidate: &Path,
    limits: &Limits,
) -> (Verdict, Option<String>) {
    let recording_path = recorded_dir.join("recording.json");
    let text = match fs::read_to_string(&recording_path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return (Verdict::Unsupported("not recorded".to_string()), None)
        }
        Err(error) => {
            return (
                Verdict::ErrorHarness(format!(
                    "cannot read recording {}: {error}",
                    recording_path.display()
                )),
                None,
            )
        }
    };
    let recording: Recording = match serde_json::from_str(&text) {
        Ok(recording) => recording,
        Err(error) => {
            return (
                Verdict::ErrorHarness(format!(
                    "invalid recording {}: {error}",
                    recording_path.display()
                )),
                None,
            )
        }
    };
    let reference = fixture_reference(&recording);
    let engine = CandidateEngine {
        binary: candidate.to_path_buf(),
    };
    let actual = match engine.run(case, limits) {
        Ok(actual) => actual,
        Err(error) => return (Verdict::ErrorHarness(error.to_string()), Some(reference)),
    };
    let verdict = evaluate(&recording.recorded_output(), recorded_dir, &actual);
    (verdict, Some(reference))
}

fn verdict_summary(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Pass => "pass".to_string(),
        Verdict::Divergence(detail) => format!("divergence: {detail}"),
        Verdict::Unsupported(detail) => format!("unsupported: {detail}"),
        Verdict::ErrorHarness(detail) => format!("error-harness: {detail}"),
    }
}

/// Run every case of `suite_dir` matching `config` (and `filter`, a substring
/// of the case id) against `candidate`, comparing against
/// `<suite_dir>/recorded/<case-id>/recording.json`.
///
/// Cases belonging to another configuration are skipped and noted in
/// `SuiteReport::notes`. Missing recordings yield `Unsupported("not recorded")`.
/// Any engine error (including limit markers) yields `ErrorHarness`. Every
/// `Divergence` appends an `Open` regression fixture to
/// `<suite_dir>/fixtures.json`.
pub fn run_suite(
    suite_dir: &Path,
    config: Config,
    candidate: &Path,
    limits: &Limits,
    filter: Option<&str>,
) -> SuiteReport {
    let dir = if suite_dir.is_file() {
        suite_dir
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    } else {
        suite_dir.to_path_buf()
    };
    let suite = match load_suite(&dir) {
        Ok(suite) => suite,
        Err(error) => {
            let detail = format!("failed to load suite: {error:#}");
            return SuiteReport {
                suite: dir
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("unknown")
                    .to_string(),
                config: config.as_str().to_string(),
                cases: vec![CaseReport {
                    id: "__suite__".to_string(),
                    verdict: Verdict::ErrorHarness(detail.clone()),
                    details: Some(detail),
                    feature: None,
                    variant: None,
                    config: Some(config),
                }],
                passed: 0,
                divergences: 0,
                unsupported: 0,
                errors: 1,
                notes: Vec::new(),
            };
        }
    };

    let other_configs = suite
        .cases
        .iter()
        .filter(|case| case.config != config)
        .count();
    let mut notes = Vec::new();
    if other_configs > 0 {
        notes.push(format!(
            "{other_configs} case(s) for other configs skipped; selected config {}",
            config.as_str()
        ));
    }

    let selected: Vec<Case> = suite
        .cases
        .iter()
        .filter(|case| case.config == config)
        .filter(|case| filter.is_none_or(|needle| case.id.contains(needle)))
        .cloned()
        .collect();

    let mut cases = Vec::with_capacity(selected.len());
    let mut passed = 0usize;
    let mut divergences = 0usize;
    let mut unsupported = 0usize;
    let mut errors = 0usize;

    for case in &selected {
        let recorded_dir = dir.join("recorded").join(&case.id);
        let (mut verdict, reference) = evaluate_case(case, &recorded_dir, candidate, limits);
        if let Verdict::Divergence(detail) = &verdict {
            let fixture = FixtureRecord {
                case_id: case.id.clone(),
                kind: "divergence".to_string(),
                reference: reference.unwrap_or_else(|| case.id.clone()),
                actual_summary: detail.clone(),
                status: FixtureStatus::Open,
                rationale: None,
            };
            if let Err(error) = write_fixture(&dir, &fixture) {
                verdict = Verdict::ErrorHarness(format!(
                    "failed to write regression fixture for {}: {error}",
                    case.id
                ));
            }
        }
        match &verdict {
            Verdict::Pass => passed += 1,
            Verdict::Divergence(_) => divergences += 1,
            Verdict::Unsupported(_) => unsupported += 1,
            Verdict::ErrorHarness(_) => errors += 1,
        }
        let feature = case.feature.clone().or_else(|| suite.feature.clone());
        if feature.is_none() {
            notes.push(format!(
                "case {} has no feature mapping in suite.json; omitted from coverage results",
                case.id
            ));
        }
        let variant = Some(
            case.variant
                .clone()
                .or_else(|| suite.variant.clone())
                .unwrap_or_else(|| "invoke".to_string()),
        );
        cases.push(CaseReport {
            id: case.id.clone(),
            details: verdict_detail(&verdict),
            verdict,
            feature,
            variant,
            config: Some(case.config),
        });
    }

    SuiteReport {
        suite: suite.name,
        config: config.as_str().to_string(),
        cases,
        passed,
        divergences,
        unsupported,
        errors,
        notes,
    }
}

fn parse_config(name: &str) -> Option<Config> {
    match name {
        "q8" => Some(Config::Q8),
        "q16" => Some(Config::Q16),
        "q16-hdri" => Some(Config::Q16Hdri),
        _ => None,
    }
}

fn fallback_suite(name: &str) -> Option<Suite> {
    if name.is_empty() {
        return None;
    }
    let candidates = [
        PathBuf::from("suites").join(name),
        Path::new(".").join(name),
    ];
    candidates.iter().find_map(|path| load_suite(path).ok())
}

/// Extract `VerifiedResult`s from a report for the coverage matrix.
///
/// A result is emitted only for cases that carry a `feature` mapping (case
/// field wins over the suite-level field). Cases without a feature are skipped
/// and are reported by `run_suite` through `SuiteReport::notes`. The variant is
/// the case/suite `variant`, defaulting to `invoke`. `recordings_sha_ok` is
/// propagated as `sha256_checked`.
pub fn results_for_coverage(report: &SuiteReport, recordings_sha_ok: bool) -> Vec<VerifiedResult> {
    let report_config = parse_config(&report.config);
    let fallback = if report.cases.iter().all(|case| case.feature.is_none()) {
        fallback_suite(&report.suite)
    } else {
        None
    };
    let mut results = Vec::new();
    for case_report in &report.cases {
        let (feature, variant, config) = match (&case_report.feature, case_report.config) {
            (Some(feature), Some(config)) => (
                Some(feature.clone()),
                case_report.variant.clone(),
                Some(config),
            ),
            (Some(feature), None) => (
                Some(feature.clone()),
                case_report.variant.clone(),
                report_config.or(Some(Config::Q16)),
            ),
            _ => match &fallback {
                Some(suite) => {
                    let case = suite.cases.iter().find(|case| case.id == case_report.id);
                    let feature = case
                        .and_then(|case| case.feature.clone().or_else(|| suite.feature.clone()));
                    let variant = case
                        .and_then(|case| case.variant.clone().or_else(|| suite.variant.clone()));
                    let config = case
                        .map(|case| case.config)
                        .or(report_config)
                        .or(Some(Config::Q16));
                    (feature, variant, config)
                }
                None => (None, None, report_config.or(Some(Config::Q16))),
            },
        };
        let (Some(feature), Some(config)) = (feature, config) else {
            continue;
        };
        let variant = variant.unwrap_or_else(|| "invoke".to_string());
        results.push(VerifiedResult {
            feature,
            fixture_id: case_report.id.clone(),
            config,
            variant,
            verdict: case_report.verdict.clone(),
            sha256_checked: recordings_sha_ok,
        });
    }
    results
}

/// Exit-code classification for a suite run:
/// - `1` when at least one `Divergence` or `ErrorHarness` occurred;
/// - `2` when at least one case was `Unsupported` (even alongside passes) and
///   there was no real failure, so unverified cases cannot pass CI silently;
/// - `0` when every case passed (or there were no cases/unsupported).
pub fn exit_code_for(report: &SuiteReport) -> i32 {
    if report.divergences > 0 || report.errors > 0 {
        1
    } else if report.unsupported > 0 {
        2
    } else {
        0
    }
}

/// Human-readable one-line summary for a verdict.
pub fn verdict_line(verdict: &Verdict) -> String {
    verdict_summary(verdict)
}
