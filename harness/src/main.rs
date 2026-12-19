//! `mrs-harness`: record, compare, report and validate differential suites.
//!
//! Task 6 provides the recording and validation paths; `compare` and `report`
//! are completed by Task 8.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

use magick_harness::case::{Config, Limits};
use magick_harness::engine::{load_digests, record_case, RefContainerEngine};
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
    /// Compare a candidate binary against recorded fixtures (Task 8).
    Compare {
        #[arg(long)]
        suite: PathBuf,
        #[arg(long)]
        candidate: PathBuf,
        #[arg(long, value_parser = parse_config)]
        config: Option<Config>,
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        report: Option<PathBuf>,
        #[arg(long)]
        update_coverage: bool,
    },
    /// Summarise a report file (Task 8).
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

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Record {
            suite,
            config,
            engine,
            corpus,
            out,
            digests,
        } => run_record(&suite, config, &engine, &corpus, out.as_deref(), &digests),
        Command::Compare { .. } => bail!("compare is implemented in Task 8"),
        Command::Report { .. } => bail!("report is implemented in Task 8"),
        Command::Validate { suites } => run_validate(&suites),
    }
}
