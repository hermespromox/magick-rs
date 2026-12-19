//! Case model shared by the harness modules.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::inventory::Provenance;

/// Pinned ImageMagick quantum configuration.
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Config {
    Q8,
    Q16,
    #[serde(rename = "q16-hdri")]
    Q16Hdri,
}

impl Config {
    /// Canonical lowercase identifier used on disk and on the command line.
    pub fn as_str(&self) -> &'static str {
        match self {
            Config::Q8 => "q8",
            Config::Q16 => "q16",
            Config::Q16Hdri => "q16-hdri",
        }
    }
}

fn default_outputs() -> Vec<String> {
    vec!["out.*".to_string()]
}

/// One differential case: inputs, CLI operations and expected outputs under a
/// pinned configuration.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct Case {
    pub id: String,
    pub suite: String,
    pub config: Config,
    /// Optional ImageMagick subcommand (e.g. `identify`) placed before
    /// operations and inputs. Without it, staged inputs come first (default
    /// `magick <inputs> <operations> <outputs>` argument order).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub operations: Vec<String>,
    #[serde(default = "default_outputs")]
    pub outputs: Vec<String>,
    #[serde(default)]
    pub expected_exit: i32,
    /// Optional coverage feature mapping for this case (e.g. `PNG*`).
    /// Overrides the suite-level `feature` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Optional coverage variant mapping for this case (e.g. `decode`).
    /// Overrides the suite-level `variant` when present; defaults to `invoke`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

/// Resource and output caps applied to every engine run.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
pub struct Limits {
    pub timeout: Duration,
    pub memory_bytes: u64,
    pub max_file_bytes: usize,
    pub max_total_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            timeout: Duration::from_secs(30),
            memory_bytes: 2 * 1024 * 1024 * 1024,
            max_file_bytes: 64 * 1024 * 1024,
            max_total_bytes: 256 * 1024 * 1024,
        }
    }
}

/// How a recorded output file is compared against a candidate's file.
#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ComparisonMode {
    PixelsExact,
    PixelsTol {
        max_abs_diff: f64,
        allow_out_of_range: bool,
    },
    Metadata,
    Structured {
        ignore_keys: Vec<String>,
    },
    Binary,
}

/// One recorded output file of a case.
#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub struct RecordedFile {
    pub name: String,
    pub sha256: String,
    pub bytes_path: String,
    pub comparison: ComparisonMode,
}

/// Reference output of a case: byte streams, exit code and output files.
#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub struct RecordedOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_code: i32,
    pub files: Vec<RecordedFile>,
}

/// Committed form of `recorded/<case-id>/recording.json`.
#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub struct Recording {
    pub case: Case,
    pub provenance: Provenance,
    pub limits: Limits,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_code: i32,
    pub files: Vec<RecordedFile>,
}

impl Recording {
    /// Rebuild the recorded output expected by comparators.
    pub fn recorded_output(&self) -> RecordedOutput {
        RecordedOutput {
            stdout: self.stdout.clone(),
            stderr: self.stderr.clone(),
            exit_code: self.exit_code,
            files: self.files.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_outputs_is_applied_when_field_is_missing() {
        let json = r#"{
            "id": "c@q16",
            "suite": "s",
            "config": "q16",
            "inputs": [],
            "operations": ["-resize", "50%"]
        }"#;
        let case: Case = serde_json::from_str(json).unwrap();
        assert_eq!(case.outputs, vec!["out.*".to_string()]);
        assert_eq!(case.expected_exit, 0);
    }

    #[test]
    fn limits_default_matches_pinned_values() {
        let limits = Limits::default();
        assert_eq!(limits.timeout, Duration::from_secs(30));
        assert_eq!(limits.memory_bytes, 2 * 1024 * 1024 * 1024);
        assert_eq!(limits.max_file_bytes, 64 * 1024 * 1024);
        assert_eq!(limits.max_total_bytes, 256 * 1024 * 1024);
    }

    #[test]
    fn comparison_mode_roundtrips() {
        let mode = ComparisonMode::PixelsTol {
            max_abs_diff: 0.0,
            allow_out_of_range: true,
        };
        let json = serde_json::to_string(&mode).unwrap();
        assert!(json.contains("\"type\":\"pixels_tol\""));
        let back: ComparisonMode = serde_json::from_str(&json).unwrap();
        assert_eq!(back, mode);
    }
}
