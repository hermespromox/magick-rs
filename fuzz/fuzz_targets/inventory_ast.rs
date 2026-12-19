#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Arbitrary bytes are decoded lossily so the JSON parser sees a valid
    // `&str` while still covering the whole byte range.
    let text = String::from_utf8_lossy(data);
    let _ = magick_harness::inventory::parse_clang_ast(&text);
    let _ = magick_harness::inventory::merge_layout(&mut [], &text);
});
