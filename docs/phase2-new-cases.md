# Phase 2 new differential cases (Task 16)

**Status: pending real recording — no fixture fabricated.**

This document defines the Phase 2 extra differential cases (`-colorspace`,
JPEG encode, `-quality`, `-depth`, `-strip`, optional `-resize`) and the exact
procedure to record them from the pinned reference ImageMagick 7.1.2-38
containers. Nothing under `suites/` is added or modified by Task 16: until the
real recording runs, `mrs-harness validate --suites suites` must keep reporting
`validated 5 suite(s), 45 case(s)` and the corresponding inventory features stay
`not_implemented` (ruling D, spec §8.4 and §11).

## Prerequisites

- Docker available locally (or the GitHub Actions runner).
- Access to the **private** reference package
  `ghcr.io/hermespromox/magick-rs-ref` with `packages:read` (digests pinned in
  `docker/pin/digests.txt`):
  - `7.1.2-38-q8`  `sha256:8d43e1eac9a92f2d868dcfb34168cb0bba32a2cfc101fc6f742b7b33f8946590`
  - `7.1.2-38-q16` `sha256:2f6dbd1446c3f0dc6f9df945cc94620a072521ef3621516e2ef013ec2f990102`
  - `7.1.2-38-q16-hdri` `sha256:300e9d9a95883d90ceb7456b9a0b419739bdfbd401cfc06fa42cb466751c50f1`
- Authenticate:

  ```sh
  echo "$GHCR_TOKEN" | docker login ghcr.io -u <user> --password-stdin
  ```

- Corpus inputs referenced below already exist in `corpus/manifest.json` and on
  disk (`png-rgb@q8`, `png-rgb@q16`, `png-rgb@q16-hdri` and, for the optional
  resize case, `png-rgba@q8`, `png-rgba@q16`, `png-rgba@q16-hdri`). No new
  corpus entry is required. Note that `png-rgb@q8` is 8-bit while
  `png-rgb@q16`/`png-rgb@q16-hdri` are 16-bit, matching each configuration.

## Proposed `suites/phase2-extra/suite.json`

Complete, schema-valid definition (6 required logical cases + 1 optional
`resize-nontrivial` logical case, each in all three configurations = 21 cases;
drop the 3 `resize-nontrivial@*` entries to get 18 cases). `suite`, `config`,
`command`, `inputs`, `operations`, `outputs`, `expected_exit`, `feature` and
`variant` follow the harness `Suite`/`Case` serde schema
(`harness/src/suite.rs`, `harness/src/case.rs`). The suite-level `feature` /
`variant` are defaults; every case declares its mapping explicitly so that
`compare --update-coverage` emits a `VerifiedResult` for all of them.

```json
{
  "name": "phase2-extra",
  "feature": "-colorspace",
  "variant": "invoke",
  "cases": [
    {
      "id": "colorspace-gray-png@q8",
      "suite": "phase2-extra",
      "config": "q8",
      "inputs": ["png-rgb@q8"],
      "operations": ["-colorspace", "Gray"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-colorspace",
      "variant": "invoke"
    },
    {
      "id": "colorspace-gray-png@q16",
      "suite": "phase2-extra",
      "config": "q16",
      "inputs": ["png-rgb@q16"],
      "operations": ["-colorspace", "Gray"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-colorspace",
      "variant": "invoke"
    },
    {
      "id": "colorspace-gray-png@q16-hdri",
      "suite": "phase2-extra",
      "config": "q16-hdri",
      "inputs": ["png-rgb@q16-hdri"],
      "operations": ["-colorspace", "Gray"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-colorspace",
      "variant": "invoke"
    },
    {
      "id": "jpeg-encode-default@q8",
      "suite": "phase2-extra",
      "config": "q8",
      "inputs": ["png-rgb@q8"],
      "operations": [],
      "outputs": ["out.jpg"],
      "expected_exit": 0,
      "feature": "JPEG*",
      "variant": "encode"
    },
    {
      "id": "jpeg-encode-default@q16",
      "suite": "phase2-extra",
      "config": "q16",
      "inputs": ["png-rgb@q16"],
      "operations": [],
      "outputs": ["out.jpg"],
      "expected_exit": 0,
      "feature": "JPEG*",
      "variant": "encode"
    },
    {
      "id": "jpeg-encode-default@q16-hdri",
      "suite": "phase2-extra",
      "config": "q16-hdri",
      "inputs": ["png-rgb@q16-hdri"],
      "operations": [],
      "outputs": ["out.jpg"],
      "expected_exit": 0,
      "feature": "JPEG*",
      "variant": "encode"
    },
    {
      "id": "jpeg-encode-q80@q8",
      "suite": "phase2-extra",
      "config": "q8",
      "inputs": ["png-rgb@q8"],
      "operations": ["-quality", "80"],
      "outputs": ["out.jpg"],
      "expected_exit": 0,
      "feature": "-quality",
      "variant": "invoke"
    },
    {
      "id": "jpeg-encode-q80@q16",
      "suite": "phase2-extra",
      "config": "q16",
      "inputs": ["png-rgb@q16"],
      "operations": ["-quality", "80"],
      "outputs": ["out.jpg"],
      "expected_exit": 0,
      "feature": "-quality",
      "variant": "invoke"
    },
    {
      "id": "jpeg-encode-q80@q16-hdri",
      "suite": "phase2-extra",
      "config": "q16-hdri",
      "inputs": ["png-rgb@q16-hdri"],
      "operations": ["-quality", "80"],
      "outputs": ["out.jpg"],
      "expected_exit": 0,
      "feature": "-quality",
      "variant": "invoke"
    },
    {
      "id": "depth-8@q8",
      "suite": "phase2-extra",
      "config": "q8",
      "inputs": ["png-rgb@q8"],
      "operations": ["-depth", "8"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-depth",
      "variant": "invoke"
    },
    {
      "id": "depth-8@q16",
      "suite": "phase2-extra",
      "config": "q16",
      "inputs": ["png-rgb@q16"],
      "operations": ["-depth", "8"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-depth",
      "variant": "invoke"
    },
    {
      "id": "depth-8@q16-hdri",
      "suite": "phase2-extra",
      "config": "q16-hdri",
      "inputs": ["png-rgb@q16-hdri"],
      "operations": ["-depth", "8"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-depth",
      "variant": "invoke"
    },
    {
      "id": "depth-16@q8",
      "suite": "phase2-extra",
      "config": "q8",
      "inputs": ["png-rgb@q8"],
      "operations": ["-depth", "16"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-depth",
      "variant": "invoke"
    },
    {
      "id": "depth-16@q16",
      "suite": "phase2-extra",
      "config": "q16",
      "inputs": ["png-rgb@q16"],
      "operations": ["-depth", "16"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-depth",
      "variant": "invoke"
    },
    {
      "id": "depth-16@q16-hdri",
      "suite": "phase2-extra",
      "config": "q16-hdri",
      "inputs": ["png-rgb@q16-hdri"],
      "operations": ["-depth", "16"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-depth",
      "variant": "invoke"
    },
    {
      "id": "strip-metadata@q8",
      "suite": "phase2-extra",
      "config": "q8",
      "inputs": ["png-rgb@q8"],
      "operations": ["-strip"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-strip",
      "variant": "invoke"
    },
    {
      "id": "strip-metadata@q16",
      "suite": "phase2-extra",
      "config": "q16",
      "inputs": ["png-rgb@q16"],
      "operations": ["-strip"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-strip",
      "variant": "invoke"
    },
    {
      "id": "strip-metadata@q16-hdri",
      "suite": "phase2-extra",
      "config": "q16-hdri",
      "inputs": ["png-rgb@q16-hdri"],
      "operations": ["-strip"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-strip",
      "variant": "invoke"
    },
    {
      "id": "resize-nontrivial@q8",
      "suite": "phase2-extra",
      "config": "q8",
      "inputs": ["png-rgba@q8"],
      "operations": ["-resize", "33%"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-resize",
      "variant": "invoke"
    },
    {
      "id": "resize-nontrivial@q16",
      "suite": "phase2-extra",
      "config": "q16",
      "inputs": ["png-rgba@q16"],
      "operations": ["-resize", "33%"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-resize",
      "variant": "invoke"
    },
    {
      "id": "resize-nontrivial@q16-hdri",
      "suite": "phase2-extra",
      "config": "q16-hdri",
      "inputs": ["png-rgba@q16-hdri"],
      "operations": ["-resize", "33%"],
      "outputs": ["out.png"],
      "expected_exit": 0,
      "feature": "-resize",
      "variant": "invoke"
    }
  ]
}
```

### Case notes

- **`colorspace-gray-png`** — `-colorspace Gray` on RGB PNG. Output `out.png`;
  the recorded case is the authority for IM's default `PixelIntensityMethod`
  coefficients (open decision tracked in the plan appendix, not guessed).
  Optional PPM output variant can be added later as a separate case.
- **`jpeg-encode-default`** — PNG → JPEG with default quality, mapped to
  `JPEG*` / `encode` so the encode variant can eventually move beyond
  `not_implemented`/`partial`. Comparison is pixel-based (`pixels_exact` for
  q8/q16, `pixels_tol` for q16-hdri) per the recording-time default; JPEG
  encode parity relies on the same libjpeg-turbo 3.1.0 engine (ruling B).
- **`jpeg-encode-q80`** — `-quality 80` before the JPEG output, mapped to
  `-quality` / `invoke`. If a `JPEG*`/`encode` mapping is also wanted for this
  vector, it needs a separate case or suite (one feature per case); do not
  invent duplicate fixtures without recording them.
- **`depth-8` / `depth-16`** — `-depth 8` / `-depth 16` on the config-matched
  `png-rgb@cfg` input (8-bit for q8, 16-bit for q16 and q16-hdri).
- **`strip-metadata`** — `-strip`. Warning: `-strip` is **not observable** under
  the current pixel/process comparators (`ComparisonMode::Metadata` is
  unsupported, see spec §11 and plan appendix). The fixture is recorded for
  completeness and future metadata comparison, but cannot be meaningfully
  diff-validated until a metadata comparator exists; treat its Pass/coverage
  promotion with that limitation documented.
- **`resize-nontrivial`** (optional) — extra geometry/alpha vector
  (`png-rgba@cfg`, `-resize 33%`). If kept, re-run resize vectors under ruling F
  (0 sample diff, no tolerance).
- **Error cases**: only a truncated **progressive** JPEG with
  `expected_exit: 1` is compatible with IM. Never add a baseline-truncated JPEG
  expecting IM's `exit 0`: the product is strict (error, exit 1, no output) while
  IM accepts baseline truncation with warnings (spec §11, JPEG spike §5).
- All cases use `expected_exit: 0`; no output is fabricated. `record` writes
  only outputs produced by the pinned reference container.

## Recording procedure

### Local (Docker + GHCR login with `packages:read`)

First add the JSON above as `suites/phase2-extra/suite.json` in the follow-up
branch (Task 16 does not add it, so `validate` stays at 45 cases).

```sh
echo "$GHCR_TOKEN" | docker login ghcr.io -u <user> --password-stdin
for c in q8 q16 q16-hdri; do
  cargo run --locked -p magick-harness -- record \
    --suite suites/phase2-extra --config "$c" --engine ref
done
cargo run --locked -p magick-harness -- validate --suites suites
```

Or run the guarded wrapper (same commands, preflight checks for docker, pinned
digests, GHCR access and presence of `suite.json`):

```sh
./harness/scripts/phase2_record_extra.sh
```

Do not hand-edit recordings; commit the generated
`suites/phase2-extra/recorded/**` produced by `record` (and `fixtures.json`
only if a later `compare` legitimately records divergences).

### GitHub Actions

Extend `.github/workflows/record-suites.yml` (`workflow_dispatch`, already logs
into GHCR with `secrets.GITHUB_TOKEN` and `packages: read`) so the record loop
also covers `phase2-extra`:

```yaml
      - name: Record all suites under q8, q16 and q16-hdri
        run: |
          set -euo pipefail
          for s in png-basic jpeg-basic gif-basic identify errors phase2-extra; do
            for c in q8 q16 q16-hdri; do
              cargo run --locked -p magick-harness -- record \
                --suite "suites/$s" --config "$c" --engine ref
            done
          done
```

The workflow's existing validate step and artifact/commit steps then cover the
new suite automatically. The follow-up PR that lands the recordings must also
update the CI `validate` assertion in `.github/workflows/ci.yml` from
`validated 5 suite(s), 45 case(s)` to the real new count.

## Follow-up obligations when recording lands

1. Update the CI assertion in `.github/workflows/ci.yml` from
   `validated 5 suite(s), 45 case(s)` to the exact new count: 6 suites and
   `45 + 18 = 63` cases without the optional resize entries, or `45 + 21 = 66`
   with them.
2. Update `docs/phase2-status.md` and promote coverage only from real
   `--update-coverage` / `coverage-gen apply` runs on complete, divergence-free,
   hash-verified reports (ruling E; never edit `inventory/coverage.json` by
   hand). `JPEG*` has an `encode` variant once recorded, but promotion to
   `diff-validé` still requires the harness's full 3-config rules; do not
   bypass `coverage.rs`. Remember `-strip` observability is limited.
3. Re-run resize vectors under ruling F (0 diff) if `resize-nontrivial` is
   included.
4. Keep `record-suites.yml` free of new blocking CI dependencies; recording
   remains a manual `workflow_dispatch` operation.
