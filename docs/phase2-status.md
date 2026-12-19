# Phase 2 status — core and vertical slice

**Date:** 2026-12-19

Reference pin: **ImageMagick 7.1.2-38**, commit
`66f4398441a0cdc08324962a98b0c472f7df0cee`, recorded under `q8`, `q16` and
`q16-hdri` (digests in `docker/pin/digests.txt`).

## Candidate semantics

- **Single candidate binary `magick-rs`, Q16 semantics only** (ruling A).
  There are no separate Q8 or Q16-HDRI candidate binaries; they are deferred.
- The blocking gate compares the single candidate against the pinned reference
  at `q16` on `png-basic`, `jpeg-basic`, `identify` and `errors`.
- The extended gate verifies `png-basic` (non-resize cases on `q8`, full suite
  on `q16-hdri`), `identify` and `errors` on `q8`/`q16-hdri`. It is
  non-blocking in CI.
- No new differential fixtures were fabricated. Task 16 (additional cases:
  `-colorspace`, JPEG encode/`-quality`, `-depth`, `-strip`) remains pending
  real recording; see `docs/phase2-new-cases.md`. `suites/` is unchanged:
  5 suites / 45 cases.

## Gate results

Blocking gate (`q16`, all Pass, 0 divergence / 0 unsupported / 0 error):

| Suite | Cases | Result | Feature (variant) |
|---|---|---|---|
| `png-basic` | 5 / 5 | Pass | `PNG*` (decode) |
| `jpeg-basic` | 3 / 3 | Pass | `JPEG*` (decode) |
| `identify` | 1 / 1 | Pass | `-identify` (invoke) |
| `errors` | 4 / 4 | Pass | error cases (`expected_exit` 1, no feature) |

Extended gate (non-blocking, verified locally):

| Suite | `q8` | `q16-hdri` | Note |
|---|---|---|---|
| `png-basic` | 4 / 4 non-resize cases | 5 / 5 | `png-rgba-resize50@q8` diverges by up to 1 |
| `jpeg-basic` | not run | not run | documented `q16` only |
| `identify` | 1 / 1 | 1 / 1 | `identify-png-rgb@<config>` |
| `errors` | 4 / 4 | 4 / 4 | no coverage feature |

Documented intermediate-quantization limits (ruling A, spec §8.2):

- `png-rgba-resize50@q8`: IM Q8 rounds resize intermediates on the u8 quantum
  grid while the single Q16 candidate rounds on the u16 grid, causing a
  difference of at most 1 (41 channels at ±1). The extended `q8` gate therefore
  runs the four non-resize PNG cases; `q16` covers the resize case with 0
  difference and `q16-hdri` runs all 5 cases.
- `jpeg-basic`: `jpeg-420-resize64` differs by up to 1 outside `q16` (q8 vs
  q16: 1933 bytes at ±1; q16 vs q16-hdri: 11 bytes at ±1), so `jpeg-basic` is
  documented as `q16` only and is never run on `q8`/`q16-hdri`.

All `q16` resize results are exact: 0 differing samples on
`png-rgba-resize50@q16` (9×7 RGBA) and `jpeg-420-resize64@q16` (64×49 RGB).

## Coverage (ruling E)

`inventory/coverage.json` was updated only through the existing generators
(`coverage-gen apply`), from real full-suite, divergence-free compare reports
with hash-checked recordings. Harness coverage rules (`coverage.rs`,
`ALL_CONFIGS`, `validate_coverage`, `update_from_results`) were not modified.

| Status | Entries |
|---|---|
| `not_implemented` | 526 |
| `partial` | 2 |
| `diff_validated` | **1** |

Definitions and promoted entries:

- `diff_validated` (1): **`-identify`** — Pass on all three pinned configs,
  `q8` (`identify-png-rgb@q8`), `q16` (`identify-png-rgb@q16`) and `q16-hdri`
  (`identify-png-rgb@q16-hdri`).
- `partial` (2): **`PNG*`** (5 `q16` fixtures) and **`JPEG*`** (3 `q16`
  fixtures) — **Q16 decode only**; the `encode` variant is not recorded and
  `q8`/`q16-hdri` are not claimed. `partial` means implementation present for
  a subset of variants/configs, not diff-validated compatibility.
- `not_implemented` (526): everything else, including `GIF*`; `errors` cases
  have no feature mapping and are excluded from coverage.

The test `harness/tests/coverage.rs::committed_coverage_matches_inventory_and_phase2_ruling`
asserts this exact state explicitly (the Phase 1 all-`not_implemented` test was
adapted, not bypassed).

## Known limitations and deferred work

See spec §11 for the full list. Summary:

- Single Q16 candidate only; separate Q8/Q16-HDRI binaries are deferred.
- No streaming/large-image paths (`TiledCache`, disk spill, `mmap`) yet;
  metadata extraction (ICC/EXIF/XMP/IPTC/COM) and metadata differential
  comparison deferred to the Phase 2 P2 sub-lot.
- Palette handling expands to `DirectClass`; `-resize` on palette without alpha
  during reduction chooses Lanczos instead of IM's Mitchell (deferred P2, not
  exercised by the gate).
- Known out-of-gate divergence: a truncated baseline JPEG is accepted by IM
  (`exit 0` + warnings) while the product is strict (`exit 1`); do not add a
  baseline-truncated fixture expecting `exit 0`.
- Deferred beyond Phase 2: Lab/XYZ/HSB/YCbCr/CMY/scRGB and ICC/LCMS colour
  management, structured EXIF/IPTC/XMP, meta channels/active masks, animated
  GIF/APNG, TIFF, WebP, other formats, `magick-abi` (Phase 3), SIMD/threads.
- Task 16 new differential cases await real recording against the private
  reference package; no fixtures were fabricated and the corpus/suites counts
  are unchanged (5 suites / 45 cases).

## Licence note — libjpeg-turbo 3.1.0

JPEG decode and encode use `turbojpeg = "=1.6.0"` / `turbojpeg-sys = "=1.2.0"`,
which build and statically link **libjpeg-turbo 3.1.0** (same version as the
reference pin). The embedded C code is under IJG / Modified BSD-3-Clause /
Zlib terms; attribution is recorded in `NOTICE` and `docs/license-policy.md`,
and the upstream `LICENSE.md` and `README.ijg` are preserved verbatim in
`docs/licenses/libjpeg-turbo/`.

## Reproducing

From the repository root (offline, no Docker, no network; toolchain pinned to
Rust 1.100.1):

```sh
bash harness/scripts/phase2_gate.sh
# png-basic 5, jpeg-basic 3, identify 1, errors 4 at q16; exit 0
# "validated 5 suite(s), 45 case(s)"

bash harness/scripts/phase2_gate.sh --extended
# png-basic 5 on q16-hdri and 4 non-resize cases on q8; identify 1 and errors 4
# on q8/q16-hdri; jpeg-basic not run outside q16; exit 0

bash harness/scripts/phase2_coverage.sh
# builds release magick-rs, runs full-suite compares for png-basic@q16,
# jpeg-basic@q16, identify@q8/q16/q16-hdri, combines the verified Pass results
# and runs `coverage-gen apply`; expected:
#   coverage: 529 entries, 2 partial, 1 diff_validated

cargo test -p magick-harness --test coverage
```

Any divergence or non-Pass verdict aborts these scripts; uncommitted
`fixtures.json` files are cleaned up on exit.
