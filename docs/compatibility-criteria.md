# Compatibility criteria (`diff-validé`)

This document is the checkable definition of the `diff-validé` status in
`inventory/coverage.json`. It mirrors §5.4 of the Phase 1 spec
([`docs/superpowers/specs/2026-12-19-phase1-reference-design.md`](superpowers/specs/2026-12-19-phase1-reference-design.md))
and the supporting guard-rails of §5.1 and §5.3.

## Definition

> Une fonctionnalité est `diff-validé` lorsque :
>
> - elle existe dans l'inventaire de référence ;
> - au moins un cas différentiel couvre chacune de ses variantes documentées
>   (options, formats, configs Q8/Q16/Q16-HDRI le cas échéant) ;
> - tous les cas passent ;
> - les divergences connues sont listées dans la fixture et ont un statut
>   explicite.

In English, a feature is `diff-validé` when:

- it exists in the reference inventory (`inventory/commands.json`,
  `inventory/formats.json`, …);
- at least one differential case covers **each of its documented variants**
  (options, formats, Q8/Q16/Q16-HDRI configurations as applicable);
- **Pass verdicts for all variants across q8/q16/q16-hdri**: every recorded
  fixture used to claim the status has verdict `Pass` for all three
  configurations, and the fixtures cover Q8, Q16 and Q16-HDRI;
- all cases pass;
- known divergences are listed in the regression fixture with an explicit
  status (`open`, `fixed`, or `wontfix` with a written `rationale`).

## Guard-rails (spec §5.1, §5.3)

- Each fixture's sha256 is verified before any comparison; a missing or extra
  output file is a divergence.
- Only a `Pass` verdict — with fixtures hash-verified and covering Q8, Q16 and
  Q16-HDRI for each variant — authorises `diff-validé` in the coverage matrix.
- A divergence fixture stays in the suite forever: `fixed` entries re-activate
  the failure on regression, and `wontfix` requires a written rationale
  referencing the phase spec decision.
- `inventory/coverage.json` is generated, never hand-edited.

## Never declare compatibility without differential validation

No feature may be declared compatible — in `README.md`, docs, commit messages or
`inventory/coverage.json` — without differential validation against the pinned
ImageMagick 7.1.2-38 reference in all three configurations (Q8, Q16, Q16-HDRI).

At the end of Phase 1 the harness and recordings exist, but the Rust engine does
not: **0** features are `diff-validé`, and all **529** coverage entries are
`not_implemented`. Nothing in this repository is claimed compatible at this
stage.
