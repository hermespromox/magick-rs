#![no_main]

use libfuzzer_sys::fuzz_target;

const HINTS: &[&str] = &[
    "png", "jpeg", "jpg", "gif", "tiff", "tif", "webp", "bmp", "pnm", "ppm", "pgm", "pbm",
    "pam", "exr", "",
];

fuzz_target!(|data: &[u8]| {
    // The first byte selects the format hint, the rest is the payload.
    let Some((selector, payload)) = data.split_first() else {
        let _ = magick_harness::raster::decode_to_raster(&[], "ppm");
        return;
    };
    let hint = HINTS[usize::from(*selector) % HINTS.len()];
    let _ = magick_harness::raster::decode_to_raster(payload, hint);
    // Half of the corpus additionally exercises the local PAM (P7) parser,
    // which would otherwise be hit only after libFuzzer discovers the magic.
    if selector & 0x80 != 0 {
        let mut pam = b"P7\n".to_vec();
        pam.extend_from_slice(payload);
        let _ = magick_harness::raster::decode_to_raster(&pam, "pam");
    }
});
