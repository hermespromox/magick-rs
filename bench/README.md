# Benchmarks and fuzzing (Phase 1 + Phase 2)

Fuzzing, malformed-input regression tests and criterion benchmarking
infrastructure for the differential harness (Phase 1) and the product crates
`magick-coders` / `magick-ops` (Phase 2). No performance threshold is blocking
(see spec §5.5 and Phase 2 spec §10); any regression greater than 10 % between
two commits must be flagged and investigated.

## Criterion benchmarks — Phase 1 (harness)

Location: `harness/benches/`.

| Benchmark | Function measured | Input |
| --- | --- | --- |
| `compare_bench` / `compare_rasters_exact_u8/1920x1080_rgb` | `compare::compare_rasters` with `ComparisonMode::PixelsExact` | 1920×1080 RGB U8 pair, ~1 sample in 4096 differs by 1 |
| `compare_bench` / `compare_rasters_tol_f32/1920x1080_gray` | `compare::compare_rasters` with `ComparisonMode::PixelsTol { max_abs_diff: 0.01, allow_out_of_range: true }` | 1920×1080 Gray F32 pair containing NaN, +Inf, -Inf, HDRI values > 1 and finite perturbations within tolerance |
| `hash_bench` / `sha256_file_64k` | `corpus::sha256_file` | 64 KiB temporary fixture |

Data is generated deterministically in the benchmark (LCG), so runs are
reproducible across machines.

### Running Phase 1 benchmarks locally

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

## Phase 2 product benchmarks

Locations: `crates/magick-coders/benches/decode_encode.rs` and
`crates/magick-ops/benches/resize.rs` (criterion `=0.5.1`, dev-dependencies of
the product crates, both declared with `[[bench]] harness = false`). All
inputs are deterministic LCG-generated images in memory; encoded decode inputs
are produced once before timing using our own codecs. Results are black-boxed.

| Benchmark ID | Function measured | Input |
| --- | --- | --- |
| `decode_png/1920x1080_rgb_u8`, `decode_png/4000x4000_rgb_u8` | `magick_coders::decode` (hint `png`) | synthetic RGB U8 encoded once with `encode_png` (default options) |
| `encode_png/1920x1080_rgb_u8`, `encode_png/4000x4000_rgb_u8` | `magick_coders::encode_png` | synthetic RGB U8 image, default `EncodeOptions` |
| `decode_jpeg/1920x1080_rgb_u8`, `decode_jpeg/4000x4000_rgb_u8` | `magick_coders::decode` (hint `jpeg`) | synthetic RGB U8 encoded once with `encode_jpeg` at quality 90 |
| `encode_jpeg/1920x1080_rgb_u8`, `encode_jpeg/4000x4000_rgb_u8` | `magick_coders::encode_jpeg` | synthetic RGB U8 image, default `EncodeOptions` (IM default quality 92) |
| `resize_im_50pct/1920x1080_rgba_u16`, `resize_im_50pct/4000x4000_rgba_u16` | `magick_ops::resize` with `50%` | synthetic RGBA U16 (alpha present ⇒ IM filter selection picks Mitchell) |
| `resize_im_50pct_rgb/1920x1080_rgb_u16`, `resize_im_50pct_rgb/4000x4000_rgb_u16` | `magick_ops::resize` with `50%` | synthetic RGB U16 (downscale without alpha ⇒ IM picks Lanczos) |
| `colorspace_gray/1920x1080_rgb_u16` | `magick_ops::colorspace(…, Gray)` | synthetic RGB U16 |

The `resize_im_50pct*` names reflect the IM filter-selection rule, not a
hardcoded kernel: Mitchell on RGBA/alpha/palette/upscale, Lanczos on RGB
downscale (spec §4.10, plan Task 15). One size is alive at a time
(4000×4000 RGBA U16 = 128 MB, dropped between benchmarks).

```sh
cargo bench --no-run

# Full run
cargo bench -p magick-coders --bench decode_encode
cargo bench -p magick-ops --bench resize

# Smoke run (fast; what CI uses)
cargo bench -p magick-coders --bench decode_encode -- --warm-up-time 1 --measurement-time 2 --sample-size 10
cargo bench -p magick-ops --bench resize -- --warm-up-time 1 --measurement-time 2 --sample-size 10
```

Criterion writes HTML and JSON reports to `target/criterion/`. The CI job
`bench` uploads that directory as the `criterion-report` artifact.

## Phase 2 malformed-input regression tests

No malformed input may panic, hang or allocate past its limits; every test
case asserts an error and a fast return (2 s bound per call).

| Test file | Coverage |
| --- | --- |
| `crates/magick-coders/tests/malformed.rs` | PNG truncated at 48 bytes, corrupted IHDR CRC, corrupted IDAT payload, handcrafted IHDR with width 0 / `0xFFFF_FFFF` / 1,000,000 with a **valid** local CRC32, `Limits::with_dimensions(8,8)` and `Limits::with_memory(32)` on a valid 17×13 PNG; JPEG truncated at several cut points, SOI only (`FF D8`, `FF D8 FF`), random bytes with PNG/JPEG/empty hints, 8×8 and 32-byte limits on a valid 17×13 JPEG; PPM malformed headers/payloads (missing tokens, zero dimensions, invalid maxval, non-numeric/negative dimensions, sample > maxval, truncated payload, P7, garbage) |
| `crates/magick-core/tests/validate_robustness.rs` | 1000 deterministic pseudo-random header combinations (dimensions including 0 and `u32::MAX`, all colorspaces, alpha traits, formats, depths 0..=20) through `Image::new`/`validate`; `from_storage` with 0..=8 channels and format/depth mismatches; oversized dimensions (`u32::MAX`, 1,000,000², 16,385, 16,384²) rejected by `DimensionLimitExceeded`/`AllocationLimitExceeded` before allocation |

```sh
cargo test -p magick-core -p magick-coders -p magick-ops
```

## Fuzzing

Location: `fuzz/` (separate Cargo workspace, excluded from the root workspace,
nightly pinned to `nightly-2026-12-18`, cargo-fuzz 0.13.1). Phase 2 targets
call the product parsers with reduced limits (`max_width = max_height = 1024`,
`max_memory_bytes = 4 MiB`, `CachePolicy::Memory`) so each iteration is
bounded.

| Target | Entry point | Notes |
| --- | --- | --- |
| `inventory_ast` | `inventory::parse_clang_ast` (+ `merge_layout`) | arbitrary bytes decoded lossily to `&str` |
| `ppm_decode` | `raster::decode_to_raster` | selector byte picks one of the supported hints (plus unsupported/empty); half the inputs are also prefixed with `P7\n` to drive the local PAM parser |
| `suite_json` | `suite::load_suite` (which runs `validate_suite`) | arbitrary bytes written to a unique temp file |
| `compare_rasters` | `compare::compare_rasters` | two `Raster`s from `Raster::from_fuzz_bytes` over split input, exercising every `ComparisonMode` including valid, NaN, +/-Inf and negative tolerances |
| `decode_png` | `magick_coders::decode(data, Some("png"), &opts)` | Phase 2 product PNG decoder, small limits |
| `decode_jpeg` | `magick_coders::decode(data, Some("jpeg"), &opts)` | Phase 2 product JPEG decoder, small limits |
| `cli_parse` | `magick_cli::parse_args` (and compat formatting on `InvalidOption`) | input split into up to 6 whitespace/NUL tokens, lossy UTF-8 plus raw `OsString` path |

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
cargo +nightly-2026-12-18 fuzz run decode_png -- -max_total_time=20 -timeout=5
cargo +nightly-2026-12-18 fuzz run decode_jpeg -- -max_total_time=20 -timeout=5
cargo +nightly-2026-12-18 fuzz run cli_parse -- -max_total_time=20 -timeout=5
```

Building the new targets compiles the product crates, which build the
vendored libjpeg-turbo via CMake; `cmake`, `nasm`, `gcc` and `make` must be
installed before building (`require-simd` fails loudly without `nasm`).

CI runs each target for 60 s with a 5 s per-input timeout. Generated corpora
(`fuzz/corpus/`) and crash artifacts (`fuzz/artifacts/`) are not committed; any
crash artifact must be added to a regression test before fixing.

## Reference ratio script (`phase2_ref_ratio.sh`)

`bench/phase2_ref_ratio.sh` compares candidate wall time and peak RSS against
the pinned ImageMagick 7.1.2-38 `q16` reference container on the same input
and operations:

```sh
bench/phase2_ref_ratio.sh [--write-baseline] <candidate-binary> <input-image> <operations...>
# example
bench/phase2_ref_ratio.sh --write-baseline target/release/magick-rs \
  corpus/synthetic/png-rgb@q16/image.png -resize 50% -quality 90
```

- Reads the `7.1.2-38-q16` digest from `docker/pin/digests.txt`, verifies the
  candidate binary, input image and `/usr/bin/time` (`-v`), and requires the
  reference image to be present locally.
- Measures both runs with `/usr/bin/time -v`, parses
  `Elapsed (wall clock) time` and `Maximum resident set size`, and prints a
  JSON report with `time_ratio` (`candidate / reference`) and `rss_ratio`.
- With `--write-baseline`, also writes the JSON to
  `bench/baselines/phase2-<input-basename>.json`.
- **Docker is optional and non-blocking** (never required by default CI;
  intended for local runs or `workflow_dispatch`). If Docker, the daemon, the
  digest entry, the reference image or `/usr/bin/time` is unavailable, the
  script exits **2** with a clear message.
- The input image must live under the current working directory so the
  reference container can mount it at `/work`; output is written to a temporary
  `.phase2-ratio-<pid>` directory and removed on exit.
- Ratio results are trends, not blocking thresholds; flag any >10 % regression
  against a baseline recorded on the same machine/container.

## CI coverage (`fuzz-bench.yml`)

- Trigger path filters include `crates/**`, `fuzz/**`, `bench/**`, `harness/**`
  (benches/tests), `Cargo.toml`, `Cargo.lock` and the workflow itself.
- All jobs compiling product crates — `fuzz-smoke`, `bench`, `bench-compile` —
  install `cmake`, `nasm`, `gcc` and `make` **before** any cargo build (the
  vendored libjpeg-turbo CMake build with `require-simd` needs `nasm`).
- `fuzz-smoke` builds and runs every target for 60 s with `-timeout=5`,
  including `decode_png`, `decode_jpeg` and `cli_parse`.
- `bench` runs the Phase 1 benchmarks and the Phase 2 product benchmarks as a
  fast smoke (`--warm-up-time 1 --measurement-time 2 --sample-size 10`).
- `bench-compile` runs `cargo bench --no-run` over the whole workspace
  (harness + product benches).

## Limits and interpretation

- Results are **trends on the same machine/container, not absolute numbers
  comparable across machines**. The pinned reference container has no
  guaranteed identical CPU; criterion's statistical comparison is only
  meaningful against a baseline recorded on the same runner.
- Phase 1 benchmarks measure the harness comparators and hashing guard.
  Phase 2 benchmarks measure our product codecs/operations only; they do not
  invoke ImageMagick. Use `phase2_ref_ratio.sh` for a reference ratio.
- Input sizes are fixed and synthetic; real-world data may have different
  cache behaviour and branch patterns. The 4000×4000 inputs are memory-heavy
  (up to 128 MB for RGBA U16), so smoke runs should be sequential.
- Short CI runs (`--measurement-time 2`, `--sample-size 10`) give noisy
  estimates; use them as smoke signals, not as publication-grade measurements.

## Baseline policy

- No blocking threshold (spec §5.5 and Phase 2 spec §10).
- Any regression greater than 10 % between two commits must be flagged and
  investigated.
- Baselines are recorded on the same runner/container: save a baseline with
  `cargo bench -- --save-baseline <label>` and compare against it with
  `cargo bench -- --baseline <label>`; keep the baseline label tied to the
  commit SHA. Reference ratios can be versioned via `--write-baseline` in
  `bench/baselines/`.
- Performance reports should be versioned with the commit (CI artifacts
  `criterion-report`; summaries in task reports) so regressions can be traced
  to a specific change.
- Phase 2 benchmarks (decode/encode per format at 1920×1080 and 4000×4000) and
  `phase2_ref_ratio.sh` report peak resident memory alongside wall time so
  memory regressions are visible; ratio comparisons against the pinned
  reference ImageMagick remain trend-only (spec §5.5).
