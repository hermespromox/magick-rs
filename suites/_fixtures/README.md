# Regression fixtures

Every `Divergence` reported by `mrs-harness compare` is recorded as a committed
regression fixture in the suite's `fixtures.json` (see `suites/README.md`).

`fixtures.json` is a JSON array of `FixtureRecord` entries, sorted by `case_id`
and deduplicated by `case_id`:

```json
[
  {
    "case_id": "png-rgba@q16",
    "kind": "divergence",
    "reference": "recorded reference exit 0 with 1 file(s)",
    "actual_summary": "out.png: pixel mismatch (exact): ...",
    "status": "open",
    "rationale": null
  }
]
```

## Status meanings

- `open` — known divergence between the candidate and the recorded reference
  that still has to be fixed. `compare` appends new entries with status `open`.
- `fixed` — the divergence was fixed. The entry stays in the suite forever so
  that a later regression re-activates the failure (`compare` exits 1 again).
- `wontfix` — accepted behaviour outside Phase 1 scope; requires a written
  `rationale` referencing the phase spec decision.

The `reference` field summarises the recorded reference run, `actual_summary`
carries the divergence detail produced by the comparator, and `rationale` is
required only for `wontfix`.

The directory keeps this README when the suites directory otherwise only
contains `.gitkeep`.
