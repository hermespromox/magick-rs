# Dependency and licence policy

magick-rs is dual-licensed under `MIT OR Apache-2.0` (see `LICENSE-MIT`,
`LICENSE-APACHE` and `NOTICE`). All dependencies of the workspace — product
crates (`crates/*`), the `harness` crate, dev-dependencies and benchmarks —
must be compatible with that distribution model.

## Allowed licences

The following permissive licences are allowed by `deny.toml` and `cargo deny`:

- `MIT`
- `Apache-2.0`
- `BSD-2-Clause`
- `BSD-3-Clause`
- `ISC`
- `Zlib`
- `MPL-2.0` (file-level copyleft; allowed as a dependency, changes to any
  modified MPL-covered files must remain under MPL-2.0)

### Phase 2 exception — `turbojpeg` / `turbojpeg-sys` (JPEG codec, ruling B)

ImageMagick's pinned reference is built against **libjpeg-turbo 3.1.0**
(`docker/ref/sources.lock`). The measured output of `image` / `zune-jpeg`
differs from that reference on JPEG fixtures, so Phase 2 decodes **and** encodes
JPEG through the `turbojpeg` binding (`turbojpeg = "=1.6.0"`,
`turbojpeg-sys = "=1.2.0"`), which statically embeds the libjpeg-turbo 3.1.0 C
sources.

- Rust binding crates: `turbojpeg` and `turbojpeg-sys` declare
  `Unlicense OR MIT`; the MIT branch is covered by the allow-list above. The
  crates are recorded as a documented exception in `deny.toml` (allowing
  `Unlicense` for these two crates only, for audit transparency).
- Embedded C code: libjpeg-turbo 3.1.0 is distributed under the **IJG
  (Independent JPEG Group) License** (libjpeg API and inherited code) and the
  **Modified BSD 3-Clause License** (TurboJPEG API and build system); its SIMD
  source files bear the **Zlib License**, subsumed by the IJG terms in the
  context of the libjpeg API library. All three are permissive licences; no
  copyleft obligation is attached to the combined work.
- **Verified embedded version:** `turbojpeg-sys 1.2.0` bundles libjpeg-turbo
  **3.1.0** (`libjpeg-turbo/CMakeLists.txt` → `set(VERSION 3.1.0)`), identical
  to the reference container pin in `docker/ref/sources.lock` (sha256
  `9564c72b…`). Re-verify this version whenever `turbojpeg-sys` is bumped.
- **Required attribution (will be added to `NOTICE` and `docs/licenses/libjpeg-turbo/` by Phase 2 Task 1 — not yet present in the current tree):**
  the exact sentence
  `This software is based in part on the work of the Independent JPEG Group.`,
  plus the full Modified BSD 3-Clause licence text (Copyright (C) 2009-2024
  D. R. Commander, Copyright (C) 2015 Viktor Szathmáry) and the IJG notice
  (`README.ijg`, Copyright (C) 1991-2020 Thomas G. Lane, Guido Vollbeding and
  contributors). Task 1 preserves `LICENSE.md` and `README.ijg` from the
  embedded libjpeg-turbo 3.1.0 source tree under `docs/licenses/libjpeg-turbo/`
  and adds a test asserting their presence and the NOTICE sentence.
- Scope: JPEG codec in `magick-coders` only. No other crate may depend on
  `turbojpeg`/`turbojpeg-sys`. `zune-jpeg`, `zune-image` and `image` are
  forbidden in product crates (`crates/*`); `image` remains a harness / corpus
  tool only.

## Forbidden licences

The following are forbidden in product crates (`crates/*`) and are rejected by
`cargo deny check licenses` for the whole workspace:

- `GPL-*` (GNU General Public License)
- `AGPL-*` (GNU Affero General Public License)
- `LGPL-*` (GNU Lesser General Public License)
- unlicensed crates (no licence field or license file) — `cargo-deny` denies
  them by default and they must not be added as an exception

Dev-dependencies and benchmarks are subject to the same allow-list: exceptions
may only be added for permissive licences and require a written justification
in this document. Never add a GPL/AGPL/LGPL exception.

Current exceptions in `deny.toml`:

- `unicode-ident` — `Unicode-3.0` (`(MIT OR Apache-2.0) AND Unicode-3.0`).
  This is a build-time proc-macro dependency (`proc-macro2`, pulled in by
  `clap_derive`/`serde_derive`, and by criterion's dependency graph), not a
  product runtime dependency. Unicode-3.0 is an OSI-approved permissive
  licence. The exception is scoped to this crate only.
- `turbojpeg` / `turbojpeg-sys` — `Unlicense OR MIT` (the MIT branch is already
  allowed; `Unlicense` is recorded as a documented exception for these two
  crates only). Their embedded libjpeg-turbo 3.1.0 C sources are permissive
  (IJG / Modified BSD-3-Clause / Zlib) and will be covered by the attribution
  in `NOTICE` added by Task 1; see "Phase 2 exception" above.

## Audit

The workspace is audited with **cargo-deny 0.18.3**, pinned in CI and installed
with:

```sh
cargo install cargo-deny --version =0.18.3
cargo deny check licenses
```

The policy is expressed in the root `deny.toml`:

- `[licenses]` contains the allow-list above (`version = 2`, confidence
  threshold `0.8`) and the documented permissive `exceptions`;
- `[sources]` only allows the crates.io registry;
- `[graph]` audits the workspace (excluding the standalone `fuzz/` crate, which
  is its own workspace and uses `libfuzzer-sys` under the same permissive
  policy).

The CI `check` job runs `cargo deny check licenses` for every push and pull
request. A new dependency that is not covered by the allow-list must be
approved by updating `docs/license-policy.md` and `deny.toml` in the same
change.

## Ported code and upstream notices

When code is ported or adapted from ImageMagick or any other project:

1. The original copyright notice and licence text are kept alongside the
   ported code (in the file header and, where applicable, a licence file);
2. The component is listed in `NOTICE` with its copyright holder, licence and
   origin;
3. The port remains isolated from the test reference: ImageMagick itself is
   used only as an out-of-process test reference in `docker/` and `reference/`,
   never linked into or vendored in product crates. No ImageMagick source,
   headers or binaries may enter the workspace.

The reference pin and its licence are recorded in `NOTICE` and
`reference/pin.toml`.
