#![no_main]

use libfuzzer_sys::fuzz_target;
use magick_harness::case::ComparisonMode;
use magick_harness::compare::compare_rasters;
use magick_harness::raster::Raster;

fuzz_target!(|data: &[u8]| {
    let middle = data.len() / 2;
    let expected = Raster::from_fuzz_bytes(&data[..middle]);
    let actual = Raster::from_fuzz_bytes(&data[middle..]);
    let modes = [
        ComparisonMode::PixelsExact,
        ComparisonMode::PixelsTol {
            max_abs_diff: 0.0,
            allow_out_of_range: false,
        },
        ComparisonMode::PixelsTol {
            max_abs_diff: 0.5,
            allow_out_of_range: true,
        },
        ComparisonMode::PixelsTol {
            max_abs_diff: f64::INFINITY,
            allow_out_of_range: true,
        },
        ComparisonMode::PixelsTol {
            max_abs_diff: f64::NAN,
            allow_out_of_range: false,
        },
        ComparisonMode::PixelsTol {
            max_abs_diff: -1.0,
            allow_out_of_range: false,
        },
        ComparisonMode::Metadata,
        ComparisonMode::Structured {
            ignore_keys: Vec::new(),
        },
        ComparisonMode::Binary,
    ];
    for mode in &modes {
        let _ = compare_rasters(&expected, &actual, mode);
    }
});
