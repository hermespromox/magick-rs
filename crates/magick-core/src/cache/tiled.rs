//! Frozen interfaces for the P2 tiled / spill cache sub-lot.
//!
//! Phase 2 ships only the resident [`MemoryCache`](super::MemoryCache). These
//! types and the [`CachePolicy::Spill`] / [`CachePolicy::MemoryMapped`]
//! variants are frozen so downstream code can compile against the intended
//! interface, but every constructor/operation returns
//! [`Error::UnsupportedOperation`] until the P2 sub-lot (after the vertical
//! slice gate). No `memmap2` / `tempfile` dependency is added in Phase 2.

use std::marker::PhantomData;
use std::sync::Arc;

use super::{PixelCache, PixelGeometry};
use crate::error::Error;
use crate::geometry::Region;
use crate::sample::Sample;

/// Tiled cache backend (P2 sub-lot; not implemented in Phase 2).
///
/// Planned design: 256×256 tiles, LRU resident budget
/// (`CachePolicy::Spill { max_memory_bytes, tile }`), lazy bounded `fork`.
#[derive(Debug)]
pub struct TiledCache<S: Sample> {
    geometry: PixelGeometry,
    max_memory_bytes: u64,
    tile: u32,
    _marker: PhantomData<S>,
}

impl<S: Sample> TiledCache<S> {
    /// Attempts to construct a tiled cache.
    ///
    /// Always fails with [`Error::UnsupportedOperation`] in Phase 2.
    pub fn new(geometry: PixelGeometry, max_memory_bytes: u64, tile: u32) -> Result<Self, Error> {
        let _ = (geometry, max_memory_bytes, tile);
        Err(Error::UnsupportedOperation("spill cache"))
    }

    /// Geometry this cache would cover.
    pub fn geometry(&self) -> PixelGeometry {
        self.geometry
    }

    /// Resident-memory budget.
    pub fn max_memory_bytes(&self) -> u64 {
        self.max_memory_bytes
    }

    /// Tile edge length.
    pub fn tile(&self) -> u32 {
        self.tile
    }
}

impl<S: Sample> PixelCache<S> for TiledCache<S> {
    fn geometry(&self) -> PixelGeometry {
        self.geometry
    }

    fn read_row(&self, _y: u32, _out: &mut [S]) -> Result<(), Error> {
        Err(Error::UnsupportedOperation("spill cache"))
    }

    fn write_row(&mut self, _y: u32, _row: &[S]) -> Result<(), Error> {
        Err(Error::UnsupportedOperation("spill cache"))
    }

    fn read_region(&self, _region: Region, _out: &mut [S]) -> Result<(), Error> {
        Err(Error::UnsupportedOperation("spill cache"))
    }

    fn write_region(&mut self, _region: Region, _src: &[S]) -> Result<(), Error> {
        Err(Error::UnsupportedOperation("spill cache"))
    }

    fn fill(&mut self, _sample: S) -> Result<(), Error> {
        Err(Error::UnsupportedOperation("spill cache"))
    }

    fn fork(&self) -> Arc<dyn PixelCache<S>> {
        Arc::new(TiledCache {
            geometry: self.geometry,
            max_memory_bytes: self.max_memory_bytes,
            tile: self.tile,
            _marker: PhantomData,
        })
    }
}

/// File-backed spill backend (P2 sub-lot; not implemented in Phase 2).
///
/// Planned design: temporary file in `Limits::temporary_path`, `pread`/`pwrite`
/// per tile, optional `mmap` behind a feature flag.
#[derive(Debug)]
pub struct FileBackend<S: Sample> {
    _marker: PhantomData<S>,
}

impl<S: Sample> FileBackend<S> {
    /// Attempts to create a file-backed backend.
    ///
    /// Always fails with [`Error::UnsupportedOperation`] in Phase 2.
    pub fn new() -> Result<Self, Error> {
        Err(Error::UnsupportedOperation("spill cache"))
    }
}
