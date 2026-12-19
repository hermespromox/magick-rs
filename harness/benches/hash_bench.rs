//! Criterion benchmark for the fixture hash guard (`sha256_file` on 64 KiB).

use std::hint::black_box;
use std::io::Write;

use criterion::{criterion_group, criterion_main, Criterion};
use magick_harness::corpus::sha256_file;

fn write_64k_fixture() -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().expect("create temp file for hash benchmark");
    let bytes: Vec<u8> = (0..65_536u32).map(|i| (i % 251) as u8).collect();
    file.write_all(&bytes)
        .expect("write hash benchmark fixture");
    file.flush().expect("flush hash benchmark fixture");
    assert!(
        file.path().is_file(),
        "hash benchmark fixture path should exist: {}",
        file.path().display()
    );
    file
}

fn sha256_file_64k(c: &mut Criterion) {
    let fixture = write_64k_fixture();
    let path = fixture.path();
    c.bench_function("sha256_file_64k", |b| {
        b.iter(|| black_box(sha256_file(black_box(path))));
    });
}

criterion_group!(benches, sha256_file_64k);
criterion_main!(benches);
