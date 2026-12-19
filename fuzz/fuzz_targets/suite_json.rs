#![no_main]

use std::sync::atomic::{AtomicU64, Ordering};

use libfuzzer_sys::fuzz_target;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fuzz_target!(|data: &[u8]| {
    // `load_suite` reads a file and runs `validate_suite`; arbitrary bytes are
    // written to a unique temporary path and loaded from there.
    let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "magick-harness-fuzz-suite-{}-{serial}.json",
        std::process::id()
    ));
    if std::fs::write(&path, data).is_ok() {
        let _ = magick_harness::suite::load_suite(&path);
    }
    let _ = std::fs::remove_file(&path);
});
