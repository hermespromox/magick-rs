# magick-rs

An **independent**, clean-room Rust rewrite of ImageMagick 7, targeting full
replacement: CLI, coders, operations, and MagickCore/MagickWand ABI.

> **Not affiliated with, endorsed by, or derived from the ImageMagick project.**
> ImageMagick is a trademark of ImageMagick Studio LLC. ImageMagick itself is
> used here **only as a test reference**, isolated in containers, never linked
> or vendored into the product. See `NOTICE` and `reference/`.

## Status

Phase 1 — compatibility reference and differential test harness. No product
engine code exists yet. See
[`docs/superpowers/specs/2026-12-19-phase1-reference-design.md`](docs/superpowers/specs/2026-12-19-phase1-reference-design.md).

## Plan

1. Reference definition + differential harness (Q8 / Q16 / Q16-HDRI)
2. Core + vertical slice: PNG/JPEG decode → internal image → operation → encode → diff vs reference
3. ABI prototype (MagickCore / MagickWand)
4. Coders and operations, in parallel
5. CLI and delegates
6. ABI completion
7. Distribution

Security, fuzzing and benchmarks are transversal from the first commit.
No feature is declared compatible without differential validation.

## License

Dual-licensed under MIT OR Apache-2.0. Third-party upstream licences and
copyright notices are preserved in `NOTICE` and `reference/`.
