//! Suite model: load and validate `suite.json` files.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::case::{Case, Config};

/// A named group of differential cases, stored as `{"name": ..., "cases": [...]}`.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct Suite {
    pub name: String,
    pub cases: Vec<Case>,
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains('\0')
}

/// Load `suite.json` from a directory (or from a direct file path) and
/// validate its structure.
pub fn load_suite(path: &Path) -> Result<Suite> {
    let file = if path.is_dir() {
        path.join("suite.json")
    } else {
        path.to_path_buf()
    };
    let text = fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let suite: Suite =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", file.display()))?;
    validate_suite(&suite).with_context(|| format!("validating {}", file.display()))?;
    Ok(suite)
}

/// Validate a suite: non-empty unique case ids usable as directory names and
/// each case tagged with the suite's name.
pub fn validate_suite(suite: &Suite) -> Result<()> {
    if suite.name.trim().is_empty() {
        bail!("suite name must not be empty");
    }
    let mut seen = BTreeSet::new();
    for case in &suite.cases {
        if case.id.trim().is_empty() {
            bail!("case id must not be empty");
        }
        if !is_safe_id(&case.id) {
            bail!("case id {} is not a safe file name", case.id);
        }
        if !seen.insert(case.id.as_str()) {
            bail!("duplicate case id: {}", case.id);
        }
        if case.suite != suite.name {
            bail!(
                "case {} declares suite {} but is listed in suite {}",
                case.id,
                case.suite,
                suite.name
            );
        }
    }
    Ok(())
}

impl Suite {
    /// Cases to run for a requested configuration; errors when none match.
    pub fn cases_for_config(&self, config: Config) -> Result<Vec<Case>> {
        let cases: Vec<Case> = self
            .cases
            .iter()
            .filter(|case| case.config == config)
            .cloned()
            .collect();
        if cases.is_empty() {
            bail!(
                "suite {} has no cases for config {}",
                self.name,
                config.as_str()
            );
        }
        Ok(cases)
    }
}

/// Directories containing a `suite.json`, sorted by name.
pub fn list_suites(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut suites = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() && path.join("suite.json").is_file() {
            suites.push(path);
        }
    }
    suites.sort();
    Ok(suites)
}
