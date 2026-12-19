//! Coverage matrix: one entry per documented feature, promoted to
//! `diff_validated` only by hash-checked `Pass` verdicts for every variant in
//! every pinned configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::case::Config;
use crate::compare::Verdict;
use crate::inventory::{CommandEntry, FormatEntry, Provenance};

/// All configurations that must be covered before a feature is diff-validated.
pub const ALL_CONFIGS: [Config; 3] = [Config::Q8, Config::Q16, Config::Q16Hdri];

/// Implementation status of one feature in the coverage matrix.
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    NotImplemented,
    Partial,
    DiffValidated,
}

/// Inventory namespace a coverage entry belongs to.
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum FeatureKind {
    Format,
    Command,
}

/// Recorded fixture ids for one feature under one configuration.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug, Default)]
pub struct ConfigCoverage {
    pub fixture_ids: Vec<String>,
}

/// One row of the generated coverage matrix.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct CoverageEntry {
    pub feature: String,
    pub kind: FeatureKind,
    pub variants: Vec<String>,
    pub status: Status,
    pub configs: BTreeMap<Config, ConfigCoverage>,
}

/// Result evidence supplied by a differential comparison run.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct VerifiedResult {
    pub feature: String,
    pub fixture_id: String,
    pub config: Config,
    pub variant: String,
    pub verdict: Verdict,
    pub sha256_checked: bool,
}

/// Committed form of `inventory/coverage.json`, with provenance header.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct CoverageFile {
    pub provenance: Provenance,
    pub entries: Vec<CoverageEntry>,
}

fn empty_configs() -> BTreeMap<Config, ConfigCoverage> {
    ALL_CONFIGS
        .iter()
        .map(|&config| (config, ConfigCoverage::default()))
        .collect()
}

/// Build the initial matrix from inventory lists. One entry is emitted per
/// distinct feature; duplicate names in the inventory (e.g. repeated help
/// lines) collapse into a single entry. Every entry starts `NotImplemented`.
pub fn build_coverage(formats: &[FormatEntry], commands: &[CommandEntry]) -> Vec<CoverageEntry> {
    let mut entries = Vec::new();
    let mut seen: BTreeSet<(FeatureKind, String)> = BTreeSet::new();

    for format in formats {
        let key = (FeatureKind::Format, format.name.clone());
        if !seen.insert(key) {
            continue;
        }
        let mut variants = Vec::new();
        let bytes = format.mode.as_bytes();
        if bytes.first() == Some(&b'r') {
            variants.push("decode".to_string());
        }
        if bytes.get(1) == Some(&b'w') {
            variants.push("encode".to_string());
        }
        entries.push(CoverageEntry {
            feature: format.name.clone(),
            kind: FeatureKind::Format,
            variants,
            status: Status::NotImplemented,
            configs: empty_configs(),
        });
    }

    for command in commands {
        let key = (FeatureKind::Command, command.name.clone());
        if !seen.insert(key) {
            continue;
        }
        entries.push(CoverageEntry {
            feature: command.name.clone(),
            kind: FeatureKind::Command,
            variants: vec!["invoke".to_string()],
            status: Status::NotImplemented,
            configs: empty_configs(),
        });
    }

    entries
}

fn has_passing_result(
    entry: &CoverageEntry,
    config: Config,
    variant: &str,
    results: &[VerifiedResult],
) -> bool {
    let Some(config_coverage) = entry.configs.get(&config) else {
        return false;
    };
    results.iter().any(|result| {
        result.feature == entry.feature
            && result.config == config
            && result.variant == variant
            && result.verdict == Verdict::Pass
            && result.sha256_checked
            && config_coverage.fixture_ids.contains(&result.fixture_id)
    })
}

fn any_passing_result(entry: &CoverageEntry, results: &[VerifiedResult]) -> bool {
    entry.variants.iter().any(|variant| {
        ALL_CONFIGS
            .iter()
            .any(|&config| has_passing_result(entry, config, variant, results))
    })
}

fn fully_validated(entry: &CoverageEntry, results: &[VerifiedResult]) -> bool {
    !entry.variants.is_empty()
        && ALL_CONFIGS
            .iter()
            .all(|&config| entry.configs.contains_key(&config))
        && entry.variants.iter().all(|variant| {
            ALL_CONFIGS
                .iter()
                .all(|&config| has_passing_result(entry, config, variant, results))
        })
}

/// Record fixture ids from valid passing results into the matching entries
/// before promotion. A result contributes only when its verdict is `Pass`, its
/// `sha256_checked` is true, its config is one of the three pinned configs,
/// and its variant is documented by the entry. Fixture ids are kept sorted
/// and deduplicated.
pub fn record_fixture_ids(entries: &mut [CoverageEntry], results: &[VerifiedResult]) {
    for entry in entries {
        for result in results {
            if result.verdict != Verdict::Pass || !result.sha256_checked {
                continue;
            }
            if result.feature != entry.feature
                || !ALL_CONFIGS.contains(&result.config)
                || !entry.variants.contains(&result.variant)
            {
                continue;
            }
            let Some(config_coverage) = entry.configs.get_mut(&result.config) else {
                continue;
            };
            config_coverage.fixture_ids.push(result.fixture_id.clone());
        }
        for config_coverage in entry.configs.values_mut() {
            config_coverage.fixture_ids.sort();
            config_coverage.fixture_ids.dedup();
        }
    }
}

/// Promote entries based on fresh results. Status only moves forward:
/// `NotImplemented` → `Partial` when at least one valid passing result exists,
/// then → `DiffValidated` once every variant passed in all three configs.
/// Demotion is never automatic; `validate_coverage` reports lost evidence.
pub fn update_from_results(entries: &mut [CoverageEntry], results: &[VerifiedResult]) {
    for entry in entries {
        if entry.status == Status::DiffValidated {
            continue;
        }
        if entry.status == Status::NotImplemented && any_passing_result(entry, results) {
            entry.status = Status::Partial;
        }
        if entry.status == Status::Partial && fully_validated(entry, results) {
            entry.status = Status::DiffValidated;
        }
    }
}

/// Check invariants of the matrix against the recorded results. Returns every
/// violation found so callers can report all of them at once.
pub fn validate_coverage(
    entries: &[CoverageEntry],
    results: &[VerifiedResult],
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let mut seen: BTreeMap<(FeatureKind, &str), usize> = BTreeMap::new();

    for (index, entry) in entries.iter().enumerate() {
        let key = (entry.kind, entry.feature.as_str());
        if let Some(previous) = seen.insert(key, index) {
            errors.push(format!(
                "duplicate feature {} ({:?}) at entries {previous} and {index}",
                entry.feature, entry.kind
            ));
        }
    }

    for entry in entries {
        match entry.status {
            Status::NotImplemented => {}
            Status::Partial => {
                if !any_passing_result(entry, results) {
                    errors.push(format!(
                        "partial feature {} ({:?}) has no hash-checked Pass result",
                        entry.feature, entry.kind
                    ));
                }
            }
            Status::DiffValidated => {
                if entry.variants.is_empty() {
                    errors.push(format!(
                        "diff_validated feature {} ({:?}) has no documented variants",
                        entry.feature, entry.kind
                    ));
                }
                for &config in &ALL_CONFIGS {
                    if !entry.configs.contains_key(&config) {
                        errors.push(format!(
                            "diff_validated feature {} ({:?}) is missing config {}",
                            entry.feature,
                            entry.kind,
                            config.as_str()
                        ));
                    }
                    for variant in &entry.variants {
                        if !has_passing_result(entry, config, variant, results) {
                            errors.push(format!(
                                "diff_validated feature {} ({:?}) lacks a hash-checked Pass result for variant {} in config {}",
                                entry.feature,
                                entry.kind,
                                variant,
                                config.as_str()
                            ));
                        }
                    }
                }
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Read a committed coverage file.
pub fn read_coverage(path: &Path) -> Result<CoverageFile> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("reading coverage file {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing coverage file {}", path.display()))
}

/// Write a coverage file as pretty JSON with a trailing newline.
pub fn write_coverage(path: &Path, file: &CoverageFile) -> Result<()> {
    let text = serde_json::to_string_pretty(file)
        .with_context(|| format!("serialising coverage file {}", path.display()))?;
    fs::write(path, format!("{text}\n"))
        .with_context(|| format!("writing coverage file {}", path.display()))
}
