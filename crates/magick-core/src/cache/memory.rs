//! Resident memory pixel cache (`Vec<S>` interleaved).

use std::sync::Arc;

use super::{check_row_len, row_out_of_bounds, row_sample_count, PixelCache, PixelGeometry};
use crate::error::Error;
use crate::geometry::Region;
use crate::sample::Sample;

/// Fully resident interleaved `Vec<S>` pixel cache.
///
/// Allocation is a single bounded vector; `try_as_slice` always returns
/// `Some`, and `fork` clones the samples (deep copy).
#[derive(Clone, Debug)]
pub struct MemoryCache<S: Sample> {
    geometry: PixelGeometry,
    samples: Vec<S>,
}

impl<S: Sample> MemoryCache<S> {
    /// Creates a memory cache filled with `fill`.
    ///
    /// Validates the geometry and computes `width * height * channels` with
    /// checked arithmetic; an overflow returns
    /// [`Error::AllocationLimitExceeded`]. Callers enforcing a memory budget
    /// (e.g. `Image::new`) must check it before calling this constructor.
    pub fn new(geometry: PixelGeometry, fill: S) -> Result<Self, Error> {
        if geometry.width == 0 || geometry.height == 0 {
            return Err(Error::InvalidDimensions {
                width: geometry.width,
                height: geometry.height,
            });
        }
        if geometry.channels == 0 {
            return Err(Error::ChannelLayoutMismatch {
                expected: 1,
                actual: 0,
            });
        }
        let overflow = || Error::AllocationLimitExceeded {
            required_bytes: u64::MAX,
            limit_bytes: 0,
        };
        let sample_count = u64::from(geometry.width)
            .checked_mul(u64::from(geometry.height))
            .and_then(|v| v.checked_mul(geometry.channels as u64))
            .ok_or_else(overflow)?;
        // Also verify the byte size cannot overflow u64.
        sample_count
            .checked_mul(std::mem::size_of::<S>() as u64)
            .ok_or_else(overflow)?;
        let len = usize::try_from(sample_count).map_err(|_| overflow())?;
        Ok(Self {
            geometry,
            samples: vec![fill; len],
        })
    }

    fn row_len(&self) -> Result<usize, Error> {
        row_sample_count(self.geometry)
    }

    fn check_y(&self, y: u32) -> Result<usize, Error> {
        if y >= self.geometry.height {
            return Err(row_out_of_bounds(y, self.geometry));
        }
        Ok(y as usize)
    }

    fn region_len(&self, region: Region) -> Result<usize, Error> {
        let count = u64::from(region.width)
            .checked_mul(u64::from(region.height))
            .and_then(|v| v.checked_mul(self.geometry.channels as u64))
            .and_then(|v| usize::try_from(v).ok())
            .ok_or(Error::AllocationLimitExceeded {
                required_bytes: u64::MAX,
                limit_bytes: 0,
            })?;
        Ok(count)
    }
}

impl<S: Sample> PixelCache<S> for MemoryCache<S> {
    fn geometry(&self) -> PixelGeometry {
        self.geometry
    }

    fn read_row(&self, y: u32, out: &mut [S]) -> Result<(), Error> {
        let y = self.check_y(y)?;
        let row_len = self.row_len()?;
        check_row_len(out.len(), row_len)?;
        let start = y * row_len;
        out.copy_from_slice(&self.samples[start..start + row_len]);
        Ok(())
    }

    fn write_row(&mut self, y: u32, row: &[S]) -> Result<(), Error> {
        let y = self.check_y(y)?;
        let row_len = self.row_len()?;
        check_row_len(row.len(), row_len)?;
        let start = y * row_len;
        self.samples[start..start + row_len].copy_from_slice(row);
        Ok(())
    }

    fn read_region(&self, region: Region, out: &mut [S]) -> Result<(), Error> {
        region.checked_against(self.geometry)?;
        let row_len = self.row_len()?;
        let expected = self.region_len(region)?;
        check_row_len(out.len(), expected)?;
        let region_row = region.width as usize * self.geometry.channels;
        let x_offset = region.x as usize * self.geometry.channels;
        for dy in 0..region.height as usize {
            let src_start = (region.y as usize + dy) * row_len + x_offset;
            let dst_start = dy * region_row;
            out[dst_start..dst_start + region_row]
                .copy_from_slice(&self.samples[src_start..src_start + region_row]);
        }
        Ok(())
    }

    fn write_region(&mut self, region: Region, src: &[S]) -> Result<(), Error> {
        region.checked_against(self.geometry)?;
        let row_len = self.row_len()?;
        let expected = self.region_len(region)?;
        check_row_len(src.len(), expected)?;
        let region_row = region.width as usize * self.geometry.channels;
        let x_offset = region.x as usize * self.geometry.channels;
        for dy in 0..region.height as usize {
            let dst_start = (region.y as usize + dy) * row_len + x_offset;
            let src_start = dy * region_row;
            self.samples[dst_start..dst_start + region_row]
                .copy_from_slice(&src[src_start..src_start + region_row]);
        }
        Ok(())
    }

    fn fill(&mut self, sample: S) -> Result<(), Error> {
        self.samples.fill(sample);
        Ok(())
    }

    fn fork(&self) -> Arc<dyn PixelCache<S>> {
        Arc::new(self.clone())
    }

    fn try_as_slice(&self) -> Option<&[S]> {
        Some(&self.samples)
    }
}
