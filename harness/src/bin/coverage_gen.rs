//! Generate and update the committed coverage matrix.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use magick_harness::coverage::{
    build_coverage, read_coverage, record_fixture_ids, update_from_results, validate_coverage,
    write_coverage, CoverageFile, FeatureKind, Status, VerifiedResult, ALL_CONFIGS,
};
use magick_harness::inventory::{CommandsFile, FormatsFile, Provenance};

#[derive(Parser, Debug)]
#[command(
    name = "coverage-gen",
    about = "Generate and update the coverage matrix"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Build initial coverage entries from inventory JSON files.
    Init {
        /// Path to inventory/formats.json.
        #[arg(long)]
        formats: PathBuf,
        /// Path to inventory/commands.json.
        #[arg(long)]
        commands: PathBuf,
        /// Output coverage JSON path.
        #[arg(long)]
        out: PathBuf,
    },
    /// Apply a JSON list of VerifiedResult verdicts to an existing coverage file.
    Apply {
        /// JSON file containing a list of VerifiedResult objects.
        #[arg(long)]
        results: PathBuf,
        /// Coverage file to update (defaults to inventory/coverage.json).
        #[arg(long, default_value = "inventory/coverage.json")]
        coverage: PathBuf,
        /// Destination path (defaults to updating the coverage file in place).
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Init {
            formats,
            commands,
            out,
        } => {
            let formats_file: FormatsFile = read_json(&formats)?;
            let commands_file: CommandsFile = read_json(&commands)?;
            if formats_file.provenance.reference_version
                != commands_file.provenance.reference_version
                || formats_file.provenance.commit_sha != commands_file.provenance.commit_sha
            {
                bail!("formats and commands inventories have different provenance");
            }
            let entries = build_coverage(&formats_file.formats, &commands_file.commands);
            let configs = ALL_CONFIGS
                .iter()
                .map(|config| config.as_str().to_string())
                .collect();
            let provenance = Provenance {
                reference_version: formats_file.provenance.reference_version,
                commit_sha: formats_file.provenance.commit_sha,
                configs,
                command: "bash harness/scripts/gen_coverage.sh".to_string(),
                reference_digest: None,
            };
            let formats_count = entries
                .iter()
                .filter(|entry| entry.kind == FeatureKind::Format)
                .count();
            let commands_count = entries.len() - formats_count;
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .with_context(|| format!("creating {}", parent.display()))?;
                }
            }
            write_coverage(
                &out,
                &CoverageFile {
                    provenance,
                    entries,
                },
            )?;
            println!(
                "coverage: {formats_count} formats, {commands_count} commands ({} entries), all not_implemented",
                formats_count + commands_count
            );
        }
        Command::Apply {
            results,
            coverage,
            out,
        } => {
            let mut file = read_coverage(&coverage)?;
            let results: Vec<VerifiedResult> = read_json(&results)?;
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
            let destination = out.unwrap_or(coverage);
            write_coverage(&destination, &file)?;
            let validated = file
                .entries
                .iter()
                .filter(|entry| entry.status == Status::DiffValidated)
                .count();
            let partial = file
                .entries
                .iter()
                .filter(|entry| entry.status == Status::Partial)
                .count();
            println!(
                "coverage: {} entries, {partial} partial, {validated} diff_validated",
                file.entries.len()
            );
        }
    }
    Ok(())
}
