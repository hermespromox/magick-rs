//! Row/region pixel cache abstraction, copy-on-write handle and runtime storage.
//!
//! The [`PixelCache`] trait never assumes the image is resident in memory:
//! critical paths read and write rows or regions. Phase 2 ships
//! [`MemoryCache`] only; [`tiled`] holds the frozen interfaces for the P2
//! spill/mmap sub-lot.

pub mod memory;
pub mod tiled;

use std::fmt;
use std::sync::Arc;

use crate::error::Error;
pub use crate::geometry::PixelGeometry;
use crate::geometry::Region;
use crate::limits::CachePolicy;
use crate::sample::{Sample, SampleFormat};

pub use memory::MemoryCache;
pub use tiled::{FileBackend, TiledCache};

/// Pixel cache backend: row and region access over typed samples.
///
/// Implementations must be `Send + Sync`; `read_row`/`write_row` expect
/// `width * channels` samples, and regions are checked with
/// [`Region::checked_against`]. A length mismatch is reported as
/// [`Error::ChannelLayoutMismatch`]; an out-of-bounds row or region is
/// [`Error::RegionOutOfBounds`].
pub trait PixelCache<S: Sample>: Send + Sync {
    /// Geometry (width, height, channels) of the cache.
    fn geometry(&self) -> PixelGeometry;

    /// Reads row `y` into `out` (`out.len() == width * channels`).
    fn read_row(&self, y: u32, out: &mut [S]) -> Result<(), Error>;

    /// Writes row `y` from `row` (`row.len() == width * channels`).
    fn write_row(&mut self, y: u32, row: &[S]) -> Result<(), Error>;

    /// Reads `region` into `out` (`width * height * channels` samples).
    fn read_region(&self, region: Region, out: &mut [S]) -> Result<(), Error>;

    /// Writes `region` from `src` (`width * height * channels` samples).
    fn write_region(&mut self, region: Region, src: &[S]) -> Result<(), Error>;

    /// Fills the whole cache with `sample`.
    fn fill(&mut self, sample: S) -> Result<(), Error>;

    /// Deep copy / COW snapshot into a fresh backend.
    fn fork(&self) -> Arc<dyn PixelCache<S>>;

    /// Optional fast path: `Some` only when the whole image is contiguous in
    /// RAM. Never an API guarantee.
    fn try_as_slice(&self) -> Option<&[S]> {
        None
    }
}

/// Builds the out-of-bounds error for a single row.
pub(crate) fn row_out_of_bounds(y: u32, geometry: PixelGeometry) -> Error {
    Error::RegionOutOfBounds {
        region: Region {
            x: 0,
            y,
            width: geometry.width.max(1),
            height: 1,
        },
        geometry,
    }
}

/// Computes `width * channels` (row sample count) with overflow protection.
pub(crate) fn row_sample_count(geometry: PixelGeometry) -> Result<usize, Error> {
    let count = u64::from(geometry.width)
        .checked_mul(geometry.channels as u64)
        .and_then(|v| usize::try_from(v).ok())
        .ok_or(Error::AllocationLimitExceeded {
            required_bytes: u64::MAX,
            limit_bytes: 0,
        })?;
    Ok(count)
}

/// Checks a caller-provided row buffer length.
pub(crate) fn check_row_len(actual: usize, expected: usize) -> Result<(), Error> {
    if actual == expected {
        Ok(())
    } else {
        Err(Error::ChannelLayoutMismatch { expected, actual })
    }
}

/// Copy-on-write handle over a [`PixelCache`] backend.
///
/// Clone and [`Cache::fork`] produce a deep copy via the backend's `fork`
/// (so a cloned image never observes later writes to the original). Writing
/// through `&mut self` checks uniqueness with `Arc::get_mut` and forks first
/// when a snapshot is still shared.
pub struct Cache<S: Sample> {
    backend: Arc<dyn PixelCache<S>>,
}

impl<S: Sample> Cache<S> {
    /// Creates a fully resident memory cache with the given geometry.
    ///
    /// The cache is filled with `value`.
    pub fn new_memory(geometry: PixelGeometry, value: S) -> Result<Self, Error> {
        let cache = MemoryCache::new(geometry, value)?;
        Ok(Self {
            backend: Arc::new(cache),
        })
    }

    /// Creates a cache according to `policy`.
    ///
    /// Phase 2 implements [`CachePolicy::Memory`]; `Spill` and `MemoryMapped`
    /// return [`Error::UnsupportedOperation`].
    pub fn new_with_policy(
        geometry: PixelGeometry,
        value: S,
        policy: &CachePolicy,
    ) -> Result<Self, Error> {
        match policy {
            CachePolicy::Memory => Self::new_memory(geometry, value),
            CachePolicy::Spill { .. } => Err(Error::UnsupportedOperation("spill cache")),
            CachePolicy::MemoryMapped { .. } => Err(Error::UnsupportedOperation("mmap cache")),
        }
    }

    /// Geometry of the underlying backend.
    pub fn geometry(&self) -> PixelGeometry {
        self.backend.geometry()
    }

    fn make_unique(&mut self) {
        if Arc::get_mut(&mut self.backend).is_none() {
            self.backend = self.backend.fork();
        }
    }

    /// Reads row `y` into `out`.
    pub fn read_row(&self, y: u32, out: &mut [S]) -> Result<(), Error> {
        self.backend.read_row(y, out)
    }

    /// Writes row `y` from `row`, forking the backend first if shared.
    pub fn write_row(&mut self, y: u32, row: &[S]) -> Result<(), Error> {
        self.make_unique();
        match Arc::get_mut(&mut self.backend) {
            Some(unique) => unique.write_row(y, row),
            None => Err(Error::Validation {
                field: "cache",
                reason: "backend still shared after fork".to_string(),
            }),
        }
    }

    /// Reads `region` into `out`.
    pub fn read_region(&self, region: Region, out: &mut [S]) -> Result<(), Error> {
        self.backend.read_region(region, out)
    }

    /// Writes `region` from `src`, forking the backend first if shared.
    pub fn write_region(&mut self, region: Region, src: &[S]) -> Result<(), Error> {
        self.make_unique();
        match Arc::get_mut(&mut self.backend) {
            Some(unique) => unique.write_region(region, src),
            None => Err(Error::Validation {
                field: "cache",
                reason: "backend still shared after fork".to_string(),
            }),
        }
    }

    /// Fills the whole cache with `sample`, forking first if shared.
    pub fn fill(&mut self, sample: S) -> Result<(), Error> {
        self.make_unique();
        match Arc::get_mut(&mut self.backend) {
            Some(unique) => unique.fill(sample),
            None => Err(Error::Validation {
                field: "cache",
                reason: "backend still shared after fork".to_string(),
            }),
        }
    }

    /// Visits every row in order `0..height`, providing a borrowed slice.
    ///
    /// Uses one reusable row buffer and calls [`PixelCache::read_row`] for
    /// each row, so it works for any backend (including future paged ones).
    #[allow(clippy::type_complexity)]
    pub fn for_each_row(
        &self,
        f: &mut dyn FnMut(u32, &[S]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let geometry = self.backend.geometry();
        let row_len = row_sample_count(geometry)?;
        let mut row = vec![S::from_normalized_raw(0.0); row_len];
        for y in 0..geometry.height {
            self.backend.read_row(y, &mut row)?;
            f(y, &row)?;
        }
        Ok(())
    }

    /// Optional contiguous slice access; see [`PixelCache::try_as_slice`].
    pub fn try_as_slice(&self) -> Option<&[S]> {
        self.backend.try_as_slice()
    }

    /// Deep copy / COW snapshot of this cache.
    pub fn fork(&self) -> Self {
        Self {
            backend: self.backend.fork(),
        }
    }
}

impl<S: Sample> Clone for Cache<S> {
    fn clone(&self) -> Self {
        self.fork()
    }
}

impl<S: Sample> fmt::Debug for Cache<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cache")
            .field("geometry", &self.geometry())
            .finish()
    }
}

/// Borrowed view of one typed row (without allocation).
#[derive(Clone, Copy, Debug)]
pub enum RowRef<'a> {
    /// 8-bit samples.
    U8(&'a [u8]),
    /// 16-bit samples.
    U16(&'a [u16]),
    /// 32-bit floating-point samples.
    F32(&'a [f32]),
}

impl RowRef<'_> {
    /// Storage format of this row view.
    pub fn format(&self) -> SampleFormat {
        match self {
            Self::U8(_) => SampleFormat::U8,
            Self::U16(_) => SampleFormat::U16,
            Self::F32(_) => SampleFormat::F32,
        }
    }

    /// Number of samples in the row.
    pub fn len(&self) -> usize {
        match self {
            Self::U8(s) => s.len(),
            Self::U16(s) => s.len(),
            Self::F32(s) => s.len(),
        }
    }

    /// Whether the row is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Borrowed mutable view of one typed row (without allocation).
#[derive(Debug)]
pub enum RowMut<'a> {
    /// 8-bit samples.
    U8(&'a mut [u8]),
    /// 16-bit samples.
    U16(&'a mut [u16]),
    /// 32-bit floating-point samples.
    F32(&'a mut [f32]),
}

impl RowMut<'_> {
    /// Storage format of this row view.
    pub fn format(&self) -> SampleFormat {
        match self {
            Self::U8(_) => SampleFormat::U8,
            Self::U16(_) => SampleFormat::U16,
            Self::F32(_) => SampleFormat::F32,
        }
    }

    /// Number of samples in the row.
    pub fn len(&self) -> usize {
        match self {
            Self::U8(s) => s.len(),
            Self::U16(s) => s.len(),
            Self::F32(s) => s.len(),
        }
    }

    /// Whether the row is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Runtime-typed pixel storage (format chosen by the codec/pipeline).
#[derive(Clone, Debug)]
pub enum Storage {
    /// 8-bit unsigned samples.
    U8(Cache<u8>),
    /// 16-bit unsigned samples (Q16).
    U16(Cache<u16>),
    /// 32-bit floating-point samples (HDRI).
    F32(Cache<f32>),
}

impl Storage {
    /// Storage sample format.
    pub fn format(&self) -> SampleFormat {
        match self {
            Self::U8(_) => SampleFormat::U8,
            Self::U16(_) => SampleFormat::U16,
            Self::F32(_) => SampleFormat::F32,
        }
    }

    /// Storage geometry.
    pub fn geometry(&self) -> PixelGeometry {
        match self {
            Self::U8(c) => c.geometry(),
            Self::U16(c) => c.geometry(),
            Self::F32(c) => c.geometry(),
        }
    }

    /// Whether this is an HDRI (floating-point) storage.
    pub fn is_hdri(&self) -> bool {
        matches!(self, Self::F32(_))
    }

    /// Reads row `y` into a caller-provided typed buffer.
    ///
    /// A buffer variant that does not match this storage returns
    /// [`Error::SampleFormatMismatch`]; a wrong length returns
    /// [`Error::ChannelLayoutMismatch`].
    pub fn read_row_into(&self, y: u32, out: &mut RowMut<'_>) -> Result<(), Error> {
        match self {
            Self::U8(cache) => match out {
                RowMut::U8(buf) => cache.read_row(y, buf),
                other => Err(Error::SampleFormatMismatch {
                    expected: SampleFormat::U8,
                    actual: other.format(),
                }),
            },
            Self::U16(cache) => match out {
                RowMut::U16(buf) => cache.read_row(y, buf),
                other => Err(Error::SampleFormatMismatch {
                    expected: SampleFormat::U16,
                    actual: other.format(),
                }),
            },
            Self::F32(cache) => match out {
                RowMut::F32(buf) => cache.read_row(y, buf),
                other => Err(Error::SampleFormatMismatch {
                    expected: SampleFormat::F32,
                    actual: other.format(),
                }),
            },
        }
    }

    /// Writes row `y` from a borrowed typed row.
    ///
    /// A row variant that does not match this storage returns
    /// [`Error::SampleFormatMismatch`]; a wrong length returns
    /// [`Error::ChannelLayoutMismatch`].
    pub fn write_row_from(&mut self, y: u32, row: RowRef<'_>) -> Result<(), Error> {
        match self {
            Self::U8(cache) => match row {
                RowRef::U8(buf) => cache.write_row(y, buf),
                other => Err(Error::SampleFormatMismatch {
                    expected: SampleFormat::U8,
                    actual: other.format(),
                }),
            },
            Self::U16(cache) => match row {
                RowRef::U16(buf) => cache.write_row(y, buf),
                other => Err(Error::SampleFormatMismatch {
                    expected: SampleFormat::U16,
                    actual: other.format(),
                }),
            },
            Self::F32(cache) => match row {
                RowRef::F32(buf) => cache.write_row(y, buf),
                other => Err(Error::SampleFormatMismatch {
                    expected: SampleFormat::F32,
                    actual: other.format(),
                }),
            },
        }
    }

    /// Visits every row in order `0..height`.
    #[allow(clippy::type_complexity)]
    pub fn for_each_row(
        &self,
        f: &mut dyn FnMut(u32, RowRef<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        match self {
            Self::U8(cache) => cache.for_each_row(&mut |y, row| f(y, RowRef::U8(row))),
            Self::U16(cache) => cache.for_each_row(&mut |y, row| f(y, RowRef::U16(row))),
            Self::F32(cache) => cache.for_each_row(&mut |y, row| f(y, RowRef::F32(row))),
        }
    }

    /// Deep copy / COW snapshot of the storage.
    pub fn fork(&self) -> Self {
        self.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Geometry;

    fn geo(width: u32, height: u32, channels: usize) -> PixelGeometry {
        PixelGeometry {
            width,
            height,
            channels,
        }
    }

    #[test]
    fn memory_cache_row_and_region_roundtrip() {
        let geometry = geo(17, 13, 4);
        let mut cache =
            Cache::new_memory(geometry, 0u16).expect("memory cache allocation should succeed");
        assert_eq!(cache.geometry(), geometry);
        assert_eq!(cache.try_as_slice().map(|s| s.len()), Some(17 * 13 * 4));
        for y in 0..13u32 {
            let row: Vec<u16> = (0..17 * 4).map(|i| (y as u16) * 100 + i as u16).collect();
            cache.write_row(y, &row).unwrap();
        }
        for y in 0..13u32 {
            let mut out = vec![0u16; 17 * 4];
            cache.read_row(y, &mut out).unwrap();
            for (i, v) in out.iter().enumerate() {
                assert_eq!(*v, (y as u16) * 100 + i as u16);
            }
        }

        let region = Region {
            x: 2,
            y: 3,
            width: 5,
            height: 4,
        };
        let mut out = vec![0u16; 5 * 4 * 4];
        cache.read_region(region, &mut out).unwrap();
        for dy in 0..4usize {
            for dx in 0..5usize {
                for c in 0..4usize {
                    let idx = (dy * 5 + dx) * 4 + c;
                    let expected = ((3 + dy) as u16) * 100 + ((2 + dx) as u16) * 4 + c as u16;
                    assert_eq!(out[idx], expected, "dy={dy} dx={dx} c={c}");
                }
            }
        }

        let src: Vec<u16> = (0..5 * 4 * 4).map(|i| 1000 + i as u16).collect();
        cache.write_region(region, &src).unwrap();
        let mut roundtrip = vec![0u16; 5 * 4 * 4];
        cache.read_region(region, &mut roundtrip).unwrap();
        assert_eq!(roundtrip, src);
        // Outside the written region is untouched.
        let mut row = vec![0u16; 17 * 4];
        cache.read_row(0, &mut row).unwrap();
        assert_eq!(row[0], 0);
        cache.read_row(3, &mut row).unwrap();
        assert_eq!(row[0], 300);
        assert_eq!(row[2 * 4], 1000);
    }

    #[test]
    fn memory_cache_bounds_and_lengths_are_checked() {
        let geometry = geo(17, 13, 4);
        let mut cache = Cache::new_memory(geometry, 0u8).unwrap();
        let mut short = vec![0u8; 17 * 4 - 1];
        let err = cache.read_row(0, &mut short).unwrap_err();
        assert!(matches!(
            err,
            Error::ChannelLayoutMismatch {
                expected: 68,
                actual: 67
            }
        ));
        let mut too_long = vec![0u8; 17 * 4 + 1];
        let err = cache.read_row(0, &mut too_long).unwrap_err();
        assert!(matches!(err, Error::ChannelLayoutMismatch { .. }));
        let err = cache.write_row(0, &short).unwrap_err();
        assert!(matches!(err, Error::ChannelLayoutMismatch { .. }));

        let mut row = vec![0u8; 17 * 4];
        let err = cache.read_row(13, &mut row).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));
        let err = cache.write_row(u32::MAX, &row).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));

        let out_of_bounds = Region {
            x: 14,
            y: 0,
            width: 4,
            height: 1,
        };
        let mut region_out = vec![0u8; 16];
        let err = cache
            .read_region(out_of_bounds, &mut region_out)
            .unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));
        let err = cache.write_region(out_of_bounds, &region_out).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));

        let overflow = Region {
            x: u32::MAX,
            y: 0,
            width: 1,
            height: 1,
        };
        let err = cache.read_region(overflow, &mut region_out).unwrap_err();
        assert!(matches!(err, Error::RegionOutOfBounds { .. }));

        let region = Region {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        let mut wrong = vec![0u8; 2 * 2 * 4 - 1];
        let err = cache.read_region(region, &mut wrong).unwrap_err();
        assert!(matches!(err, Error::ChannelLayoutMismatch { .. }));
    }

    #[test]
    fn memory_cache_fill_and_for_each_row_order() {
        let geometry = geo(3, 5, 2);
        let mut cache = Cache::new_memory(geometry, 1u16).unwrap();
        cache.fill(7u16).unwrap();
        let mut visited = Vec::new();
        cache
            .for_each_row(&mut |y, row| {
                visited.push(y);
                assert_eq!(row, &[7u16; 6]);
                Ok(())
            })
            .unwrap();
        assert_eq!(visited, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn cow_clone_forks_independently() {
        let geometry = geo(4, 2, 1);
        let mut a = Cache::new_memory(geometry, 0u16).unwrap();
        a.write_row(0, &[1, 2, 3, 4]).unwrap();
        let mut b = a.clone();
        assert_eq!(b.try_as_slice(), Some(&[1, 2, 3, 4, 0, 0, 0, 0][..]));
        a.write_row(0, &[9, 9, 9, 9]).unwrap();
        let mut row = vec![0u16; 4];
        b.read_row(0, &mut row).unwrap();
        assert_eq!(row, vec![1, 2, 3, 4]);
        // Mutating the clone also leaves the original independent.
        b.write_row(1, &[5, 6, 7, 8]).unwrap();
        let mut row = vec![0u16; 4];
        a.read_row(1, &mut row).unwrap();
        assert_eq!(row, vec![0, 0, 0, 0]);
    }

    #[test]
    fn cache_policy_spill_is_documented_stub() {
        let geometry = geo(2, 2, 1);
        let policy = CachePolicy::Spill {
            max_memory_bytes: 1024,
            tile: 256,
        };
        let err = Cache::new_with_policy(geometry, 0u8, &policy).unwrap_err();
        assert!(matches!(err, Error::UnsupportedOperation("spill cache")));
        let err = Cache::new_with_policy(geometry, 0u8, &CachePolicy::MemoryMapped { tile: 256 })
            .unwrap_err();
        assert!(matches!(err, Error::UnsupportedOperation(_)));
        let cache = Cache::new_with_policy(geometry, 0u8, &CachePolicy::Memory).unwrap();
        assert_eq!(cache.geometry(), geometry);
    }

    #[test]
    fn memory_cache_rejects_invalid_geometry() {
        let err = MemoryCache::new(geo(0, 5, 1), 0u8).unwrap_err();
        assert!(matches!(
            err,
            Error::InvalidDimensions {
                width: 0,
                height: 5
            }
        ));
        let err = MemoryCache::new(geo(5, 0, 1), 0u8).unwrap_err();
        assert!(matches!(err, Error::InvalidDimensions { .. }));
        let err = MemoryCache::new(geo(5, 5, 0), 0u8).unwrap_err();
        assert!(matches!(
            err,
            Error::ChannelLayoutMismatch {
                expected: 1,
                actual: 0
            }
        ));
        // Overflow on sample count.
        let err = MemoryCache::new(geo(u32::MAX, u32::MAX, usize::MAX), 0u8).unwrap_err();
        assert!(matches!(err, Error::AllocationLimitExceeded { .. }));
    }

    #[test]
    fn storage_all_formats_row_read_write() {
        let geometry = geo(3, 2, 2);
        let mut storage = Storage::U8(Cache::new_memory(geometry, 0u8).unwrap());
        assert_eq!(storage.format(), SampleFormat::U8);
        assert!(!storage.is_hdri());
        storage
            .write_row_from(0, RowRef::U8(&[1, 2, 3, 4, 5, 6]))
            .unwrap();
        let mut out = [0u8; 6];
        storage.read_row_into(0, &mut RowMut::U8(&mut out)).unwrap();
        assert_eq!(out, [1, 2, 3, 4, 5, 6]);

        let mut storage = Storage::U16(Cache::new_memory(geometry, 0u16).unwrap());
        assert_eq!(storage.format(), SampleFormat::U16);
        assert!(!storage.is_hdri());
        storage
            .write_row_from(1, RowRef::U16(&[10, 20, 30, 40, 50, 60]))
            .unwrap();
        let mut out = [0u16; 6];
        storage
            .read_row_into(1, &mut RowMut::U16(&mut out))
            .unwrap();
        assert_eq!(out, [10, 20, 30, 40, 50, 60]);

        let mut storage = Storage::F32(Cache::new_memory(geometry, 0.0f32).unwrap());
        assert_eq!(storage.format(), SampleFormat::F32);
        assert!(storage.is_hdri());
        let special = [f32::NAN, f32::INFINITY, -0.0, 2.5, f32::NEG_INFINITY, 0.25];
        storage.write_row_from(0, RowRef::F32(&special)).unwrap();
        let mut out = [0.0f32; 6];
        storage
            .read_row_into(0, &mut RowMut::F32(&mut out))
            .unwrap();
        assert!(out[0].is_nan());
        assert_eq!(out[1], f32::INFINITY);
        assert!(out[2].is_sign_negative());
        assert_eq!(out[3], 2.5);
        assert_eq!(out[4], f32::NEG_INFINITY);
        assert_eq!(out[5], 0.25);

        let mut visited = Vec::new();
        storage
            .for_each_row(&mut |y, row| {
                visited.push((y, row.len(), row.format()));
                Ok(())
            })
            .unwrap();
        assert_eq!(
            visited,
            vec![(0, 6, SampleFormat::F32), (1, 6, SampleFormat::F32)]
        );
    }

    #[test]
    fn storage_format_and_length_mismatches() {
        let geometry = geo(3, 2, 2);
        let mut storage = Storage::U16(Cache::new_memory(geometry, 0u16).unwrap());
        let mut out = [0u8; 6];
        let err = storage
            .read_row_into(0, &mut RowMut::U8(&mut out))
            .unwrap_err();
        assert!(matches!(
            err,
            Error::SampleFormatMismatch {
                expected: SampleFormat::U16,
                actual: SampleFormat::U8
            }
        ));
        let err = storage.write_row_from(0, RowRef::U8(&[0; 6])).unwrap_err();
        assert!(matches!(err, Error::SampleFormatMismatch { .. }));

        let mut short = [0u16; 5];
        let err = storage
            .read_row_into(0, &mut RowMut::U16(&mut short))
            .unwrap_err();
        assert!(matches!(
            err,
            Error::ChannelLayoutMismatch {
                expected: 6,
                actual: 5
            }
        ));
        let err = storage.write_row_from(0, RowRef::U16(&short)).unwrap_err();
        assert!(matches!(err, Error::ChannelLayoutMismatch { .. }));

        // Wrong geometry using a header-sized cache in a storage mismatch.
        let small = Storage::U16(Cache::new_memory(geo(1, 1, 1), 0u16).unwrap());
        assert_ne!(small.geometry(), geometry);
        let _ = Geometry::new(1, 1).unwrap();
    }

    #[test]
    fn tiled_interfaces_compile_and_report_unsupported() {
        let geometry = geo(4, 4, 3);
        let err = TiledCache::<u8>::new(geometry, 1024, 256).unwrap_err();
        assert!(matches!(err, Error::UnsupportedOperation("spill cache")));
        let err = FileBackend::<u16>::new().unwrap_err();
        assert!(matches!(err, Error::UnsupportedOperation("spill cache")));
    }
}
