//! `mrs-harness`: record, compare, report and validate differential suites.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};

use magick_harness::case::{Config, Limits, Recording};
use magick_harness::coverage::{
    read_coverage, record_fixture_ids, update_from_results, validate_coverage, write_coverage,
};
use magick_harness::engine::{load_digests, record_case, RefContainerEngine};
use magick_harness::report::{
    exit_code_for, results_for_coverage, run_suite, verdict_line, SuiteReport,
};
use magick_harness::suite::{list_suites, load_suite};

#[derive(Parser, Debug)]
#[command(
    name = "mrs-harness",
    about = "Differential test harness for magick-rs (Phase 1)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run the pinned reference and freeze outputs for a suite and config.
    Record {
        /// Suite directory containing `suite.json` (or a direct path to it).
        #[arg(long)]
        suite: PathBuf,
        /// Reference configuration: q8, q16 or q16-hdri.
        #[arg(long, value_parser = parse_config)]
        config: Config,
        /// Engine to record from; only `ref` is supported.
        #[arg(long, default_value = "ref")]
        engine: String,
        /// Corpus directory used to resolve input ids.
        #[arg(long, default_value = "corpus")]
        corpus: PathBuf,
        /// Recorded output root (default: `<suite>/recorded`).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Pinned digest list.
        #[arg(long, default_value = "docker/pin/digests.txt")]
        digests: PathBuf,
    },
    /// Compare a candidate binary against recorded fixtures.
    Compare {
        /// Suite name under `suites/` or path to a suite directory/file.
        #[arg(long)]
        suite: PathBuf,
        /// Candidate binary to execute.
        #[arg(long)]
        candidate: PathBuf,
        /// Selected configuration (defaults to q16); other-config cases are skipped.
        #[arg(long, value_parser = parse_config)]
        config: Option<Config>,
        /// Only run cases whose id contains this substring.
        #[arg(long)]
        filter: Option<String>,
        /// Write the machine-readable `SuiteReport` JSON to this path.
        #[arg(long)]
        report: Option<PathBuf>,
        /// Apply results to `inventory/coverage.json` after validation.
        #[arg(long)]
        update_coverage: bool,
        /// Coverage file updated by `--update-coverage`.
        #[arg(long, default_value = "inventory/coverage.json")]
        coverage: PathBuf,
    },
    /// Summarise a report file.
    Report {
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Validate every suite under a suites directory.
    Validate {
        #[arg(long)]
        suites: PathBuf,
    },
}

fn parse_config(value: &str) -> Result<Config, String> {
    match value {
        "q8" => Ok(Config::Q8),
        "q16" => Ok(Config::Q16),
        "q16-hdri" => Ok(Config::Q16Hdri),
        other => Err(format!(
            "invalid config {other:?}: expected q8, q16 or q16-hdri"
        )),
    }
}

fn suite_dir(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent().unwrap_or(Path::new(".")).to_path_buf()
    }
}

fn resolve_suite_dir(path: &Path) -> Result<PathBuf> {
    if path.is_file() {
        return Ok(suite_dir(path));
    }
    if path.is_dir() && path.join("suite.json").is_file() {
        return Ok(path.to_path_buf());
    }
    if !path.is_absolute() {
        let candidate = Path::new("suites").join(path);
        if candidate.is_dir() && candidate.join("suite.json").is_file() {
            return Ok(candidate);
        }
    }
    bail!(
        "suite directory not found or missing suite.json: {}",
        path.display()
    )
}

fn run_record(
    suite_path: &Path,
    config: Config,
    engine_name: &str,
    corpus: &Path,
    out: Option<&Path>,
    digests_path: &Path,
) -> Result<()> {
    if engine_name != "ref" {
        bail!("record requires --engine ref (got {engine_name:?})");
    }
    let suite = load_suite(suite_path)?;
    let cases = suite.cases_for_config(config)?;
    let digests = load_digests(digests_path)?;
    let engine = RefContainerEngine {
        digests,
        corpus_dir: corpus.to_path_buf(),
    };
    let out_root = out
        .map(Path::to_path_buf)
        .unwrap_or_else(|| suite_dir(suite_path).join("recorded"));
    let limits = Limits::default();
    for case in &cases {
        let case_out = out_root.join(&case.id);
        let recorded = record_case(&engine, case, &limits, corpus, &case_out)
            .with_context(|| format!("recording case {}", case.id))?;
        println!(
            "recorded {} ({} files, exit {}) -> {}",
            case.id,
            recorded.files.len(),
            recorded.exit_code,
            case_out.display()
        );
    }
    println!(
        "recorded {} case(s) of suite {} for config {}",
        cases.len(),
        suite.name,
        config.as_str()
    );
    Ok(())
}

fn recordings_sha_ok(suite_dir: &Path, report: &SuiteReport) -> bool {
    for case in &report.cases {
        let dir = suite_dir.join("recorded").join(&case.id);
        let text = match fs::read_to_string(dir.join("recording.json")) {
            Ok(text) => text,
            Err(_) => return false,
        };
        let recording: Recording = match serde_json::from_str(&text) {
            Ok(recording) => recording,
            Err(_) => return false,
        };
        for file in &recording.files {
            let bytes = match fs::read(dir.join(&file.bytes_path)) {
                Ok(bytes) => bytes,
                Err(_) => return false,
            };
            use sha2::{Digest, Sha256};
            let digest = Sha256::digest(&bytes);
            let mut hex = String::with_capacity(64);
            for byte in digest {
                use std::fmt::Write as _;
                let _ = write!(hex, "{byte:02x}");
            }
            if hex != file.sha256 {
                return false;
            }
        }
    }
    true
}

fn write_report_json(path: &Path, report: &SuiteReport) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
    }
    let text = serde_json::to_string_pretty(report)
        .with_context(|| format!("serialising report {}", path.display()))?;
    fs::write(path, format!("{text}\n"))
        .with_context(|| format!("writing report {}", path.display()))
}

#[allow(clippy::too_many_arguments)]
fn run_compare(
    suite_path: &Path,
    candidate: &Path,
    config: Option<Config>,
    filter: Option<&str>,
    report_path: Option<&Path>,
    update_coverage: bool,
    coverage_path: &Path,
) -> Result<i32> {
    let dir = resolve_suite_dir(suite_path)?;
    let config = config.unwrap_or(Config::Q16);
    let report = run_suite(&dir, config, candidate, &Limits::default(), filter);
    if let Some(path) = report_path {
        write_report_json(path, &report)?;
    }
    for case in &report.cases {
        println!("{}: {}", case.id, verdict_line(&case.verdict));
    }
    for note in &report.notes {
        println!("warning: {note}");
    }
    println!(
        "suite {} config {}: {} passed, {} divergences, {} unsupported, {} errors",
        report.suite,
        report.config,
        report.passed,
        report.divergences,
        report.unsupported,
        report.errors
    );
    if update_coverage {
        let sha_ok = recordings_sha_ok(&dir, &report);
        let results = results_for_coverage(&report, sha_ok);
        let mut file = read_coverage(coverage_path)?;
        record_fixture_ids(&mut file.entries, &results);
        update_from_results(&mut file.entries, &results);
        if let Err(errors) = validate_coverage(&file.entries, &results) {
            for error in &errors {
                eprintln!("coverage violation: {error}");
            }
            bail!(
                "coverage validation failed with {} violation(s)",
                errors.len()
            );
        }
        write_coverage(coverage_path, &file)?;
        println!(
            "coverage updated: {} result(s) applied -> {}",
            results.len(),
            coverage_path.display()
        );
    }
    Ok(exit_code_for(&report))
}

fn run_report(json: Option<&Path>) -> Result<()> {
    let path = json.ok_or_else(|| anyhow!("report requires --json <file>"))?;
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let report: SuiteReport = serde_json::from_str(&text)
        .with_context(|| format!("parsing report {}", path.display()))?;
    println!("suite: {}", report.suite);
    println!("config: {}", report.config);
    println!("cases: {}", report.cases.len());
    println!("passed: {}", report.passed);
    println!("divergences: {}", report.divergences);
    println!("unsupported: {}", report.unsupported);
    println!("errors: {}", report.errors);
    Ok(())
}

fn run_validate(suites_dir: &Path) -> Result<()> {
    let dirs = list_suites(suites_dir)?;
    let mut total_cases = 0usize;
    for dir in &dirs {
        let suite = load_suite(dir)?;
        total_cases += suite.cases.len();
        println!("suite {}: {} case(s)", suite.name, suite.cases.len());
    }
    println!("validated {} suite(s), {} case(s)", dirs.len(), total_cases);
    Ok(())
}

fn run() -> Result<i32> {
    let cli = Cli::parse();
    match cli.command {
        Command::Record {
            suite,
            config,
            engine,
            corpus,
            out,
            digests,
        } => {
            run_record(&suite, config, &engine, &corpus, out.as_deref(), &digests)?;
            Ok(0)
        }
        Command::Compare {
            suite,
            candidate,
            config,
            filter,
            report,
            update_coverage,
            coverage,
        } => run_compare(
            &suite,
            &candidate,
            config,
            filter.as_deref(),
            report.as_deref(),
            update_coverage,
            &coverage,
        ),
        Command::Report { json } => {
            run_report(json.as_deref())?;
            Ok(0)
        }
        Command::Validate { suites } => {
            run_validate(&suites)?;
            Ok(0)
        }
    }
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("Error: {error:#}");
            std::process::exit(1);
        }
    }
}
