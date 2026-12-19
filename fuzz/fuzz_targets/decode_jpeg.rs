#![no_main]

use libfuzzer_sys::fuzz_target;
use magick_coders::{decode, DecodeOptions};
use magick_core::{CachePolicy, Limits};

fuzz_target!(|data: &[u8]| {
    // Small limits keep each iteration bounded: 1024x1024 max, 4 MiB budget.
    let mut limits = Limits::default();
    limits.max_width = 1024;
    limits.max_height = 1024;
    limits.max_memory_bytes = 4 * 1024 * 1024;
    let opts = DecodeOptions {
        limits,
        cache: CachePolicy::Memory,
        first_frame_only: true,
    };
    let _ = decode(data, Some("jpeg"), &opts);
});
