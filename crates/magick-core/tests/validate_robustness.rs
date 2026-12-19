//! Robustness tests for `Image::new`/`from_storage`/`validate` (Task 15,
//! spec §10).
//!
//! 1000 deterministic pseudo-random header combinations (dimensions including
//! 0 and `u32::MAX`, colorspaces, alpha traits, formats, depths 0..=20) must
//! never panic; oversized dimensions are rejected by limits before any
//! allocation. A separate sweep builds storages with 0..=8 channels and
//! checks `from_storage` rejects mismatches without panicking.

use std::time::{Duration, Instant};

use magick_core::{
    AlphaTrait, Cache, CachePolicy, ChannelMap, Colorspace, Depth, Error, Geometry, Image,
    ImageHeader, Limits, PixelGeometry, RowMut, SampleFormat, Storage,
};

const DIMENSIONS: [u32; 10] = [0, 1, 2, 3, 17, 16_384, 16_385, 65_535, 1_000_000, u32::MAX];
const COLORSPACES: [Colorspace; 12] = [
    Colorspace::Undefined,
    Colorspace::SRGB,
    Colorspace::RGB,
    Colorspace::Gray,
    Colorspace::LinearGray,
    Colorspace::CMYK,
    Colorspace::CMY,
    Colorspace::Lab,
    Colorspace::XYZ,
    Colorspace::HSB,
    Colorspace::YCbCr,
    Colorspace::Transparent,
];
const ALPHAS: [AlphaTrait; 3] = [
    AlphaTrait::None,
    AlphaTrait::Straight,
    AlphaTrait::Premultiplied,
];
const FORMATS: [SampleFormat; 3] = [SampleFormat::U8, SampleFormat::U16, SampleFormat::F32];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() >> 33) as usize % bound
    }
}

#[test]
fn thousand_random_header_combinations_never_panic() {
    let mut rng = Lcg(0x5eed_2026_1219);
    let mut ok_count = 0usize;
    let mut err_count = 0usize;

    for iteration in 0..1000 {
        let width = DIMENSIONS[rng.below(DIMENSIONS.len())];
        let height = DIMENSIONS[rng.below(DIMENSIONS.len())];
        let colorspace = COLORSPACES[rng.below(COLORSPACES.len())];
        let alpha = ALPHAS[rng.below(ALPHAS.len())];
        let format = FORMATS[rng.below(FORMATS.len())];
        let depth_bits = rng.below(21) as u8; // 0..=20
        let limits = match rng.below(4) {
            0 => Limits::default(),
            1 => Limits::with_dimensions(8, 8),
            2 => Limits::with_memory(32),
            _ => Limits {
                max_pixels: Some(64 * 64),
                ..Limits::default()
            },
        };

        let started = Instant::now();
        let geometry = Geometry::new(width, height);
        let result = match (geometry, Depth::new(depth_bits)) {
            (Ok(geometry), Ok(depth)) => {
                let created = Image::new(geometry, colorspace, alpha, format, depth, &limits);
                if let Ok(image) = &created {
                    // validate() must agree with the constructor and never panic.
                    assert!(
                        image.validate().is_ok(),
                        "iteration {iteration}: constructed image failed validate"
                    );
                    assert_eq!(image.width(), width);
                    assert_eq!(image.height(), height);
                    let bytes = u64::from(width)
                        .checked_mul(u64::from(height))
                        .and_then(|v| v.checked_mul(image.channels() as u64))
                        .and_then(|v| v.checked_mul(format.bytes() as u64))
                        .unwrap();
                    assert!(
                        bytes <= limits.max_memory_bytes,
                        "iteration {iteration}: {bytes} bytes exceeded budget {}",
                        limits.max_memory_bytes
                    );
                }
                created
            }
            (Err(error), _) | (_, Err(error)) => Err(error),
        };
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(1),
            "iteration {iteration}: {width}x{height} {colorspace:?} depth={depth_bits} took {elapsed:?}"
        );

        match result {
            Ok(_) => ok_count += 1,
            Err(error) => {
                err_count += 1;
                // Every rejection is a classified error, never a panic.
                match error {
                    Error::InvalidDimensions { .. }
                    | Error::DimensionLimitExceeded { .. }
                    | Error::AllocationLimitExceeded { .. }
                    | Error::InvalidDepth { .. }
                    | Error::DepthExceedsFormat { .. }
                    | Error::UnsupportedColorspace(_)
                    | Error::InvalidChannelMap { .. }
                    | Error::ChannelLayoutMismatch { .. }
                    | Error::UnsupportedOperation(_)
                    | Error::Validation { .. } => {}
                    other => panic!("iteration {iteration}: unexpected error {other:?}"),
                }
            }
        }
    }

    assert_eq!(ok_count + err_count, 1000);
    assert!(ok_count > 0, "expected some valid combinations");
    assert!(err_count > 0, "expected some rejected combinations");
}

#[test]
fn from_storage_rejects_channel_and_format_mismatches_without_panic() {
    let limits = Limits::default();
    let geometry = Geometry::new(2, 1).unwrap();
    let header_channels = ChannelMap::for_colorspace(Colorspace::SRGB, AlphaTrait::None)
        .unwrap()
        .len();
    assert_eq!(header_channels, 3);

    for channels in 0usize..=8 {
        let pixel_geometry = PixelGeometry {
            width: 2,
            height: 1,
            channels,
        };
        // Channel count 0 is rejected by the cache itself.
        if channels == 0 {
            let err_u8 = Cache::new_memory(pixel_geometry, 0u8).unwrap_err();
            assert!(matches!(err_u8, Error::ChannelLayoutMismatch { .. }));
            let err_u16 = Cache::new_memory(pixel_geometry, 0u16).unwrap_err();
            assert!(matches!(err_u16, Error::ChannelLayoutMismatch { .. }));
            let err_f32 = Cache::new_memory(pixel_geometry, 0.0f32).unwrap_err();
            assert!(matches!(err_f32, Error::ChannelLayoutMismatch { .. }));
            continue;
        }

        for (format, storage) in [
            (
                SampleFormat::U8,
                Storage::U8(Cache::new_memory(pixel_geometry, 0u8).unwrap()),
            ),
            (
                SampleFormat::U16,
                Storage::U16(Cache::new_memory(pixel_geometry, 0u16).unwrap()),
            ),
            (
                SampleFormat::F32,
                Storage::F32(Cache::new_memory(pixel_geometry, 0.0f32).unwrap()),
            ),
        ] {
            let header = ImageHeader::new(
                geometry,
                Colorspace::SRGB,
                AlphaTrait::None,
                format,
                Depth::BITS_8,
            )
            .unwrap();
            let result = Image::from_storage(header, storage, &limits);
            if channels == header_channels {
                let image = result.expect("matching storage must be accepted");
                image.validate().unwrap();
                assert_eq!(image.channels(), header_channels);
                match format {
                    SampleFormat::U8 => {
                        let mut row = vec![0u8; 2 * 3];
                        image.read_row(0, &mut RowMut::U8(&mut row)).unwrap();
                    }
                    SampleFormat::U16 => {
                        let mut row = vec![0u16; 2 * 3];
                        image.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
                    }
                    _ => {
                        let mut row = vec![0.0f32; 2 * 3];
                        image.read_row(0, &mut RowMut::F32(&mut row)).unwrap();
                    }
                }
            } else {
                let err = result.expect_err("mismatched channels must be rejected");
                assert!(
                    matches!(err, Error::ChannelLayoutMismatch { .. }),
                    "channels={channels} format={format:?} -> {err:?}"
                );
            }
        }
    }

    // Format mismatch: U16 storage behind a U8 header.
    let header = ImageHeader::new(
        geometry,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    )
    .unwrap();
    let storage = Storage::U16(
        Cache::new_memory(
            PixelGeometry {
                width: 2,
                height: 1,
                channels: 3,
            },
            0u16,
        )
        .unwrap(),
    );
    let err = Image::from_storage(header, storage, &limits).unwrap_err();
    assert!(matches!(err, Error::SampleFormatMismatch { .. }), "{err:?}");

    // Depth above format bits is rejected by from_storage.
    let header = ImageHeader::new(
        geometry,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_16,
    )
    .unwrap();
    let storage = Storage::U8(
        Cache::new_memory(
            PixelGeometry {
                width: 2,
                height: 1,
                channels: 3,
            },
            0u8,
        )
        .unwrap(),
    );
    let err = Image::from_storage(header, storage, &limits).unwrap_err();
    assert!(matches!(err, Error::DepthExceedsFormat { .. }), "{err:?}");

    // Non-memory cache policies remain explicit unsupported errors.
    let policy = CachePolicy::Spill {
        max_memory_bytes: 1024,
        tile: 64,
    };
    let err = Cache::new_with_policy(
        PixelGeometry {
            width: 2,
            height: 1,
            channels: 3,
        },
        0u8,
        &policy,
    )
    .unwrap_err();
    assert!(matches!(err, Error::UnsupportedOperation(_)), "{err:?}");
}

#[test]
fn oversized_dimensions_are_rejected_before_allocation() {
    let limits = Limits::default();
    let cases = [
        (u32::MAX, u32::MAX),
        (u32::MAX, 1),
        (1, u32::MAX),
        (1_000_000, 1_000_000),
        (16_385, 1),
        (1, 16_385),
        // Within dimension limits but far beyond the 256 MiB memory budget.
        (16_384, 16_384),
    ];
    for (width, height) in cases {
        for format in FORMATS {
            let started = Instant::now();
            let result = Image::new(
                Geometry { width, height },
                Colorspace::SRGB,
                AlphaTrait::None,
                format,
                Depth::BITS_8,
                &limits,
            );
            let elapsed = started.elapsed();
            assert!(
                elapsed < Duration::from_millis(100),
                "{width}x{height} {format:?} took {elapsed:?} (allocated before limit?)"
            );
            let err = result.unwrap_err();
            assert!(
                matches!(
                    err,
                    Error::DimensionLimitExceeded { .. } | Error::AllocationLimitExceeded { .. }
                ),
                "{width}x{height} {format:?} -> {err:?}"
            );
        }
    }
}
