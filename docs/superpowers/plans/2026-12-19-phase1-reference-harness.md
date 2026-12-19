# Phase 1 — Reference & Differential Harness Implementation Plan (rev. 2)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver the pinned ImageMagick 7.1.2-38 reference (Q8/Q16/Q16-HDRI) as immutable OCI digests, the Clang-AST-generated feature inventory, a deterministic synthetic corpus, and a differential harness with recorded suites, regression fixtures, fuzzing and benchmark infrastructure.

**Architecture:** A Cargo workspace holds stub product crates plus a `harness` crate whose binaries generate the inventory, generate the corpus, and run differential suites. The reference ImageMagick is built from the pinned commit inside OCI images (one per quantum configuration, base and delegates pinned), published to GHCR and always referenced by manifest digest. It is invoked out-of-process only. All outputs are decoded to a canonical `Raster` before comparison; recorded reference outputs are committed fixtures with sha256 verification, so replaying suites needs neither network nor container.

**Tech Stack:** Rust 1.100.1 (pinned), cargo with committed `Cargo.lock`, OCI/Docker images pinned by digest, Clang AST JSON, bash, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-19-phase1-reference-design.md`

## Global Constraints

- Reference is ImageMagick **7.1.2-38**, commit `66f4398441a0cdc08324962a98b0c472f7df0cee`, three configurations: `q8`, `q16`, `q16-hdri`; default comparison config is `q16`.
- Rust toolchain pinned to **1.100.1** (`rust-toolchain.toml`); `Cargo.lock` is committed; dependency versions exact or locked.
- OCI base image pinned by digest: `ubuntu:24.04@sha256:b70dd3c4c01054b2d52f59986b17a9b070612a0a8eee1bc8a8dde885bd120e18`. Delegates and header-only dependencies are built from pinned source versions with sha256 recorded in `docker/ref/sources.lock`.
- Reference images are published to `ghcr.io/hermespromox/magick-rs-ref` and referenced **only by `@sha256:` digest**; a local Docker image ID is never a reference.
- If Docker cannot run in the CT, build the images via GitHub Actions (or a dedicated VM) — never abandon the containerised reference or weaken its isolation.
- No product crate may link, load, or vendor ImageMagick code, headers, or binaries; `harness` calls the reference only out-of-process (`docker run`), never links it.
- No feature is marked `diff-validé` without recorded fixtures whose verdict is `Pass`, covering all three configurations and every documented variant; `inventory/coverage.json` is generated, never hand-edited.
- Every recorded fixture is sha256-verified before each comparison; the actual output file set must equal the recorded file set (extra files are divergences).
- Both engines run with explicit limits: timeout, memory cap, per-file and total output byte caps; each run uses a unique temporary directory (`tempfile::TempDir`).
- Repository `hermespromox/magick-rs`, public, dual licence `MIT OR Apache-2.0`; project declared independent of ImageMagick (README, NOTICE).
- Dependency policy: permissive licences only (MIT, Apache-2.0, BSD-2/3, ISC, Zlib, MPL-2.0 acceptable); no GPL/AGPL/LGPL crates in product crates.
- Committed fixture caps: 5 MB per file, 50 MB per suite.
- Every generator output carries provenance: reference version, commit SHA, config(s), regeneration command.
- `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` must pass on the workspace.
- A harness step in CI must assert explicit expected exit codes; `|| true` on a harness call is forbidden.

## Review Focus

- False-positive harness results: comparator normalising away real differences (stderr over-masking, dropped metadata keys, tolerance applied by default), or fixtures not hash-verified.
- Reference drift: rebuilt or changed images/delegates silently altering recorded pixels — digest pinning and provenance must catch it.
- Misleading compatibility claims: coverage entries flipping to `diff-validé` without `Pass` verdicts for all variants/configs, or fixtures recorded under the wrong config.
- Silent limit bypass: a runaway candidate that times out, exhausts memory, or emits huge/extra files must produce `ErrorHarness`/`Divergence`, not hang or fill the disk.
- Non-replayable suites: `compare` requiring `docker` or network instead of recorded fixtures.
- Unlicensed corpus content: real-world images entering `corpus/` without documented provenance/licence.

---

### Task 1: Workspace bootstrap, pinned toolchain, committed lockfile, CI lint

**Files:**
- Create: `Cargo.toml` (workspace root), `Cargo.lock` (committed)
- Create: `crates/magick-core/src/lib.rs`, `crates/magick-coders/src/lib.rs`, `crates/magick-ops/src/lib.rs`, `crates/magick-cli/src/main.rs`, `crates/magick-abi/src/lib.rs` (stubs only)
- Create: `harness/Cargo.toml`, `harness/src/lib.rs`, `harness/src/main.rs`
- Create: `rust-toolchain.toml`, `.github/workflows/ci.yml`
- Create: `harness/tests/bootstrap.rs`

**Interfaces:**
- Produces: workspace members `crates/magick-core`, `crates/magick-coders`, `crates/magick-ops`, `crates/magick-cli`, `crates/magick-abi`, `harness` (package `magick-harness`, lib name `magick_harness`, binary `mrs-harness`).

- [ ] **Step 1: Install the pinned toolchain**

`rust-toolchain.toml`:

```toml
[toolchain]
channel = "1.100.1"
components = ["rustfmt", "clippy"]
```

Run: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.1 && . /root/.cargo/env && rustc --version`
Expected: `rustc 1.100.1 (`.

- [ ] **Step 2: Check container runtime availability (do NOT install a substitute)**

Run: `apt-get install -y docker.io && docker run --rm ubuntu:24.04@sha256:b70dd3c4c01054b2d52f59986b17a9b070612a0a8eee1bc8a8dde885bd120e18 echo ok`
Expected: `ok`. If `dockerd` cannot run in this LXC, STOP this task's docker path, record the evidence, and switch Tasks 2/3/9 recording to the GitHub Actions build workflow (images pulled by digest from GHCR; recording job runs in Actions). Do not replace OCI images with a host build.

- [ ] **Step 3: Create workspace, exact dependency pins, stubs**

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
serde = { version = "=1.0.219", features = ["derive"] }
serde_json = "=1.0.140"
sha2 = "=0.10.8"
clap = { version = "=4.5.37", features = ["derive"] }
anyhow = "=1.0.97"
tempfile = "=3.19.1"
image = { version = "=0.25.6", default-features = false, features = ["png", "jpeg", "gif", "tiff", "webp", "bmp", "pnm"] }
```

(`image` is used by the harness only — permissive licences MIT/Apache-2.0; it implements the decoder to the canonical raster required in Task 6.) Commit `Cargo.lock`; later `cargo update` is a dedicated commit changing only `Cargo.lock`.

Each product crate: `license.workspace = true`, edition 2021, empty lib (`//! Stub; Phase 2 implements this crate.`), `magick-cli` main `fn main() {}`, `magick-abi` `crate-type = ["cdylib"]` stub. `harness` depends on serde, serde_json, sha2, clap, anyhow, tempfile, image from workspace.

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
    assert!(root.join("Cargo.lock").exists());
}
```

- [ ] **Step 5: Run tests and lint**

Run: `cargo test --workspace && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: bootstrap test PASS, no lint error.

- [ ] **Step 6: CI workflow**

`.github/workflows/ci.yml`: on push/PR; job `check` on `ubuntu-latest`: checkout, `dtolnay/rust-toolchain@stable` not used — use `rustup toolchain install` driven by `rust-toolchain.toml` (`rustup show`), `cargo test --workspace`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`. Build-side container jobs are added in Task 2.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock rust-toolchain.toml crates harness .github
git commit -m "chore: bootstrap workspace pinned to rust 1.100.1 with committed lockfile"
```

### Task 2: Pinned reference OCI images, published and referenced by digest

**Files:**
- Create: `docker/ref/Dockerfile`, `docker/ref/configure.txt`, `docker/ref/sources.lock`
- Create: `docker/ref/build.sh`, `docker/pin/digests.txt`
- Create: `harness/scripts/ref_smoke.sh`, `harness/tests/reference_pin.rs`
- Create: `.github/workflows/build-ref.yml`

**Interfaces:**
- Produces: GHCR images `ghcr.io/hermespromox/magick-rs-ref:7.1.2-38-q8@sha256:<digest>` etc.; `docker/pin/digests.txt` lines `7.1.2-38-<config> ghcr.io/hermespromox/magick-rs-ref@sha256:<digest>`; `harness/scripts/ref_smoke.sh <config>` pulls by digest from `docker/pin/digests.txt` and exits 0 iff the image runs and reports the pinned version/config; `harness/tests/reference_pin.rs` checks pin consistency offline.

- [ ] **Step 1: Pin sources**

`docker/ref/sources.lock`: one line per source dependency (`name url version sha256`): ImageMagick tarball at commit `66f4398441a0cdc08324962a98b0c472f7df0cee`, and the delegate libraries built from source: zlib, libpng, libjpeg-turbo, libtiff, libwebp, freetype, lcms2; plus the clang/llvm package version used for inventory (`clang-18` from Ubuntu noble, pinned apt version recorded). Exact versions and sha256 are resolved when writing the file; the Dockerfile downloads each URL and verifies its sha256 before unpacking (`ADD --checksum=sha256:<hash> <url> /src/`).

- [ ] **Step 2: Write the Dockerfile**

`docker/ref/Dockerfile` starts `FROM ubuntu:24.04@sha256:b70dd3c4c01054b2d52f59986b17a9b070612a0a8eee1bc8a8dde885bd120e18`; builds the pinned sources in dependency order into `/usr/local`; builds ImageMagick 7.1.2-38 with `ARG CONFIG=q16` mapping to `--quantum-depth`/`--enable-hdri` (q8: 8 no hdri, q16: 16 no hdri, q16-hdri: 16 + hdri), `--with-freetype --with-lcms --with-png --with-jpeg --with-tiff --with-webp --without-x --without-perl --disable-openmp`, `--prefix=/usr/local`; installs `clang-18` for Task 3; runtime stage copies `/usr/local` and clang headers only; `ENTRYPOINT ["magick"]`. The exact `./configure` line is committed as `docker/ref/configure.txt`.

- [ ] **Step 3: Build, publish by digest, pin**

`.github/workflows/build-ref.yml` (on `workflow_dispatch`): job matrix `[q8, q16, q16-hdri]`: login to GHCR with `GITHUB_TOKEN`, build `docker build --build-arg CONFIG=$c`, push to a temporary tag, read `docker buildx imagetools inspect ... --format '{{json .Manifest.Digest}}'`, then write the `image@sha256:` reference to the job artifact. `docker/ref/build.sh publish` does the same locally (`docker login ghcr.io`) and updates `docker/pin/digests.txt` via `gh`/API; `build.sh verify` pulls each digest and re-runs the smoke test, failing if the digest resolves differently. The CT workflow: run the Actions job (or a VM with Docker) and copy the digests into `docker/pin/digests.txt`; local Docker may pull those digests for recording.

- [ ] **Step 4: Smoke test script**

`harness/scripts/ref_smoke.sh`:

```bash
#!/usr/bin/env bash
set -euo pipefail
c="${1:?config}"
ref="$(awk -v c="7.1.2-38-$c" '$1==c {print $2}' docker/pin/digests.txt)"
[ -n "$ref" ] || { echo "no digest pinned for $c"; exit 2; }
case "$ref" in *@sha256:*) ;; *) echo "reference is not an OCI digest: $ref"; exit 2 ;; esac
out="$(docker run --rm "$ref" -version)"
echo "$out" | grep -q 'Version: ImageMagick 7.1.2-38'
case "$c" in
  q8) echo "$out" | grep -q 'Q8 ' ;;
  q16) echo "$out" | grep -q 'Q16 ' ;;
  q16-hdri) echo "$out" | grep -q 'Q16-HDRI ' ;;
  *) echo "unknown config $c"; exit 2 ;;
esac
```

- [ ] **Step 5: Pin consistency test**

`harness/tests/reference_pin.rs`: reads `reference/pin.toml` as text; asserts version `7.1.2-38`, commit `66f4398441a0cdc08324962a98b0c472f7df0cee`, three configs, `default = "q16"`; `docker/pin/digests.txt` has exactly one `7.1.2-38-<config>` line per config, every reference matches `^ghcr\.io/hermespromox/magick-rs-ref@sha256:[0-9a-f]{64}$`, and `docker/ref/Dockerfile` `FROM` line contains the pinned base digest. Fails (not skips) if `digests.txt` is absent or contains `BUILD-PENDING`.

- [ ] **Step 6: Build/publish, verify, record version outputs**

Run: `bash docker/ref/build.sh publish` (or Actions) `&& for c in q8 q16 q16-hdri; do bash harness/scripts/ref_smoke.sh $c; done`
Expected: three digests pinned; all smoke tests exit 0. Save exact `magick -version` output per config into `reference/version-$c.txt`.

- [ ] **Step 7: Commit**

```bash
git add docker reference/version-*.txt .github/workflows/build-ref.yml harness/scripts/ref_smoke.sh harness/tests/reference_pin.rs
git commit -m "feat: pin and publish ImageMagick 7.1.2-38 reference images by OCI digest"
```

### Task 3: Inventory generator from Clang AST (commands, options, formats, symbols, structs/enums/layouts)

**Files:**
- Create: `harness/src/inventory.rs`, `harness/src/bin/inventory_gen.rs`
- Create: `harness/scripts/run_inventory.sh`
- Create: `harness/tests/inventory.rs`
- Generate: `inventory/commands.json`, `inventory/options.json`, `inventory/formats.json`, `inventory/symbols.json`, `inventory/structs.json`, `inventory/enums.json`

**Interfaces:**
- Produces: `pub struct Provenance { pub reference_version: String, pub commit_sha: String, pub configs: Vec<String>, pub command: String }`;
  `pub fn parse_formats_list(text: &str) -> Vec<FormatEntry>` where `FormatEntry { name: String, module: String, mode: String, description: String }`;
  `pub fn parse_symbols(nm_output: &str) -> Vec<String>` (defined dynamic symbols, sorted, deduped);
  `pub fn parse_help_commands(help_text: &str) -> Vec<CommandEntry>` where `CommandEntry { name: String, summary: String }`;
  `pub fn parse_clang_ast(ast_json: &str) -> Result<Vec<AstDecl>, String>`, `pub enum AstDecl { Record { name: String, kind: String, fields: Vec<AstField> }, Enum { name: String, constants: Vec<(String, String)> } }`, `AstField { c_type: String, name: String }`;
  `pub fn merge_layout(decls: &mut [AstDecl], layout_txt: &str) -> Result<(), String>` attaches `size: Option<u64>`, `align: Option<u64>` and per-field `offset: Option<u64>` parsed from `clang -Xclang -fdump-record-layouts` output;
  `pub fn probe_source(headers: &[&str]) -> String` returns the C translation unit (`#include <MagickCore/MagickCore.h>` / `MagickWand.h` + `int main(void){return 0;}`).

- [ ] **Step 1: Write failing tests** in `harness/tests/inventory.rs`

```rust
use magick_harness::inventory::*;

#[test]
fn parses_formats_list() {
    let sample = "   PNG* PNG         rw-   Portable Network Graphics\n   JPEG* JPEG        rw-   Joint Photographic Experts Group JFIF\n";
    let f = parse_formats_list(sample);
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].name, "PNG*"); assert_eq!(f[0].mode, "rw-"); assert_eq!(f[1].module, "JPEG");
}

#[test]
fn parses_defined_symbols_only() {
    let nm = "0000000000001234 T MagickGenImage\n                 U free\n0000000000002000 T MagickCoreGenesis\n";
    assert_eq!(parse_symbols(nm), vec!["MagickCoreGenesis".to_string(), "MagickGenImage".to_string()]);
}

#[test]
fn parses_clang_ast_struct_union_enum() {
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[
      {"kind":"RecordDecl","name":"_PixelInfo","tagUsed":"struct","inner":[
        {"kind":"FieldDecl","name":"red","type":{"qualType":"double"}},
        {"kind":"FieldDecl","name":"green","type":{"qualType":"double"}}]},
      {"kind":"RecordDecl","name":"_PixelPacket","tagUsed":"union","inner":[
        {"kind":"FieldDecl","name":"v","type":{"qualType":"unsigned short"}}]},
      {"kind":"EnumDecl","name":"ColorspaceType","inner":[
        {"kind":"EnumConstantDecl","name":"UndefinedColorspace","inner":[
          {"kind":"ConstantExpr","value":"0"}]}]}]}"#;
    let d = parse_clang_ast(ast).unwrap();
    assert_eq!(d.len(), 3);
    assert!(matches!(&d[0], AstDecl::Record { kind, fields, .. } if kind == "struct" && fields.len() == 2));
    assert!(matches!(&d[1], AstDecl::Record { kind, .. } if kind == "union"));
    assert!(matches!(&d[2], AstDecl::Enum { constants, .. } if constants[0].0 == "UndefinedColorspace"));
}

#[test]
fn merges_clang_layout_offsets() {
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[{"kind":"RecordDecl","name":"_PixelInfo","tagUsed":"struct","inner":[
      {"kind":"FieldDecl","name":"red","type":{"qualType":"double"}},{"kind":"FieldDecl","name":"green","type":{"qualType":"double"}}]}]}"#;
    let layout = "*** Dumping AST Record Layout\n    0 | struct _PixelInfo\n    0 |   double red\n    8 |   double green\n      | [sizeof=16, align=8]\n";
    let mut d = parse_clang_ast(ast).unwrap();
    merge_layout(&mut d, layout).unwrap();
    match &d[0] { AstDecl::Record { fields, size, align, .. } => {
        assert_eq!(fields[0].offset, Some(0)); assert_eq!(fields[1].offset, Some(8));
        assert_eq!(*size, Some(16)); assert_eq!(*align, Some(8));
    }, _ => panic!("expected record") }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test inventory`
Expected: FAIL (functions not defined).

- [ ] **Step 3: Implement `harness/src/inventory.rs`**

`parse_clang_ast` walks the JSON tree recursively, collects `RecordDecl` nodes with non-empty `name` and `tagUsed` in `{struct, union}` (dedup by name, first wins), their direct `FieldDecl` children (`type.qualType`, `name`, skipping anonymous bitfields without name), and `EnumDecl` with `EnumConstantDecl` children whose value comes from the nested `ConstantExpr.value` or `InnerConstantExpr` text. `merge_layout` parses lines of the record-layout dump: record header `^\s*0 \| (struct|union) (\S+)`, field lines `^\s*(\d+) \| {3,}[^|]*?(\w+);?$` (match by field name), trailer `\[sizeof=(\d+), align=(\d+)\]` (union layout uses `align`/`sizeof` similarly). Unknown names in layout are ignored; a record in AST without layout keeps `size: None` (the generator then errors — offsets must never be guessed). `parse_formats_list`, `parse_symbols`, `parse_help_commands` operate on the fixed-column formats described in the samples.

- [ ] **Step 4: Extraction script (Clang, inside the reference image)**

`harness/scripts/run_inventory.sh <config defaults q16>`: pull the reference image by digest; `docker run --rm <ref> magick -help > inventory/raw/<config>/help.txt`, `magick -list format > .../formats.txt`, `nm -D --defined-only /usr/local/lib/libMagickCore-7.Q16HDRI.so` (resp. `.Q16.`/`.Q8.`) and `libMagickWand-...so > .../nm.txt`; write the C probe from `probe_source` to a mounted dir; run `clang-18 -Xclang -ast-dump=json -fsyntax-only -I/usr/local/include/ImageMagick-7 /probe/probe.c > .../ast.json` and `clang-18 -fsyntax-only -Xclang -fdump-record-layouts` with a probe main that declares `sizeof` expressions for every type mentioned in the AST (second pass: generator emits `layout_probe.c` from AST names; script compiles it and saves `layout.txt`). No header text is copied into the repository; only the derived JSON.

- [ ] **Step 5: Run generator, verify**

Run: `bash harness/scripts/run_inventory.sh && cargo run -p magick-harness --bin inventory-gen -- inventory/raw inventory && cargo test -p magick-harness --test inventory`
Expected: six JSON files non-empty with provenance (version `7.1.2-38`, commit SHA); formats > 100; symbols > 1000; every `structs.json` record has `size` and every named field has `offset`; enums include `ColorspaceType`, `QuantumDepth` constants.

- [ ] **Step 6: Commit**

```bash
git add harness/src/inventory.rs harness/src/bin/inventory_gen.rs harness/scripts/run_inventory.sh harness/tests/inventory.rs inventory/
git commit -m "feat: generate reference inventory from clang AST (symbols, structs, enums, layouts)"
```

### Task 4: Coverage matrix requiring verified Pass verdicts on all variants

**Files:**
- Create: `harness/src/coverage.rs`, `harness/src/bin/coverage_gen.rs`
- Create: `harness/tests/coverage.rs`, `harness/scripts/gen_coverage.sh`
- Generate: `inventory/coverage.json`

**Interfaces:**
- Produces: `pub enum Status { NotImplemented, Partial, DiffValidated }`; `pub enum Config { Q8, Q16, Q16Hdri }` (defined in `case.rs`, reused);
  `pub struct CoverageEntry { pub feature: String, pub kind: FeatureKind, pub variants: Vec<String>, pub status: Status, pub configs: BTreeMap<Config, ConfigCoverage> }`, `ConfigCoverage { pub fixture_ids: Vec<String> }`, each fixture id present in a config gate means that config has a recorded fixture for the feature;
  `pub struct VerifiedResult { pub fixture_id: String, pub config: Config, pub variant: String, pub verdict: Verdict, pub sha256_checked: bool }` (from `compare.rs`, Task 8; `variant` names the feature variant the fixture exercises, e.g. `decode`/`encode`);
  `pub fn build_coverage(formats: &[FormatEntry], commands: &[CommandEntry]) -> Vec<CoverageEntry>`;
  `pub fn update_from_results(entries: &mut [CoverageEntry], results: &[VerifiedResult]) -> ()` promotes an entry to `DiffValidated` only when, for **all three** configs, for **each** entry `variant`, there is at least one result with matching `variant`, `config`, `fixture_id` listed in `entry.configs[config].fixture_ids`, `Verdict::Pass` and `sha256_checked == true`;
  `pub fn validate_coverage(entries: &[CoverageEntry], results: &[VerifiedResult]) -> Result<(), Vec<String>>` rejects any `DiffValidated` lacking the above, and any `Partial` with zero passing results.

- [ ] **Step 1: Write failing tests**

```rust
use magick_harness::coverage::*;
use magick_harness::case::Config;
use magick_harness::compare::Verdict;
use std::collections::BTreeMap;

fn entry() -> CoverageEntry { CoverageEntry { feature: "PNG".into(), kind: FeatureKind::Format,
    variants: vec!["decode".into(), "encode".into()], status: Status::Partial,
    configs: BTreeMap::from([(Config::Q8, ConfigCoverage { fixture_ids: vec!["decode@q8".into(), "encode@q8".into()] }),
                            (Config::Q16, ConfigCoverage { fixture_ids: vec!["decode@q16".into(), "encode@q16".into()] }),
                            (Config::Q16Hdri, ConfigCoverage { fixture_ids: vec!["decode@q16-hdri".into(), "encode@q16-hdri".into()] })]) } }
fn pass(c: Config, v: &str) -> VerifiedResult { VerifiedResult { fixture_id: format!("{v}@{}", c.as_str()), config: c, variant: v.to_string(), verdict: Verdict::Pass, sha256_checked: true } }

#[test]
fn one_variant_pass_is_not_validation() {
    let mut e = vec![entry()];
    let r = vec![pass(Config::Q16, "decode")];
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::Partial);
    assert!(validate_coverage(&e, &r).is_ok());
}

#[test]
fn all_variants_all_configs_pass_promotes() {
    let mut e = vec![entry()];
    let mut r = Vec::new();
    for c in [Config::Q8, Config::Q16, Config::Q16Hdri] { r.push(pass(c, "decode")); r.push(pass(c, "encode")); }
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::DiffValidated);
    assert!(validate_coverage(&e, &r).is_ok());
}

#[test]
fn validation_rejects_unhashchecked_or_unknown_fixture() {
    let mut e = vec![entry()]; e[0].status = Status::DiffValidated;
    let r = vec![VerifiedResult { sha256_checked: false, ..pass(Config::Q16, "decode") }];
    assert!(validate_coverage(&e, &r).is_err());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test coverage`
Expected: FAIL.

- [ ] **Step 3: Implement `harness/src/coverage.rs`**

`build_coverage`: one entry per format (`variants` seeded as `["decode", "encode"]` where `mode` indicates r/w, else the applicable one) and per CLI command (`variants` from option inventory), all `NotImplemented`. `update_from_results` only ever upgrades `NotImplemented→Partial→DiffValidated`; demotion is not automatic — `validate_coverage` fails the run if a `DiffValidated` loses a passing result (forcing fixture/coverage regeneration). Duplicate features are violations. `coverage_gen` binary: `init` and `apply --results <report.json>`.

- [ ] **Step 4: Generator script and run**

`harness/scripts/gen_coverage.sh`: `coverage-gen init --formats inventory/formats.json --commands inventory/commands.json --out inventory/coverage.json`. Run: `bash harness/scripts/gen_coverage.sh && cargo test -p magick-harness --test coverage`. Expected: coverage has one entry per format/command, all `not_implemented`; tests PASS.

- [ ] **Step 5: Commit**

```bash
git add harness/src/coverage.rs harness/src/bin/coverage_gen.rs harness/tests/coverage.rs harness/scripts/gen_coverage.sh inventory/coverage.json
git commit -m "feat: coverage matrix validated only by hash-checked Pass verdicts across all configs"
```

### Task 5: Deterministic synthetic corpus

**Files:**
- Create: `harness/src/corpus.rs`, `harness/src/bin/corpus_gen.rs`
- Create: `harness/scripts/gen_corpus.sh`, `harness/tests/corpus.rs`
- Generate: `corpus/manifest.json`, `corpus/synthetic/...`

**Interfaces:**
- Produces: `pub fn lcg_pixels(seed: u64, width: u32, height: u32, channels: u32, max: u32) -> Vec<u32>` (LCG `state = state*6364136223846793005 + 1442695040888963407`, value `(state >> 33) % (max+1)`);
  `pub fn write_pnm(path: &Path, header: &str, samples: &[u32], max_val: u32) -> io::Result<()>`;
  `pub struct CorpusEntry { pub id: String, pub path: String, pub format: String, pub width: u32, pub height: u32, pub depth: u32, pub colorspace: String, pub source: String, pub config: Option<Config>, pub sha256: String, pub derivation: Option<String>, pub license: String }`;
  `pub fn sha256_file(path: &Path) -> String`; `pub fn manifest_entries(dir: &Path) -> Vec<CorpusEntry>` (sorted by `id`); `pub fn check_caps(entries: &[CorpusEntry], root: &Path) -> Result<(), Vec<String>>` (5 MB file / 50 MB total).

- [ ] **Step 1: Write failing tests**

```rust
use magick_harness::corpus::*;

#[test]
fn lcg_is_deterministic_and_bounded() {
    let a = lcg_pixels(42, 4, 3, 3, 255);
    assert_eq!(a, lcg_pixels(42, 4, 3, 3, 255));
    assert_eq!(a.len(), 36);
    assert!(a.iter().all(|&v| v <= 255));
    assert_ne!(a, lcg_pixels(43, 4, 3, 3, 255));
}

#[test]
fn sha256_of_known_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("abc.txt");
    std::fs::write(&p, b"abc").unwrap();
    assert_eq!(sha256_file(&p), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test corpus`
Expected: FAIL (`tempfile` is a dev-dependency of `harness`).

- [ ] **Step 3: Implement `harness/src/corpus.rs`**

`corpus_gen` writes pure-Rust base images (PGM/PPM/PAM/PBM): gray 8/16, rgb 8/16, rgba 8, gray+alpha, CMYK PAM (`TUPLTYPE CMYK`), gradients/edges/single-colour/1×1/odd widths, fixed seeds and sizes (17×13, 64×1, 1×1, 255×3, 129×127; seeds 1..8). Base entries: `license: "CC0-1.0 (synthetic, generated by corpus-gen)"`, `source: "synthetic"`, `config: None`.

- [ ] **Step 4: Derivation script through the reference (all three configs)**

`harness/scripts/gen_corpus.sh`: generate base PNMs, then for each config pull the reference digest and run derivations (PNG rgb/rgba/gray/palette/interlaced; JPEG q50/q95/4:2:0/4:4:4/progressive; GIF single/3-frame animated/transparent; TIFF none/lzw/deflate; WebP lossy/lossless/anim; BMP) into `corpus/synthetic/<id>/`; ids `<format>-<variant>@<config>`; `derivation` records the exact `magick` command; `source: "derived-by-reference 7.1.2-38"`; `corpus_gen index corpus` writes sha256s; `check_caps` failure exits non-zero. Also adds corrupt fixtures (`errors/truncated@q16`, `errors/not-an-image@q16`) by pure Rust truncation of a generated PNG.

- [ ] **Step 5: Run and verify determinism**

Run: `bash harness/scripts/gen_corpus.sh && cargo test -p magick-harness --test corpus` then rerun the script and `git status --porcelain corpus`
Expected: manifest has ≥ 25 ids per derived format set across configs; second run produces no diff (deterministic).

- [ ] **Step 6: Commit**

```bash
git add harness/src/corpus.rs harness/src/bin/corpus_gen.rs harness/scripts/gen_corpus.sh harness/tests/corpus.rs corpus/
git commit -m "feat: deterministic synthetic corpus derived under q8/q16/q16-hdri reference"
```

### Task 6: Canonical raster, case model, engines with limits, record mode

**Files:**
- Create: `harness/src/raster.rs`, `harness/src/case.rs`, `harness/src/engine.rs`, `harness/src/suite.rs`
- Create: `harness/src/lib.rs` (module exports)
- Create: `harness/src/main.rs` (`mrs-harness` CLI skeleton)
- Create: `harness/tests/suite.rs`, `harness/tests/raster.rs`

**Interfaces:**
- Produces (raster): `pub enum SampleStorage { U8(Vec<u8>), U16(Vec<u16>), F32(Vec<f32>) }`, `pub enum Colorspace { Gray, GrayAlpha, RGB, RGBA, CMYK, CMYKA, Unknown }`, `pub struct Raster { pub width: u32, pub height: u32, pub colorspace: Colorspace, pub storage: SampleStorage }`, `pub struct RasterShape { pub width: u32, pub height: u32, pub colorspace: Colorspace }`;
  `pub fn decode_to_raster(bytes: &[u8], format_hint: &str) -> Result<Raster, String>` (uses `image` crate for png/jpeg/gif/tiff/webp/bmp/pnm; first frame for animated; maps `ColorType`→`Colorspace`, `DynamicImage`→`SampleStorage`; other hints return `Err("unsupported format: <hint>")`);
  `impl Raster { pub fn channels(&self) -> u32; pub fn shape(&self) -> RasterShape; }`;
- Produces (case): `pub enum Config { Q8, Q16, Q16Hdri }` (serde lowercase `q8|q16|q16-hdri`, `impl Config { pub fn as_str(&self) -> &'static str }`), `pub struct Case { pub id: String, pub suite: String, pub config: Config, pub inputs: Vec<String>, pub operations: Vec<String>, pub outputs: Vec<String>, pub expected_exit: i32 }` (`outputs` default `vec!["out.*".into()]`), `pub struct Limits { pub timeout: Duration, pub memory_bytes: u64, pub max_file_bytes: usize, pub max_total_bytes: usize }` with `Default` = 30 s / 2 GiB / 64 MiB / 256 MiB;
  `pub struct RecordedFile { pub name: String, pub sha256: String, pub bytes_path: String, pub comparison: ComparisonMode }`, `pub enum ComparisonMode { PixelsExact, PixelsTol { max_abs_diff: f64, allow_out_of_range: bool }, Metadata, Structured { ignore_keys: Vec<String> }, Binary }`;
  `pub struct RecordedOutput { pub stdout: Vec<u8>, pub stderr: Vec<u8>, pub exit_code: i32, pub files: Vec<RecordedFile> }`;
  `pub struct EngineOutput { pub stdout: Vec<u8>, pub stderr: Vec<u8>, pub exit_code: i32, pub files: BTreeMap<String, Vec<u8>> }` (all byte streams are `Vec<u8>` — no String/Vec<u8> mixing anywhere in interfaces);
  `pub trait Engine { fn name(&self) -> &str; fn run(&self, case: &Case, limits: &Limits) -> anyhow::Result<EngineOutput>; }`;
  `pub struct RefContainerEngine { pub digests: BTreeMap<Config, String>, pub corpus_dir: PathBuf }` (runs `docker run --rm --network none --memory <limits.memory_bytes> --memory-swap <same> --pids-limit 256 --read-only -v <unique tmpdir>:/work:rw -w /work <ref@sha256> magick ...`, enforces `timeout` via `docker stop`/kill on deadline, collects files matching `outputs` globs, rejects files > `max_file_bytes` or total > `max_total_bytes` with `LimitKind::OutputSize`);
  `pub struct CandidateEngine { pub binary: PathBuf }` (spawns in a unique `TempDir`, enforces deadline kill, polls `/proc/<pid>/status` `VmHWM` every 25 ms against `memory_bytes` and kills on breach, captures stdout/stderr to capped files);
  `pub enum LimitKind { Timeout, Memory, OutputSize }` and `pub fn limit_marker(kind: LimitKind) -> String` returning stable marker text `"harness-limit: timeout"` / `"- memory"` / `"- output-size"` returned inside `anyhow` error so callers can classify `Verdict::ErrorHarness`;
  `pub fn record_case(engine: &dyn Engine, case: &Case, limits: &Limits, corpus_dir: &Path, out_dir: &Path) -> anyhow::Result<RecordedOutput>` writes each output file, verifies `bytes_path` content sha256 matches before writing `recording.json` (case, provenance, stdout, stderr, exit_code, files with sha256, limits used).

- [ ] **Step 1: Write failing tests** in `harness/tests/raster.rs` and `harness/tests/suite.rs`

```rust
// raster.rs
use magick_harness::raster::*;

#[test]
fn ppm_decodes_to_u8_raster() {
    let r = decode_to_raster(b"P3\n2 1\n255\n10 20 30\n40 50 60\n", "ppm").unwrap();
    assert_eq!(r.shape(), RasterShape { width: 2, height: 1, colorspace: Colorspace::RGB });
    match r.storage { SampleStorage::U8(v) => assert_eq!(v, vec![10, 20, 30, 40, 50, 60]), _ => panic!("u8 expected") }
}

#[test]
fn unknown_format_is_error() {
    assert!(decode_to_raster(b"xxxx", "exr").unwrap_err().starts_with("unsupported format:"));
}
```

```rust
// suite.rs
use magick_harness::case::*;
use magick_harness::engine::*;
use std::collections::BTreeMap;

struct FakeEngine;
impl Engine for FakeEngine {
    fn name(&self) -> &str { "fake" }
    fn run(&self, _case: &Case, _limits: &Limits) -> anyhow::Result<EngineOutput> {
        Ok(EngineOutput { stdout: b"ok".to_vec(), stderr: vec![], exit_code: 0,
            files: BTreeMap::from([("out.png".to_string(), vec![1, 2, 3])]) })
    }
}

#[test]
fn config_roundtrips_lowercase() {
    assert_eq!(serde_json::to_string(&Config::Q16Hdri).unwrap(), "\"q16-hdri\"");
    assert_eq!(serde_json::from_str::<Config>("\"q8\"").unwrap(), Config::Q8);
    assert_eq!(Config::Q16Hdri.as_str(), "q16-hdri");
}

#[test]
fn record_writes_files_verifies_hash_and_uses_unique_dirs() {
    let corpus = tempfile::tempdir().unwrap();
    let c = Case { id: "demo@q16".into(), suite: "demo".into(), config: Config::Q16,
        inputs: vec![], operations: vec!["-resize".into(), "50%".into()],
        outputs: vec!["out.png".into()], expected_exit: 0 };
    let o1 = tempfile::tempdir().unwrap(); let o2 = tempfile::tempdir().unwrap();
    let rec = record_case(&FakeEngine, &c, &Limits::default(), corpus.path(), o1.path()).unwrap();
    assert_eq!(rec.files.len(), 1);
    let sha = magick_harness::corpus::sha256_file(&o1.path().join("out.png"));
    assert_eq!(rec.files[0].sha256, sha);
    let rec2 = record_case(&FakeEngine, &c, &Limits::default(), corpus.path(), o2.path()).unwrap();
    assert_eq!(rec2.files[0].sha256, rec.files[0].sha256);
    assert!(std::fs::read_to_string(o1.path().join("recording.json")).unwrap().contains("\"suite\": \"demo\""));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p magick-harness --test raster --test suite`
Expected: FAIL.

- [ ] **Step 3: Implement raster/case/engine/suite modules**

Per Interfaces. `decode_to_raster` uses `image::load_from_memory` (no format sniffing override: `format_hint` only gates supported hints), matches `ImageRgba8/ImageLuma8/…` and `ImageRgba16/…` and converts 8-bit to `U8`, 16-bit to `U16`, float to `F32` without clamping; `Colorspace` derived from the decoded `ColorType` (Luma→Gray, LumaA→GrayAlpha, Rgb→RGB, Rgba→RGBA; CMYK sources are decoded through `image`'s RGB conversion, recorded as RGB in Phase 1). `Case` JSON is `suite.json` = `{ "name": String, "cases": [Case] }`; `suite.rs` loads/validates it (unique case ids, config matches request or errors). If Docker is unavailable locally, `--engine ref` errors out with the evidence message; recording then happens via the Actions `record` workflow (added in Task 9) or a VM.

- [ ] **Step 4: Implement limits and unique temp dirs**

Every run gets `tempfile::TempDir::new()` (unique per invocation), inputs copied into `<tmp>/in/`, outputs collected from `<tmp>/out/`. Docker engine: `--memory=<limit> --memory-swap=<limit> --pids-limit 256 --network none`; candidate: deadline loop with `try_wait`, `kill()` on deadline, RSS polling, output files read via `File::take(max_file_bytes + 1)` and error if exceeded. `limit_marker` is always the first line of the error's display.

- [ ] **Step 5: CLI skeleton and tests**

`harness/src/main.rs` clap subcommands `record`, `compare`, `report`, `validate`; `record --suite <path> --config <cfg>` requires `--engine ref`. Run: `cargo test -p magick-harness --test raster --test suite && cargo run -p magick-harness -- validate --suites suites`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add harness/src harness/tests/raster.rs harness/tests/suite.rs suites
git commit -m "feat: canonical raster, unified byte interfaces, limited engines, unique temp dirs"
```

### Task 7: Comparators on canonical rasters (pixels incl. float/HDRI, metadata, process, structured, file set)

**Files:**
- Create: `harness/src/compare.rs`
- Create: `harness/tests/compare.rs`

**Interfaces:**
- Produces: `pub enum Verdict { Pass, Divergence(String), Unsupported(String), ErrorHarness(String) }` (serde tagged internally as `{"type":"pass"}`, `{"type":"divergence","detail":"…"}` etc.);
  `pub fn compare_process(expected: &RecordedOutput, actual: &EngineOutput) -> Vec<String>` — stdout byte-equal; exit code equal; stderr normalised only by: replacing the pinned version string `7.1.2-38`→`<ver>`? no; mask rules strictly limited to: absolute paths inside the run dir → `<work>`, timing tokens `\d+\.\d+s` → `<t>`, and the literal version line `Version: ImageMagick .*` → `<version-line>`. No other masking;
  `pub fn compare_file_sets(expected: &[RecordedFile], actual: &BTreeMap<String, Vec<u8>>) -> Vec<String>` — missing file and **extra file** both reported;
  `pub fn compare_rasters(expected: &Raster, actual: &Raster, mode: &ComparisonMode) -> Vec<String>`:
   - `RasterShape` (width, height, colorspace, channels, sample type) must be equal, else divergence naming both shapes;
   - `PixelsExact`: bitwise equality per sample (sign of zero and NaN payload bits included); first differing pixel index + channel + both values reported;
   - `PixelsTol { max_abs_diff, allow_out_of_range }`: same-position NaNs are equal, a single NaN diverges; `+Inf`/`-Inf` equal only to same-signed Inf; finite values compared by absolute difference in the storage's native scale (U8: 0..255, U16: 0..65535, F32: full float including values outside [0,1] when `allow_out_of_range`, otherwise out-of-range values are a divergence); report count of differing samples and max abs diff;
  `pub fn compare_metadata(expected: &BTreeMap<String,String>, actual: &BTreeMap<String,String>, ignore_keys: &[String]) -> Vec<String>`;
  `pub fn compare_structured(expected_json: &str, actual_json: &str, ignore_keys: &[String]) -> Vec<String>`;
  `pub fn evaluate(recording: &RecordedOutput, recorded_dir: &Path, actual: &EngineOutput) -> Verdict` — first verifies every `RecordedFile.sha256` against `<recorded_dir>/<bytes_path>` (mismatch → `ErrorHarness("fixture hash mismatch: <name>")`), then process, then file set, then per-file comparison by extension: raster formats via `decode_to_raster` (unsupported decode → `Unsupported`), `.json` → structured, else `ComparisonMode`.
  `pub fn default_mode_for(case: &Case, name: &str) -> ComparisonMode` (`PixelsExact` for q8/q16 outputs; for q16-hdri the suite may declare `PixelsTol { max_abs_diff: 0.0, allow_out_of_range: true }`).

- [ ] **Step 1: Write failing tests** in `harness/tests/compare.rs`

```rust
use magick_harness::case::*;
use magick_harness::compare::*;
use magick_harness::engine::EngineOutput;
use magick_harness::raster::*;
use std::collections::BTreeMap;

fn raster_rgb_u8(px: &[u8]) -> Raster { Raster { width: 2, height: 1, colorspace: Colorspace::RGB, storage: SampleStorage::U8(px.to_vec()) } }

#[test]
fn process_compare_masks_only_whitelisted_noise() {
    let exp = RecordedOutput { stdout: b"ok".to_vec(), stderr: vec![], exit_code: 0, files: vec![] };
    let act = EngineOutput { stdout: b"ok".to_vec(), stderr: vec![], exit_code: 0, files: BTreeMap::new() };
    assert!(compare_process(&exp, &act).is_empty());
    let mut bad = act.clone(); bad.exit_code = 1;
    assert_eq!(compare_process(&exp, &bad).len(), 1);
    let exp_e = RecordedOutput { stderr: b"error writing /work/out.png at 0.12s".to_vec(), ..exp };
    let act_e = EngineOutput { stderr: b"error writing /tmp/abc/out.png at 3.4s".to_vec(), ..act };
    assert!(compare_process(&exp_e, &act_e).is_empty());
    let unmasked = EngineOutput { stderr: b"error writing file".to_vec(), ..act };
    assert!(!compare_process(&exp_e, &unmasked).is_empty());
}

#[test]
fn extra_and_missing_files_diverge() {
    let exp = vec![RecordedFile { name: "out.png".into(), sha256: "x".into(), bytes_path: "out.png".into(), comparison: ComparisonMode::PixelsExact }];
    let mut actual = BTreeMap::new(); actual.insert("out.png".to_string(), vec![1]);
    assert!(compare_file_sets(&exp, &actual).is_empty());
    actual.insert("extra.png".to_string(), vec![2]);
    assert!(!compare_file_sets(&exp, &actual).is_empty());
    actual.remove("out.png");
    assert!(!compare_file_sets(&exp, &actual).is_empty());
}

#[test]
fn raster_exact_and_tolerance() {
    let a = raster_rgb_u8(&[10, 20, 30, 40, 50, 60]);
    let b = raster_rgb_u8(&[10, 20, 30, 40, 50, 61]);
    assert!(compare_rasters(&a, &a, &ComparisonMode::PixelsExact).is_empty());
    assert!(!compare_rasters(&a, &b, &ComparisonMode::PixelsExact).is_empty());
    assert!(compare_rasters(&a, &b, &ComparisonMode::PixelsTol { max_abs_diff: 1.0, allow_out_of_range: false }).is_empty());
    let wrong_shape = Raster { width: 1, height: 2, colorspace: Colorspace::RGB, storage: SampleStorage::U8(vec![0; 6]) };
    assert!(!compare_rasters(&a, &wrong_shape, &ComparisonMode::PixelsExact).is_empty());
}

#[test]
fn float_nan_inf_and_out_of_range() {
    let inf = f32::INFINITY;
    let a = Raster { width: 2, height: 1, colorspace: Colorspace::Gray, storage: SampleStorage::F32(vec![f32::NAN, 3.5]) };
    let same = a.clone();
    let diff = Raster { width: 2, height: 1, colorspace: Colorspace::Gray, storage: SampleStorage::F32(vec![1.0, 3.5]) };
    let out = Raster { width: 2, height: 1, colorspace: Colorspace::Gray, storage: SampleStorage::F32(vec![f32::NAN, -2.0]) };
    let tol = ComparisonMode::PixelsTol { max_abs_diff: 0.0, allow_out_of_range: true };
    assert!(compare_rasters(&a, &same, &tol).is_empty());
    assert!(!compare_rasters(&a, &diff, &tol).is_empty());
    assert!(compare_rasters(&a, &out, &tol).is_empty());           // out-of-range allowed, diff 0
    assert!(!compare_rasters(&a, &out, &ComparisonMode::PixelsTol { max_abs_diff: 0.0, allow_out_of_range: false }).is_empty());
    let a_inf = Raster { width: 1, height: 1, colorspace: Colorspace::Gray, storage: SampleStorage::F32(vec![inf]) };
    let neg_inf = Raster { width: 1, height: 1, colorspace: Colorspace::Gray, storage: SampleStorage::F32(vec![-inf]) };
    assert!(!compare_rasters(&a_inf, &neg_inf, &tol).is_empty());
    assert!(compare_rasters(&a_inf, &a_inf, &tol).is_empty());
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

Per Interfaces, plus: `Raster::clone` derived. `evaluate` checks the sha256 of every recorded file against its bytes file first; the recorded `recording.json` stores the relative `bytes_path`. `compare_metadata` reports missing, extra (unless in `ignore_keys`), and differing values. `compare_structured` parses both JSON docs, removes `ignore_keys` recursively at top level, compares `serde_json::Value` equality, reports sorted key paths of differences.

- [ ] **Step 4: Run tests**

Run: `cargo test -p magick-harness --test compare`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add harness/src/compare.rs harness/tests/compare.rs
git commit -m "feat: raster comparators incl. HDRI float semantics, file-set and fixture-hash checks"
```

### Task 8: compare / report CLI, regression fixtures, harness self-tests (positive & negative)

**Files:**
- Create: `harness/src/report.rs`, `harness/src/bin/` none (CLI in main.rs)
- Modify: `harness/src/main.rs`, `harness/src/compare.rs` (export `compare_process` path-mask rule)
- Create: `harness/tests/fixtures.rs`, `harness/tests/harness_selftest.rs`
- Create: `suites/_fixtures/README.md`

**Interfaces:**
- Produces: `mrs-harness compare --suite <name> --candidate <binary> [--config q8|q16|q16-hdri] [--filter substr] [--report out.json] [--update-coverage]` → exit **0** all `Pass`, **1** any `Divergence`/`ErrorHarness`, **2** all `Unsupported`;
  `pub struct FixtureRecord { pub case_id: String, pub kind: String, pub reference: String, pub actual_summary: String, pub status: FixtureStatus, pub rationale: Option<String> }`, `pub enum FixtureStatus { Open, Fixed, Wontfix }`, `pub fn write_fixture(suite_dir: &Path, fixture: &FixtureRecord) -> io::Result<()>` (dedupes by `case_id`, sorted by `case_id`);
  `pub struct CaseReport { pub id: String, pub verdict: Verdict }`, `pub struct SuiteReport { pub suite: String, pub config: String, pub cases: Vec<CaseReport>, pub passed: usize, pub divergences: usize, pub unsupported: usize, pub errors: usize }` serialised to `--report` JSON;
  `pub fn run_suite(suite_dir: &Path, config: Config, candidate: &Path, limits: &Limits, filter: Option<&str>) -> SuiteReport`;
  `pub fn results_for_coverage(report: &SuiteReport, recordings_sha_ok: bool) -> Vec<VerifiedResult>`.
- Path-mask rule (compare_process): tokens matching `(?:/work|/tmp/[A-Za-z0-9._-]+)/([^\s:'"]+)` are replaced by `<work>/<basename>`; version lines `^Version: ImageMagick .*$` and `\d+\.\d+s` masked; nothing else.

- [ ] **Step 1: Write failing tests** in `harness/tests/fixtures.rs`

```rust
use magick_harness::report::*;

#[test]
fn fixture_appends_sorts_and_dedupes() {
    let dir = tempfile::tempdir().unwrap();
    let f = FixtureRecord { case_id: "b".into(), kind: "divergence".into(), reference: "x".into(),
        actual_summary: "y".into(), status: FixtureStatus::Open, rationale: None };
    write_fixture(dir.path(), &f).unwrap();
    let f2 = FixtureRecord { case_id: "a".into(), ..f.clone() };
    write_fixture(dir.path(), &f2).unwrap();
    write_fixture(dir.path(), &f).unwrap(); // duplicate ignored
    let text = std::fs::read_to_string(dir.path().join("fixtures.json")).unwrap();
    assert_eq!(text.matches("\"case_id\": \"b\"").count(), 1);
    assert!(text.find("\"a\"").unwrap() < text.find("\"b\"").unwrap());
}
```

- [ ] **Step 2: Write failing self-tests** in `harness/tests/harness_selftest.rs`

Builds tiny fake candidate binaries (shell scripts in a `TempDir`, `chmod 755`) and a temp suite whose recorded files come from a fake reference recording made with `record_case` over a scripted engine (`ScriptedEngine` returning fixed bytes). Cases:

```rust
// Each scenario calls run_suite on the same temp suite with a different candidate script and asserts the exact verdict:
// identical        -> all Pass, exit classification 0
// different bytes  -> Divergence (pixels or binary), fixtures.json gains an Open entry
// missing output   -> Divergence mentioning "missing output"
// extra output     -> Divergence mentioning "unexpected output"
// crash (exit 101) -> Divergence on exit code
// timeout          -> ErrorHarness containing "harness-limit: timeout" (Limits { timeout: 1s, ..Default::default() })
// huge output      -> ErrorHarness containing "harness-limit: output-size" (Limits { max_file_bytes: 16, .. })
// tampered fixture -> ErrorHarness containing "fixture hash mismatch"
#[test]
fn harness_selftest_scenarios() {
    use magick_harness::{case::*, compare::Verdict, engine::*, report::*};
    // helper: write_script(dir, name, body) -> PathBuf; make_suite(dir, outputs) -> suite dir recorded with a fixed engine
    // (implementation lives in this test file; see Step 3)
    let d = tempfile::tempdir().unwrap();
    let suite = make_suite(d.path(), &[("out.ppm", b"P2\n1 1\n255\n7\n")]);
    let limits = Limits { timeout: std::time::Duration::from_secs(5), ..Limits::default() };
    let ok = write_script(d.path(), "ok.sh", "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n7\\n' > out.ppm\nexit 0\n");
    let r = run_suite(&suite, Config::Q16, &ok, &limits, None);
    assert!(matches!(r.cases[0].verdict, Verdict::Pass));
    let bad = write_script(d.path(), "bad.sh", "#!/bin/sh\nprintf 'P2\\n1 1\\n255\\n8\\n' > out.ppm\nexit 0\n");
    let r = run_suite(&suite, Config::Q16, &bad, &limits, None);
    assert!(matches!(r.cases[0].verdict, Verdict::Divergence(_)));
    // ... remaining scenarios per the list above, each asserting its own verdict text
}
```

(Complete the test body for all eight scenarios; each scenario must be an `assert!` on the verdict variant and a substring of its detail.)

- [ ] **Step 3: Implement `report.rs` and CLI**

`compare`: resolves suite path, loads `suite.json` + `recorded/<case-id>/recording.json` (missing recording → `Unsupported("not recorded")`), runs `CandidateEngine` per case with `Limits::default()`, calls `evaluate`, writes report JSON and a human summary; on `Divergence` writes `FixtureRecord` (`Open`) into `suites/<suite>/fixtures.json`; classifies `Err` containing `limit_marker(...)` as `ErrorHarness`. `--update-coverage` applies `update_from_results` + validates and writes `inventory/coverage.json` (via `coverage_gen` logic). `report --json <file>` prints counts. Exit codes per Interfaces.

- [ ] **Step 4: Run tests**

Run: `cargo test -p magick-harness --test fixtures --test harness_selftest`
Expected: PASS (all eight scenarios).

- [ ] **Step 5: Commit**

```bash
git add harness/src harness/tests/fixtures.rs harness/tests/harness_selftest.rs suites/_fixtures
git commit -m "feat: compare/report CLI, regression fixtures and harness self-tests (positive/negative)"
```

### Task 9: Initial suites recorded under Q8, Q16 and Q16-HDRI

**Files:**
- Create: `suites/png-basic/suite.json`, `suites/jpeg-basic/suite.json`, `suites/gif-basic/suite.json`, `suites/identify/suite.json`, `suites/errors/suite.json`
- Create: `.github/workflows/record-suites.yml` (manual, runs in Actions when Docker is unavailable in the CT)
- Generate: `suites/*/recorded/...`
- Modify: `inventory/coverage.json` (via `compare --update-coverage` only if all variants pass; otherwise stays `not_implemented`)

**Interfaces:**
- Consumes: `Case`/`Suite` JSON from Task 6, corpus ids from Task 5, `mrs-harness record` from Task 6.

- [ ] **Step 1: Author suites with cases for each config**

Every suite lists, for each logical case, three entries `…@q8`, `…@q16`, `…@q16-hdri` (same inputs/operations, `config` differing):
- `png-basic`: decode→ppm, decode→resize 50%→png, grayscale→png, rgba→png, palette→png (inputs `png-rgba@<cfg>`, `png-gray@<cfg>`, `png-palette@<cfg>`).
- `jpeg-basic`: jpeg→ppm, jpeg→resize 64x64→png, progressive→png.
- `gif-basic`: gif→ppm, animated gif→3 frames `out-0.png`/`out-1.png`/`out-2.png` from `gif-3frame@<cfg>` (`operations: ["out-%d.png"]`, `outputs: ["out-*.png"]`).
- `identify`: `identify -format "%m %wx%h %[colorspace] %z" in.png` (process/stdout fixture).
- `errors`: missing input, unknown option `-bogus`, truncated PNG from `corpus/errors/truncated@<cfg>`, expected_exit 1 for each.

For q16-hdri raster outputs, the recording stores `ComparisonMode::PixelsTol { max_abs_diff: 0.0, allow_out_of_range: true }` by default (config-dependent default in `record`; there is no per-case `comparison` override field in `suite.json`), while q8/q16 raster outputs default to `PixelsExact`.

- [ ] **Step 2: Record all suites for all three configs**

Run: `for s in png-basic jpeg-basic gif-basic identify errors; do for c in q8 q16 q16-hdri; do cargo run -p magick-harness -- record --suite suites/$s --config $c; done; done`
(or trigger `record-suites.yml` on Actions if Docker is unavailable locally; artifacts are committed to the repo by a follow-up PR).
Expected: `suites/<s>/recorded/<case-id>/` has `recording.json`, `stdout`, `stderr`, outputs; fixture caps respected; `recording.json` provenance shows the digest pinned in `docker/pin/digests.txt`.

- [ ] **Step 3: Validate and prove offline replay**

Run: `cargo run -p magick-harness -- validate --suites suites`; then for one suite assert the expected exit code explicitly:

```bash
set +e
cargo run -p magick-harness -- compare --suite identify --config q16 --candidate "$(command -v false)" --report /tmp/mrs-report.json
code=$?
set -e
[ "$code" -eq 1 ] || { echo "expected exit 1, got $code"; exit 1; }
python3 -c 'import json,sys; r=json.load(open("/tmp/mrs-report.json")); assert r["divergences"]>0 and r["errors"]==0, r'
```

Expected: validate counts all cases; compare runs **without docker or network**, exits 1, report shows divergences only (no harness errors).

- [ ] **Step 4: Commit**

```bash
git add suites .github/workflows/record-suites.yml inventory/coverage.json
git commit -m "test: recorded differential suites for png/jpeg/gif/identify/errors in q8, q16 and q16-hdri"
```

### Task 10: Fuzzing and benchmark infrastructure from Phase 1

**Files:**
- Create: `fuzz/Cargo.toml`, `fuzz/fuzz_targets/{inventory_ast.rs,ppm_decode.rs,suite_json.rs,compare_rasters.rs}`
- Create: `harness/benches/compare_bench.rs`, `harness/benches/hash_bench.rs`
- Create: `harness/tests/bench_smoke.rs`
- Create: `.github/workflows/fuzz-bench.yml`
- Create: `bench/README.md`

**Interfaces:**
- Consumes: `magick_harness::inventory::parse_clang_ast`, `raster::decode_to_raster`, `suite::load_suite`, `compare::compare_rasters`.
- Produces: fuzz targets that must never panic/timeout on arbitrary bytes (`#![no_main]`, `Arbitrary`-free raw `&[u8]` entry points); criterion benchmarks `compare_rasters_exact_u8`, `compare_rasters_tol_f32`, `sha256_file_64k`; `cargo bench` compiles and runs.

- [ ] **Step 1: Add fuzz targets**

`fuzz/Cargo.toml` depends on `libfuzzer-sys = "=0.4.9"` and `magick-harness` (path), `cargo-fuzz` pinned via `cargo install cargo-fuzz --version =0.13.1`. Each target calls the parser/decoder/comparator and discards the result; no unwraps outside `libfuzzer` harness. `ppm_decode` target asserts only no panic; `compare_rasters` target builds two `Raster`s from split fuzz bytes via a helper `Raster::from_fuzz_bytes(&[u8])` (add in `raster.rs`: chunks of 4 bytes → f32, 1 byte → u8, 2 bytes → u16; length selects storage; returns `Raster`).

- [ ] **Step 2: Add criterion benchmarks and smoke test**

`harness/benches/compare_bench.rs`: `criterion_group!` with `compare_rasters_exact_u8` (1920×1080 RGB vs perturbed) and `compare_rasters_tol_f32` (1920×1080 Gray F32 with NaNs/Infs). `hash_bench.rs`: `sha256_file_64k`. `harness/Cargo.toml` `[dev-dependencies] criterion = "=0.5.1"`, `fuzz` excluded from workspace `exclude = ["fuzz"]`. `bench_smoke.rs`: runs the pure functions once on 64×64 to assert they terminate and return expected verdicts (cheap CI check that bench code compiles and works without requiring `cargo bench`).

- [ ] **Step 3: CI workflow**

`.github/workflows/fuzz-bench.yml` (on push/PR for `harness/src/**`, `fuzz/**`): job `fuzz-smoke`: nightly toolchain, `cargo install cargo-fuzz --version =0.13.1`, for each target `cargo fuzz run <target> -- -max_total_time=60 -timeout=5`; job `bench`: `cargo bench --bench compare_bench -- --warm-up-time 1 --measurement-time 2` and upload `target/criterion` artifact; job `bench-compile`: `cargo bench --no-run`.

- [ ] **Step 4: Verify locally**

Run: `cargo bench --no-run && cargo test -p magick-harness --test bench_smoke && (cd fuzz && cargo fuzz run ppm_decode -- -max_total_time=20 -timeout=5)` (if cargo-fuzz/nightly installed; else the Actions job is the verification and its run URL is recorded in the task report).
Expected: benches compile; smoke test PASS; fuzz target runs 20 s without crash.

- [ ] **Step 5: Commit**

```bash
git add fuzz harness/benches harness/tests/bench_smoke.rs harness/Cargo.toml harness/src/raster.rs .github/workflows/fuzz-bench.yml bench
git commit -m "test: fuzzing targets and criterion benchmarks for harness parsers and comparators"
```

### Task 11: Documentation, licence policy, CI with explicit exit-code assertions

**Files:**
- Create: `CONTRIBUTING.md`, `docs/license-policy.md`, `docs/compatibility-criteria.md`
- Modify: `README.md`, `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: coverage CLI (`mrs-harness validate`, `compare --update-coverage`), `inventory/coverage.json`.

- [ ] **Step 1: Write docs**

`docs/license-policy.md`: allowed licences (MIT, Apache-2.0, BSD-2/3, ISC, Zlib, MPL-2.0); forbidden in product crates (GPL, AGPL, LGPL, unlicensed); `cargo deny`-style audit step (`cargo install cargo-deny --version =0.18.3` + `deny.toml` with allow-list); rule that ported code keeps upstream copyright and is listed in `NOTICE`. `CONTRIBUTING.md`: regenerate inventory/corpus/suites, add a case, fixture status meanings, `MIT OR Apache-2.0` sign-off. `docs/compatibility-criteria.md`: mirror spec §5.4 verbatim as the checkable definition, including "Pass verdicts for all variants across q8/q16/q16-hdri".

- [ ] **Step 2: Update README**

Inventory counts (formats/commands), coverage totals (`diff-validé 0` at Phase 1 end), suite list with configs, statement that nothing is claimed compatible yet, independence statement, links to spec/plan.

- [ ] **Step 3: CI without error masking**

`ci.yml` `check` job: `cargo test --workspace`, fmt, clippy, `cargo deny check licenses` (with `deny.toml`), and a `replay` step asserting exit codes explicitly:

```bash
set +e
cargo run -p magick-harness -- compare --suite identify --config q16 --candidate "$(command -v false)" --report replay.json
code=$?
set -e
[ "$code" -eq 1 ] || { echo "expected exit 1 from compare, got $code"; exit 1; }
python3 -c 'import json; r=json.load(open("replay.json")); assert r["divergences"]>0 and r["errors"]==0'
cargo run -p magick-harness -- validate --suites suites
```

No `|| true` on any harness call. A `docker` job on `workflow_dispatch` runs `build.sh verify` against the pinned digests.

- [ ] **Step 4: Verify everything end-to-end**

Run: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo run -p magick-harness -- validate --suites suites`
Expected: all green; validate reports the recorded case count.

- [ ] **Step 5: Commit**

```bash
git add CONTRIBUTING.md docs README.md .github/workflows/ci.yml deny.toml
git commit -m "docs: phase 1 docs, licence policy and CI with explicit harness exit-code assertions"
```
