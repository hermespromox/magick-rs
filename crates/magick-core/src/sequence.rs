//! Image sequence (frames) with per-frame timing/loop/page metadata.

use crate::error::Error;
use crate::image::Image;
use crate::sample::quantize;

/// Ordered list of image frames (no linked list; ABI reconstruction is a
/// Phase 3 concern).
///
/// Timing (`delay`, `duration`, `ticks_per_second`), `iterations`, `page`,
/// `dispose` and `scene` live on each frame's header, matching ImageMagick's
/// `_Image`. The sequence helpers [`Sequence::delay_millis`],
/// [`Sequence::set_delay_millis`] and [`Sequence::set_loop`] operate on
/// individual frames or apply to all frames.
///
/// A `Sequence` is never empty: the only public constructors are
/// [`Sequence::from_frames`] (which rejects an empty list with
/// [`Error::SequenceEmpty`]) and [`Sequence::push`] on an existing non-empty
/// sequence. There is intentionally no `Default` or infallible
/// `FromIterator` implementation, so an invalid or empty sequence can never
/// be produced silently; callers must handle errors explicitly.
#[derive(Clone, Debug)]
pub struct Sequence {
    frames: Vec<Image>,
}

fn validate_frame(image: &Image) -> Result<(), Error> {
    image.validate().map_err(|error| Error::Validation {
        field: "frame",
        reason: error.to_string(),
    })
}

impl Sequence {
    /// Builds a non-empty sequence from frames; every frame must validate.
    ///
    /// An empty list returns [`Error::SequenceEmpty`]; an invalid frame
    /// returns [`Error::Validation`] with field `"frame"`.
    pub fn from_frames(frames: Vec<Image>) -> Result<Self, Error> {
        if frames.is_empty() {
            return Err(Error::SequenceEmpty);
        }
        for frame in &frames {
            validate_frame(frame)?;
        }
        Ok(Self { frames })
    }

    /// Number of frames.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether the sequence has no frames.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// All frames as a slice.
    pub fn frames(&self) -> &[Image] {
        &self.frames
    }

    /// All frames mutably.
    pub fn frames_mut(&mut self) -> &mut [Image] {
        &mut self.frames
    }

    /// Frame at `index`, if present.
    pub fn frame(&self, index: usize) -> Option<&Image> {
        self.frames.get(index)
    }

    /// Mutable frame at `index`, if present.
    pub fn frame_mut(&mut self, index: usize) -> Option<&mut Image> {
        self.frames.get_mut(index)
    }

    /// Pushes a validated frame.
    ///
    /// Returns [`Error::Validation`] (field `"frame"`) if the image does not
    /// validate; the sequence is left unchanged in that case.
    pub fn push(&mut self, image: Image) -> Result<(), Error> {
        validate_frame(&image)?;
        self.frames.push(image);
        Ok(())
    }

    /// Consumes the sequence and returns its frames.
    pub fn into_frames(self) -> Vec<Image> {
        self.frames
    }

    /// Iterates frames in sequence order.
    pub fn iter(&self) -> core::slice::Iter<'_, Image> {
        self.frames.iter()
    }

    /// Frame delay in milliseconds.
    ///
    /// - If the frame has `ticks_per_second = Some(t)` with `t > 0`:
    ///   `delay * 1000 / t`.
    /// - Otherwise the GIF convention of 100 ticks/second applies:
    ///   `delay as f64 * 10.0` (documented explicit default).
    ///
    /// Returns `None` when `index` is out of range.
    pub fn delay_millis(&self, index: usize) -> Option<f64> {
        let frame = self.frames.get(index)?;
        Some(match frame.header().ticks_per_second {
            Some(t) if t > 0 => f64::from(frame.header().delay) * 1000.0 / t as f64,
            _ => f64::from(frame.header().delay) * 10.0,
        })
    }

    /// Sets a frame delay in milliseconds, converting to ticks with
    /// [`quantize::round_half_away`].
    ///
    /// Uses `ticks_per_second` when present and positive, otherwise the GIF
    /// convention (100 ticks/second: `ticks = ms / 10`). Negative/NaN delays
    /// clamp to `0`; oversized values saturate to `u32::MAX`. Out-of-range
    /// indices are ignored.
    pub fn set_delay_millis(&mut self, index: usize, ms: f64) {
        let Some(frame) = self.frames.get_mut(index) else {
            return;
        };
        let ticks = match frame.header().ticks_per_second {
            Some(t) if t > 0 => ms * t as f64 / 1000.0,
            _ => ms / 10.0,
        };
        let ticks = if ticks.is_nan() || ticks <= 0.0 {
            0
        } else {
            let rounded = quantize::round_half_away(ticks);
            if rounded >= f64::from(u32::MAX) {
                u32::MAX
            } else {
                rounded as u32
            }
        };
        frame.header_mut().delay = ticks;
    }

    /// Sets the loop count (`iterations`) on every frame.
    pub fn set_loop(&mut self, iterations: u32) {
        for frame in &mut self.frames {
            frame.header_mut().iterations = iterations;
        }
    }

    /// Validates that the sequence is non-empty and every frame is valid.
    pub fn validate(&self) -> Result<(), Error> {
        if self.frames.is_empty() {
            return Err(Error::SequenceEmpty);
        }
        for frame in &self.frames {
            validate_frame(frame)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colorspace::{AlphaTrait, Colorspace};
    use crate::geometry::Geometry;
    use crate::limits::Limits;
    use crate::sample::{Depth, SampleFormat};

    fn image(scene: u32, delay: u32, ticks: Option<i64>, iterations: u32) -> Image {
        let mut img = Image::new(
            Geometry::new(2, 2).unwrap(),
            Colorspace::SRGB,
            AlphaTrait::None,
            SampleFormat::U16,
            Depth::BITS_16,
            &Limits::default(),
        )
        .unwrap();
        {
            let header = img.header_mut();
            header.scene = scene;
            header.delay = delay;
            header.duration = delay;
            header.ticks_per_second = ticks;
            header.iterations = iterations;
        }
        img
    }

    #[test]
    fn from_frames_rejects_empty() {
        let err = Sequence::from_frames(Vec::new()).unwrap_err();
        assert!(matches!(err, Error::SequenceEmpty));
    }

    #[test]
    fn sequence_three_frames_delay_loop_and_scene() {
        let frames = vec![
            image(0, 10, Some(100), 1),
            image(1, 25, Some(100), 1),
            image(2, 5, None, 1),
        ];
        let mut seq = Sequence::from_frames(frames).unwrap();
        assert_eq!(seq.len(), 3);
        assert!(!seq.is_empty());
        assert_eq!(seq.frames().len(), 3);
        assert_eq!(seq.frame(0).unwrap().header().scene, 0);
        assert_eq!(seq.frame(1).unwrap().header().scene, 1);
        assert_eq!(seq.frame(2).unwrap().header().scene, 2);
        assert!(seq.frame(3).is_none());
        assert_eq!(seq.iter().count(), 3);

        // ticks_per_second = Some(100): delay 10 -> 100 ms.
        assert_eq!(seq.delay_millis(0), Some(100.0));
        assert_eq!(seq.delay_millis(1), Some(250.0));
        // No ticks_per_second -> GIF 100 ticks/s convention: 5 * 10 = 50 ms.
        assert_eq!(seq.delay_millis(2), Some(50.0));
        assert_eq!(seq.delay_millis(3), None);

        // set_delay_millis converts back to ticks.
        seq.set_delay_millis(0, 200.0);
        assert_eq!(seq.frame(0).unwrap().header().delay, 20);
        assert_eq!(seq.delay_millis(0), Some(200.0));
        seq.set_delay_millis(2, 75.0);
        assert_eq!(seq.frame(2).unwrap().header().delay, 8); // 7.5 rounds away -> 8
        assert_eq!(seq.delay_millis(2), Some(80.0));

        // Edge values.
        seq.set_delay_millis(0, -5.0);
        assert_eq!(seq.frame(0).unwrap().header().delay, 0);
        seq.set_delay_millis(0, f64::NAN);
        assert_eq!(seq.frame(0).unwrap().header().delay, 0);
        seq.set_delay_millis(0, 1e30);
        assert_eq!(seq.frame(0).unwrap().header().delay, u32::MAX);
        seq.set_delay_millis(99, 10.0); // out of range: ignored

        seq.set_loop(7);
        for i in 0..seq.len() {
            assert_eq!(seq.frame(i).unwrap().header().iterations, 7);
        }

        seq.frames_mut()[1].header_mut().scene = 42;
        assert_eq!(seq.frame(1).unwrap().header().scene, 42);
        assert_eq!(seq.frame_mut(1).unwrap().header().scene, 42);
    }

    #[test]
    fn push_validates_and_invalid_frame_maps_to_validation() {
        let mut seq = Sequence::from_frames(vec![image(0, 0, None, 0)]).unwrap();
        assert_eq!(seq.len(), 1);
        seq.push(image(1, 0, None, 0)).unwrap();
        assert_eq!(seq.len(), 2);

        // A truly invalid frame (zero columns) is rejected with the documented
        // Error::Validation { field: "frame" } mapping and not appended.
        let err = seq
            .push(crate::image::invalid_frame_for_test())
            .unwrap_err();
        assert!(
            matches!(&err, Error::Validation { field, .. } if *field == "frame"),
            "unexpected error: {err:?}"
        );
        assert_eq!(seq.len(), 2);
        assert!(seq.validate().is_ok());
    }

    #[test]
    fn from_frames_rejects_invalid_frame_with_validation_error() {
        let invalid = crate::image::invalid_frame_for_test();
        // Also ensure an invalid image itself fails its own validation with
        // the mapped dimension error.
        assert!(matches!(
            invalid.validate().unwrap_err(),
            Error::InvalidDimensions { width: 0, .. }
        ));
        let err = Sequence::from_frames(vec![image(0, 0, None, 0), invalid]).unwrap_err();
        assert!(
            matches!(&err, Error::Validation { field, .. } if *field == "frame"),
            "unexpected error: {err:?}"
        );
    }

    #[test]
    fn into_frames_and_iter_preserve_order() {
        let seq = Sequence::from_frames(vec![
            image(0, 1, None, 0),
            image(1, 2, None, 0),
            image(2, 3, None, 0),
        ])
        .unwrap();
        assert_eq!(seq.len(), 3);
        let scenes: Vec<u32> = seq.iter().map(|f| f.header().scene).collect();
        assert_eq!(scenes, vec![0, 1, 2]);
        let frames = seq.into_frames();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[2].header().scene, 2);
    }

    #[test]
    fn from_frames_validates_each_frame() {
        let frames = vec![image(0, 0, None, 0), image(1, 0, None, 0)];
        let seq = Sequence::from_frames(frames).unwrap();
        seq.validate().unwrap();
    }
}
