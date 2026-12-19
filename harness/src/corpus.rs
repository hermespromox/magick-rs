//! Deterministic synthetic corpus: data generators, manifest model and size caps.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::case::Config;
use crate::inventory::Provenance;

/// Maximum committed size of a single corpus file (5 MiB).
pub const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
/// Maximum committed total size of a corpus (50 MiB).
pub const MAX_TOTAL_BYTES: u64 = 50 * 1024 * 1024;

/// Deterministic linear-congruential pixel samples.
///
/// `state = state * 6364136223846793005 + 1442695040888963407` and each sample
/// is `(state >> 33) % (max + 1)`. The sequence has `width * height * channels`
/// values in row-major, channel-interleaved order.
pub fn lcg_pixels(seed: u64, width: u32, height: u32, channels: u32, max: u32) -> Vec<u32> {
    let count = (width as usize) * (height as usize) * (channels as usize);
    let modulus = u64::from(max) + 1;
    let mut state = seed;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        out.push(((state >> 33) % modulus) as u32);
    }
    out
}

fn header_dimensions(header: &str) -> (u32, u32) {
    let mut tokens = header.split_whitespace();
    let magic = tokens.next().unwrap_or_default();
    let _ = magic;
    let width = tokens
        .next()
        .and_then(|t| t.parse::<u32>().ok())
        .unwrap_or(0);
    let height = tokens
        .next()
        .and_then(|t| t.parse::<u32>().ok())
        .unwrap_or(0);
    (width, height)
}

/// Write a binary PNM/PAM image.
///
/// `header` holds everything up to (but not including) the max-value line: for
/// P5/P6 it is `"P5\n<w> <h>\n"`, for P7 it contains the `WIDTH`/`HEIGHT`/
/// `DEPTH`/`TUPLTYPE` lines, and for P4 it is `"P4\n<w> <h>\n"`. This function
/// appends `MAXVAL <max_val>\n` for PAM, `<max_val>\n` for PGM/PPM, and packs
/// bits for PBM. Samples above 255 are written as big-endian `u16`.
pub fn write_pnm(path: &Path, header: &str, samples: &[u32], max_val: u32) -> io::Result<()> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(header.as_bytes());
    if header.starts_with("P4") {
        let (width, height) = header_dimensions(header);
        let row_bytes = (width as usize).div_ceil(8);
        let mut row = vec![0u8; row_bytes];
        for y in 0..height as usize {
            row.fill(0);
            for x in 0..width as usize {
                let idx = y * width as usize + x;
                if samples.get(idx).copied().unwrap_or(0) != 0 {
                    row[x / 8] |= 1 << (7 - (x % 8));
                }
            }
            bytes.extend_from_slice(&row);
        }
    } else {
        if header.starts_with("P7") {
            bytes.extend_from_slice(format!("MAXVAL {max_val}\nENDHDR\n").as_bytes());
        } else {
            bytes.extend_from_slice(format!("{max_val}\n").as_bytes());
        }
        if max_val <= 255 {
            for &sample in samples {
                bytes.push(sample as u8);
            }
        } else {
            for &sample in samples {
                bytes.extend_from_slice(&(sample as u16).to_be_bytes());
            }
        }
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut file = fs::File::create(path)?;
    file.write_all(&bytes)
}

/// SHA-256 of a file as lowercase hexadecimal.
pub fn sha256_file(path: &Path) -> String {
    let bytes = fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// One entry of `corpus/manifest.json`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CorpusEntry {
    pub id: String,
    pub path: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub colorspace: String,
    pub source: String,
    pub config: Option<Config>,
    pub sha256: String,
    pub derivation: Option<String>,
    pub license: String,
}

/// Committed corpus manifest (`corpus/manifest.json`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub provenance: Provenance,
    pub entries: Vec<CorpusEntry>,
}

/// Read `dir/manifest.json`.
pub fn read_manifest(dir: &Path) -> Result<Manifest> {
    let path = dir.join("manifest.json");
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

/// Read the manifest in `dir` and return its entries sorted by `id`.
pub fn manifest_entries(dir: &Path) -> Vec<CorpusEntry> {
    let mut entries = read_manifest(dir)
        .unwrap_or_else(|e| panic!("reading manifest in {}: {e}", dir.display()))
        .entries;
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    entries
}

/// Write a manifest with entries sorted by `id` and a trailing newline.
pub fn write_manifest(dir: &Path, mut manifest: Manifest) -> Result<()> {
    manifest.entries.sort_by(|a, b| a.id.cmp(&b.id));
    let path = dir.join("manifest.json");
    let mut text = serde_json::to_string_pretty(&manifest)?;
    text.push('\n');
    fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

fn is_safe_relative(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let p = Path::new(path);
    if p.is_absolute() {
        return false;
    }
    p.components()
        .all(|component| matches!(component, Component::Normal(_)))
}

/// Verify that every file exists, stays within the 5 MiB per-file cap and that
/// the total stays within 50 MiB. Returns all violations at once.
pub fn check_caps(entries: &[CorpusEntry], root: &Path) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let mut total: u64 = 0;
    for entry in entries {
        if !is_safe_relative(&entry.path) {
            errors.push(format!("{}: unsafe corpus path {}", entry.id, entry.path));
            continue;
        }
        let file = root.join(&entry.path);
        match fs::metadata(&file) {
            Ok(metadata) => {
                let size = metadata.len();
                if size > MAX_FILE_BYTES {
                    errors.push(format!(
                        "{}: {} is {} bytes, exceeds the 5 MiB per-file cap",
                        entry.id, entry.path, size
                    ));
                }
                total += size;
            }
            Err(e) => errors.push(format!(
                "{}: missing corpus file {} ({e})",
                entry.id, entry.path
            )),
        }
    }
    if total > MAX_TOTAL_BYTES {
        errors.push(format!(
            "total corpus size {} bytes exceeds the 50 MiB total cap (total cap is 52428800 bytes)",
            total
        ));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}
