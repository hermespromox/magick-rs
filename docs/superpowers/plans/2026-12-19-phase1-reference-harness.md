# Phase 1 — Reference & Differential Harness Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver the pinned ImageMagick 7.1.2-38 reference (Q8/Q16/Q16-HDRI), the generated feature inventory, a deterministic synthetic corpus, and the differential harness with record/compare/report and regression fixtures.

**Architecture:** A Cargo workspace holds stub product crates plus a `harness` crate whose binaries generate the inventory, generate the corpus, and run differential suites. The reference ImageMagick is built from the pinned commit inside OCI images (one per quantum configuration) and invoked out-of-process only; recorded reference outputs are committed fixtures, so replaying suites needs neither network nor container.

**Tech Stack:** Rust (stable, edition 2021), cargo, OCI/Docker (build + run), bash, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-19-phase1-reference-design.md`

## Global Constraints

- Reference is ImageMagick **7.1.2-38**, commit `66f4398441a0cdc08324962a98b0c472f7df0cee`, three configurations: `q8`, `q16`, `q16-hdri`; default comparison config is `q16`.
- No product crate may link, load, or vendor ImageMagick code, headers, or binaries; `harness` calls the reference only out-of-process (`docker run`), never links it.
- No feature is marked `diff-validé` without passing differential fixtures; `inventory/coverage.json` is generated, never hand-edited.
- Repository `hermespromox/magick-rs`, public, dual licence `MIT OR Apache-2.0`; project declared independent of ImageMagick (README, NOTICE).
- Dependency policy: permissive licences only (MIT, Apache-2.0, BSD-2/3, ISC, Zlib, MPL-2.0 acceptable); no GPL/AGPL/LGPL crates in product crates.
- Committed fixture caps: 5 MB per file, 50 MB per suite.
- Every generator output carries provenance: reference version, commit SHA, config(s), regeneration command.
- `cargo fmt --check` and `cargo clippy -- -D warnings` must pass on the workspace.

## Review Focus

- Reference drift: a rebuilt image or changed delegate set silently alters recorded pixels — provenance in fixtures and digest pinning must catch it.
- Misleading compatibility claims: coverage entries flipping to `diff-validé` without fixtures, or fixtures recorded with the wrong config (e.g. q16 output stored under q8).
- Harness false positives: comparators normalizing away real differences (stderr token over-masking, metadata key dropping, pixel tolerance applied by default).
- Non-replayable suites: a suite that needs `docker` to `compare` (instead of only `record`) breaks offline replay.
- Unlicensed corpus content: real-world images entering `corpus/` without documented provenance/licence.

---

### Task 1: Workspace bootstrap, toolchain, CI lint

**Files:**
- Create: `Cargo.toml` (workspace root)
- Create: `crates/magick-core/src/lib.rs`, `crates/magick-coders/src/lib.rs`, `crates/magick-ops/src/lib.rs`, `crates/magick-cli/src/main.rs`, `crates/magick-abi/src/lib.rs` (stubs only)
- Create: `harness/Cargo.toml`, `harness/src/lib.rs`, `harness/src/main.rs`
- Create: `rust-toolchain.toml`, `.github/workflows/ci.yml`
- Create: `harness/tests/bootstrap.rs`

**Interfaces:**
- Produces: workspace members `crates/magick-core`, `crates/magick-coders`, `crates/magick-ops`, `crates/magick-cli`, `crates/magick-abi`, `harness` (package `magick-harness`, lib name `magick_harness`, binary `mrs-harness`).

- [ ] **Step 1: Install Rust toolchain**

Run: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable && . /root/.cargo/env && rustc --version`
Expected: prints `rustc 1.x`.

- [ ] **Step 2: Check container runtime availability**

Run: `apt-get install -y docker.io && docker run --rm hello-world`
Expected: `Hello from Docker!`. If `dockerd` cannot start in this LXC, STOP and report the blocker (the reference infra in Tasks 2–4 depends on OCI images).

- [ ] **Step 3: Create workspace and stubs**

Root `Cargo.toml`:

```toml
[workspace]
resolver = "2"
members = ["crates/*", "harness"]

[workspace.package]
version = "0.1.0"
edition = "2021"
license = "MIT OR Apache-2.0"
repository = "https://github.com/hermespromox/magick-rs"

[workspace.dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
sha2 = "0.10"
clap = { version = "4", features = ["derive"] }
anyhow = "1"
```

Each product crate: `license.workspace = true`, edition 2021, empty lib (`//! Stub; Phase 2 implements this crate.`), `magick-cli` main `fn main() {}`, `magick-abi` `crate-type = ["cdylib"]` stub. `harness` crate depends on serde, serde_json, sha2, clap, anyhow from workspace.

`rust-toolchain.toml`: channel `stable`, components `rustfmt`, `clippy`.

- [ ] **Step 4: Write the bootstrap test**

`harness/tests/bootstrap.rs`:

```rust
#[test]
fn workspace_licence_and_crate_names() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for name in ["magick-core", "magick-coders", "magick-ops", "magick-cli", "magick-abi"] {
        assert!(root.join("crates").join(name).join("Cargo.toml").exists(), "missing crate {name}");
    }
    let ws = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(ws.contains(r#"license = "MIT OR Apache-2.0""#));
}
```

- [ ] **Step 5: Run tests and lint**

Run: `cargo test --workspace && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: bootstrap test PASS, no lint error.

- [ ] **Step 6: CI workflow**

`.github/workflows/ci.yml`: on push/PR; job `check` on `ubuntu-latest`: checkout, rustup stable with rustfmt/clippy, `cargo test --workspace`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`. Second job `container-ref` is manual (`workflow_dispatch`) and builds `docker/ref` (added in Task 2).

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml rust-toolchain.toml crates harness .github
git commit -m "chore: bootstrap cargo workspace with stub crates and harness"
```

### Task 2: Pinned reference OCI images (Q8 / Q16 / Q16-HDRI)

**Files:**
- Create: `docker/ref/Dockerfile`
- Create: `docker/ref/build.sh`
- Create: `docker/pin/digests.txt`
- Create: `harness/scripts/ref_smoke.sh`
- Create: `harness/tests/reference_pin.rs`

**Interfaces:**
- Produces: local images `magick-rs-ref:7.1.2-38-q8`, `...-q16`, `...-q16-hdri`; `harness/scripts/ref_smoke.sh <config>` exits 0 iff the image runs and reports the pinned version/config; `harness/tests/reference_pin.rs` checks `reference/pin.toml` consistency (no docker needed).

- [ ] **Step 1: Write the Dockerfile**

`docker/ref/Dockerfile` builds IM 7.1.2-38 from source in a builder stage checked out at commit `66f4398441a0cdc08324962a98b0c472f7df0cee`; `ARG CONFIG=q16` maps to `--quantum-depth`/`--enable-hdri` (q8: 8, no hdri; q16: 16, no hdri; q16-hdri: 16 + hdri). Delegates enabled: `--with-freetype --with-lcms --with-png --with-jpeg --with-tiff --with-webp --without-x --without-perl --disable-openmp` (record the exact `./configure` line in `docker/ref/configure.txt` committed next to it). Runtime stage copies `/usr/local` only. Entrypoint `magick`.

- [ ] **Step 2: Write the build script**

`docker/ref/build.sh`: for each config, `docker build --build-arg CONFIG=$c -t magick-rs-ref:7.1.2-38-$c docker/ref`, then `docker image inspect --format '{{.Id}}'` and append `magick-rs-ref:7.1.2-38-$c <image-id>` to `docker/pin/digests.txt`. `build.sh check` re-resolves digests and diffs against the committed file.

- [ ] **Step 3: Smoke test script**

`harness/scripts/ref_smoke.sh`:

```bash
#!/usr/bin/env bash
set -euo pipefail
c="${1:?config}"
out="$(docker run --rm "magick-rs-ref:7.1.2-38-$c" -version)"
echo "$out" | grep -q 'Version: ImageMagick 7.1.2-38'
case "$c" in
  q8) echo "$out" | grep -q 'Q8 ' ;;
  q16) echo "$out" | grep -q 'Q16 ' ;;
  q16-hdri) echo "$out" | grep -q 'Q16-HDRI ' ;;
  *) echo "unknown config $c"; exit 2 ;;
esac
echo "$out" | grep -q 'HDRI' || [ "$c" != q16-hdri ]
```

- [ ] **Step 4: Pin consistency test**

`harness/tests/reference_pin.rs`: reads `reference/pin.toml` as text (no toml dep needed), asserts version `7.1.2-38`, commit `66f4398441a0cdc08324962a98b0c472f7df0cee`, three configs `q8`, `q16`, `q16-hdri`, `default = "q16"`, and that `docker/pin/digests.txt` has one line per config (skipped while the file contains `BUILD-PENDING`).

- [ ] **Step 5: Build and verify all three images**

Run: `docker/ref/build.sh && for c in q8 q16 q16-hdri; do bash harness/scripts/ref_smoke.sh $c; done`
Expected: three images built, all smoke tests exit 0. Save exact `magick -version` output per config into `reference/version-$c.txt`.

- [ ] **Step 6: Commit**

```bash
git add docker reference/version-*.txt harness/scripts/ref_smoke.sh harness/tests/reference_pin.rs
git commit -m "feat: pin ImageMagick 7.1.2-38 reference images for q8/q16/q16-hdri"
```

### Task 3: Inventory generator (commands, options, formats, symbols, structs)

**Files:**
- Create: `harness/src/inventory.rs` (module, `pub mod inventory;` in lib.rs)
- Create: `harness/src/bin/inventory_gen.rs` (binary `inventory-gen`)
- Create: `harness/scripts/run_inventory.sh`
- Create: `harness/tests/inventory.rs`
- Generate: `inventory/commands.json`, `inventory/options.json`, `inventory/formats.json`, `inventory/symbols.json`, `inventory/structs.json`

**Interfaces:**
- Produces: `pub struct Provenance { pub reference_version: String, pub commit_sha: String, pub configs: Vec<String>, pub command: String }`;
  `pub fn parse_formats_list(text: &str) -> Vec<FormatEntry>` where `FormatEntry { name: String, module: String, mode: String, description: String }` from `magick -list format` output;
  `pub fn parse_symbols(nm_output: &str) -> Vec<String>` (defined dynamic symbols, sorted, deduped);
  `pub fn parse_help_commands(help_text: &str) -> Vec<CommandEntry>` where `CommandEntry { name: String, summary: String }` parsed from `magick -help` command list;
  `pub fn parse_header_structs(header_source: &str) -> Vec<StructDef>` where `StructDef { name: String, fields: Vec<FieldDef> }`, `FieldDef { c_type: String, name: String }`;
  `pub fn render_struct_probe(structs: &[StructDef]) -> String` emits a C file printing `sizeof` and `offsetof` per struct/field via `printf("%s %s %zu %zu\n", ...)`;
  `pub fn header_fingerprint(version: &str) -> String` (stable provenance string).

- [ ] **Step 1: Write failing unit tests** in `harness/tests/inventory.rs`

```rust
use magick_harness::inventory::*;

#[test]
fn parses_formats_list() {
    let sample = "   PNG* PNG         rw-   Portable Network Graphics\n   JPEG* JPEG        rw-   Joint Photographic Experts Group JFIF\n";
    let f = parse_formats_list(sample);
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].name, "PNG*");
    assert_eq!(f[0].mode, "rw-");
    assert_eq!(f[1].module, "JPEG");
}

#[test]
fn parses_defined_symbols_only() {
    let nm = "0000000000001234 T MagickGenImage\n                 U free\n0000000000002000 T MagickCoreGenesis\n";
    assert_eq!(parse_symbols(nm), vec!["MagickCoreGenesis".to_string(), "MagickGenImage".to_string()]);
}

#[test]
fn parses_header_struct_and_emits_probe() {
    let hdr = "typedef struct _PixelInfo { double red; double green; double alpha; } PixelInfo;";
    let s = parse_header_structs(hdr);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].name, "PixelInfo");
    assert_eq!(s[0].fields.len(), 3);
    let probe = render_struct_probe(&s);
    assert!(probe.contains("offsetof(PixelInfo, red)"));
    assert!(probe.contains("sizeof(PixelInfo)"));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test inventory`
Expected: FAIL (module/functions not defined).

- [ ] **Step 3: Implement `harness/src/inventory.rs`**

Parsers are line-oriented exactly as the samples above: `parse_formats_list` splits fixed columns (leading spaces, name, module, 3-char mode, description); `parse_symbols` keeps lines with ` T ` (or ` W `), takes the last field, sorts/dedups; `parse_help_commands` takes the `Commands:` block entries; `parse_header_structs` matches `typedef struct _Name {` blocks up to `} Name;` and splits fields on `;`, filtering preprocessor lines; `render_struct_probe` emits `#include <MagickCore/MagickCore.h>` + a `main` printing one line per field `name field sizeof offsetof` and one `name - sizeof 0` per struct.

- [ ] **Step 4: Extraction script**

`harness/scripts/run_inventory.sh <config defaults q16>`: for each config, `docker run --rm` the reference to collect `magick -help`, `magick -list format`, and `nm -D --defined-only /usr/local/lib/libMagickCore-7.Q*.so` / `libMagickWand-7.Q*.so` into `inventory/raw/<config>/`; copy headers (`docker cp`-equivalent via `docker create` + `docker cp` of `/usr/local/include/ImageMagick-7/MagickCore` and `MagickWand`) into a temp dir; compile the generated probe inside the container (`docker run -v tmp:/probe ... cc -I/usr/local/include/ImageMagick-7 /probe/probe.c`) and capture its output. `inventory_gen` binary reads those raw files (path args) and writes the five JSON files with `Provenance` header; the probe JSON is emitted per config.

- [ ] **Step 5: Run generator, verify**

Run: `bash harness/scripts/run_inventory.sh && cargo run -p magick-harness --bin inventory-gen -- inventory/raw inventory && cargo test -p magick-harness --test inventory`
Expected: five JSON files non-empty; formats count > 100; symbols count > 1000; each file has provenance with version `7.1.2-38` and commit SHA.

- [ ] **Step 6: Commit**

```bash
git add harness/src/inventory.rs harness/src/bin/inventory_gen.rs harness/scripts/run_inventory.sh harness/tests/inventory.rs inventory/
git commit -m "feat: generate reference feature inventory (commands, options, formats, symbols, structs)"
```

### Task 4: Coverage matrix and its validator

**Files:**
- Create: `harness/src/coverage.rs`
- Create: `harness/tests/coverage.rs`
- Create: `harness/scripts/gen_coverage.sh`
- Generate: `inventory/coverage.json`

**Interfaces:**
- Produces: `pub enum Status { NotImplemented, Partial, DiffValidated }`;
  `pub struct CoverageEntry { pub feature: String, pub kind: FeatureKind, pub status: Status, pub fixtures: Vec<String> }`;
  `pub fn build_coverage(formats: &[FormatEntry], commands: &[CommandEntry]) -> Vec<CoverageEntry>`;
  `pub fn validate_coverage(entries: &[CoverageEntry], suites: &[SuiteSummary]) -> Result<(), Vec<String>>` (rejects any `DiffValidated` with empty `fixtures` or whose fixture ids are absent from recorded suites).

- [ ] **Step 1: Write failing tests**

```rust
use magick_harness::coverage::*;

#[test]
fn initial_entries_are_not_implemented() {
    let e = build_coverage(&[], &[]);
    assert!(e.is_empty());
    let f = vec![magick_harness::inventory::FormatEntry { name: "PNG*".into(), module: "PNG".into(), mode: "rw-".into(), description: "x".into() }];
    let e = build_coverage(&f, &[]);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].status, Status::NotImplemented);
}

#[test]
fn diff_validated_requires_known_fixture() {
    let bad = vec![CoverageEntry { feature: "PNG".into(), kind: FeatureKind::Format, status: Status::DiffValidated, fixtures: vec![] }];
    assert!(validate_coverage(&bad, &[]).is_err());
    let ok = vec![CoverageEntry { feature: "PNG".into(), kind: FeatureKind::Format, status: Status::DiffValidated, fixtures: vec!["png-encode-rgba@q16".into()] }];
    let suites = vec![SuiteSummary { fixture_ids: vec!["png-encode-rgba@q16".into()] }];
    assert!(validate_coverage(&ok, &suites).is_ok());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test coverage`
Expected: FAIL (module missing).

- [ ] **Step 3: Implement `harness/src/coverage.rs`**

`build_coverage` produces one entry per format (kind `Format`) and per CLI command (kind `Command`), all `NotImplemented`, empty fixtures; entries sorted by feature name. `validate_coverage` returns the list of violation strings (unknown fixture, validated without fixtures, duplicate features) or `Ok(())`.

- [ ] **Step 4: Generator script**

`harness/scripts/gen_coverage.sh`: runs `cargo run -p magick-harness --bin mrs-harness -- coverage init --formats inventory/formats.json --commands inventory/commands.json --out inventory/coverage.json` (binary CLI is added in Task 6; until then the script calls `coverage-gen` binary created here). Add `harness/src/bin/coverage_gen.rs` wrapping `build_coverage` + JSON serialization.

- [ ] **Step 5: Generate and validate**

Run: `bash harness/scripts/gen_coverage.sh && cargo test -p magick-harness --test coverage`
Expected: `inventory/coverage.json` has one entry per format/command, all `not_implemented`; tests PASS.

- [ ] **Step 6: Commit**

```bash
git add harness/src/coverage.rs harness/src/bin/coverage_gen.rs harness/tests/coverage.rs harness/scripts/gen_coverage.sh inventory/coverage.json
git commit -m "feat: generated coverage matrix with diff-validated guard"
```

### Task 5: Deterministic synthetic corpus

**Files:**
- Create: `harness/src/corpus.rs`, `harness/src/bin/corpus_gen.rs`
- Create: `harness/scripts/gen_corpus.sh`
- Create: `harness/tests/corpus.rs`
- Generate: `corpus/manifest.json`, `corpus/synthetic/...`

**Interfaces:**
- Produces: `pub fn lcg_pixels(seed: u64, width: u32, height: u32, channels: u32, max: u32) -> Vec<u32>` (deterministic LCG: `state = state*6364136223846793005 + 1442695040888963407`, value `(state >> 33) % (max+1)`);
  `pub fn write_pnm(path: &Path, header: &str, samples: &[u32], max: u32) -> io::Result<()>`;
  `pub struct CorpusEntry { pub id: String, pub path: String, pub format: String, pub width: u32, pub height: u32, pub depth: u32, pub colorspace: String, pub source: String, pub sha256: String, pub derivation: Option<String>, pub license: String }`;
  `pub fn sha256_file(path: &Path) -> String`; `pub fn manifest_entries(dir: &Path) -> Vec<CorpusEntry>` (sorted by `id`).

- [ ] **Step 1: Write failing tests**

```rust
use magick_harness::corpus::*;

#[test]
fn lcg_is_deterministic_and_bounded() {
    let a = lcg_pixels(42, 4, 3, 3, 255);
    let b = lcg_pixels(42, 4, 3, 3, 255);
    assert_eq!(a, b);
    assert_eq!(a.len(), 36);
    assert!(a.iter().all(|&v| v <= 255));
    assert_ne!(a, lcg_pixels(43, 4, 3, 3, 255));
}

#[test]
fn sha256_of_known_bytes() {
    let dir = std::env::temp_dir().join("magick-rs-corpus-test");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("abc.txt");
    std::fs::write(&p, b"abc").unwrap();
    assert_eq!(sha256_file(&p), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test corpus`
Expected: FAIL.

- [ ] **Step 3: Implement `harness/src/corpus.rs`**

Implements above; `corpus_gen` binary writes base synthetic images with pure Rust (no IM): PGM/PPM/PAM/PBM covering gray 8/16, rgb 8/16, rgba 8, gray+alpha, CMYK PAM (`TUPLTYPE CMYK`), pattern gradients/edges/single-color/1x1/odd-widths; seeds and sizes fixed in code (e.g. 17x13, 64x1, 1x1, 255x3, 129x127 with seeds 1..8). Each base image gets `license: "CC0-1.0 (synthetic, generated by corpus-gen)"`, `source: "synthetic"`.

- [ ] **Step 4: Derivation script through the reference**

`harness/scripts/gen_corpus.sh`: generate base PNMs, then for each config run the reference container with mounted corpus dir to derive PNG (rgb/rgba/gray/palette/interlaced), JPEG (q50/q95/4:2:0/4:4:4/progressive), GIF (single, animated 3 frames, transparent), TIFF (none/lzw/deflate), WebP (lossy/lossless), BMP. Each derivation command is recorded as the entry's `derivation` string and `source: "derived-by-reference 7.1.2-38"`; ids are `<format>-<variant>@<config>`. Manifest written by `corpus_gen index corpus` with sha256s. Enforce size caps (5 MB file / 50 MB total); non-zero exit if exceeded.

- [ ] **Step 5: Run and verify**

Run: `bash harness/scripts/gen_corpus.sh && cargo test -p magick-harness --test corpus`
Expected: `corpus/manifest.json` has ≥ 25 entries across PNG/JPEG/GIF/TIFF/WebP/BMP/PNM; rerunning the script produces identical sha256s (check by running twice and diffing `git status --porcelain corpus`).

- [ ] **Step 6: Commit**

```bash
git add harness/src/corpus.rs harness/src/bin/corpus_gen.rs harness/scripts/gen_corpus.sh harness/tests/corpus.rs corpus/
git commit -m "feat: deterministic synthetic corpus with reference-derived formats"
```

### Task 6: Harness case model, suite format, engines, record mode

**Files:**
- Create: `harness/src/case.rs`, `harness/src/engine.rs`, `harness/src/suite.rs`, `harness/src/lib.rs` (exports)
- Create: `harness/src/main.rs` (`mrs-harness` CLI: `record`, `compare`, `report`, `validate`)
- Create: `harness/tests/suite.rs`
- Create: `suites/README.md`

**Interfaces:**
- Produces: `pub struct Case { pub id: String, pub suite: String, pub config: Config, pub inputs: Vec<String>, pub operations: Vec<String>, pub outputs: Vec<String>, pub expected_exit: i32 }` (`outputs` with `#[serde(default = "default_outputs")]` returning `vec!["out.*".into()]`; glob patterns collected as output files), `pub enum Config { Q8, Q16, Q16Hdri }` (serde lowercase `q8|q16|q16-hdri`);
  `pub struct RecordedOutput { pub stdout: String, pub stderr: String, pub exit_code: i32, pub files: Vec<RecordedFile> }`, `RecordedFile { pub name: String, pub sha256: String, pub bytes_path: String, pub comparison: ComparisonMode }`;
  `pub enum ComparisonMode { PixelsExact, PixelsTol { tol_per_channel: u32 }, Metadata, Structured { ignore_keys: Vec<String> }, Binary }`;
  `pub trait Engine { fn name(&self) -> &str; fn run(&self, case: &Case) -> anyhow::Result<EngineOutput>; }`, `EngineOutput { stdout: Vec<u8>, stderr: Vec<u8>, exit_code: i32, files: BTreeMap<String, Vec<u8>> }`;
  `pub struct RefContainerEngine { pub configs: BTreeMap<Config, String>, pub corpus_dir: PathBuf }` (runs `docker run --rm -v <workdir>:/work -w /work <image> magick ...args`, outputs collected from `/work/out/*`; refuses to run unless `configs` covers the case config);
  `pub struct CandidateEngine { pub binary: PathBuf }`;
  `pub struct Suite { pub name: String, pub config: Config, pub cases: Vec<Case> }` loaded from `suites/<name>/suite.json`;
  `pub fn record_case(engine: &dyn Engine, case: &Case, out_dir: &Path) -> anyhow::Result<RecordedOutput>` writes output files and `recording.json`.

- [ ] **Step 1: Write failing tests** in `harness/tests/suite.rs`

```rust
use magick_harness::case::*;
use magick_harness::engine::*;

struct FakeEngine;
impl Engine for FakeEngine {
    fn name(&self) -> &str { "fake" }
    fn run(&self, case: &Case) -> anyhow::Result<EngineOutput> {
        Ok(EngineOutput { stdout: b"ok".to_vec(), stderr: vec![], exit_code: 0,
            files: [("out.png".to_string(), vec![1, 2, 3])].into() })
    }
}

#[test]
fn config_roundtrips_lowercase() {
    assert_eq!(serde_json::to_string(&Config::Q16Hdri).unwrap(), "\"q16-hdri\"");
    assert_eq!(serde_json::from_str::<Config>("\"q8\"").unwrap(), Config::Q8);
}

#[test]
fn record_writes_files_and_metadata() {
    let c = Case { id: "demo@q16".into(), suite: "demo".into(), config: Config::Q16,
        inputs: vec!["in.png".into()], operations: vec!["-resize".into(), "50%".into()],
        outputs: vec!["out.png".into()], expected_exit: 0 };
    let dir = std::env::temp_dir().join("magick-rs-record-test");
    let _ = std::fs::remove_dir_all(&dir);
    let rec = record_case(&FakeEngine, &c, &dir).unwrap();
    assert_eq!(rec.exit_code, 0);
    assert_eq!(rec.files.len(), 1);
    assert!(dir.join("out.png").exists());
    let meta = std::fs::read_to_string(dir.join("recording.json")).unwrap();
    assert!(meta.contains("\"suite\": \"demo\""));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test suite`
Expected: FAIL.

- [ ] **Step 3: Implement case/engine/suite modules**

Serde structs exactly as in Interfaces; `Config` uses `#[serde(rename_all = "lowercase")]` with variant `Q16Hdri` renamed `"q16-hdri"`. `record_case` runs the engine in a fresh temp workdir, copies inputs from `corpus_dir` (resolved relative to suite), copies output files to `out_dir`, writes `recording.json` with `case`, `provenance` (reference version/commit/config), `stdout`, `stderr`, `exit_code`, `files` (name, sha256, bytes_path, comparison mode default `PixelsExact` for known image extensions, `Structured` for `.json`). Reference container engine is only constructed when `--engine ref` is passed.

- [ ] **Step 4: CLI skeleton**

`harness/src/main.rs` with clap subcommands `record`, `compare`, `report`, `validate`; `record --suite <path> --config <cfg>` uses `RefContainerEngine`, writes into `suites/<name>/recorded/<case-id>/`. `compare` and `report` added in Tasks 7–8; for now `validate` loads suites and prints case counts.

- [ ] **Step 5: Run tests, verify, commit**

Run: `cargo test -p magick-harness --test suite && cargo run -p magick-harness -- validate --suites suites`
Expected: PASS; validate prints 0 cases (no suites yet) with exit 0.

```bash
git add harness/src harness/tests/suite.rs suites
git commit -m "feat: harness case model, engine abstraction and record mode"
```

### Task 7: Comparators (pixels, metadata, process, structured)

**Files:**
- Create: `harness/src/compare.rs`
- Create: `harness/tests/compare.rs`

**Interfaces:**
- Produces: `pub enum Verdict { Pass, Divergence(String), Unsupported(String), ErrorHarness(String) }`;
  `pub fn compare_process(expected: &RecordedOutput, actual: &EngineOutput, mask_paths: bool) -> Vec<String>` returns normalized differences (stdout bytes equal, stderr normalized by masking version lines `Version: ImageMagick .*`, absolute paths under `/work` replaced by `<work>`, and timings `\d+\.\d+s` replaced by `<t>`; exit code equal);
  `pub fn compare_pixels(expected: &[u8], actual: &[u8], mode: &ComparisonMode) -> Result<Vec<String>, String>` decodes only PPM/PGM/PBM (ASCII P2/P3, binary P5/P6) and returns `Err("unsupported: pixel comparison requires decoded rasters (Phase 2)")` for any other format;
  `pub fn compare_metadata(expected: &BTreeMap<String,String>, actual: &BTreeMap<String,String>, ignore_keys: &[String]) -> Vec<String>`;
  `pub fn compare_structured(expected_json: &str, actual_json: &str, ignore_keys: &[String]) -> Vec<String>`;
  `pub fn evaluate(recorded: &RecordedOutput, recorded_dir: &Path, actual: &EngineOutput) -> Verdict`.

- [ ] **Step 1: Write failing tests**

```rust
use magick_harness::compare::*;
use magick_harness::case::ComparisonMode;
use magick_harness::engine::EngineOutput;
use std::collections::BTreeMap;

#[test]
fn process_compare_masks_noise() {
    let exp = magick_harness::case::RecordedOutput { stdout: b"ok".to_vec(), stderr: vec![], exit_code: 0, files: vec![] };
    let act = EngineOutput { stdout: b"ok".to_vec(), stderr: vec![], exit_code: 0, files: BTreeMap::new() };
    assert!(compare_process(&exp, &act, true).is_empty());
    let bad = EngineOutput { exit_code: 1, ..act.clone() };
    assert!(!compare_process(&exp, &bad, true).is_empty());
}

#[test]
fn ppm_pixel_exact_and_tolerance() {
    let a = b"P2\n2 1\n255\n10 20\n";
    let b = b"P2\n2 1\n255\n10 21\n";
    assert!(compare_pixels(a, a, &ComparisonMode::PixelsExact).unwrap().is_empty());
    assert!(!compare_pixels(a, b, &ComparisonMode::PixelsExact).unwrap().is_empty());
    assert!(compare_pixels(a, b, &ComparisonMode::PixelsTol { tol_per_channel: 1 }).unwrap().is_empty());
    assert!(compare_pixels(b"\x89PNG\r\n\x1a\nxx", b"\x89PNG\r\n\x1a\nxx", &ComparisonMode::PixelsExact)
        .unwrap_err().starts_with("unsupported:"));
}

#[test]
fn structured_ignores_listed_keys() {
    let a = r#"{"version":"7.1","geometry":"2x2","elapsed":"0.1"}"#;
    let b = r#"{"version":"7.1","geometry":"2x2","elapsed":"0.9"}"#;
    assert!(!compare_structured(a, b, &[]).is_empty());
    assert!(compare_structured(a, b, &["elapsed".into()]).is_empty());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test compare`
Expected: FAIL.

- [ ] **Step 3: Implement `harness/src/compare.rs`**

PPM/PGM/PBM parsing: binary P5/P6 and ASCII P2/P3, maxval ≤ 65535, comments skipped; pixel compare returns messages with first differing pixel index and values. `evaluate` applies process compare then file-by-file: missing file → divergence; `Err` from `compare_pixels` → `Verdict::Unsupported`; `.json` → structured; otherwise mode from `RecordedFile.comparison`. `Unsupported` (not `Divergence`) is returned when the comparator cannot decode the format yet.

- [ ] **Step 4: Run tests**

Run: `cargo test -p magick-harness --test compare`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add harness/src/compare.rs harness/tests/compare.rs
git commit -m "feat: differential comparators with process noise masking and structured ignore lists"
```

### Task 8: compare / report CLI and regression fixtures

**Files:**
- Modify: `harness/src/main.rs`
- Create: `harness/src/report.rs`
- Create: `harness/tests/fixtures.rs`
- Create: `suites/_fixtures/README.md`

**Interfaces:**
- Produces: `mrs-harness compare --suite <name> --candidate <binary> [--config q8|q16|q16-hdri] [--filter substr] [--report out.json]`; exit 0 iff all cases `Pass`, 1 if any `Divergence`/`ErrorHarness`, 2 if all only `Unsupported`;
  `pub struct FixtureRecord { pub case_id: String, pub kind: String, pub reference: String, pub actual_summary: String, pub status: FixtureStatus, pub rationale: Option<String> }`, `pub enum FixtureStatus { Open, Fixed, Wontfix }` stored in `suites/<name>/fixtures.json`;
  `pub fn write_fixture(suite_dir: &Path, fixture: &FixtureRecord) -> io::Result<()>` (appends, dedupes by `case_id`, sorted).

- [ ] **Step 1: Write failing test**

```rust
#[test]
fn fixture_appends_and_sorts() {
    let dir = std::env::temp_dir().join("magick-rs-fixtures-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let f = magick_harness::report::FixtureRecord { case_id: "b".into(), kind: "divergence".into(),
        reference: "x".into(), actual_summary: "y".into(),
        status: magick_harness::report::FixtureStatus::Open, rationale: None };
    magick_harness::report::write_fixture(&dir, &f).unwrap();
    let f2 = magick_harness::report::FixtureRecord { case_id: "a".into(), ..f };
    magick_harness::report::write_fixture(&dir, &f2).unwrap();
    let text = std::fs::read_to_string(dir.join("fixtures.json")).unwrap();
    assert!(text.find("\"a\"").unwrap() < text.find("\"b\"").unwrap());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p magick-harness --test fixtures`
Expected: FAIL.

- [ ] **Step 3: Implement `report.rs` and wire CLI**

`compare`: for each case loads `recorded/<case-id>/recording.json` (missing recording → `Unsupported("not recorded")`), runs `CandidateEngine`, calls `evaluate`, writes JSON report (per-case verdict) and human-readable summary table; on `Divergence` calls `write_fixture(..., status: Open)` into `suites/<name>/fixtures.json`. `report --json <file>` prints summary counts. Report JSON schema: `{ "suite", "config", "passed", "divergences", "unsupported", "errors", "cases": [{ "id", "verdict", "details" }] }`.

- [ ] **Step 4: Run tests and commit**

Run: `cargo test -p magick-harness --test fixtures`
Expected: PASS.

```bash
git add harness/src harness/tests/fixtures.rs suites/_fixtures
git commit -m "feat: compare/report CLI and divergence fixture registry"
```

### Task 9: Initial suites recorded against the reference

**Files:**
- Create: `suites/png-basic/suite.json`, `suites/jpeg-basic/suite.json`, `suites/gif-basic/suite.json`, `suites/identify/suite.json`, `suites/errors/suite.json`
- Generate: `suites/*/recorded/...`

**Interfaces:**
- Consumes: `Case` JSON format from Task 6 (`{ "id", "suite", "config", "inputs", "operations", "expected_exit" }`), corpus ids from Task 5, `mrs-harness record` from Task 6.

- [ ] **Step 1: Author suite files**

- `png-basic` (q16): decode→ppm (`magick in.png out.ppm`), decode→resize 50%→png (`magick in.png -resize 50% out.png`), grayscale→png, rgba→png, palette→png; inputs from `corpus/manifest.json` ids `png-rgba@q16`, `png-gray@q16`, `png-palette@q16`.
- `jpeg-basic` (q16): jpeg→ppm (`jpeg-q95@q16`), jpeg→resize 64x64→png, progressive→png.
- `gif-basic` (q16): gif→ppm, animated gif→ 2 frames (`magick in.gif out-%d.png`) using the `outputs` glob `["out-*.png"]` declared in `suite.json`.
- `identify` (q16): `identify -format "%m %wx%h %[colorspace] %z" in.png` recorded as stdout fixture (`Structured`/process-only case with no output files).
- `errors` (q16): missing input file (`magick missing.png out.png`, expected_exit 1), unknown option (`magick in.png -bogus out.png`, expected_exit 1), corrupt PNG (truncated file in corpus `errors/truncated@q16`, expected_exit 1); stderr compared with masking.

- [ ] **Step 2: Record all suites**

Run: `for s in png-basic jpeg-basic gif-basic identify errors; do cargo run -p magick-harness -- record --suite suites/$s --config q16; done`
Expected: each `suites/<s>/recorded/<case-id>/` has `recording.json`, `stdout`, `stderr`, and output files; fixture size caps respected.

- [ ] **Step 3: Validate and verify offline replay**

Run: `cargo run -p magick-harness -- validate --suites suites && cargo run -p magick-harness -- compare --suite identify --candidate "$(command -v false)"`
Expected: validate counts all cases; compare runs without docker (all divergences recorded in fixtures, exit 1).

- [ ] **Step 4: Commit**

```bash
git add suites
git commit -m "test: initial recorded differential suites for png, jpeg, gif, identify and errors"
```

### Task 10: Documentation, dependency/licence policy, final CI

**Files:**
- Create: `CONTRIBUTING.md`, `docs/license-policy.md`, `docs/compatibility-criteria.md`
- Modify: `README.md`, `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: coverage CLI (`mrs-harness validate`) and `inventory/coverage.json`.

- [ ] **Step 1: Write licence policy doc**

`docs/license-policy.md`: allowed crates licences (MIT, Apache-2.0, BSD-2/3, ISC, Zlib, MPL-2.0); forbidden in product crates (GPL, AGPL, LGPL, unlicensed); cargo license auditing command; rule that ported code keeps upstream copyright and is listed in `NOTICE`. `CONTRIBUTING.md`: how to regenerate inventory/corpus/suites, how to add a case, fixtures status meanings, `MIT OR Apache-2.0` sign-off. `docs/compatibility-criteria.md`: mirror spec section 5.4 verbatim as the checkable definition.

- [ ] **Step 2: Update README status table**

README gets: inventory counts (formats/commands), coverage totals (`diff-validé 0`), suite list, and the statement that nothing is claimed compatible yet.

- [ ] **Step 3: Extend CI**

CI `check` job adds `cargo test --workspace` (harness tests only need no docker; `reference_pin` skips when digests are `BUILD-PENDING`) and a `replay` step running `mrs-harness compare --suite identify --candidate "$(command -v false)" || true` only to prove offline replay works (non-blocking). A `docker` job builds reference images on `workflow_dispatch`.

- [ ] **Step 4: Verify everything end-to-end**

Run: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo run -p magick-harness -- validate --suites suites`
Expected: all green; validate reports the recorded case count.

- [ ] **Step 5: Commit**

```bash
git add CONTRIBUTING.md docs README.md .github/workflows/ci.yml
git commit -m "docs: phase 1 docs, licence policy and CI replay check"
```
