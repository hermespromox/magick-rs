# Benchmarks and fuzzing (Phase 1)

Fuzzing and criterion benchmarking infrastructure for the differential harness.
Phase 1 defines the infrastructure and records baselines; no performance
threshold is blocking yet (see spec §5.5).

## Criterion benchmarks

Location: `harness/benches/`.

| Benchmark | Function measured | Input |
| --- | --- | --- |
| `compare_bench` / `compare_rasters_exact_u8/1920x1080_rgb` | `compare::compare_rasters` with `ComparisonMode::PixelsExact` | 1920×1080 RGB U8 pair, ~1 sample in 4096 differs by 1 |
| `compare_bench` / `compare_rasters_tol_f32/1920x1080_gray` | `compare::compare_rasters` with `ComparisonMode::PixelsTol { max_abs_diff: 0.01, allow_out_of_range: true }` | 1920×1080 Gray F32 pair containing NaN, +Inf, -Inf, HDRI values > 1 and finite perturbations within tolerance |
| `hash_bench` / `sha256_file_64k` | `corpus::sha256_file` | 64 KiB temporary fixture |

Data is generated deterministically in the benchmark (LCG), so runs are
reproducible across machines.

### Running locally

```sh
cargo bench --bench compare_bench
cargo bench --bench hash_bench
```

Fast pass (what CI uses):

```sh
cargo bench --bench compare_bench -- --warm-up-time 1 --measurement-time 2
cargo bench --bench hash_bench -- --warm-up-time 1 --measurement-time 2
```

Compile only (no run):

```sh
cargo bench --no-run
```

Cheap functional check of the benchmarked functions (64×64, no `cargo bench`):

```sh
cargo test -p magick-harness --test bench_smoke
```

Criterion writes HTML and JSON reports to `target/criterion/`. The CI job
`bench` uploads that directory as the `criterion-report` artifact.

## Fuzzing

Location: `fuzz/` (separate Cargo workspace, excluded from the root workspace).

| Target | Entry point | Notes |
| --- | --- | --- |
| `inventory_ast` | `inventory::parse_clang_ast` (+ `merge_layout`) | arbitrary bytes decoded lossily to `&str` |
| `ppm_decode` | `raster::decode_to_raster` | selector byte picks one of the supported hints (plus unsupported/empty); half the inputs are also prefixed with `P7\n` to drive the local PAM parser |
| `suite_json` | `suite::load_suite` (which runs `validate_suite`) | arbitrary bytes written to a unique temp file |
| `compare_rasters` | `compare::compare_rasters` | two `Raster`s from `Raster::from_fuzz_bytes` over split input, exercising every `ComparisonMode` including valid, NaN, +/-Inf and negative tolerances |

Setup and smoke run:

```sh
# Fuzz targets require nightly; CI pins the nightly by date.
rustup toolchain install nightly-2026-12-18 --profile minimal
# cargo-fuzz 0.13.1 pulls rustix 0.36.5, which fails to compile under recent
# nightly toolchains (removed `rustc_layout_scalar_valid_range_end` attribute).
# Install cargo-fuzz with the pinned stable toolchain, then run targets with
# the pinned nightly.
rustup toolchain install 1.100.1 --profile minimal
cargo +1.100.1 install cargo-fuzz --version =0.13.1
cd fuzz
cargo +nightly-2026-12-18 fuzz run ppm_decode -- -max_total_time=20 -timeout=5
```

CI runs each target for 60 s with a 5 s per-input timeout. Generated corpora
(`fuzz/corpus/`) and crash artifacts (`fuzz/artifacts/`) are not committed; any
crash artifact must be added to a regression test before fixing.

## Limits and interpretation

- Results are **trends on the same machine/container, not absolute numbers
  comparable across machines**. The pinned reference container has no
  guaranteed identical CPU; criterion's statistical comparison is only
  meaningful against a baseline recorded on the same runner.
- The benchmarks measure the harness comparators and hashing guard only; they
  do not measure ImageMagick or any Phase 2 Rust codec yet.
- Input sizes are fixed and synthetic; real-world data may have different
  cache behaviour and branch patterns.
- A single 1920×1080 comparison is millisecond-scale, so short CI runs
  (`--measurement-time 2`) give noisy estimates; use them as smoke signals,
  not as publication-grade measurements.

## Baseline policy

- No blocking threshold in Phase 1 (spec §5.5).
- Any regression greater than 10 % between two commits must be flagged and
  investigated.
- Baselines are recorded on the same runner/container: save a baseline with
  `cargo bench -- --save-baseline <label>` and compare against it with
  `cargo bench -- --baseline <label>`; keep the baseline label tied to the
  commit SHA.
- Performance reports should be versioned with the commit (CI artifacts
  `criterion-report`; summaries in task reports) so regressions can be traced
  to a specific change.
- Phase 2 benchmarks (decode/encode per format at 1920×1080 and 4000×4000) must
  also report peak resident memory and compare against the pinned reference
  ImageMagick time with a ratio (spec §5.5).
