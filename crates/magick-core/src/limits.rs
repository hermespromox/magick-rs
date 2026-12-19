//! Structural limits and cache policy for the core image model.
//!
//! These are the product-level anti-bomb limits (spec §4.6); they are
//! deliberately separate from the harness process limits.

use std::path::PathBuf;

/// Structural limits enforced by constructors and decoders before allocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Maximum accepted image width (default `16_384`).
    pub max_width: u32,
    /// Maximum accepted image height (default `16_384`).
    pub max_height: u32,
    /// Optional maximum total pixel count per image (`None` by default).
    pub max_pixels: Option<u64>,
    /// Maximum resident memory budget in bytes (default 256 MiB).
    pub max_memory_bytes: u64,
    /// Disk budget for spilled caches (P2 sub-lot; unused in Phase 2).
    pub max_disk_bytes: Option<u64>,
    /// Directory for temporary/cache files. `None` resolves to
    /// `MAGICK_TEMPORARY_PATH` / `TMPDIR` at use time (P2).
    pub temporary_path: Option<PathBuf>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_width: 16_384,
            max_height: 16_384,
            max_pixels: None,
            max_memory_bytes: 256 * 1024 * 1024,
            max_disk_bytes: None,
            temporary_path: None,
        }
    }
}

impl Limits {
    /// Convenience constructor overriding the dimension limits.
    pub fn with_dimensions(max_width: u32, max_height: u32) -> Self {
        Self {
            max_width,
            max_height,
            ..Self::default()
        }
    }

    /// Convenience constructor overriding the memory budget (bytes).
    pub fn with_memory(max_memory_bytes: u64) -> Self {
        Self {
            max_memory_bytes,
            ..Self::default()
        }
    }
}

/// Pixel-cache backend policy.
///
/// Phase 2 implements [`CachePolicy::Memory`] only. [`CachePolicy::Spill`]
/// and [`CachePolicy::MemoryMapped`] are frozen interfaces for the P2
/// sub-lot; requesting them returns
/// [`Error::UnsupportedOperation`](crate::Error::UnsupportedOperation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum CachePolicy {
    /// Fully resident `Vec`-backed cache (default; errors above budget).
    #[default]
    Memory,
    /// Tiled on-disk spill cache (P2 sub-lot, not implemented yet).
    Spill {
        /// Resident-memory budget for the LRU tile cache.
        max_memory_bytes: u64,
        /// Tile edge length in pixels.
        tile: u32,
    },
    /// Memory-mapped tiled cache (P2 optional feature, not implemented yet).
    MemoryMapped {
        /// Tile edge length in pixels.
        tile: u32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_limits_match_spec() {
        let limits = Limits::default();
        assert_eq!(limits.max_width, 16_384);
        assert_eq!(limits.max_height, 16_384);
        assert_eq!(limits.max_pixels, None);
        assert_eq!(limits.max_memory_bytes, 256 * 1024 * 1024);
        assert_eq!(limits.max_disk_bytes, None);
        assert_eq!(limits.temporary_path, None);
    }

    #[test]
    fn helpers_override_single_field() {
        let dims = Limits::with_dimensions(8, 9);
        assert_eq!(dims.max_width, 8);
        assert_eq!(dims.max_height, 9);
        assert_eq!(dims.max_memory_bytes, Limits::default().max_memory_bytes);

        let mem = Limits::with_memory(32);
        assert_eq!(mem.max_memory_bytes, 32);
        assert_eq!(mem.max_width, Limits::default().max_width);
    }

    #[test]
    fn cache_policy_default_is_memory() {
        assert_eq!(CachePolicy::default(), CachePolicy::Memory);
        let spill = CachePolicy::Spill {
            max_memory_bytes: 1024,
            tile: 256,
        };
        assert_ne!(spill, CachePolicy::Memory);
        let mmap = CachePolicy::MemoryMapped { tile: 128 };
        assert_ne!(mmap, CachePolicy::Memory);
    }
}
