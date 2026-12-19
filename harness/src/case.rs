//! Case model shared by the harness modules.

use serde::{Deserialize, Serialize};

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
