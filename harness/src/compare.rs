//! Comparison verdict model shared by the harness modules.

use serde::{Deserialize, Serialize};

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
