# Phase 2 — Core Model & Vertical Slice Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver the `magick-core` image model (multichannel, sequences, CMYK, HDRI, depths, metadata, row/region cache) and a complete PNG/JPEG → operation → encode vertical slice exposing a single Q16-semantics CLI (`magick` + `magick-rs`) that passes the recorded differential gate on `png-basic` (5/5), `jpeg-basic` (3/3), `identify` (1/1) and `errors` (4/4) in configuration `q16`.

**Architecture:** Five product crates under `crates/` plus the existing `harness`. `magick-canonical` is a frozen serde-only DTO crate shared by `harness` (re-exported under its Phase 1 public API) and `magick-core` (for canonical projection). `magick-core` is dependency-light (`thiserror`, `magick-canonical`) and never depends on codecs, `image`, `anyhow`, or the harness. `magick-coders` uses `png =0.18.1` for PNG and `turbojpeg =1.6.0` / `turbojpeg-sys =1.2.0` (embedded libjpeg-turbo 3.1.0, same version as the pinned reference) for JPEG decode **and** encode; PPM/PGM is internal. `magick-ops` implements IM-exact resize (0-diff against recorded fixtures), `-colorspace`, `-depth`, `-strip`. `magick-cli` manual ordered IM parser, verbatim IM error strings + help block, pipeline and two binaries. `magick-abi` stays a stub. The differential harness never depends on product crates; candidate execution is out-of-process via `mrs-harness compare --candidate`.

**Tech Stack:** Rust 1.100.1 (pinned, edition 2021, resolver 2), committed `Cargo.lock`, `png 0.18.1`, `turbojpeg 1.6.0` + `turbojpeg-sys 1.2.0` (cmake C build of libjpeg-turbo 3.1.0), `thiserror 2.0.21`, `serde 1.0.219`, `clap 4.5.37` (workspace pin, not required by the CLI parser), `criterion 0.5.1`, `cargo-deny 0.18.3`, `cargo-fuzz 0.13.1` + `nightly-2026-12-18`, bash, GitHub Actions, Docker/GHCR for recording only.

**Spec:** `docs/superpowers/specs/2026-12-19-phase2-core-design.md`

**Task dependency graph:**

```text
T1 ─► T2 ─► T3 ─► T4
 │     │     ├─► T5 ─► T6
 │     │     ├─► T7 ─► T8
 │     │     └─► T10
 │     └─────► (T2 types)
 ├─► T5/T7 (deps png/turbojpeg; core via T3)
 T2,T3 ──────────► T11 (shared parsers in magick-core; no T10 dependency)
 T5,T6,T7 ─► T9 ─► T12
 T6 ─► T8 ─► T12
 T10 ────────────► T12
 T11 ────────────► T12
 T12 ─► T13 ─► T14
 T5..T10 ─► T15 ; T11 ─► T15 (cli_parse)
 T12 ─► T16 (non bloquante, GHCR requis)
```

## Global Constraints

- Reference is ImageMagick **7.1.2-38**, commit `66f4398441a0cdc08324962a98b0c472f7df0cee`, configurations `q8`, `q16`, `q16-hdri`; default comparison config is `q16`. No product crate may link, load or vendor ImageMagick code, headers or binaries; the harness calls the reference only out-of-process.
- Rust toolchain pinned to **1.100.1** (`rust-toolchain.toml`); `Cargo.lock` committed; every external dependency exact-pinned (`=x.y.z`).
- **Ruling A:** one candidate binary, Q16 semantics; `magick-cli` builds `magick` and `magick-rs`, gate target is `target/release/magick-rs`; blocking gate is `compare --config q16 --candidate target/release/magick-rs` on `png-basic` (5/5), `jpeg-basic` (3/3), `identify` (1/1), `errors` (4/4), exit 0. Extended gate `png-basic`, `identify`, `errors` on `q8`/`q16-hdri` is verified/documented but non-blocking; `jpeg-basic` documented "q16 only".
- **Ruling B:** JPEG decode and encode via `turbojpeg = { version = "=1.6.0", default-features = false, features = ["cmake", "require-simd"] }` + `turbojpeg-sys = "=1.2.0"` (Unlicense OR MIT; embedded libjpeg-turbo **3.1.0** IJG/BSD-3-Clause/Zlib). `NOTICE` (with `docs/licenses/libjpeg-turbo/LICENSE.md` + `README.ijg`), `deny.toml`, `docs/license-policy.md` carry the exception/attribution. `require-simd` makes CMake fail if `nasm` is missing — CI installs `cmake`, `nasm`, `gcc`, `make`. `zune-jpeg`, `zune-image`, `image` are forbidden in product crates; `image` remains harness-only.
- **Ruling C:** IM error strings `@ error/<file>.c/<Func>/<line>.` are interface constants reproduced verbatim; no IM source code copied. Error strings are observed outputs only.
- **Ruling D:** initial gate uses existing fixtures only; new cases (`-colorspace`, JPEG encode, `-depth`, `-strip`, `-quality`) are in scope but require real recording via Docker/GHCR (private package: login with `packages:read`) — separate non-blocking task, never fabricated fixtures. `validate --suites suites` stays `5 suite(s), 45 case(s)`.
- **Ruling E:** do not modify harness coverage rules. `-identify` may become `diff-validé` only if all 3 configs Pass hash-verified; `PNG*`/`JPEG*` at best `partial`; `GIF*` stays `not_implemented`; `errors` excluded. Promotion requires real `--update-coverage`/`coverage-gen apply` runs on divergence-free reports; adapt the Phase 1 `coverage.rs` test honestly if promotion is real, never bypass.
- **Ruling F:** IM resize exactness = 0 sample difference, no tolerance, no per-case comparison override (ruling G). The resize spike is delivered (`.superpowers/sdd/2026-12-19-phase2-core/spike-resize.md`): default filter is **Mitchell** (B=C=1/3, support 2) when `PseudoClass`/alpha/upscale (`x_factor*y_factor > 1`), else **Lanczos `SincFast×SincFast`** support 3; both gate fixtures are Mitchell; passes are **vertical then horizontal** unless `x_factor > 1.15*y_factor` (horizontal first); alpha colour channels are alpha-weighted (`Σ(w·a·v)/Σ(w·a)`) with a separate plain-weighted alpha channel; intermediate u16 quantization via `ClampToQuantum`; Q16→U8 via `ScaleQuantumToChar(q)=((q+128)-((q+128)>>8))>>8 ≡ floor((q+128)/257)`. All exact constants/formulas are copied into Task 9.
- **Ruling H:** `gif-basic` excluded; `validate` remains 45 cases.
- **Ruling I:** operations in scope: `identify`/`-identify`, `-colorspace`, `-depth`, `-strip`, `-quality`, `-resize`. DAG: `magick-core` ← `magick-coders`, `magick-ops`; `magick-cli` → all three; `magick-abi` stub.
- Security/fuzzing/bench transversals: dimensions/allocation limits before allocation and no panic on malformed input are enforced from Task 1 (architecture/dependency guards) and in every decoder/operation (Tasks 2–12), with targeted regression tests on malformed inputs; full product criterion benches and smoke fuzz targets are delivered in Task 15 (not deferred out of Phase 2).
- Non-negotiable model scope: multichannel, sequences, CMYK, HDRI (F32 unclamped, NaN/Inf/−0.0 preserved), depths 1..=16, metadata, images > RAM (row/region cache interface + memory impl in Phase 2; spill/tiled P2 documented).
- `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` must pass; no `|| true` on harness calls; harness exit codes asserted explicitly.
- Commit `Cargo.lock` changes in the same commit as dependency changes (Task 1). Do not commit `.superpowers/` research reports.

## Review Focus

- Hidden dependence: product crates importing `image`/`harness`/`zune-*`; `magick-core` growing codec or serde dependencies; `harness` depending on product crates (only `magick-canonical` allowed).
- Silent pixel conversions: `f32` intermediates on integer paths, `as u8` truncation outside `sample::quantize`, clamping F32 values, `+0.0` erasing `-0.0`, palette/interlace shortcuts.
- Harness contract leaks: stdout newline on `identify`, extra/temporary files in cwd, partial output on error, canonicalised paths in error messages, wrong exit code (2/101 instead of 1), help text mismatch after masking.
- False coverage promotion: `diff-validé` without 3-config hash-checked Pass evidence; editing `coverage.json` by hand; bypassing `coverage.rs` test rather than adapting it explicitly; fabricated fixtures for new cases.
- Resize "almost exact": tolerances or special cases; alpha treated as a naive fourth channel; wrong edge/rounding rule; using JPEG decoded by `image`/`zune-jpeg`.
- Unsafe/limits: `png::Limits` left at 64 MiB default, JPEG header allocation before limits check, panics/overflows on malformed PNG/JPEG, unbounded temporary files.

---

### Task 1: Workspace dependencies, turbojpeg, NOTICE/licence, bootstrap

**Dependencies:** none.

**Goal:** Wire the Phase 2 dependency graph with exact pins, the libjpeg-turbo licence exception and attribution, two CLI binary targets, and an architecture guard test.

**Files:**
- Modify: `Cargo.toml`, `crates/magick-core/Cargo.toml`, `crates/magick-coders/Cargo.toml`, `crates/magick-ops/Cargo.toml`, `crates/magick-cli/Cargo.toml`, `harness/Cargo.toml`, `deny.toml`, `NOTICE`, `docs/license-policy.md` (already updated in docs commit — verify consistency), `.github/workflows/ci.yml` (install `cmake`, `nasm`, `gcc`, `make` for the C build)
- Create: `crates/magick-canonical/Cargo.toml`, `crates/magick-canonical/src/lib.rs` (empty placeholder until Task 4)
- Create: `docs/licenses/libjpeg-turbo/LICENSE.md`, `docs/licenses/libjpeg-turbo/README.ijg` (copied verbatim from the embedded `turbojpeg-sys 1.2.0` source tree `libjpeg-turbo/`)
- Create: `crates/magick-cli/src/bin/magick-rs.rs` (thin wrapper calling `magick_cli::run()`, body completed in Task 12)
- Create: `harness/tests/phase2_bootstrap.rs`
- Modify: `Cargo.lock` (regenerated and committed)

**Interfaces / exact configuration:**
- Root `[workspace.dependencies]` additions:
  ```toml
  png = "=0.18.1"
  # cmake = vendored C build of libjpeg-turbo 3.1.0; require-simd = fail loudly if nasm is missing
  turbojpeg = { version = "=1.6.0", default-features = false, features = ["cmake", "require-simd"] }
  turbojpeg-sys = "=1.2.0"
  thiserror = "=2.0.21"
  criterion = "=0.5.1"
  image = { version = "=0.25.10", default-features = false, features = ["png", "jpeg", "gif", "tiff", "webp", "bmp", "pnm"] }
  ```
  Keep `serde = "=1.0.219"` (derive), `serde_json`, `sha2`, `clap = "=4.5.37"`, `anyhow`, `tempfile` unchanged.
- `magick-canonical`: `serde.workspace = true`, crate name `magick_canonical`.
- `magick-core`: `magick-canonical = { path = "../magick-canonical" }`, `thiserror.workspace = true`.
- `magick-coders`: `magick-core = { path = "../magick-core" }`, `png.workspace = true`, `turbojpeg.workspace = true`, `turbojpeg-sys.workspace = true`, `thiserror.workspace = true`; `[dev-dependencies] criterion.workspace = true` (Task 15 adds benches).
- `magick-ops`: `magick-core = { path = "../magick-core" }`, `thiserror.workspace = true`, dev `criterion.workspace = true`.
- `magick-cli`: lib `magick_cli` (`src/lib.rs` placeholder `pub fn run() -> i32 { 110 }` to be replaced in Task 12), deps `magick-core`, `magick-coders`, `magick-ops`, `thiserror`; `[[bin]] name = "magick" path = "src/main.rs"` and `[[bin]] name = "magick-rs" path = "src/bin/magick-rs.rs"`; `[dev-dependencies] tempfile.workspace = true`.
- `harness`: add **only** `magick-canonical = { path = "../crates/magick-canonical" }` (no magick-core/coders/ops/cli); bump `image` via workspace.
- `deny.toml`: add to `[licenses].exceptions` (documented, permissive only):
  ```toml
  { name = "turbojpeg", allow = ["Unlicense"] },
  { name = "turbojpeg-sys", allow = ["Unlicense"] },
  ```
  with a comment citing the embedded libjpeg-turbo 3.1.0 C code expected licences (IJG / Modified BSD-3-Clause / Zlib — embedded C, not audited by cargo-deny as a crate) and `docs/license-policy.md`.
- `NOTICE`: append a `JPEG CODEC (libjpeg-turbo 3.1.0)` section containing verbatim:
  `This software is based in part on the work of the Independent JPEG Group.`
  plus the **full Modified BSD 3-Clause licence text** (Copyright (C) 2009-2024 D. R. Commander; Copyright (C) 2015 Viktor Szathmáry) and the IJG notice reference (Copyright (C) 1991-2020 Thomas G. Lane, Guido Vollbeding and contributors), point to `docs/licenses/libjpeg-turbo/LICENSE.md` and `docs/licenses/libjpeg-turbo/README.ijg`, and note libjpeg-turbo 3.1.0 is embedded via `turbojpeg-sys 1.2.0` in `magick-coders` only. Copy `LICENSE.md` and `README.ijg` **verbatim** from the vendored crate source (`~/.cargo/registry/src/*/turbojpeg-sys-1.2.0/libjpeg-turbo/`) into `docs/licenses/libjpeg-turbo/` (no hand rewriting).
- CI `check` job: add `sudo apt-get update && sudo apt-get install -y cmake nasm gcc make` before cargo steps. `require-simd` makes the vendored CMake build fail if `nasm` is missing (no silent non-SIMD fallback); `cmake`, `nasm`, `gcc`, `make` are all required.

**Tests (`harness/tests/phase2_bootstrap.rs`):**
- Parse root `Cargo.toml` as text: contains `png = "=0.18.1"`, `turbojpeg = { version = "=1.6.0", default-features = false, features = ["cmake", "require-simd"] }`, `turbojpeg-sys = "=1.2.0"`, `thiserror = "=2.0.21"`, `image = { version = "=0.25.10"`.
- For each product `crates/<c>/Cargo.toml`: `license.workspace = true`; no `image`, `zune-jpeg`, `zune-image`, `zune-png`, `harness` dependency string; `magick-core` has no `png`/`turbojpeg`/`anyhow`; `magick-ops` has no `magick-coders`; `magick-coders` has no `magick-ops`.
- **`harness/Cargo.toml` depends on `magick-canonical` only**: contains `magick-canonical` path dep and does NOT contain `magick-core`, `magick-coders`, `magick-ops` or `magick-cli`.
- `magick-cli/Cargo.toml` contains both `name = "magick"` and `name = "magick-rs"`.
- `deny.toml` contains `name = "turbojpeg"` and `name = "turbojpeg-sys"` in exceptions with the IJG/BSD-3-Clause/Zlib comment; `NOTICE` contains `This software is based in part on the work of the Independent JPEG Group.`, `3.1.0`, and the full BSD-3 clause text; `docs/licenses/libjpeg-turbo/LICENSE.md` exists and contains `Independent JPEG Group` and `Redistributions of source code`; `docs/licenses/libjpeg-turbo/README.ijg` exists and contains `Thomas G. Lane`.
- Existing `harness/tests/bootstrap.rs` still passes unchanged.

**Verification:**
```sh
cargo build --workspace
cargo test --workspace
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo run --locked -p magick-harness -- validate --suites suites   # validated 5 suite(s), 45 case(s)
cargo deny check licenses                                          # licenses ok
cargo build --release -p magick-cli --bin magick --bin magick-rs
test -x target/release/magick && test -x target/release/magick-rs && echo BINS_OK
```
Expected: all exit 0, `BINS_OK`, `licenses ok`, `validated 5 suite(s), 45 case(s)`. Confirm libjpeg-turbo version from registry source (`~/.cargo/registry/src/*/turbojpeg-sys-1.2.0/libjpeg-turbo/CMakeLists.txt` → `set(VERSION 3.1.0)`) and record it in `NOTICE` if different from 3.1.0 (must be 3.1.0).

**Acceptance criteria:** all commands above pass; `Cargo.lock` committed; architecture guards enforce forbidden dependencies; `magick` and `magick-rs` release binaries exist; no functional change to harness tests.

---

### Task 2: `magick-core` — samples, depth, colorspace, alpha, channels, geometry

**Dependencies:** Task 1.

**Goal:** Implement the value-layer types of the model: geometry/region/resize geometry, `SampleFormat`/`Depth`/`Sample`/central quantize, `PixelChannel`/`ChannelMap`/`ChannelMask`, `Colorspace`/`AlphaTrait`/`PixelIntensityMethod`.

**Files:**
- Create: `crates/magick-core/src/{error.rs, geometry.rs, sample.rs, channel.rs, colorspace.rs}`
- Modify: `crates/magick-core/src/lib.rs` (module declarations + re-exports)

**Interfaces (exact signatures from spec §4.1–4.3):**
- `Error`/`Result<T>` full enum from spec §4.8 (defined in `error.rs`; used by all modules).
- `Geometry { width: u32, height: u32 }` with `new` (reject 0 → `InvalidDimensions`), `pixel_count() -> u64`.
- `PixelGeometry { width: u32, height: u32, channels: usize }` is **defined in `geometry.rs`** (crate-root re-export; `cache` imports/re-exports it), not in `cache/mod.rs`.
- `Region { x, y, width, height: u32 }` with `checked_against(PixelGeometry) -> Result<()>` using `u64` math.
- `PageGeometry { width: u32, height: u32, x: i32, y: i32 }`, `Point { x: f64, y: f64 }`, `Resolution { x: f64, y: f64, units: ResolutionUnits }`, `ResolutionUnits { Undefined, PixelsPerInch, PixelsPerCentimeter }`.
- `BoxMode { Fit, Fill, Force }` and
  ```rust
  pub enum ResizeGeometry { Percent(f64), Box { width: Option<u32>, height: Option<u32>, mode: BoxMode } }
  ```
  implementing `FromStr` with `Err = Error`. Accepted forms: `"<positive number>%"`; `"<W>x<H>"` (Fit), `"<W>x<H>^"` (Fill), `"<W>x<H>!"` (Force), `"<W>x"` and `"x<H>"` with positive integers. Reject 0, NaN, Infinity, empty, trailing garbage, both dimensions absent (`"x"`, `"x^"`), and unsupported flags `>`/`<`/`@` (`UnsupportedOperation`). Provide:
  ```rust
  impl ResizeGeometry {
      pub fn target_dimensions(self, width: u32, height: u32) -> Result<(u32, u32), Error>;
  }
  ```
  Rules (spike §1.3, exact): Percent → `floor(pct * dim / 100.0 + 0.5)` per axis (no `max(1)` in this branch; 0 → `InvalidDimensions`). Box Force → `(W.unwrap_or(w), H.unwrap_or(h))`. Otherwise `scale`: both dims → `min(W/w, H/h)` for Fit, `max(W/w, H/h)` for Fill; W only → `W/w`; H only → `H/h`; target `max(floor(scale * w + 0.5), 1)` and same for height. **9 mandatory vector rows (17×13)**: `50%`→9×7, `33%`→6×4, `110%`→19×14, `64x64`→64×49, `20x20`→20×15, `20x20^`→26×20, `64x64!`→64×64, `10x`→10×8, `x10`→13×10.
- `SampleFormat { U8, U16, F32 }` with `bits()`, `bytes()`, `is_hdri()`; `Depth(u8)` with consts `BITS_1..BITS_16`, `new`, `bits`, `validate_for`; `trait Sample` with `FORMAT`, `to_normalized`, `from_normalized_raw`, `from_normalized_clamped`; impls for `u8`, `u16`, `f32`.
- `pub mod quantize` (in `sample.rs`, **only** place performing rounding/scaling):
  ```rust
  pub fn round_half_away(v: f64) -> f64;
  pub fn u8_to_u16(v: u8) -> u16;                    // u16::from(v) * 257
  pub fn u16_to_u8(v: u16) -> u8;                    // IM ScaleQuantumToChar: ((x)-(x>>8))>>8, x=v+128; == floor(v+128 / 257) == round_half_away(v*255/65535) (verified all q)
  pub fn scale_quantum_to_char(q: u16) -> u8;        // same exact formula; canonical name used by resize/coders
  pub fn normalized_to_u16(x: f64) -> u16;           // NaN -> 0, clamp, round_half_away(x*65535)
  pub fn normalized_to_u8(x: f64) -> u8;             // NaN -> 0, clamp, round_half_away(x*255)
  pub fn depth_to_normalized(v: u32, depth: Depth) -> f64; // v / ((1<<d)-1)
  pub fn normalized_to_depth(x: f64, depth: Depth) -> u32; // round_half_away(x * ((1<<d)-1))
  ```
- `PixelChannel` (values per spec §4.3; helper `pub const fn im_value(self) -> u16`), `PixelTrait` bitflags with `UNDEFINED/COPY/UPDATE/BLEND` and `contains`, `ChannelEntry`, `ChannelMap` with `for_colorspace(cs, alpha)`, `entries`, `len`, `offset`, `has_alpha`, `validate(cs, alpha, format, depth)`.
  Layouts: Gray/LinearGray (+alpha) → `[Red]` or `[Red, Alpha]`; SRGB/RGB (+alpha) → `[Red, Green, Blue]` (+`Alpha`); CMYK (+alpha) → `[Red, Green, Blue, Black]` (+`Alpha`) where Red/Green/Blue slots represent C/M/Y in CMYK; offsets `0..n`; traits default `COPY | UPDATE` for colour, `COPY | UPDATE | BLEND` for Alpha (document choice; ABI mapping deferred).
- `ChannelMask(u32)` constants: `RED/GRAY=1`, `GREEN=2`, `BLUE=4`, `BLACK=8`, `ALPHA=16`, `INDEX=32`, `READ_MASK=64`, `WRITE_MASK=128`, `META=256`, `COMPOSITE_MASK=512`, `COMPOSITE=31`, `ALL=134_217_727`; `contains`, `union`, `raw`.
- `Colorspace` (variants from spec §4.3, `#[non_exhaustive]`) with `color_channels()`, `base_colors()`, `is_supported_phase2()`; `AlphaTrait`; `PixelIntensityMethod`.
- **Shared CLI value parsers live in `magick-core`** (crate root re-exports), used by `magick-ops` and `magick-cli` (no CLI→ops parser dependency):
  ```rust
  pub fn parse_colorspace(name: &str) -> Result<Colorspace, Error>; // case-insensitive: gray/grey, lineargray/linear-gray, srgb, rgb, cmyk; else InvalidOptionValue { option: "colorspace", value }
  pub fn parse_depth(value: &str) -> Result<Depth, Error>;          // integer 1..=16; else InvalidOptionValue { option: "depth", .. }
  pub fn parse_quality(value: &str) -> Result<u8, Error>;           // integer 1..=100; else InvalidOptionValue { option: "quality", .. }
  ```
  `Error::InvalidOptionValue { option: &'static str, value: String }` is added to the `Error` enum in `error.rs` (spec §4.8).

**Tests (`#[cfg(test)]` in each module or `tests/types.rs`):**
- Positive: geometry 17×13 pixel count 221; region exactly at bounds; `ResizeGeometry::from_str` + `target_dimensions(17, 13)` for **all 9 rows** `50%`→9×7, `33%`→6×4, `110%`→19×14, `64x64`→64×49, `20x20`→20×15, `20x20^`→26×20, `64x64!`→64×64, `10x`→10×8, `x10`→13×10; channel maps for all 5 supported colorspaces with/without alpha; `ChannelMask::COMPOSITE.raw() == 31`, `ALL.raw() == 134_217_727`; `parse_colorspace` accepts case-insensitive aliases (`"Gray"`, `"grey"`, `"sRGB"`, `"RGB"`, `"CMYK"`, `"LinearGray"`), `parse_depth("8")==BITS_8`, `parse_depth("16")==BITS_16`, `parse_quality("80")==80`.
- Negative: `Geometry::new(0, 5)` / `(5, 0)` → `InvalidDimensions`; `Region` overflow/wrap (`x=u32::MAX`) → `RegionOutOfBounds`; `Depth::new(0)`, `Depth::new(17)` → `InvalidDepth`; `Depth::BITS_16.validate_for(U8)` → `DepthExceedsFormat`; `ResizeGeometry::from_str` rejects `"0%"`, `"-5%"`, `"0x10"`, `"64x0"`, `"abc"`, `""`, `"x"`, `"64x64>"`, `"@100"`; `parse_colorspace("bogus")` → `InvalidOptionValue { option: "colorspace", .. }`; `parse_depth("0")`/`"17"`/`"x"` and `parse_quality("0")`/`"101"`/`""` → `InvalidOptionValue`; `ChannelMap::validate` rejects missing alpha, duplicate channel, non-contiguous offsets, wrong base count for colorspace.
- Quantize table: `u8_to_u16(0)=0`, `u8_to_u16(255)=65535`, `u8_to_u16(128)=32896`; roundtrip `u16_to_u8(u8_to_u16(v)) == v` for all 256 values; midpoint checks `normalized_to_u8(0.5)=128` (`127.5 → 128`), `normalized_to_u8(f64::NAN)=0`, `normalized_to_u8(2.0)=255`, `normalized_to_u8(-1.0)=0`; `normalized_to_u16(1.0)=65535`; `f32::from_normalized_raw` preserves `-0.0` (`is_sign_negative`), `f32::NAN` (is_nan), `f32::INFINITY`, `2.5`; `f32::from_normalized_clamped(2.5)=1.0`.
- Alpha trait/channel invariant mismatch returns correct error.

**Verification:**
```sh
cargo test -p magick-core
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: all unit tests pass, 0 warnings.

**Acceptance criteria:** all listed types/signatures public and documented; rounding isolated in `sample::quantize` (no `as` casts for quantisation elsewhere); tests above green.

---

### Task 3: `magick-core` — Image, Metadata, Sequence, cache, limits, errors

**Dependencies:** Task 2 (`PixelGeometry` is defined in Task 2 `geometry.rs`).

**Goal:** Deliver `Image`/`ImageHeader`/`Sequence`/`Metadata`/`Limits`/`CachePolicy`, the row/region `PixelCache` trait, `MemoryCache`, COW `Cache`/`Storage`, invariants `validate()`, and pixel/conversion helpers.

**Files:**
- Create: `crates/magick-core/src/{pixel.rs, cache/mod.rs, cache/memory.rs, cache/tiled.rs, limits.rs, metadata.rs, image.rs, sequence.rs, convert.rs}`
- Modify: `crates/magick-core/src/lib.rs`

**Interfaces:**
- `Pixel { colorspace, alpha_trait, red, green, blue, black, alpha, index: f64 }` with `from_samples(&[f64], &ChannelMap)`, `to_samples(&ChannelMap) -> Vec<f64>`, `from_channel_map<S: Sample>(&[S], &ChannelMap)`, `write_to<S: Sample>`; `PixelRef`/`PixelMut` line views (`new(row: &[S], x: usize, map)`, `channel`, `channel_mut`).
- `PixelGeometry`, `trait PixelCache<S: Sample>: Send + Sync` exactly as spec §4.5; `MemoryCache<S>` (single `Vec<S>`, allocation bounded, `try_as_slice = Some`, `fork` clones); `Cache<S>` with `new_memory`, `read_row`, `write_row` (COW via `Arc::get_mut` else `fork`), `read_region`, `write_region`, `fill`, `for_each_row`, `try_as_slice`, `clone`-like `fork`; `Storage { U8(Cache<u8>), U16(Cache<u16>), F32(Cache<f32>) }` with `format`, `geometry`, `is_hdri`, `read_row_into(&mut RowMut)`, `write_row_from(RowRef)`, `for_each_row(&mut dyn FnMut(u32, RowRef) -> Result<()>)`; `RowRef<'a>`/`RowMut<'a>`.
- `cache/tiled.rs`: **frozen interfaces only** (compiles, `unimplemented`/returns `Error::UnsupportedOperation("spill cache")`): `TiledCache<S>`, `FileBackend<S>`, `CachePolicy::Spill { max_memory_bytes, tile }`, `MemoryMapped { tile }`; documented P2 sub-lot. Do not add `memmap2` yet.
- `Limits` with `Default`: `max_width = 16_384`, `max_height = 16_384`, `max_pixels = None`, `max_memory_bytes = 256 * 1024 * 1024`, `max_disk_bytes = None`, `temporary_path = None`; constructor helpers `Limits::with_dimensions(w, h)`, `Limits::with_memory(bytes)` (test convenience).
- `Metadata`: `ProfileName`, `Profile`, `Metadata` methods exactly as spec §4.6 (BTreeMap deterministic order; `ProfileName::new` validates ASCII lowercase non-empty, allows letters/digits/`-`/`_`; `strip()` clears profiles + properties, keeps artifacts; `without_artifacts()`).
- `ImageHeader`, `Image` API exactly as spec §4.6; enums `ImageClass { Direct, Pseudo }`, `Orientation` (9 variants IM 0..8), `DisposeOp`, `Compression`, `RenderingIntent`; `Clone` for `Image` forks storage COW.
- `Sequence` (`from_frames`, `len`, `is_empty`, `frames`, `frames_mut`, `frame`, `frame_mut`, `push`, `into_frames`, `iter`, `delay_millis`, `set_delay_millis`, `set_loop`, `validate`, `FromIterator<Image>`); `delay_millis` uses `ticks_per_second.unwrap_or(100)`? — default must be explicit: return `delay * 1000 / ticks_per_second` when `ticks_per_second` is `Some(t)`, else `delay as f64 * 10.0` (GIF 100 ticks/s convention), documented.
- `convert.rs`: `gray_to_rgb`, `rgb_to_gray(r,g,b, PixelIntensityMethod)`, `cmyk_to_rgb`, `rgb_to_cmyk`, `transform_colorspace(image: &mut Image, target: Colorspace)`, `associate_alpha`, `disassociate_alpha`. Implement explicit intensity methods; `Undefined` maps to Rec709Luma coefficients `0.212656, 0.715158, 0.072186` **flagged in doc comment as pending differential confirmation** (Task 16 case). CMYK formula per spec §4.9. Alpha: `c *= a` / `c /= a` (a==0 → 0); use `quantize` for integer targets, unclamped F32.
- `Image::validate()` enforcing invariants I1–I13 from spec §4.7. `Image::new` fills samples from the default `background` `Pixel` (black, alpha 1.0 for Straight/Premultiplied, 0.0 for None), document and test. `set_depth` validates and updates header depth (no pixel requantisation in core; Task 10 `-depth` requantises). `transform_colorspace` converts via `Pixel` normalised (P0) preserving F32 NaN/Inf. `set_alpha_trait` adds/removes channel: adding all-ones alpha; removing drops alpha channel; reject invalid transition with `AlphaNotRepresentable` where relevant.

**Tests:**
- Constructors: `Image::new` for Gray/RGB/RGBA/CMYK, U8/U16/F32; assert columns/rows/channels/format/geometry; `Image::new(0,0,...)` rejected.
- Each invariant I1–I13 has a negative test triggering the mapped error (e.g. `from_storage` with header/storage format mismatch → `SampleFormatMismatch`; channel count mismatch → `ChannelLayoutMismatch`; depth > format bits → `DepthExceedsFormat`; profile name `"ICC"` → `InvalidProfileName`; empty sequence → `SequenceEmpty`).
- Row/region roundtrip on 17×13 RGBA: write deterministic pattern via `write_row`, read via `read_row`, compare; region roundtrip `Region{x:2,y:3,width:5,height:4}`; out-of-bounds region error; `for_each_row` visits each row exactly once in order.
- COW: `let b = a.clone();` mutate row in `a`; `b` unchanged; `Arc::ptr_eq` not exposed — verify via content; `write_row` with shared arc triggers fork (content independence).
- `Storage` all three variants row read/write; `RowMut` length mismatch → `ChannelLayoutMismatch` (or `RegionOutOfBounds` for geometry) — choose and assert documented error.
- Limits: `Image::new` beyond `max_width` → `DimensionLimitExceeded`; allocation > `max_memory_bytes` (e.g. 16384×16384×4×2 bytes with budget 1 MiB) → `AllocationLimitExceeded` and **no allocation occurs** (test completes fast).
- Metadata: set/get/remove profile binary bytes preserved exactly (including 0x00/0xFF), case-normalisation (`set_profile("ICC")` stores `icc`? define: `ProfileName::new` rejects uppercase or normalises? spec says "normalise : ASCII, non vide, minuscules" — implement `new` accepting and lowercasing? Spec §4.6 says validates ASCII lowercase non-empty; tests should follow: `ProfileName::new("ICC")` → lowercase `"icc"` OR error. Choose: **normalise to lowercase** in `Metadata::set_profile`/`profile` key lookup via `as_str().to_ascii_lowercase()`; `ProfileName::new("ICC")` returns `InvalidProfileName` (strict), while `Metadata` helpers lowercase input before `ProfileName::new`. Document this in rustdoc and test both.) `strip()` clears profiles + properties but keeps artifacts; `without_artifacts` drops artifacts.
- Sequence: build 3 frames with delays/scene/iterations; `delay_millis` with `ticks_per_second = Some(100)` and delay 10 → 100.0; `set_loop` applies to all frames; `to_canonical` placeholder deferred to Task 4.
- Convert: gray↔rgb, cmyk→rgb known values (e.g. (0,0,0,0) → (1,1,1); (0,0,0,1) → (0,0,0); (1,0,0,0) → (0,1,1)), rgb→cmyk roundtrip; alpha associate/disassociate: `(0.5, 1.0)` → associated `(0.25, 1.0)`; a=0 disassociate → 0; F32 NaN through `transform_colorspace` remains NaN; U16 no `f32` rounding drift on gray→RGB (exact copy).
- `tiled.rs`: constructing `CachePolicy::Spill` with `Cache::new_memory` policy returns `UnsupportedOperation` (documented stub), ensuring the interface compiles.

**Verification:**
```sh
cargo test -p magick-core
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: all green.

**Acceptance criteria:** spec §4 types/invariants implemented; `validate()` covers I1–I13 with tests; memory cache and COW tested; spill/tiled interfaces compile and are documented as P2; no external dependency beyond `thiserror`/`magick-canonical`.

---

### Task 4: `magick-canonical` extraction and canonical projection

**Dependencies:** Task 3 (and Task 1 workspace).

**Goal:** Move the frozen comparison DTO into `magick-canonical`, preserve the harness public API/JSON/tests exactly, and implement `to_canonical`/`to_canonical_with`/`from_canonical` in `magick-core`.

**Files:**
- Create: `crates/magick-canonical/src/lib.rs` (types moved from `harness/src/raster.rs`, plus `from_fuzz_bytes`, `channels`, `shape`, constants)
- Modify: `crates/magick-canonical/Cargo.toml` (if placeholder created in Task 1)
- Modify: `harness/src/raster.rs` (re-export DTO; keep `decode_to_raster`, `parse_pam`, `validate_pnm_header`, decode logic)
- Modify: `harness/Cargo.toml` (already has path dep from Task 1)
- Create: `crates/magick-core/src/canonical.rs`
- Create: `crates/magick-core/tests/canonical.rs`
- Modify: `crates/magick-core/src/lib.rs`

**Interfaces:**
- `magick-canonical`:
  ```rust
  #[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
  #[serde(rename_all = "snake_case")]
  pub enum CanonicalColorspace { Gray, GrayAlpha, RGB, RGBA, CMYK, CMYKA, Unknown }
  // + channels()
  #[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
  #[serde(tag = "type", content = "samples", rename_all = "snake_case")]
  pub enum SampleStorage { U8(Vec<u8>), U16(Vec<u16>), F32(Vec<f32>) }
  #[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
  pub struct Raster { pub width: u32, pub height: u32, pub colorspace: CanonicalColorspace, pub storage: SampleStorage }
  // + channels(), shape(), from_fuzz_bytes()
  #[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
  pub struct RasterShape { pub width: u32, pub height: u32, pub colorspace: CanonicalColorspace }
  pub const MAX_DECODE_DIMENSION: u32 = 16_384;
  pub const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;
  ```
- `harness/src/raster.rs` top:
  ```rust
  pub use magick_canonical::{
      CanonicalColorspace as Colorspace, Raster, RasterShape, SampleStorage,
      MAX_DECODE_ALLOC_BYTES, MAX_DECODE_DIMENSION,
  };
  ```
  Nothing else in the harness changes functionally; `from_fuzz_bytes` now comes from `magick-canonical`.
- `magick-core`:
  ```rust
  pub struct CanonicalOptions {
      pub format: Option<SampleFormat>,
      pub alpha: Option<AlphaTrait>,
      pub fail_on_non_layout_channels: bool,
  }
  impl Default for CanonicalOptions { /* format: None, alpha: None, fail_on_non_layout_channels: true */ }
  impl Image {
      pub fn to_canonical(&self) -> Result<magick_canonical::Raster, Error>;
      pub fn to_canonical_with(&self, opts: &CanonicalOptions) -> Result<magick_canonical::Raster, Error>;
      pub fn from_canonical(r: &magick_canonical::Raster, format: SampleFormat, depth: Depth) -> Result<Image, Error>;
  }
  impl Sequence { pub fn to_canonical(&self) -> Result<Vec<magick_canonical::Raster>, Error>; }
  ```
  Implementation rules from spec §5.2: mapping table; no hidden storage conversion; `Premultiplied` disassociated unless `alpha: Some(Premultiplied)`; non-layout channels → `Error::UnsupportedLayout` if `fail_on_non_layout_channels` else ignored; `SampleFormat` conversion when `opts.format` is `Some` via `quantize` (F32 raw); allocation guard: compute `width*height*channels*bytes` with checked math and compare with a limit of `MAX_DECODE_ALLOC_BYTES` (document; return `ImageTooLargeForCanonical`), since the API has no limit param in Phase 2.
  `from_canonical`: build `Image` in requested `format` (converting storage from Raster variant via `quantize`/normalised), `Depth` validation, `Colorspace` inferred from `CanonicalColorspace` (`Gray`/`GrayAlpha` → `Gray`, `RGB/RGBA` → `SRGB`, `CMYK/CMYKA` → `CMYK`; `Unknown` → `UnsupportedLayout`), alpha trait `Straight` when alpha present else `None`.

**Tests:**
- `harness` tests unchanged: `cargo test -p magick-harness` all pass.
- Golden serialization test in `magick-canonical` (or harness): JSON of `Raster { 1x1, RGB, U8([1,2,3]) }` equals `{"width":1,"height":1,"colorspace":"rgb","storage":{"type":"u8","samples":[1,2,3]}}`; `CanonicalColorspace::Gray` serialises `"gray"`.
- `from_fuzz_bytes` behavior preserved (empty → Gray U8 width 0; selector 1/2, colorspace modulo 7, trailing bytes ignored) — move/copy existing harness tests if any; add direct tests.
- `to_canonical` mapping for all 12 layout rows of the table (Gray/LinearGray × None/Straight, SRGB/RGB × None/Straight, CMYK × None/Straight, Premultiplied disassociates: alpha 0.5, colour 0.5 premult implies straight 1.0; F32 preserved exact bits including NaN sign/payload and `-0.0`); `UnsupportedLayout` for `Lab`; mask/meta channel behaviour strict vs ignore.
- `CanonicalOptions.format = Some(U16)` on U8 image produces `SampleStorage::U16` with exact `*257`; no implicit conversion when `None`.
- `from_canonical(to_canonical)` roundtrip for U8/U16/F32 × Gray/RGB/RGBA/CMYK.
- `Sequence::to_canonical` returns one raster per frame.
- `ImageTooLargeForCanonical`: simulate via image 16384×16384 SRGB U16 RGBA? Constructing memory image that large is heavy; instead test helper `check_canonical_size(width, height, channels, bytes)` unit or use limits-injected function; document that actual check uses checked arithmetic and add a unit test on the guard function with oversized dimensions. Do not allocate 16k×16k in tests.

**Verification:**
```sh
cargo test -p magick-canonical -p magick-core -p magick-harness
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: all Phase 1 harness tests pass unchanged; new canonical tests pass.

**Acceptance criteria:** crate extracted; harness public API identical; JSON golden preserved; projection rules implemented/tested; no core→harness dependency.

---

### Task 5: `magick-coders` — PNG decode

**Dependencies:** Task 3 (core model), Task 1 (`png` dependency).

**Goal:** Decode PNG bytes into `Sequence`/`Image` with Q16 U16 storage, palette/tRNS expansion, depth metadata, error classification and anti-bomb limits.

**Files:**
- Create: `crates/magick-coders/src/{lib.rs, error.rs, png.rs, ppm.rs}` (`ppm.rs` can be stubbed in Task 6)
- Modify: `crates/magick-coders/src/lib.rs` (public `decode`, `DecodeOptions`, `CoderError`, module visibility)
- Create: `crates/magick-coders/tests/png_decode.rs`

**Interfaces:**
```rust
// error.rs
#[derive(Debug)]
#[non_exhaustive]
pub enum CoderError {
    UnknownFormat { hint: Option<String> },       // input: magic unknown and hint unknown
    UnsupportedFormat { format: String },          // encode/decode: format name not supported
    Truncated { format: &'static str },
    InvalidData { format: &'static str, detail: String },
    UnsupportedColorspace(magick_core::Colorspace),
    Limit(magick_core::Error),
    Core(magick_core::Error),
}
impl std::fmt::Display for CoderError; impl std::error::Error for CoderError;
impl From<magick_core::Error> for CoderError; // -> Core

// lib.rs
pub struct DecodeOptions { pub limits: magick_core::Limits, pub cache: magick_core::CachePolicy, pub first_frame_only: bool }
impl Default for DecodeOptions; // Limits::default(), CachePolicy::Memory, first_frame_only: true
pub fn decode(bytes: &[u8], hint: Option<&str>, opts: &DecodeOptions) -> Result<magick_core::Sequence, CoderError>;
pub fn detect_format(bytes: &[u8], hint: Option<&str>) -> Option<&'static str>; // "PNG" | "JPEG" | "PPM" | None
```
Detection: magic first (`\x89PNG\r\n\x1a\n` → PNG; `FF D8 FF` → JPEG; `P5`/`P6` → PPM), extension hint lowercase as fallback (`.png`, `.jpg`/`.jpeg`, `.ppm`/`.pnm`). PNG magic recognized but body too short/corrupt → `CoderError::Truncated { format: "PNG" }` for EOF/insufficient-data conditions from `png`, `InvalidData` for CRC/format errors.

PNG decoding implementation details:
- `png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: opts.limits.max_memory_bytes as usize })` (cap at `usize::MAX`); `read_info()`; validate `info.width/height` against `Limits` and allocation bytes (`width*height*channels*bytes`, `u64` checked, where channels derived from color type + tRNS) **before** allocating `Image`.
- With `Transformations::IDENTITY`, handle pixel layout ourselves:
  - color types: Grayscale (0), RGB (2), Indexed (3), GrayscaleAlpha (4), RGBA (6); bit depths 1/2/4/8/16 allowed by PNG spec.
  - Expand indexed via `info.palette` (3 bytes/entry) and `info.trns` (`Option<Vec<u8>>` alpha table): tRNS present → RGBA, absent → RGB (no tRNS fixture output must be RGB). Expand Gray with tRNS (transparent gray value) to GrayAlpha/RGBA as appropriate (document: GrayAlpha if only gray; acceptable).
  - 1/2/4-bit gray: sample `v` scaled to 8-bit using `quantize::depth_to_normalized` then to U16 directly (`round_half_away(x*65535)`) — equivalent to scaling to `255` then `*257` via exact normalized; depth metadata = source bit depth.
  - 8-bit samples → U16 `quantize::u8_to_u16`; 16-bit samples → U16 as-is (big-endian decode).
  - Use `Reader::next_frame(&mut buf)` (handles interlacing in `png 0.18`); buffer size `output_buffer_size()`. Read row by row from the decoded output buffer into `Image::write_row` (or build a `MemoryCache` then rows). Palette expansion must happen before writing.
  - `Image` header: `magick = Some("PNG")`, `colorspace`: Gray/GrayAlpha → `Gray`, RGB/RGBA → `SRGB`, **header depth via `Image::set_depth(Depth::new(info.bit_depth as u8)?)` (i.e. `ImageHeader.depth`, not a metadata field)**, `alpha_trait` per output channel, `format = U16`, `background` default. `metadata` may capture `info.icc_profile`/`exif_metadata`/text chunks on best-effort basis (optional, no pixel effect; if omitted document).
  - Note: expanding palette to `Direct` loses `PseudoClass`; a palette-without-alpha downscale would select Lanczos instead of IM Mitchell. No gate fixture is affected (see spec §4.10/§11; P2 `ImageClass::Pseudo`).
- Only first frame in Phase 2 (PNG APNG: `first_frame_only = true` default; if false and multiple frames, return first + document; single sequence frame). Return `Sequence::from_frames(vec![image])`.
- Limit errors: map `magick_core::Error` → `CoderError::Limit` for dimensions/allocation; `png` decoding errors indicating unexpected EOF/insufficient data → `Truncated { format: "PNG" }`; other decode errors → `InvalidData { format: "PNG", .. }`.

**Tests (`tests/png_decode.rs`, small inline/synthetic PNGs constructed with `png` encoder in dev scope — `png` is a normal dependency so usable in tests):**
- Positive: generate tiny 3×2 RGBA8, RGB8, Gray8, GrayAlpha8, Gray1/Gray4 (write via encoder with appropriate bit depth or hand-built bytes), Indexed8 with and without tRNS, 16-bit RGB; decode and assert dimensions, colorspace, alpha trait, format U16, depth metadata (8 or 16), pixel values exact (`u8::to_u16` scaling).
- Palette without tRNS → RGB; with tRNS where pixel index has alpha → RGBA with alpha 0/65535 values.
- Truncated PNG: take valid bytes, truncate to 48 bytes → `CoderError::Truncated { format: "PNG" }` (not `UnknownFormat`, not panic).
- Random/`not-an-image` bytes with hint None/`bin` → `UnknownFormat`.
- Limit negative: craft PNG header 20 000×20 000 (e.g. valid signature+IHDR only? use encoder? simplest: mutate IHDR width/height with fixed CRC or construct small raw header and expect limit/truncated; alternatively call with `Limits::with_dimensions(10, 10)` on a 17×13 PNG → `CoderError::Limit(Error::DimensionLimitExceeded {..})`). Use the latter: decode 17×13 fixture/synthetic with limits 10×10.
- Allocation negative: `Limits::with_memory(16)` on 17×13 RGBA (17*13*4*2 = 1768 bytes) → `AllocationLimitExceeded`.
- Fuzz-ish: 100 deterministic arbitrary byte buffers (LCG) with PNG hint/magic variants → `Err`, no panic.

**Verification:**
```sh
cargo test -p magick-coders
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: all green.

**Acceptance criteria:** PNG decode supports all listed color types/bit depths/palette/tRNS/interlace; Q16 U16 storage and depth metadata correct; errors distinguish truncated vs unknown vs limit; no panic on malformed input.

---

### Task 6: `magick-coders` — PNG and PPM/PGM encode

**Dependencies:** Task 5 (shared coder crate/lib), Task 3.

**Goal:** Encode `Image` to PNG (colour type and bit depth derived from model) and to PPM P6 8-bit (exact header), plus P5/P6 decode for internal tests/hints.

**Files:**
- Modify: `crates/magick-coders/src/{lib.rs, png.rs, ppm.rs, error.rs}` (use the `CoderError::UnsupportedFormat { format: String }` variant already declared in Task 5 — do not add a duplicate)
- Create: `crates/magick-coders/tests/encode.rs`

**Interfaces:**
```rust
pub struct EncodeOptions { pub quality: Option<u8>, pub strip: bool, pub progressive: bool }
impl Default for EncodeOptions; // strip: false, quality: None, progressive: false
pub fn encode(image: &magick_core::Image, format: &str, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError>;
pub fn encode_png(image: &magick_core::Image, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError>;
pub fn encode_ppm(image: &magick_core::Image, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError>;
pub fn encode_sequence(seq: &magick_core::Sequence, format: &str, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError>; // Phase 2: accepts single-frame sequence, errors on multi-frame
```
`format` case-insensitive: `"png"`, `"ppm"`/`"pnm"`; unknown → **`CoderError::UnsupportedFormat { format: format.to_string() }`** (frozen choice; no other error variant for unknown output format).

PNG encoding:
- Colour type from `image.colorspace()` + `image.alpha_trait()`:
  - `Gray`/`LinearGray` + None → `Grayscale` (0); + alpha → `GrayscaleAlpha` (4) (or expand to RGBA? use GrayscaleAlpha; fixtures only need Gray without alpha and RGB/RGBA. Document choice).
  - `SRGB`/`RGB` + None → `RGB` (2); + alpha → `RGBA` (6).
  - `CMYK` + anything → `CoderError::UnsupportedColorspace(Colorspace::CMYK)` in Phase 2.
- Bit depth: `8` if `image.depth().bits() <= 8` else `16`. For 8-bit output, quantise each U16/U8/F32 sample with `quantize::normalized_to_u8`/`u16_to_u8` (for U16 storage, `u16_to_u8`); for 16-bit output write big-endian U16 (convert U8/F32 via normalised → U16). Never emit 16-bit for a depth ≤ 8 image (harness would see U16 vs recorded U8 → shape mismatch).
- Iterate rows via `image.pixels().for_each_row(...)`; convert into an encoder buffer (`Encoder::new(&mut out, w, h)`, `set_color`, `set_depth(BitDepth::Eight|Sixteen)`, `set_compression(Compression::Balanced)` or `Fast`), `write_header()`, `write_image_data(&bytes)`, `finish()`.
- Ignore metadata except if `opts.strip` already applied upstream (no chunk emission required in Phase 2; document).
- Deterministic bytes for a given input (no timestamps) — enables unit tests.

PPM encoding:
- Header exactly `format!("P6\n{width} {height}\n255\n")` then RGB 8-bit bytes row-major.
- Gray → replicate `[g,g,g]`; GrayAlpha → replicate gray, drop alpha; RGB → RGB; RGBA → RGB dropping alpha; if `alpha_trait == Premultiplied`, disassociate the colour before dropping alpha (implement via a local conversion helper in `magick-core::convert`); test both Straight RGBA (drop alpha) and Premultiplied RGBA (disassociate then drop).
- CMYK → `UnsupportedColorspace`.
- Sample conversion to 8-bit via `quantize` (U16→U8 `u16_to_u8`, F32→U8 `normalized_to_u8`).
- Output length invariant: header `"P6\n17 13\n255\n"` is 13 bytes, payload `17*13*3 = 663` bytes, total **676** bytes. Assert exact 676.

PPM decode (`ppm.rs`): parse P5 (gray) and P6 (RGB), magic `P5`/`P6`, tokens separated by whitespace, comment `#` handling, maxval 1..65535; 8-bit maxval ≤255 → U16 `*257`, 16-bit maxval >255 → scale to 16-bit via normalised (`v*65535/maxval` round); bounds/truncation checks before alloc; reject malformed with `InvalidData`/`Truncated`. Used for tests and `.ppm` input hint.

**Tests:**
- PNG encode Gray/RGB/RGBA 8-bit: decode with `decode()` and assert colorspace, alpha, dims, exact pixel values; use `png` crate's own decoder? Our decode is enough. Also test via harness canonical struct if needed: assert encoded bytes decode to expected canonical colorspace. Assert RGBA stays RGBA (not RGB), Gray stays Gray.
- PNG 16-bit: image with `Depth::BITS_16` and U16 storage encodes 16-bit PNG; our decode returns depth 16; values exact.
- PNG U8/F32 image conversions to 8-bit: F32 0.0/0.5/1.0 → 0/128/255.
- PNG CMYK returns `UnsupportedColorspace`.
- PPM header exact for 17×13 RGBA and Gray images; total length 676 for 17×13 RGB; decoded PPM matches expected; PPM always maxval 255 even for 16-bit images; PPM decode roundtrip P5/P6 incl. comment and 16-bit.
- Malformed PPM headers (missing maxval, truncated payload, zero dims) → errors no panic.
- Determinism: encoding same image twice yields identical bytes.

**Verification:**
```sh
cargo test -p magick-coders
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: all green.

**Acceptance criteria:** PNG output color type/bit depth match harness expectations (Gray/RGB/RGBA 8-bit for fixtures); PPM P6 exact header/length; CMYK rejected explicitly; deterministic; tests cover negative cases.

---

### Task 7: `magick-coders` — JPEG decode via turbojpeg (libjpeg-turbo 3.1.0)

**Dependencies:** Task 1 (turbojpeg pins), Task 3 (core model), Task 5 (`CoderError`/detection; can be developed in parallel after Task 3).

**Goal:** Decode JPEG bytes (baseline, progressive, 4:2:0/4:4:4) with the exact libjpeg-turbo 3.1.0 engine used by the reference, producing Q16 U16 RGB/Gray `Image` with header limits checked before allocation and 0 sample difference on recorded fixtures.

**Files:**
- Create: `crates/magick-coders/src/jpeg.rs`
- Modify: `crates/magick-coders/src/lib.rs` (dispatch detection `JPEG`)
- Create: `crates/magick-coders/tests/jpeg_decode.rs`

**Interfaces:**
`decode(bytes, hint, opts)` dispatches `detect_format == Some("JPEG")` to `jpeg::decode_jpeg(bytes, opts) -> Result<Image, CoderError>`. No public API beyond `decode` required, but expose for tests:
```rust
pub(crate) fn decode_jpeg(bytes: &[u8], opts: &DecodeOptions) -> Result<magick_core::Image, CoderError>;
```

Implementation (facts from `spike-jpeg-turbojpeg.md`, verified 0/663 on all 3 fixtures):
- `turbojpeg::Decompressor::new()`; `decompressor.set_max_memory(Some(opts.limits.max_memory_bytes as usize))?` (returns `Result<()>`). **Do NOT call `set_accept_warnings(true)`** — strict default `accept_warnings = false`, any TurboJPEG warning becomes an error. Do **not** call `set_fast_upsample(true)` or enable FASTDCT (crate defaults match IM: `fastDCT=false` → `JDCT_ISLOW`, `fastUpsample=false` → `do_fancy_upsampling=TRUE`; FASTDCT gives 549/479/490 diffs, FASTUPSAMPLE 629 diffs max 78 on 4:2:0).
- `let header = decompressor.read_header(bytes)` → `width`, `height`, colorspace/subsamp/progressive fields. Header parse errors: truncated/insufficient data → `CoderError::Truncated { format: "JPEG" }`; other → `InvalidData { format: "JPEG", detail }`.
- **`read_header()` is not validation**: it succeeds on some truncated files (e.g. baseline q95 cut at 50% reads 17×13). Require `decompress()` to return `Ok` before producing any output; on error map `turbojpeg::Error::TurboJpegError(msg)` → `Truncated { format: "JPEG" }` for premature-end/insufficient-data messages, else `InvalidData { format: "JPEG", detail }`.
- Validate dimensions vs `opts.limits.max_width/max_height` and `max_pixels` if set; compute channels from header component count/colorspace; compute `width*height*channels*1` (U8 decode buffer) and `*2` (U16 storage) with `checked_mul`; enforce `max_memory_bytes` before allocating → `CoderError::Limit(Error::DimensionLimitExceeded / AllocationLimitExceeded)`.
- Choose output `PixelFormat`:
  - 3 components (YCbCr/RGB) → `PixelFormat::RGB`;
  - 1 component → `PixelFormat::Gray`;
  - CMYK/YCCK → **`PixelFormat::CMYK` only** (TurboJPEG cannot convert CMYK→RGB: `Unsupported color conversion request`). Store core CMYK in IM convention: `C_im = 255 - C_tj` (and M/Y/K). Provide helper for optional sRGB conversion `cmyk_tj_to_srgb(c_tj, m_tj, y_tj, k_tj) -> [u8;3]` = `round(C_tj * K_tj / 255)` per component (R←C, G←M, B←Y; verified 0/663); do not silently convert in the decode path.
- Build the `turbojpeg::Image` **literal** (there is no `Image::new` constructor in `turbojpeg 1.6.0`):
  ```rust
  let mut buf = vec![0u8; width * height * channels];
  let out = turbojpeg::Image {
      pixels: &mut buf[..],
      width,
      pitch: width * channels,
      height,
      format: pixel_format,
  };
  decompressor.decompress(bytes, out)?;
  ```
  Invariants enforced by the crate (panics/assertions if violated): `pitch >= width * format.size()` and `pixels.len() >= pitch * height`.
- Build core `Image`: `Geometry`, `Colorspace` (`SRGB` for RGB, `Gray` for Gray, `CMYK` for CMYK), `AlphaTrait::None`, `Format = U16`, `Depth = Depth::BITS_8`, `Limits` budget. For each row, convert U8 → U16 (`quantize::u8_to_u16`; for CMYK core values use `255 - tj` then `u8_to_u16`), write via `RowMut::U16` + `write_row`. Header `magick = Some("JPEG")`.
- Return `Image`. Sequence wrapper done in `decode`.

**Tests (`tests/jpeg_decode.rs`):**
- Synthetic roundtrip: encode a small RGB image via the Task 8 raw encoder (or `turbojpeg` at q90) then decode via `magick_coders::decode`; assert dims 17×13, `Colorspace::SRGB`, `AlphaTrait::None`, `format == U16`, `depth == 8`, and U16 values are multiples of 257.
- **Fixture parity (q16, read-only repo files via `CARGO_MANIFEST_DIR`):**
  - `corpus/synthetic/jpeg-q95@q16/image.jpg` decoded by `decode` MUST equal, sample for sample, `suites/jpeg-basic/recorded/jpeg-q95-to-ppm@q16/out.ppm` decoded by `decode` (both RGB U16) — exact `width`, `height`, `channels`, every row.
  - `corpus/synthetic/jpeg-progressive@q16/image.jpg` decoded MUST equal `suites/jpeg-basic/recorded/jpeg-progressive-to-png@q16/out.png` decoded by `decode` (RGB U16), exact.
  - `jpeg-420@q16`: decode must equal IM `ppm:-`; assert against the same fixture parity path once a recorded direct PPM exists or compare against decoded `jpeg-420-resize64` only after Task 9; at minimum assert decode of 17×13 fixture succeeds and has 4:2:0 subsamp header. (Spike verified 0/663.)
  - Any sample difference fails the task: no tolerance; investigate options (defaults ISLOW + fancy upsampling, no fast upsample, no scaling factor).
- **CMYK unit test:** helper takes **TurboJPEG-convention** CMYK (inverted vs IM: TJ 255 = no ink ⇒ white). Vectors: `cmyk_tj_to_srgb(255,255,255,255)=[255,255,255]`, `(0,0,0,0)=[0,0,0]` (matches `round(C_tj * K_tj / 255)`), plus a sampling case where `floor(c*k/255)` differs from rounded `(c*k+127)/255` to assert rounding; core CMYK inversion `C_im = 255 - C_tj` tested. (Encoding YCCK is out of gate scope; no fabricated fixture.)
- Negative: **strict/truncated** — truncate a valid baseline JPEG at 50% → `Err` (no panic); truncate progressive at 50% → `Err`; `read_header` may succeed but decode must fail; random bytes with JPEG magic → `Err` no panic; `Limits::with_dimensions(8, 8)` on 17×13 JPEG → `CoderError::Limit(DimensionLimitExceeded)`; `Limits::with_memory(32)` → `Limit(AllocationLimitExceeded)`.
- Malformed sweep: 100 deterministic arbitrary buffers prefixed with `FF D8 FF` → `Err` no panic.
- Document in code/test comment: IM accepts truncated baseline with exit 0 + warnings while product is strict (known divergence, spec §11; never add a baseline-truncated `expected_exit: 0` fixture).

**Verification:**
```sh
cargo test -p magick-coders
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: fixture parity tests pass with 0 differing samples; all negative tests return errors without panic.

**Acceptance criteria:** JPEG decode exact vs recorded q16 fixtures (jpeg-q95→PPM, jpeg-progressive→PNG); limits checked before allocation; truncated/unknown errors classified; CMYK path explicit; no `image`/`zune-jpeg` dependency.

---

### Task 8: `magick-coders` — JPEG encode via turbojpeg

**Dependencies:** Task 7 (jpeg module + turbojpeg wiring), Task 3, Task 6 (`EncodeOptions`).

**Goal:** Encode RGB/Gray `Image` to JPEG byte-identically to IM 7.1.2-38 by calling the raw TurboJPEG 3 API (`turbojpeg::raw`), reproducing `coders/jpeg.c` defaults: `optimize=1`, sampling 4:4:4 if `quality >= 90` else 4:2:0, `FASTDCT=1` if `quality <= 90` else 0, default quality 92. RGBA alpha dropped, Q16→U8 via `quantize`.

**Files:**
- Modify: `crates/magick-coders/src/jpeg.rs`, `crates/magick-coders/src/lib.rs` (`encode` dispatch `"jpeg"`/`"jpg"`), `crates/magick-coders/src/error.rs` if mapping needs a dedicated variant
- Create: `crates/magick-coders/tests/jpeg_encode.rs`

**Interfaces / exact encoding config (verified byte-identical by spike):**
```rust
pub fn encode_jpeg(image: &magick_core::Image, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError>;
pub(crate) fn jpeg_params(quality: u8) -> (i32 /*subsamp*/, i32 /*fastdct*/, i32 /*optimize*/) {
    // IM coders/jpeg.c 7.1.2-38: quality default 92;
    // subsamp = 4:4:4 (TJSAMP_444) if quality >= 90 else 4:2:0 (TJSAMP_420);
    // fastdct = 1 if quality <= 90 else 0; optimize = 1 always.
}
```
- **Do not use the safe `Compressor` façade for the IM path**: it does not expose `FASTDCT` (and defaults differ: quality 95, optimize false, subsamp None). Use `turbojpeg::raw` (`turbojpeg` re-exports it; `turbojpeg-sys = "=1.2.0"` pins the version):
  ```rust
  use turbojpeg::raw;
  let quality = opts.quality.unwrap_or(92);
  if !(1..=100).contains(&quality) {
      return Err(CoderError::InvalidQuality { quality }); // library API returns Err, never panics
  }
  let (subsamp, fastdct) = if quality >= 90 {
      (raw::TJSAMP_TJSAMP_444 as i32, 0)
  } else {
      (raw::TJSAMP_TJSAMP_420 as i32, 1)
  };
  let handle = unsafe { raw::tj3Init(raw::TJINIT_TJINIT_COMPRESS as i32) };
  assert!(!handle.is_null());
  unsafe {
      assert_eq!(raw::tj3Set(handle, raw::TJPARAM_TJPARAM_QUALITY as i32, quality as i32), 0);
      assert_eq!(raw::tj3Set(handle, raw::TJPARAM_TJPARAM_SUBSAMP as i32, subsamp), 0);
      assert_eq!(raw::tj3Set(handle, raw::TJPARAM_TJPARAM_OPTIMIZE as i32, 1), 0);
      assert_eq!(raw::tj3Set(handle, raw::TJPARAM_TJPARAM_FASTDCT as i32, fastdct), 0);
      // progressive = 0 unless opts.progressive (CLI Phase 2 never sets it);
      // if progressive: tj3Set(TJPARAM_PROGRESSIVE, 1)
      let mut buf: *mut u8 = std::ptr::null_mut();
      let mut len: u64 = 0;
      let rc = raw::tj3Compress8(
          handle, rgb.as_ptr(), w as i32, (w * channels) as i32, h as i32,
          raw::TJPF_TJPF_RGB as i32, &mut buf, &mut len,
      );
      // check rc == 0; copy slice::from_raw_parts(buf, len as usize).to_vec();
      // raw::tj3Free(buf as *mut std::ffi::c_void); raw::tj3Destroy(handle) on ALL paths (RAII guard)
  }
  ```
  Type pitfalls: `TJPARAM_*` are `u32` in bindings but `tj3Set` takes `i32`; `tj3Compress8` length is `u64` (not `usize`); `tj3Free` takes `*mut c_void`; always destroy the handle (RAII guard to avoid leaks on error). For Gray input use `TJPF_GRAY` and pitch `w`; for RGB/RGBA input produce interleaved RGB8 buffer (alpha dropped; if `Premultiplied`, disassociate first).
- Inputs: `SRGB`/`RGB` (with or without alpha), `Gray`/`LinearGray` (`TJPF_GRAY`), `CMYK` → `UnsupportedColorspace` in Phase 2 (YCCK byte-parity untested). F32/U16 → U8 via `quantize::normalized_to_u8` / `quantize::u16_to_u8`. **Exact Q16→U8 = IM `ScaleQuantumToChar(q)=((q+128)-((q+128)>>8))>>8`**; verified exhaustively equal to `floor((q+128)/257)` **and** to `round_half_away(q*255/65535)` for all 65536 values — implement `quantize::scale_quantum_to_char(q: u16) -> u8` with the IM formula and make `u16_to_u8` delegate to it (so PNG/JPEG/ops share one rule).
- Read rows via `read_row`/`for_each_row`; encode into memory; map `turbojpeg`/raw errors to `CoderError::InvalidData { format: "JPEG", detail }` / `Core`.
- `EncodeOptions::quality`: CLI passes `Some(header.quality)` only if `-quality` was set, else `None` → 92. `progressive` (already a field in Task 6) defaults to `false` (Phase 2 CLI doesn't expose `-interlace JPEG`).

**Tests (`tests/jpeg_encode.rs`):**
- Roundtrip: encode synthetic RGB 17×13 quality 92, decode via own decoder; dims match, colorspace RGB; JPEG magic `FF D8 FF` and EOI `FF D9`.
- Default quality: `encode_jpeg(img, &EncodeOptions::default())` bytes equal `encode_jpeg(img, &EncodeOptions { quality: Some(92), .. })`.
- **IM byte-parity sizes** using `corpus/synthetic/pnm-rgb-u8/image.ppm` (17×13 RGB8, decoded by own PPM decoder) — spike-measured against `magick in.ppm -strip -quality Q out.jpg` and **byte-identical**:
  - q92 default → **847 bytes**; q95 → **919**; q91 → **831**; q90 → **815**; q50 → **450**; q75 → **506**; q85 → **554**; q89 → **570**; q86/… only listed ones required: assert at least q92=847, q95=919, q90=815, q75=506, q50=450 exact lengths **and** exact bytes compare against optional committed hashes? Lengths + decoded pixel equality are the deterministic assertions; if a reference-encoded file is not committed, assert exact lengths above and that output decodes via own decoder to expected IM pixels (spike verified). (Do not fabricate reference bytes.)
  - q92 with `-sampling-factor 4:2:0` equivalent (subsamp override not exposed in Phase 2 API; may be tested via a unit-only params helper) → 599; 4:2:2 → 691; progressive q92 → 1114 (optional if helper exposes overrides).
- Quality effect: q50 vs q95 differ; both decode.
- RGBA input: encodes, decoded output RGB (no alpha) opaque.
- Gray input: encodes grayscale JPEG (decodes Gray).
- Determinism: two encodes identical bytes.
- CMYK image → `UnsupportedColorspace`.
- U16 Q16 input `v*257` → encoded/decoded 8-bit values match `v` (no `round(q*255/65535)` drift: verify `scale_quantum_to_char` threshold q=128→0, q=129→1, q=32896 (128*257) → 128, q=65535→255); F32 0.5 → 128.
- Invalid format string `encode(..., "jpegx", ..)` → `UnsupportedFormat`.

**Verification:**
```sh
cargo test -p magick-coders
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: all green.

**Acceptance criteria:** JPEG encode works via libjpeg-turbo with default quality 92 and centralized subsampling; RGBA/Gray/Q16 paths tested; determinism; CMYK rejected explicitly; no `image`/`jpeg-encoder` dependency.

---

### Task 9: `magick-ops` — IM-exact `resize` (Mitchell/Lanczos, alpha, rounding; 0-diff)

**Dependencies:** Task 2 (`ResizeGeometry`, `BoxMode`, `quantize`), Task 3 (model), Tasks 5/6/7 (decode PNG/JPEG + decode recorded outputs for vectors).

**Goal:** Implement `-resize` matching ImageMagick 7.1.2-38 Q16 pixel-for-pixel on the recorded fixtures (`png-rgba-resize50@q16` → 9×7 RGBA, **Mitchell + alpha blend**; `jpeg-420-resize64@q16` → 64×49 RGB, **Mitchell**), per `spike-resize.md` (prototype verified 0/252 and 0/9408, control Lanczos 0/189). **0 differing samples required; no tolerance/override.**

**Files:**
- Create: `crates/magick-ops/src/{lib.rs, resize.rs}`
- Create: `crates/magick-ops/tests/resize_geometry.rs`, `crates/magick-ops/tests/resize_vectors.rs`
- Spike reference (read-only, not modified): `.superpowers/sdd/2026-12-19-phase2-core/spike-resize.md`; prototype reference `/root/.hermes/cache/scratch/resize-spike/prototype/resize_proto.rs`. Everything needed is copied below.

**Interfaces:**
```rust
pub fn resize(image: &magick_core::Image, geometry: ResizeGeometry) -> Result<magick_core::Image, magick_core::Error>;
```
Behavior:
- Target `(cols, rows) = geometry.target_dimensions(w, h)?` (spec §4.1, 9 vectors). If `cols == w && rows == h`, return faithful clone.
- Output image: same `Colorspace`, `AlphaTrait`, `SampleFormat`, `Depth`, metadata as input. Q16 path works on `u16` interleaved rows (U16 storage). If storage is U8, U16 or F32: implement Q16 (`U16`) exact path required by fixtures; U8 can be widened (`v as u16 * 257`) → resize → narrow with `scale_quantum_to_char`; F32 HDRI uses IM formulas not covered by the Q16 spike → return `Error::UnsupportedOperation("resize F32 HDRI")` for F32 in Phase 2 (documented; Q16 candidate). Do not silently apply Q16 clamp to F32.
- **Default filter selection** (replicate IM `ResizeImage`, `resize.c:4034-4044`; no explicit `-filter` in Phase 2):
  ```text
  if (x_factor == 1.0 && y_factor == 1.0) -> Point (handled by identity clone)
  else if PseudoClass || alpha_trait != None || (x_factor * y_factor > 1.0) -> MITCHELL
  else -> LANCZOS
  ```
  Our model has no `PseudoClass` in Phase 2 (`ImageClass::Direct`; palette expanded at decode). Both gate fixtures select Mitchell via alpha (`png-rgba`) and upscale (`jpeg-420`, `64/17`). **Known gap**: IM selects Mitchell for palette-without-alpha downscale because of `PseudoClass`; our Direct expansion would pick Lanczos — no gate fixture affected; handle in P2 sub-lot (`ImageClass::Pseudo`), document in code/spec §11.
- **Constants / kernels (exact)**:
  ```text
  EPS = 1.0e-12 ; QUANTUM_RANGE = 65535.0 ; QSCALE = 1.0 / 65535.0

  safe_reciprocal(x): sign = if x < 0 { -1.0 } else { 1.0 };
      if sign * x < EPS { sign / EPS } else { 1.0 / x }

  ClampToQuantum(q): if q.is_nan() || q <= 0.0 { 0 }
      else if q >= 65535.0 { 65535 } else { (q + 0.5) as u16 }

  ScaleQuantumToChar(q): x = q as u32 + 128; ((x - (x >> 8)) >> 8) as u8
      // == floor((q+128)/257); use quantize::scale_quantum_to_char

  MITCHELL (B = C = 1/3, support = 2.0, blur = 1.0):
      two_b = 2.0*B
      c = [1.0 - B/3.0,  -3.0 + two_b + C,  2.0 - 1.5*B - C,
           (4.0/3.0)*B + 4.0*C,  -8.0*C - two_b,  B + 5.0*C,  (-1.0/6.0)*B - C]
        // = [8/9, -2, 7/6, 16/9, -10/3, 2, -7/18] up to f64 repr
      cubic_bc(x): if x < 1.0 { c0 + x*(x*(c1 + x*c2)) }
                   else if x < 2.0 { c3 + x*(c4 + x*(c5 + x*c6)) }
                   else { 0.0 }

  LANCZOS (SincFast x SincFast, support = 3.0):
      weight(x) = sinc_fast(|x| / 3.0) * sinc_fast(|x|)
      sinc_fast(x):
        if x > 4.0 { let a = PI * x; return a.sin() / a; }
        xx = x * x;
        const C: [f64; 10] = [
          0.173611107357320220183368594093166520811e-2,
         -0.384240921114946632192116762889211361285e-3,
          0.394201182359318128221229891724947048771e-4,
         -0.250963301609117217660068889165550534856e-5,
          0.111902032818095784414237782071368805120e-6,
         -0.372895101408779549368465614321137048875e-8,
          0.957694196677572570319816780188718518330e-10,
         -0.187208577776590710853865174371617338991e-11,
          0.253524321426864752676094495396308636823e-13,
         -0.177084805010701112639035485248501049364e-15,
        ];
        p = C[9]; for k in (0..9).rev() { p = C[k] + xx * p; }
        (xx - 1.0)*(xx - 4.0)*(xx - 9.0)*(xx - 16.0)*p
  ```
- **Separable pass** `filter_pass(src, out_len, factor, is_horizontal, kernel)`:
  ```text
  in_len = if horizontal { src.width } else { src.height }
  scale_raw = max(1.0 / factor + EPS, 1.0)
  support   = scale_raw * kernel.support()          // 2.0 Mitchell, 3.0 Lanczos
  scale     = safe_reciprocal(scale_raw)
  for o in 0..out_len:
      bisect = (o as f64 + 0.5) / factor + EPS
      start  = ((bisect - support + 0.5).max(0.0)) as usize      // truncation/floor
      stop   = ((bisect + support + 0.5).min(in_len as f64)) as usize
      n = stop.saturating_sub(start); if n == 0 { continue }
      weights[k] = kernel.weight(scale * (p as f64 - bisect + 0.5)) for p in start..stop
      density = sum(weights)
      if density != 0.0 && density != 1.0 { d = safe_reciprocal(density); weights[k] *= d }
      for other in 0..other_len:
          if has_alpha (RGBA; GrayAlpha handled analogously):
              gamma = 0.0; num = [0.0; 3]
              for k, w in weights:
                  s = src[start+k, other]
                  a = w * QSCALE * (s.alpha as f64)
                  for c in 0..3 { num[c] += a * s[c] as f64 }
                  gamma += a
              gamma = safe_reciprocal(gamma)
              for c in 0..3 { dst[c] = ClampToQuantum(gamma * num[c]) }
              acc = sum(w * s.alpha as f64)
              dst[alpha] = ClampToQuantum(acc)
          else:
              for c in 0..channels:
                  acc = 0.0; for k, w in weights { acc += w * src[start+k, other][c] as f64 }
                  dst[c] = ClampToQuantum(acc)
  ```
  No clamp/edge extension: window is intersected with `[0, in_len)` and renormalized (`start`/`stop` are truncations, not `round()`). Accumulate in `f64`, `k` increasing; **no FMA (`mul_add`), no reassociation/SIMD reduction over taps** (parallelize only over independent output rows/columns). Intermediate pass stored in `u16` via `ClampToQuantum` (one quantization per pass); `tmp` is u16 Q16.
- **Pass order** in `resize`:
  ```text
  x_factor = cols as f64 * safe_reciprocal(w_in as f64)
  y_factor = rows as f64 * safe_reciprocal(h_in as f64)
  if x_factor > 1.15 * y_factor {          // CachePenaltyFactor
      tmp = filter_pass(src, cols, x_factor, horizontal=true)
      out = filter_pass(tmp, rows, y_factor, horizontal=false)
  } else {
      tmp = filter_pass(src, rows, y_factor, horizontal=false)
      out = filter_pass(tmp, cols, x_factor, horizontal=true)
  }
  ```
  Both gate fixtures take the `else` branch (vertical then horizontal).
- 8-bit input → Q16: `v as u16 * 257` (our decoded PNG/JPEG U16 storage already satisfies this). Output 8-bit conversion via `scale_quantum_to_char`.
- Do not implement `-filter` explicitly (deferred); only the two default kernels above.

**Tests:**
- Geometry: all **9 rows** from Task 2 (`50%`→9×7, `33%`→6×4, `110%`→19×14, `64x64`→64×49, `20x20`→20×15, `20x20^`→26×20, `64x64!`→64×64, `10x`→10×8, `x10`→13×10); invalid geometry errors.
- Filter-selection unit tests: Direct RGB 17×13 downscale 50% → Lanczos; RGBA → Mitchell; upscale (64x64 on 17×13 RGB) → Mitchell; identity → clone.
- `scale_quantum_to_char` exhaustive over 0..=65535 equals `floor((q+128)/257)`.
- Identity: resize to same dimensions returns equal pixels (all channels/depth/metadata).
- **Vector parity tests (q16 fixtures, read-only):**
  1. `png-rgba-resize50@q16`: input `corpus/synthetic/png-rgba@q16/image.png` → `decode()` (RGBA U16) → `resize(50%)` → assert exactly equals `decode("suites/png-basic/recorded/png-rgba-resize50@q16/out.png")`: dims 9×7, RGBA, every U16 sample equal (0/252 diffs; no tolerance).
  2. `jpeg-420-resize64@q16`: input `corpus/synthetic/jpeg-420@q16/image.jpg` → `decode()` (RGB U16, libjpeg-turbo) → `resize(64x64)` → assert exactly equals `decode("suites/jpeg-basic/recorded/jpeg-420-resize64@q16/out.png")`: dims 64×49, RGB, every sample equal (0/9408).
  3. Optional control vector: `jpeg-420` downscale `50%` vs a Lanczos reference is not committed; rely on unit filter-selection tests and the spike's 0/189 control (do not fabricate fixture bytes).
- Synthetic tests: 2×2 → 1×1; alpha corner cases (all opaque, all transparent, half transparent, alpha=0 colour division by gamma uses `safe_reciprocal` → must not NaN/panic); constant-colour image stays constant; single-row/column; 1×1 source; F32 returns explicit `UnsupportedOperation` (test the error).
- Out-of-range geometry (`Box { width: Some(u32::MAX), .. }`) → error from target dims/allocation limits, no panic.

**Vector loop (ruling F):** Run vector tests; if a sample differs, inspect first differing coordinate/channel and verify one variable at a time (filter selection, kernel constants, vertical/horizontal order, `start`/`stop` truncation, `bisect` EPS, `scale_raw` EPS, `safe_reciprocal` for density/gamma, intermediate `ClampToQuantum` u16, accumulation order/no FMA, alpha QSCALE before accumulation). Do not add tolerances. Acceptance requires 0-diff on both vectors.

**Verification:**
```sh
cargo test -p magick-ops
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: `resize_vectors` passes with 0 differing samples; geometry/filter/quantize/synthetic tests green.

**Acceptance criteria:** both q16 resize fixtures exact (0-diff) with Mitchell + alpha-weighting + Q16 rules above; filter selection and pass order implemented as specified; no comparison override or tolerance; deterministic; tests do not depend on harness; PseudoClass palette gap documented as known limitation (out of gate).

---

### Task 10: `magick-ops` — `colorspace`, `depth`, `strip` (+ quality helper)

**Dependencies:** Task 3 (convert/metadata), Task 2.

**Goal:** Implement the Phase 2 operations surface consumed by the CLI: `-colorspace` (Gray/sRGB/RGB/CMYK model support), `-depth` requantisation, `-strip`, `-quality` header setting.

**Files:**
- Create: `crates/magick-ops/src/{colorspace.rs, depth.rs, strip.rs}`
- Modify: `crates/magick-ops/src/lib.rs`
- Create: `crates/magick-ops/tests/ops.rs`

**Interfaces:**
```rust
pub fn colorspace(image: &magick_core::Image, target: magick_core::Colorspace) -> Result<magick_core::Image, magick_core::Error>;
pub fn depth(image: &magick_core::Image, depth: magick_core::Depth) -> Result<magick_core::Image, magick_core::Error>;
pub fn strip(image: &magick_core::Image) -> magick_core::Image; // metadata.strip()
pub fn set_quality(image: &magick_core::Image, quality: u8) -> Result<magick_core::Image, magick_core::Error>; // 1..=100, sets header.quality
```
- **No `parse_colorspace` in `magick-ops`**: parsing lives in `magick-core` (Task 2: `magick_core::{parse_colorspace, parse_depth, parse_quality}`), defined in `magick-core` and consumed by `magick-cli`. `magick-ops` receives typed `Colorspace`/`Depth`/`u8`.
- `colorspace`: uses `Image::transform_colorspace` (clone then transform, or mutate clone); Gray→RGB replicates gray; RGB→Gray uses `PixelIntensityMethod::Undefined` centralized rule (documented pending Task 16 parity); CMYK conversions per spec §4.9 without ICC. Preserve alpha trait where valid (Gray+alpha ↔ RGBA etc. via `Pixel`); metadata retained (`magick` changes only at encode time).
- `depth` (**frozen behavior**): clone image; requantise samples to target depth in current storage format **and** set header depth via `Image::set_depth`. Formula for U16 storage: `norm = f64::from(q)/65535`; `d = normalized_to_depth(norm, depth)`; `q' = round_half_away(d * 65535 / ((1<<depth.bits())-1))`; this makes `-depth 8` values exact 8-bit multiples of 257 and `-depth 16` identity on those values. **F32 storage:** clamp finite values to `[0,1]`, `NaN → 0.0`, `+Inf → 1.0`, `-Inf → 0.0`, quantize to depth lattice `d / ((1<<bits)-1)` and store as `f32` (documented: F32 `-depth` IM parity unverified — no HDRI recording in Phase 2). U8 storage: `Depth::validate_for` / `Image::set_depth` enforce invariant I7 — requesting a depth > 8 on U8 storage returns `Error::DepthExceedsFormat` (reject before clone; the behaviour is therefore the only one consistent with the spec and supersedes the earlier "values remain 8-bit lattice" wording). `-depth` never changes `SampleFormat` (storage stays U16 in Q16 candidate; output encoder chooses bit depth from `header.depth`).
- `strip`: clone + `metadata.strip()` (profiles + properties cleared, artifacts retained); pixels unchanged.
- `quality`: validate 1..=100 else `Error::InvalidOptionValue { option: "quality", value: quality.to_string() }`; set header.quality (CLI parses via `magick_core::parse_quality`).

**Tests:**
- `colorspace` Gray→RGB: gray value 0.5 (U16 32768?) replicate exactly to R=G=B; RGB→Gray yields expected luma for a known red/green/blue triple using documented coefficients; alpha preserved (GrayAlpha → RGBA with same alpha); CMYK→RGB values `(0,0,0,0)→white`, `(0,0,0,1)→black`.
- `depth` U16: image with values 0, 128*257, 65535; `depth(8)` yields each sample multiple of 257 and nearest 8-bit level; `depth(16)` leaves exact 8-bit-lattice values unchanged; header.depth updated (`image.depth() == 8`); `depth(BITS_1)` and `depth(BITS_16)` endpoints. `depth` F32: `[0.25, 0.5, 1.5, NaN, +Inf, -Inf]` with `BITS_8` → `[64/255, 128/255, 1.0, 0.0, 1.0, 0.0]` (clamp finite to [0,1], NaN→0, +Inf→1, -Inf→0, rounded to 8-bit lattice stored as f32) asserted explicitly; document F32 IM parity unverified.
- `strip`: image with profile `icc` + property `comment` + artifact `png:compression-level` → after strip profiles/properties empty, artifact retained, pixels/header unchanged.
- `set_quality`: 0 and 101 rejected (`InvalidOptionValue { option: "quality", .. }`); 80 sets header.quality; encode JPEG later uses it.
- Roundtrip canonical: `colorspace(Gray→RGB)` then `to_canonical` gives RGB with replicated values.
- Parser tests live in Task 2 (`magick-core`), not here.

**Verification:**
```sh
cargo test -p magick-ops
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: all green; note parity of `-colorspace`/`-depth`/`-strip`/`-quality` with IM is **not** claimed until recorded cases exist (Task 16); unit tests validate model semantics only.

**Acceptance criteria:** operations implemented on model with tests; invalid inputs error cleanly; metadata stripping semantics; no codec dependency.

---

### Task 11: `magick-cli` — ordered IM parser, compatibility messages, help block

**Dependencies:** Task 1 (bins/lib skeleton), Task 2 (`ResizeGeometry`, `parse_colorspace`, `parse_depth`, `parse_quality`), Task 3 (errors/colorspace/depth types). Does **not** depend on Task 10 (`magick-ops`): all value parsers live in `magick-core`.

**Goal:** Implement argument parsing (conversion + `identify`), operation enum, verbatim IM error strings and the exact help block for unknown options; unit/integration tests on argv → parsed command/errors without requiring the full pipeline.

**Files:**
- Create: `crates/magick-cli/src/{lib.rs, args.rs, compat.rs, help.rs}`
- Create: `crates/magick-cli/tests/data/help_masked.txt` (18 180 bytes, extracted from `suites/errors/recorded/unknown-option@q16/stdout` by replacing the 6 identity header lines with markers per spec §7.3)
- Create: `crates/magick-cli/tests/args.rs`
- Modify: `crates/magick-cli/src/main.rs`, `crates/magick-cli/src/bin/magick-rs.rs`

**Interfaces:**
```rust
pub enum Operation {
    Resize(magick_core::ResizeGeometry),
    Colorspace(magick_core::Colorspace),
    Depth(magick_core::Depth),
    Quality(u8),
    Strip,
}
pub struct ConvertInvocation { pub input: std::ffi::OsString, pub operations: Vec<Operation>, pub output: std::ffi::OsString }
pub struct IdentifyInvocation { pub format: String, pub inputs: Vec<std::ffi::OsString> }
pub enum Command { Convert(ConvertInvocation), Identify(IdentifyInvocation), Help, Version }
#[derive(Debug)]
pub enum CliError {
    InvalidOption(String),       // "-bogus" as received
    MissingOptionValue(String),  // "-resize"
    MissingInput,
    MissingOutput,
    MultipleInputsUnsupported,
    InvalidResize(String),
    InvalidColorspace(String),
    InvalidDepth(String),
    InvalidQuality(String),
    UnknownSubcommand(String),
    Io { message: String },
    Decode { message: String },
    Encode { message: String },
}
pub fn parse_args(args: &[std::ffi::OsString]) -> Result<Command, CliError>;
```
**Exact compatibility strings (`compat.rs`)** — constants/functions, no formatting surprises:
- `const PREFIX: &str = "magick: ";`
- `unable_open_image(path: &str) -> String` → `format!("magick: unable to open image '{path}': No such file or directory @ error/blob.c/OpenBlob/3759.")`
- `invalid_argument_option(opt: &str) -> String` → `format!("magick: invalid argument for option {opt} @ error/magick-cli.c/MagickImageCommand/1420.")`
- `insufficient_image_data(path: &str) -> String` → `format!("magick: insufficient image data in file `{path}' @ error/png.c/ReadPNGImage/3998.")`
- `no_decode_delegate(path: &str) -> String` → `format!("magick: no decode delegate for this image format `{path}' @ error/constitute.c/ReadImageInternal/776.")`
- All messages are emitted with a single trailing `\n` on stderr; stdout empty except `invalid_argument_option` which prints the help block on stdout before the stderr line.
- Paths are inserted verbatim from argv (`OsString` → lossy? use `to_string_lossy()`; fixture paths are ASCII; preserve exactly as received, no canonicalisation, no basename extraction).
- Provisional messages for errors not covered by fixtures (missing option value, unknown output extension, wrong arg count, invalid colorspace/depth/quality) must be defined as constants in `compat.rs` and documented as "provisional, to be frozen by recording"; they must exit 1 and print nothing on stdout. Recommended format: `magick: invalid argument for option {opt} @ error/magick-cli.c/MagickImageCommand/1420.` for missing value; `magick: unable to write image '{out}' @ error/constitute.c/WriteImage/1355.` for unknown output extension (provisional, flagged in doc comment).

**Parser rules (exact):**
- `args` excludes argv[0].
- If first arg is `identify` → identify parser: accepts `-format <value>` anywhere; other `-x` → `InvalidOption`; remaining positionals are inputs (at least one else error); **`-format` is required in Phase 2 (frozen): absence → `CliError::MissingOptionValue("-format")`, exit 1, stdout empty — no implicit default format**; tests use explicit `-format`.
- Conversion parser sequential:
  - Iterate tokens. Token starts with `-`: must match known options; consume following value for `-resize`, `-colorspace`, `-depth`, `-quality` (if missing → `MissingOptionValue`); `-strip` no value. Value parsing delegates to **`magick_core::parse_colorspace` / `parse_depth` / `parse_quality` / `ResizeGeometry::from_str`** (mapping their error to the matching `CliError::InvalidColorspace`/`InvalidDepth`/`InvalidQuality`/`InvalidResize` carrying the message; see Task 2). Unknown option → `InvalidOption(token)` immediately (even if other args exist; `-bogus` alone → invalid).
  - Non-option token: before any option → candidate input (first one); after at least one option → candidate output (last one). For `magick missing.png out.png`: first non-option input=`missing.png`, second non-option output=`out.png` (no options: rule = first positional input, last positional output, extra positional → error). For `identify` args are handled separately.
  - After loop: require exactly one input and one output; missing output/input → error. Multiple inputs before first option → error (Phase 2 single-input).
  - `--help`/`-help` → `Command::Help` (prints help block, exit 0); `--version`/`-version` → `Command::Version` (prints `Version: ImageMagick 7.1.2-38 Q16 x86_64 (magick-rs)` and exits 0; not compared by harness).
- `parse_args` never touches filesystem.

**Help block (`help.rs` + data extraction):**
- Build `crates/magick-cli/tests/data/help_masked.txt` once by running a small Python snippet over `suites/errors/recorded/unknown-option@q16/stdout`: splitlines(keepends=True); replace each line whose prefix is one of the 6 mask prefixes with `<version-line>\n` / `<copyright-line>\n` / `<license-line>\n` / `<features-line>\n` / `<delegates-line>\n` / `<compiler-line>\n` exactly as `harness/src/compare.rs` does (check exact marker names and newline handling in `compare.rs::mask_paths_bytes`/header-mask function before writing the script); concatenate remainder. Assert resulting length == 18 180 and sha256 prefix `ea85486d6d31`.
- `help.rs` stores the body text after the 6 header lines; `pub fn help_text() -> String` emits 6 header lines starting exactly with the required prefixes (`Version: ImageMagick `, `Copyright: `, `License: https://imagemagick.org`, `Features: `, `Delegates:`, `Compiler: `) followed by the exact body from `help_masked.txt` (excluding markers). The body is a compatibility interface constant derived from recorded output (ruling C), not copied from IM source.

**Tests (`tests/args.rs`):**
- Parse `["img.png", "-resize", "50%", "out.png"]` → Convert with input `img.png`, ops `[Resize(Percent(50.0))]`, output `out.png`; parse `"-resize", "64x64"` order preserved; `-colorspace Gray`, `-depth 8`, `-quality 80`, `-strip`; multiple ops order preserved.
- Parse `["missing.png", "out.png"]` → input/output; `["-bogus"]` → `InvalidOption("-bogus")`; `["-resize"]` → missing value; `["img.png"]` → missing output; `["-bogus", "img.png", "out.png"]` → invalid option; invalid values `-colorspace bogus`, `-depth 17`, `-quality 101`, `-resize 0%` → corresponding `Invalid*` errors sourced from core parsers.
- Identify: `["identify", "-format", "%m %wx%h %[colorspace] %z", "/tmp/in/image.png"]` → IdentifyInvocation format/inputs; unknown option → invalid; `["identify", "/tmp/in/image.png"]` → `MissingOptionValue("-format")`; empty input list → error.
- Help: `help_text()` masked with the same 6-prefix rule equals `help_masked.txt` **exactly** (byte-for-byte), length 18 180, and sha256 hex starts with `ea85486d6d31`. Also assert the raw text contains the 6 required prefix starts at the first 6 lines.
- Exact message bytes: each compat function returns the literal string from spec §7.3 including punctuation and final period (no trailing newline inside function; newline added by emitter). Assert via `assert_eq!`.
- Provisional errors: each returns a `CliError` variant and no panic.

**Verification:**
```sh
cargo test -p magick-cli --test args
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: help masked equality and message byte assertions pass.

**Acceptance criteria:** exact parser semantics for all harness argv forms; four IM messages byte-exact; help block masked byte-exact (18 180 bytes); no clap error output path; no filesystem access in parser; provisional messages clearly documented.

---

### Task 12: `magick-cli` — pipeline, I/O, `magick` + `magick-rs` binaries, q16 gate

**Dependencies:** Tasks 5, 6, 7, 8, 9, 10, 11.

**Goal:** Assemble the end-to-end CLI: format detection, decode → operations → encode, `identify`, atomic output, exact error routing/exit codes, both binaries, and pass the blocking q16 gate on all four suites.

**Files:**
- Modify: `crates/magick-cli/src/{lib.rs, main.rs, args.rs}`; create `crates/magick-cli/src/{run.rs, identify.rs}` (names flexible)
- Create: `crates/magick-cli/tests/cli.rs`
- Verify no changes to `harness/` or `suites/`

**Interfaces / behavior:**
- `pub fn run_with_args(args: &[OsString]) -> i32` (or `run()` reading `std::env::args_os().skip(1)`) returning exit code; `main.rs` and `bin/magick-rs.rs` both `fn main() { std::process::exit(magick_cli::run()); }` (same behavior, prefix fixed `magick: `).
- Conversion flow:
  1. parse args (Task 11); on `CliError::InvalidOption` → print `help_text()` to stdout, `eprintln!("{message}")`, return 1. Other parse errors → stderr message + 1, stdout empty.
  2. Read input file bytes with `std::fs::read(&input)`. On error: if `NotFound` → `unable_open_image(&input_string)`; other IO → `unable_open_image`-like or `Io` provisional message; stderr + 1; **no output file**.
  3. Detect format with `magick_coders::decode(bytes, extension_hint, &DecodeOptions::default())`. `UnknownFormat` → `no_decode_delegate(&input_string)`; `Truncated { format: "PNG" }` (and JPEG if desired) → `insufficient_image_data(&input_string)` for PNG; other decode errors → provisional stderr + 1; no output file. Input path string = exact argument.
  4. Apply operations in order to `Sequence` frames (Phase 2 single frame; operate via `magick-ops`): `Resize` → `resize`, `Colorspace` → `colorspace`, `Depth` → `depth`, `Quality` → `set_quality`, `Strip` → `strip`. Propagate op errors to provisional stderr + exit 1.
  5. Determine output format from output extension (lowercase): `.png` → "png"; `.ppm`/`.pnm` → "ppm"; `.jpg`/`.jpeg` → "jpeg"; else `CoderError::UnsupportedFormat` → provisional message + exit 1, no file.
  6. Encode to `Vec<u8>` via `magick_coders::encode` with `EncodeOptions { quality: quality_set.then_some(header.quality), strip: false, progressive: false }`; on error stderr + 1. JPEG decode is strict: a truncated baseline/progressive JPEG is an error (exit 1, no output).
  7. Write output with `std::fs::write(&output, &bytes)` **only after** successful encode; on write error stderr + 1 (and remove partial if any? write is single call).
  8. Success: exit 0, stdout empty, stderr empty.
- `identify` flow:
  1. parse (Task 11 requires `-format`; absence is `MissingOptionValue("-format")` → exit 1, stdout empty); read each input (same missing/unknown/truncated error mapping; exact path); decode header/image via `decode` with default options (17×13 tiny; acceptable; alternatively a future header-only path). Determine `%m` = `image.header().magick` ("PNG"/"JPEG"/"PPM"), `%w`/`%h` = columns/rows, `%[colorspace]` = display name (`SRGB` → `sRGB`, `Gray` → `Gray`, `RGB` → `RGB`, `CMYK` → `CMYK`), `%z` = `image.depth().bits()` (8 for 8-bit PNG, 16 for 16-bit PNG).
  2. Substitute format: scan chars; `%m`, `%w`, `%h`, `%z` simple tokens; `%[colorspace]` exact; `%w` followed by literal `x` is fine (`%wx%h` → `<w>x<h>`); unknown `%...` left literal or error? Define: `%[unknown]` → error provisional; tests only use known. Print for each input with `print!` **no trailing newline**; exit 0, stderr empty. No files created.
- `--help` → print `help_text()`, exit 0; `--version` → print version line, exit 0.
- Never read stdin; never create temp files in cwd; do not canonicalise paths.

**Tests (`tests/cli.rs`)** — use `env!("CARGO_BIN_EXE_magick")` and `env!("CARGO_BIN_EXE_magick-rs")`, `tempfile::TempDir` (add dev-dependency `tempfile = "=3.19.1"` to magick-cli Cargo.toml; workspace pin exists):
- For both binaries, run argv forms mirroring suites against copies of real fixture inputs (read from `corpus/synthetic/...` and `errors/...` via `CARGO_MANIFEST_DIR/../../`):
  - `png-rgba@q16/image.png out.ppm` → exit 0, stdout/stderr empty, `out.ppm` exists, no other files; bytes start `P6\n17 13\n255\n`.
  - `png-rgba@q16/image.png -resize 50% out.png` → 0, `out.png` exists; not required pixel-exact here (Task 13 gate asserts), but assert file exists and no extra files.
  - `png-gray@q16/image.png out.png`, `png-palette@q16/image.png out.png`, `jpeg-q95@q16/image.jpg out.ppm`, `jpeg-progressive@q16/image.jpg out.png`, `jpeg-420@q16/image.jpg -resize 64x64 out.png` → exit 0, only expected output.
  - `identify -format "%m %wx%h %[colorspace] %z" <png-rgb@q8>` → stdout exactly `PNG 17x13 sRGB 8` (**16 bytes**, no newline), exit 0; `<png-rgb@q16>` → `PNG 17x13 sRGB 16` (**17 bytes**); `<png-rgb@q16-hdri>` → `PNG 17x13 sRGB 16` (17 bytes).
- Errors (cwd temp empty):
  - `missing.png out.png` → exit 1, stdout empty, stderr exactly `magick: unable to open image 'missing.png': No such file or directory @ error/blob.c/OpenBlob/3759.\n`, no files.
  - `-bogus` → exit 1, stderr exactly `magick: invalid argument for option -bogus @ error/magick-cli.c/MagickImageCommand/1420.\n`, stdout masked equals `help_masked.txt` (reuse helper/masking in test; verify 18 180 bytes after masking), no files.
  - `<errors truncated image.png> out.png` → exit 1, stderr exactly ``magick: insufficient image data in file `<path>' @ error/png.c/ReadPNGImage/3998.\n`` with `<path>` = exact argument passed, stdout empty, **no out.png**.
  - `<errors not-an-image image.bin> out.png` → exit 1, stderr exactly ``magick: no decode delegate for this image format `<path>' @ error/constitute.c/ReadImageInternal/776.\n``, no out.png.
  - Output extension `.xyz` → exit 1, no output; `-resize` without value → exit 1, no output.
- No extra files anywhere in temp cwd after every case (read_dir count check).

**Gate verification (blocking):**
```sh
cargo build --release -p magick-cli --bin magick --bin magick-rs
test -x target/release/magick && test -x target/release/magick-rs
CAND="$PWD/target/release/magick-rs"
for s in png-basic jpeg-basic identify errors; do
  cargo run --locked -p magick-harness -- compare \
    --suite "$s" --config q16 --candidate "$CAND" \
    --report "/tmp/phase2-$s-q16.json"
done
```
Expected lines:
- `suite png-basic config q16: 5 passed, 0 divergences, 0 unsupported, 0 errors` exit 0
- `suite jpeg-basic config q16: 3 passed, 0 divergences, 0 unsupported, 0 errors` exit 0
- `suite identify config q16: 1 passed, 0 divergences, 0 unsupported, 0 errors` exit 0
- `suite errors config q16: 4 passed, 0 divergences, 0 unsupported, 0 errors` exit 0
- `git status --porcelain -- 'suites/*/fixtures.json'` empty (no divergence fixture written).
- `cargo run --locked -p magick-harness -- validate --suites suites` → `validated 5 suite(s), 45 case(s)`.

**Acceptance criteria:** blocking q16 gate fully green on all four suites with exit 0; both binaries behave identically; CLI tests cover positive/negative argv, exact stdout/stderr/exit, no stray files; no harness or suite edits.

---

### Task 13: Phase 2 CI gate (script + `ci.yml`) and negative gate self-tests

**Dependencies:** Task 12.

**Goal:** Make the blocking q16 gate reproducible in CI with explicit exit-code and JSON counter assertions, add the non-blocking extended (`q8`/`q16-hdri`) gate, and prove the gate catches bad candidates via temporary-suite negative tests. Never modify harness rules.

**Files:**
- Create: `harness/scripts/phase2_gate.sh`
- Create: `harness/scripts/phase2_gate_selftest.sh`
- Modify: `.github/workflows/ci.yml` (add `phase2` and `phase2-extended` jobs)

**`harness/scripts/phase2_gate.sh` specification:**
```bash
#!/usr/bin/env bash
set -euo pipefail
# Usage: bash harness/scripts/phase2_gate.sh [--extended]
# Run from repo root. Default: blocking q16 gate. --extended: q8/q16-hdri checks.
```
- Resolve repo root from script path (`cd "$(dirname "$0")/../.."`).
- `cargo build --release -p magick-cli --bin magick-rs` (and assert `target/release/magick-rs` executable; also build/verify `magick` in the check job).
- Candidate absolute path `CAND="$PWD/target/release/magick-rs"`.
- Snapshot `sha256sum suites/*/fixtures.json` into a temp file (handling absent files consistently, e.g. `find suites -name fixtures.json -print0 | sort -z | xargs -0 sha256sum`).
- Blocking loop: for `s:expected` pairs `png-basic:5 jpeg-basic:3 identify:1 errors:4`:
  - `set +e; cargo run --locked -p magick-harness -- compare --suite "$s" --config q16 --candidate "$CAND" --report "$TMP/phase2-$s-q16.json"; code=$?; set -e`
  - Assert `code -eq 0` else exit 1 with message.
  - Parse report with `python3`: assert `report["suite"] == s`, `report["config"] == "q16"`, `report["passed"] == expected`, `report["divergences"] == 0`, `report["unsupported"] == 0`, `report["errors"] == 0`, and no case verdict is not `{"type":"pass"}`; print summary line.
  - Exit non-zero on any assertion; never `|| true`.
- Assert `git status --porcelain -- 'suites/*/fixtures.json'` is empty or snapshot unchanged (fail if any suite `fixtures.json` changed).
- Validate: run `cargo run --locked -p magick-harness -- validate --suites suites`; assert output contains exactly `validated 5 suite(s), 45 case(s)`.
- If `--extended`: `png-basic` on `q16-hdri` (5/5) plus the four non-resize PNG cases on `q8` (filtered: `png-rgba-to-ppm`, `png-gray-to-png`, `png-rgba-to-png`, `png-palette-to-png`, 1/1 each — a Q16 candidate cannot byte-match IM Q8 resize intermediates, ≤1 difference, see spec §8.2/ruling A); `identify:1` and `errors:4` on `q8` and `q16-hdri`. Same compare + JSON assertions (`passed == expected`, zeros). **Never run `jpeg-basic` on q8/q16-hdri** (documented q16-only; jpeg-420-resize64 diverges ≤1). Extended checks exit nonzero on failure; the CI job sets `continue-on-error: true` (non-blocking initially).
- Reports written to `mktemp -d` (outside repo, e.g. `${TMPDIR:-/tmp}`), cleaned via trap. No files in `suites/` or repo.

**`harness/scripts/phase2_gate_selftest.sh` specification (negative tests, temp suites only):**
- `set -euo pipefail`; repo root; require `harness` built (`cargo build --locked -p magick-harness`).
- `TMP="$(mktemp -d)"`; trap cleanup.
- Copy `suites/identify` → `$TMP/identify` and `suites/errors` → `$TMP/errors` and `suites/png-basic` → `$TMP/png-basic` (do not copy `recorded`? copy whole suite; compare reads recorded relative to suite dir; corpus inputs resolved from repo root because cwd = repo root; verify this works in implementation; if compare resolves corpus relative to suite path, adapt path copying accordingly while keeping suite temp).
- Create fake candidate scripts (POSIX shell) and a helper `run_expect_divergence <suite_dir> <script> <case_filter_or_all> <expect_substr>`:
  - run `cargo run --locked -p magick-harness -- compare --suite "$suite_dir" --config q16 --candidate "$script" --report "$TMP/report.json"` with `set +e`; assert exit code **1** (not 0/2); parse report assert `divergences > 0` and `errors == 0`; assert `$suite_dir/fixtures.json` exists and contains `"open"`; assert repo `suites/<name>/fixtures.json` unchanged (checksum before/after).
- Negative cases:
  1. `identify` fake candidate: prints correct stdout **plus `\n`** → divergence (stdout) + exit 1.
  2. `identify` fake candidate: writes an extra file `extra.tmp` in cwd (and correct stdout) → divergence `unexpected output file` + exit 1.
  3. `identify` fake candidate: exits `2` with correct stdout → divergence (exit code) + exit 1.
  4. `identify` fake candidate: correct stdout but stderr `error: bad` → divergence (stderr) + exit 1.
  5. `errors` fake candidate: on `truncated-png` case prints exact stderr and exits 1 but also creates `out.png` → divergence (unexpected output file / files mismatch) + exit 1.
  6. `png-basic` fake candidate for `png-rgba-to-png@q16`: copies `suites/png-basic/recorded/png-gray-to-png@q16/out.png` to `out.png` (wrong colorspace/type) and exits 0 → divergence (raster shape/colorspace mismatch) + exit 1.
- Keep the script offline (no Docker/network), store fake scripts under `$TMP/bin`, clean up.

**`.github/workflows/ci.yml` changes:**
- In `check` job: install `cmake nasm gcc make` (apt, `sudo apt-get update && sudo apt-get install -y cmake nasm gcc make`) before build/tests so the turbojpeg C build works; keep existing tests/fmt/clippy/deny/replay/validate steps unchanged.
- New job `phase2` (blocking): `runs-on: ubuntu-latest`; checkout; install pinned Rust 1.100.1 with rustfmt/clippy; `sudo apt-get update && sudo apt-get install -y cmake nasm gcc make`; run `bash harness/scripts/phase2_gate.sh`; run `bash harness/scripts/phase2_gate_selftest.sh`; upload reports artifact optional.
- New job `phase2-extended` (`continue-on-error: true`, non-blocking initially): checkout; toolchain; `sudo apt-get update && sudo apt-get install -y cmake nasm gcc make`; run `bash harness/scripts/phase2_gate.sh --extended` (only q8/q16-hdri for `png-basic`, `identify`, `errors`; no `jpeg-basic`).
- Do not weaken existing jobs; keep explicit exit-code assertions.

**Verification:**
```sh
bash harness/scripts/phase2_gate.sh
# expected: four "suite <s> config q16: <n> passed, 0 divergences, 0 unsupported, 0 errors"
# plus "validated 5 suite(s), 45 case(s)" ; exit 0
bash harness/scripts/phase2_gate.sh --extended
# expected: png-basic 5 passed on q8 & q16-hdri; identify 1; errors 4; exit 0
bash harness/scripts/phase2_gate_selftest.sh
# expected: all negative cases detected; exit 0
git status --porcelain -- suites   # empty
```
Expected: exit 0 for all three; any changed committed `fixtures.json` fails the scripts.

**Acceptance criteria:** q16 gate script + CI job enforce explicit assertions; extended non-blocking job configured and passes locally; negative selftest proves detection of newline/extra file/exit 2/wrong stderr/partial file/wrong raster; no modifications to `harness/src`, `suites/*` committed files, or coverage rules.

---

### Task 14: Coverage ruling E, coverage test adaptation, README/status report

**Dependencies:** Task 13 (real q16 + extended runs produce reports).

**Goal:** Apply ruling E with real divergence-free reports, promote `-identify` to `diff-validé` (3 configs Pass) and `PNG*`/`JPEG*` to `partial` (q16), adapt the Phase 1 coverage test honestly, and document Phase 2 status.

**Files:**
- Create: `harness/scripts/phase2_coverage.sh`
- Modify (generated by tool): `inventory/coverage.json`
- Modify: `harness/tests/coverage.rs` (adapt `committed_coverage_matches_inventory_and_is_all_not_implemented`)
- Create: `docs/phase2-status.md`
- Modify: `README.md`

**Important verified constraint:** `validate_coverage` checks all promoted entries against **only the current invocation's results**. Sequential `compare --update-coverage` invocations cannot accumulate multiple promoted features (a second run would fail validation because previously promoted entries lack Pass results in the new report). Therefore the sanctioned procedure uses the existing `coverage-gen apply` with a **combined `VerifiedResult` list derived from the real, divergence-free compare reports**, without changing any harness coverage rule:

`harness/scripts/phase2_coverage.sh`:
1. Build release `magick-rs`.
2. Run full-suite (no `--filter`) compares with reports in temp:
   - `png-basic --config q16`
   - `jpeg-basic --config q16`
   - `identify --config q8`, `--config q16`, `--config q16-hdri`
   Each must exit 0 and contain only Pass verdicts for the selected config; abort otherwise.
3. Build `/tmp/phase2-results.json` (`Vec<VerifiedResult>` JSON; **exact fields per `harness/src/coverage.rs` `VerifiedResult`: `feature`, `fixture_id`, `config`, `variant`, `verdict: {"type":"pass"}`, `sha256_checked: true` — there is NO `kind` field, and `Verdict::Pass` serialises as `{"type":"pass"}`**; `config` uses `"q8"`/`"q16"`/`"q16-hdri"`) from the reports:
   - `png-basic` cases → `feature: "PNG*"`, `variant: "decode"`, `config: "q16"`, each passing `case.id`;
   - `jpeg-basic` cases → `feature: "JPEG*"`, `variant: "decode"`, `config: "q16"`;
   - `identify` cases → `feature: "-identify"`, `variant: "invoke"`, `config` per report (`q8`/`q16`/`q16-hdri`), `case.id`.
   Only Pass cases whose recording sha256 was verified by `compare` (a Pass from `compare` means fixtures were sha-checked and no divergence; document this mapping).
4. `cargo run --locked -p magick-harness --bin coverage-gen -- apply --results /tmp/phase2-results.json --coverage inventory/coverage.json`
   Expected stdout: `coverage: 529 entries, 2 partial, 1 diff_validated`.
   Expected resulting statuses: `PNG*` = `partial` with `configs.q16.fixture_ids` = the 5 png-basic q16 case ids; `JPEG*` = `partial` with configs.q16 = 3 jpeg-basic q16 ids; `-identify` = `diff_validated` with configs q8/q16/q16-hdri each containing `identify-png-rgb@<cfg>`; all other 526 entries = `not_implemented` (verify counts programmatically).
5. Optionally also demonstrate a real `compare --update-coverage` on a temporary copy of `inventory/coverage.json` (never needed for final state; document the limitation in the script comment).

**Adapt `harness/tests/coverage.rs`:**
- Replace `committed_coverage_matches_inventory_and_is_all_not_implemented` with an explicit Phase 2 assertion (rename e.g. `committed_coverage_matches_inventory_and_phase2_ruling`):
  - same equality with `build_coverage` features/variants/length 529;
  - `-identify` entry status `Status::DiffValidated`, `configs` has q8/q16/q16-hdri fixture ids `["identify-png-rgb@q8"]`, `["identify-png-rgb@q16"]`, `["identify-png-rgb@q16-hdri"]`;
  - `PNG*` and `JPEG*` status `Status::Partial` with non-empty `configs.q16.fixture_ids`, empty q8/q16-hdri;
  - every other entry `Status::NotImplemented`;
  - counts: 526 not_implemented, 2 partial, 1 diff_validated;
  - keep provenance assertions unchanged.
- Do **not** alter `validate_coverage`/`update_from_results`/`ALL_CONFIGS` or any rule.

**`docs/phase2-status.md` content:** date, reference pin, candidate semantics (Q16 only; Q8/Q16-HDRI binaries deferred), gate results table (4 suites × q16, plus extended results png-basic/identify/errors q8/q16-hdri; jpeg-basic documented q16-only with `jpeg-420-resize64` ≤1 divergence), coverage table (526/2/1 with definitions: `partial` = Q16 decode only, encode variant missing; `diff-validé` = `-identify` across 3 configs), known limitations/deferred (see spec §11), libjpeg-turbo 3.1.0 licence note, reproduction commands (`phase2_gate.sh`, `phase2_coverage.sh`), note that no new fixtures were fabricated (Task 16 pending).
**`README.md` updates:** Status section reflects Phase 2 (core + vertical slice, Q16 single candidate; the 3 coverage entries above; still explicitly "Q16 only" and not claiming other formats/ops); Documents list adds Phase 2 spec/plan/status; Roadmap marks item 2 in progress/complete with scope note; coverage table counts 526/2/1; corpus/suites counts remain 5 suites/45 cases.

**Verification:**
```sh
bash harness/scripts/phase2_coverage.sh
cargo test -p magick-harness --test coverage
cargo test --workspace
python3 - <<'PY'
import json
c=json.load(open("inventory/coverage.json"))
from collections import Counter
print(Counter(e["status"] for e in c["entries"]))
for e in c["entries"]:
    if e["feature"] in ("PNG*","JPEG*","-identify"):
        print(e["feature"], e["status"], {k:v["fixture_ids"] for k,v in e["configs"].items()})
PY
```
Expected: script prints `529 entries, 2 partial, 1 diff_validated`; coverage test passes; Counter `not_implemented: 526, partial: 2, diff_validated: 1`; printout shows `PNG* partial`, `JPEG* partial` (q16 ids only), `-identify diff_validated` (q8/q16/q16-hdri ids). `cargo fmt --check` and clippy clean.

**Acceptance criteria:** coverage updated only via generator tool from real reports; ruling E statuses exact; coverage.rs test adapted explicitly (not bypassed); README/docs honest (no over-claim); no harness rule code modified.

---

### Task 15: Product criterion benches, smoke fuzzing/regression tests, bench docs

**Dependencies:** Tasks 5–10 (crates functional), Task 12 (CLI/parse for fuzz target optional).

**Goal:** Deliver product benchmarks (decode/encode/resize), malformed-input regression tests, new fuzz targets and CI wiring; document in `bench/README.md`. Security/fuzzing/bench are transversal and must land with the slice.

**Files:**
- Create: `crates/magick-coders/benches/decode_encode.rs`
- Create: `crates/magick-ops/benches/resize.rs`
- Modify: `crates/magick-coders/Cargo.toml`, `crates/magick-ops/Cargo.toml` (already dev `criterion` from Task 1; add `[[bench]] name = ... harness = false`)
- Create: `crates/magick-coders/tests/malformed.rs`
- Create: `crates/magick-core/tests/validate_robustness.rs`
- Create: `fuzz/fuzz_targets/decode_png.rs`, `fuzz/fuzz_targets/decode_jpeg.rs`, `fuzz/fuzz_targets/cli_parse.rs`
- Modify: `fuzz/Cargo.toml` (deps `magick-core`, `magick-coders`, `magick-cli` path; add `[[bin]]` entries)
- Create: `bench/phase2_ref_ratio.sh`
- Modify: `bench/README.md`, `.github/workflows/fuzz-bench.yml`

**Benchmarks (criterion 0.5.1, deterministic LCG synthetic images in memory):**
- `decode_encode.rs`: bench functions `decode_png`, `encode_png`, `decode_jpeg`, `encode_jpeg`; sizes `1920x1080` and `4000x4000` RGB (U16 / 8-bit as appropriate; PNG decode from encoded PNG bytes generated once before timing; JPEG decode from `turbojpeg`-encoded bytes at quality 90; encode RGB image). Use `criterion_group!`/`criterion_main!`; `black_box` outputs to prevent optimization elision.
- `resize.rs`: **`resize_im_50pct`** (name reflects IM filter selection — Mitchell on RGBA/alpha/upscale, Lanczos on RGB downscale — not hardcoded "lanczos") on 1920×1080→960×540 and 4000×4000→2000×2000 RGBA U16 (pre-filled deterministic pattern; Mitchell selected), plus optionally `resize_im_50pct_rgb` on RGB U16 (Lanczos); `colorspace_gray` on 1920×1080 RGB U16.
- Bench IDs match spec §10; keep memory reasonable (4000×4000 RGBA U16 = 128 MB, one at a time; drop between benches).

**Regression tests:**
- `crates/magick-coders/tests/malformed.rs`: truncated PNG bytes (prefix 48 bytes from a valid encoded PNG), corrupted PNG CRC, PNG with IHDR width=0 / huge width (construct minimal IHDR or mutate+recompute? simplest: handcraft 33-byte signature+IHDR with width `0xFFFF_FFFF` and valid CRC using a small CRC32 helper or use `png` to encode? If CRC invalid, decoder rejects anyway before alloc; test both with valid CRC crafted via `crc32fast` unavailable — compute CRC32 in test helper (small table) or use flate2? implement tiny CRC32 in test; assert error `Limit`/`InvalidData`, no panic, and completes fast (no allocation)), truncated JPEG, JPEG with only SOI, random bytes on both; `Limits::with_dimensions(8,8)` and `Limits::with_memory(32)` on 17×13 inputs; PPM malformed headers/payload. Each test asserts `Err` and returns quickly.
- `crates/magick-core/tests/validate_robustness.rs`: generate 1000 deterministic pseudo-random header combinations (dimensions including 0, u32::MAX, channels 0..8, formats, depths 0..20) via `Image::new`/`from_storage` and assert `Err` or `Ok` with `validate()` never panics; oversized dimensions rejected by `Limits` before allocation.
- CLI error fixtures covered in Task 12 (`tests/cli.rs`); no panic paths.

**Fuzz targets (`fuzz/` separate workspace; nightly-2026-12-18 per README):**
- `decode_png`: `magick_coders::decode(data, Some("png"), &opts)` with small limits (e.g. `max_width=1024, max_height=1024, max_memory_bytes=4 MiB`, `CachePolicy::Memory`); must return Ok/Err, never panic.
- `decode_jpeg`: same with hint `"jpeg"`, small limits.
- `cli_parse`: split input bytes into up to 6 tokens (whitespace/NUL), convert lossy to `OsString`, call `magick_cli::parse_args`; never panic; optionally call `compat` formatting on error.
- Add `[[bin]]` entries in `fuzz/Cargo.toml`; ensure `cargo +nightly-2026-12-18 fuzz build` compiles (or document local limitation; CI runs it).

**`bench/phase2_ref_ratio.sh`:** usage `bench/phase2_ref_ratio.sh <candidate-binary> <input-image> <operations...>`; reads q16 reference digest from `docker/pin/digests.txt`; verifies candidate exists; runs candidate with `/usr/bin/time -v` (captures `Elapsed (wall clock) time` and `Maximum resident set size`); runs `docker run --rm -v "$PWD:/work" -w /work <ref-digest> ...` with `/usr/bin/time -v`; prints ratio JSON (time ratio, RSS ratio) and appends/writes to `bench/baselines/phase2-<basename>.json` only when `--write-baseline` passed; exits 2 with clear message if Docker/digest unavailable (documented non-blocking, `workflow_dispatch` only).

**Workflow `fuzz-bench.yml`:** add `crates/**` to `push`/`pull_request` path filters; **install the native build tools in ALL jobs that compile product crates — `fuzz-smoke`, `bench`, `bench-compile` — before any cargo build**: `sudo apt-get update && sudo apt-get install -y cmake nasm gcc make` (same for the new smoke-fuzz steps; `require-simd` fails without `nasm`, and `fuzz/` now depends on product crates that build `turbojpeg-sys`)**; add smoke-fuzz steps for `decode_png`, `decode_jpeg`, `cli_parse` (60 s, timeout 5) after existing targets; add product bench step (fast `--warm-up-time 1 --measurement-time 2`) for `-p magick-coders -p magick-ops` or extend `bench-compile` to `cargo bench --no-run`; keep existing jobs.

**`bench/README.md`:** new "Phase 2 product benchmarks" table (bench ids, inputs), "Phase 2 fuzz targets" table, malformed regression tests, `phase2_ref_ratio.sh` usage (Docker optional, non-blocking, baseline policy >10 % signal), CI coverage.

**Verification:**
```sh
cargo test -p magick-core -p magick-coders -p magick-ops
cargo bench --no-run
cargo bench -p magick-coders -- --warm-up-time 1 --measurement-time 1 --sample-size 10   # smoke compile+run
cargo bench -p magick-ops -- --warm-up-time 1 --measurement-time 1 --sample-size 10
cargo +nightly-2026-12-18 fuzz build decode_png   # from fuzz/ ; requires nightly-2026-12-18 + cargo-fuzz
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
```
Expected: tests pass; benches compile and smoke-run; fuzz targets build (if nightly/cargo-fuzz installed; else document and CI verifies); malformed tests complete in < few seconds with no panic.

**Acceptance criteria:** all bench/regression/fuzz deliverables exist and compile; no panic on malformed inputs; CI paths updated; bench README accurate; no blocking performance threshold introduced.

---

### Task 16: New recorded cases (non-blocking, record via Actions/GHCR)

**Dependencies:** Task 12 (CLI supports all operations). **Non-blocking** for Phase 2 gate; requires Docker + GHCR login (`packages:read` on private `ghcr.io/hermespromox/magick-rs-ref`).

**Goal:** Document and prepare the Phase 2 new differential cases (`-colorspace`, JPEG encode, `-depth`, `-strip`, `-quality`) and the exact real recording procedure, without fabricating fixtures and without changing `validate`'s 45-case count.

**Files:**
- Create: `docs/phase2-new-cases.md`
- Create: `harness/scripts/phase2_record_extra.sh` (executed only in a future follow-up with GHCR credentials; not called by default CI)
- Do **not** modify `suites/**` in this task (adding a suite would change `validate` count from 45; requires explicit CI assertion update in the follow-up that records it).

**`docs/phase2-new-cases.md` content:**
- Purpose, status "pending real recording — no fixture fabricated", private GHCR prerequisite, how to authenticate (`echo "$GHCR_TOKEN" | docker login ghcr.io -u <user> --password-stdin`).
- Proposed `suites/phase2-extra/suite.json` definition (complete JSON, all three configs q8/q16/q16-hdri, `feature`/`variant` per case) with cases:
  - `colorspace-gray-png` — input `png-rgb@cfg`, operations `["-colorspace","Gray"]`, output `out.png`, feature `-colorspace` (variant `invoke`); also a PPM variant optional.
  - `jpeg-encode-default` — input `png-rgb@cfg`, operations `[]`, output `out.jpg`, feature `JPEG*`, variant `encode` (case-level override).
  - `jpeg-encode-q80` — input `png-rgb@cfg`, operations `["-quality","80"]`, output `out.jpg`, feature `-quality`, variant `invoke` (and optional `JPEG*`/`encode` mapping via second suite or note).
  - `depth-8` / `depth-16` — input `png-rgb@cfg` (16-bit for q16/q16-hdri, 8-bit for q8), operations `["-depth","8"]`/`["-depth","16"]`, output `out.png`, feature `-depth`.
  - `strip-metadata` — input `png-rgb@cfg`, operations `["-strip"]`, output `out.png`, feature `-strip`; note that `-strip` is not observable under current pixel/process comparators (`ComparisonMode::Metadata` unsupported) — fixture recorded for completeness but cannot be diff-validated until metadata comparator exists (spec §11).
  - Optional `resize-nontrivial` cases for extra geometry/alpha vectors.
  - For each: `expected_exit: 0`, configs q8/q16/q16-hdri; note input corpus entries must exist (`corpus/manifest.json`) and be generated/committed if not (e.g. reuse png-rgb@cfg).
- Exact recording commands (local and GitHub Actions):
  ```sh
  # Local (Docker + GHCR login with packages:read)
  for c in q8 q16 q16-hdri; do
    cargo run --locked -p magick-harness -- record \
      --suite suites/phase2-extra --config "$c" --engine ref
  done
  cargo run --locked -p magick-harness -- validate --suites suites
  ```
  Note: `record` requires suite directory with `suite.json` in place; do this in the follow-up branch/commit, then commit `suites/phase2-extra/recorded/**`; do not hand-edit recordings. The existing `record-suites.yml` workflow must be extended (workflow_dispatch) to loop over `phase2-extra`; requires GHCR login (already present in the workflow) and repository secret/token context. For error-case additions, only a truncated **progressive** JPEG (`expected_exit: 1`) is compatible with IM; never add a baseline-truncated JPEG expecting IM's `exit 0` (product is strict, spec §11).
- Follow-up obligations when recording lands: update CI `validate` assertion from `5 suite(s), 45 case(s)` to the new count explicitly; update `docs/phase2-status.md` and coverage promotions using real reports per ruling E; map JPEG encode variant properly (`variant: "encode"` case override) so `JPEG*` can eventually reach `diff-validé`; re-run resize vectors if new resize cases are added (ruling F 0-diff).

**`harness/scripts/phase2_record_extra.sh`:** `set -euo pipefail`, checks `docker` and GHCR login (e.g. `docker pull "$(awk ... docker/pin/digests.txt)"` or clear error if unauthenticated), refuses to run if `suites/phase2-extra/suite.json` does not exist (created in follow-up), records q8/q16/q16-hdri with `--engine ref`, validates; must not fabricate or alter recordings.

**Verification:**
```sh
cargo run --locked -p magick-harness -- validate --suites suites
# expected: validated 5 suite(s), 45 case(s)  (unchanged)
test -f docs/phase2-new-cases.md && test -x harness/scripts/phase2_record_extra.sh && echo DOC_OK
git status --porcelain -- suites   # empty
```
Expected: `validated 5 suite(s), 45 case(s)`, `DOC_OK`, `suites/` untouched.

**Acceptance criteria:** documentation contains concrete JSON case definitions and exact `record` commands incl. GHCR login; script is safe/guarded; no fabricated fixtures; `validate` count unchanged; no blocking CI dependency added.

---

## Appendix — Remaining non-finalized decisions (tracked, not blockers for the gate)

| Decision | Status / source |
|---|---|
| Exact resize kernel/alpha/rounding strategy | **Resolved by spike** `.superpowers/sdd/2026-12-19-phase2-core/spike-resize.md` (Mitchell default on PseudoClass/alpha/upscale, Lanczos SincFast×SincFast otherwise; vertical-then-horizontal except x_factor > 1.15·y_factor; truncated-window density normalization; alpha-weighted colour `Σ(w·a·v)/Σ(w·a)` + separate alpha; intermediate u16 ClampToQuantum; prototypes 0/252 and 0/9408). Remaining open: palette-without-alpha downscale `PseudoClass` vs Direct (P2 sub-lot, out of gate); q8/q16-hdri formulas out of Phase 2 Q16 semantics. |
| JPEG encode defaults/subsampling/FASTDCT | **Resolved by spike** `.superpowers/sdd/2026-12-19-phase2-core/spike-jpeg-turbojpeg.md` (optimize=1, 4:4:4 if q>=90 else 4:2:0, FASTDCT=1 if q<=90 else 0; byte-identical IM; raw API; CMYK TJ inverted and `round(C*K/255)`). Remaining: actual new recorded JPEG-encode fixtures (Task 16, non-blocking). |
| Default `PixelIntensityMethod::Undefined` coefficients for `-colorspace Gray` | Open — must be confirmed by a recorded case (Task 16), not guessed; centralized in `magick-core::convert` (research-core-model §9). |
| IM `alpha_trait` ↔ `PixelTrait` mapping | Deferred to Phase 3 ABI (`magick-abi`); explicit `AlphaTrait` in core avoids propagating ambiguity (research-core-model §9.4). |
| Sequence semantics: `iterations = 0` (infinite vs once), `start_loop`, `delay` ticks | Deferred with GIF (ruling H); model stores per-frame fields; to validate on `gif-3frame` when GIF lands (research-core-model §9.11). |
| Metadata differential comparison (`ComparisonMode::Metadata`) and structured EXIF | Deferred to P2 sub-lot after the gate; `-strip` observability under current comparators is limited (spec §8.4, §11; research-core-model D8). |
| JPEG encode parity vs IM | Defaults resolved by spike (optimize=1, 4:4:4 if q>=90 else 4:2:0, FASTDCT=1 if q<=90 else 0; raw API; byte-identical IM on q50..q98 and sampling variants). **Not diff-validated** in the harness until new recorded cases (Task 16); ruling B mandates same libjpeg-turbo 3.1.0 engine. Known strict divergence: truncated baseline JPEG (product errors, IM exit 0 + warnings). |
| `-colorspace`, `-depth`, `-strip`, `-quality` parity with IM | In scope, implemented, but coverage remains `not_implemented` until recorded cases (ruling D; research-vertical-slice §4.3). |
| `png` crate version | Resolved in this spec: `png = "=0.18.1"` with harness `image` bump to `=0.25.10` (recommendation research-ecosystem §4.7/§5.1; vertical-slice mentioned `0.17.16` but the ecosystem report's dedup/limits rationale prevails). If the image bump breaks a Phase 1 harness test functionally, keep `0.25.6` and accept a `multiple-versions` warning rather than modify harness semantics. |
| `fast_image_resize` as accelerator | Not used in the initial 16 tasks; re-evaluate only if its kernels are proven IM-equivalent by vectors (research-ecosystem §3.4/§6.5). |
| Private GHCR recording access for Task 16 | Requires credentials/`packages:read`; non-blocking, scheduled separately. |

