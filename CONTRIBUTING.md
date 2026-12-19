# Contributing to magick-rs

magick-rs is an independent, clean-room Rust rewrite of ImageMagick 7. The
pinned ImageMagick **7.1.2-38** reference (Q8, Q16, Q16-HDRI) is used only
out-of-process as a differential test oracle; it is never linked or vendored
into the product.

Read [`docs/compatibility-criteria.md`](docs/compatibility-criteria.md) and
[`docs/license-policy.md`](docs/license-policy.md) before contributing.

## Golden rule: no compatibility claim without differential validation

No feature is declared compatible (`diff-validé` in `inventory/coverage.json`,
or "supported"/"compatible" in README/docs/messages) without differential
validation against the pinned reference with `Pass` verdicts for every
documented variant across **all three configurations Q8, Q16 and Q16-HDRI**.

- `inventory/coverage.json` is generated, never hand-edited.
- Fixtures for the `diff-validé` matrix must be hash-verified and cover
  q8/q16/q16-hdri; a `Pass` without those fixtures does not qualify.
- Known divergences must be listed in `fixtures.json` with an explicit status.

## Prerequisites

- Rust **1.100.1** (pinned in `rust-toolchain.toml`).
- Docker with GHCR login for any `record`, corpus regeneration or inventory
  extraction. The reference images are published to
  `ghcr.io/hermespromox/magick-rs-ref` by digest (see
  `docker/pin/digests.txt`); the package is currently private, so:

  ```sh
  echo "$GHCR_TOKEN" | docker login ghcr.io -u <user> --password-stdin
  ```

  A token with `packages:read` is sufficient to pull. The package is planned to
  become public later.
- `python3` (used by CI assertions and helper checks).

Local checks that do **not** need Docker, the network or any reference image:
`cargo test --workspace`, `cargo fmt --check`, `cargo clippy --workspace
--all-targets -- -D warnings`, `cargo deny check licenses`, and
`cargo run --locked -p magick-harness -- validate --suites suites`.

## Regenerating generated artefacts

### Inventory (`inventory/*.json`)

The inventory is generated from the pinned Q16 reference image (raw outputs go
to the git-ignored `inventory/raw/`):

```sh
bash harness/scripts/run_inventory.sh q16
bash harness/scripts/gen_coverage.sh
cargo test -p magick-harness --test inventory --test coverage
```

`run_inventory.sh` pulls the digest-pinned image, extracts help/formats/symbols
and Clang AST layouts, then emits `commands.json`, `options.json`,
`formats.json`, `symbols.json`, `structs.json`, `enums.json`.
`gen_coverage.sh` rebuilds `inventory/coverage.json` from formats + commands,
all entries `not_implemented`. Both outputs carry provenance (reference
version, commit SHA, configs, regeneration command).

### Corpus (`corpus/`)

Deterministic synthetic corpus (74 entries) and error cases:

```sh
bash harness/scripts/gen_corpus.sh
cargo test -p magick-harness --test corpus
```

Requires Docker + GHCR login (it runs the pinned q8/q16/q16-hdri images to
derive fixture images). Re-running with unchanged recipes must produce
byte-identical files and `corpus/manifest.json`.

### Recorded suites (`suites/*/recorded/`)

Record the reference for every suite under the three configurations, then
validate:

```sh
for s in png-basic jpeg-basic gif-basic identify errors; do
  for c in q8 q16 q16-hdri; do
    cargo run --locked -p magick-harness -- record \
      --suite "suites/$s" --config "$c" --engine ref
  done
done
cargo run --locked -p magick-harness -- validate --suites suites
```

`record` requires Docker + GHCR login (pull the digest-pinned reference image).
`compare` and `validate` are offline and require neither Docker nor network.

## Adding a suite case

A suite lives in `suites/<name>/suite.json`. Every case is
`(inputs, operations, config) -> expected outputs/streams/exit code`.

1. Add one case per configuration — **q8, q16 and q16-hdri** — for the same
   logical scenario. Do not add only one config. Default comparison config is
   `q16`.
2. Reuse existing corpus fixtures whenever possible: `inputs` references corpus
   manifest ids such as `png-rgb@q16`, `png-rgba@q8`, `errors/truncated@q16`
   (do not duplicate image files in `suites/`). If a genuinely new fixture is
   needed, add it through the corpus generator (`harness/scripts/gen_corpus.sh`)
   with provenance and a permissive/CC0 licence.
3. Fill the case fields:

   ```json
   {
     "id": "png-rgb-to-ppm@q16",
     "suite": "png-basic",
     "config": "q16",
     "inputs": ["png-rgb@q16"],
     "operations": [],
     "outputs": ["out.ppm"],
     "expected_exit": 0
   }
   ```

   - `id` must be unique and conventionally ends with `@<config>`.
   - `command` (optional, e.g. `"identify"`) selects an ImageMagick
     subcommand; argument order becomes `magick <command> <operations>
     <inputs> <outputs>`.
   - `outputs: []` is valid for stream/exit-code cases (`identify`) and for
     error cases (`expected_exit` non-zero).
4. Map the case to the coverage matrix with the optional `feature` and
   `variant` fields:
   - `feature` names the inventory feature (e.g. `"PNG*"` for a format, or a
     command such as `"-identify"`); `variant` names the documented variant
     (`decode`/`encode` for formats, `invoke` for commands).
   - Both may be declared at suite level as defaults and overridden per case
     (case value wins). When absent, `compare --update-coverage` skips the case
     and emits a warning. See `suites/README.md`.
5. Record each config (`record --suite suites/<name> --config <q8|q16|q16-hdri>
   --engine ref`), then `validate --suites suites`.
6. Run the candidate and inspect divergences:
   `cargo run --locked -p magick-harness -- compare --suite <name> --config
   q16 --candidate <path-to-binary> --report report.json [--update-coverage]`.
   `compare` exits 0 (all Pass), 1 (Divergence/ErrorHarness) or 2 (Unsupported
   with no real failure). Divergences append `open` fixtures to
   `suites/<name>/fixtures.json`.
7. Only update `inventory/coverage.json` through `--update-coverage`; do not
   edit it by hand.

Committed fixture caps: 5 MB per file, 50 MB per suite.

## Fixture status meanings

`suites/<name>/fixtures.json` is a sorted, deduplicated array of
`FixtureRecord` entries (see `suites/_fixtures/README.md`):

- `open` — known divergence between candidate and recorded reference, still to
  be fixed; newly appended entries start as `open`.
- `fixed` — the divergence was fixed. The entry stays in the suite forever so
  a later regression re-activates the failure (`compare` exits 1 again).
- `wontfix` (spec: `wontfix-with-rationale`) — accepted behaviour outside the
  phase scope; **requires** a written `rationale` field referencing the phase
  spec decision. Never use it to mask a real divergence.

## Licences, copyright and sign-off

- All contributions are licensed under **MIT OR Apache-2.0**.
- Sign off every commit under the Developer Certificate of Origin (DCO 1.1)
  with a `Signed-off-by:` trailer, certifying you have the right to submit the
  work under `MIT OR Apache-2.0`:

  ```text
  Signed-off-by: Jane Doe <jane@example.com>
  ```

  Use `git commit -s` to add it automatically. You may also add
  `SPDX-License-Identifier: MIT OR Apache-2.0` to new source files.
- New dependencies must use the allowed permissive licences
  (`docs/license-policy.md`); run `cargo deny check licenses` before pushing.
  GPL/AGPL/LGPL and unlicensed crates are forbidden.
- Any code ported from ImageMagick or another project keeps the upstream
  copyright and licence notice in the file and is listed in `NOTICE`.
- Never add ImageMagick source, headers or binaries to the workspace, and never
  link the harness to ImageMagick.

## Local checks before opening a pull request

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check licenses
cargo run --locked -p magick-harness -- validate --suites suites
```

CI also replays the harness with explicit expected exit codes (no `|| true` on
any harness call) and checks the pinned reference digests on
`workflow_dispatch`.
