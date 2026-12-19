#!/usr/bin/env bash
set -euo pipefail
# Usage: bash harness/scripts/phase2_coverage.sh
# Run from repo root. Applies Phase 2 ruling E (spec §8.3) to
# inventory/coverage.json using real, divergence-free compare reports from the
# single Q16 candidate binary.
#
# Harness coverage rules are NOT modified. `validate_coverage` only checks the
# results of the current invocation, so sequential `compare --update-coverage`
# runs cannot accumulate multiple promoted entries (a later run would fail
# validation because previously promoted entries lack Pass results in the new
# report). The sanctioned procedure therefore combines the real VerifiedResult
# objects from the full-suite compare reports below and applies them once with
# the existing `coverage-gen apply` tool.
#
# Promoted state: `-identify` diff_validated (q8/q16/q16-hdri), `PNG*` and
# `JPEG*` partial (q16 only; encode variant not recorded), all other 526 entries
# not_implemented. No fixture is fabricated: a Pass verdict from `compare`
# means the recorded sha256 was checked and no divergence occurred.

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

TMP="$(mktemp -d "${TMPDIR:-/tmp}/phase2-coverage.XXXXXX")"
FIXTURES_BACKUP="$TMP/fixtures-backup"
mkdir -p "$FIXTURES_BACKUP"

# Back up committed fixtures so the script can always leave `suites/` exactly
# as it found it, including on failure. A diverging compare would write an
# `open` fixture; any uncommitted fixtures.json is removed on cleanup.
mapfile -t COMMITTED_FIXTURES < <(git ls-files 'suites/*/fixtures.json')
while IFS= read -r file; do
  [ -n "$file" ] || continue
  mkdir -p "$FIXTURES_BACKUP/$(dirname "$file")"
  cp -p "$file" "$FIXTURES_BACKUP/$file"
done < <(find suites -name fixtures.json -print 2>/dev/null)

cleanup() {
  local code=$?
  set +e
  while IFS= read -r file; do
    [ -n "$file" ] || continue
    local committed=0
    for tracked in "${COMMITTED_FIXTURES[@]:-}"; do
      if [ "$file" = "$tracked" ]; then
        committed=1
        break
      fi
    done
    if [ "$committed" -eq 1 ] && [ -f "$FIXTURES_BACKUP/$file" ]; then
      cp -p "$FIXTURES_BACKUP/$file" "$file"
    else
      rm -f "$file"
    fi
  done < <(find suites -name fixtures.json -print 2>/dev/null)
  rm -rf "$TMP"
  exit "$code"
}
trap cleanup EXIT

echo "== phase2 coverage: building release candidate (locked) =="
cargo build --release --locked -p magick-cli --bin magick-rs
CAND="$PWD/target/release/magick-rs"
if [ ! -x "$CAND" ]; then
  echo "FAIL: candidate is missing or not executable: $CAND" >&2
  exit 1
fi

assert_report() {
  local suite="$1"
  local config="$2"
  local expected="$3"
  local report="$4"
  python3 - "$suite" "$config" "$expected" "$report" <<'PY'
import json
import sys

suite, config, expected, path = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
with open(path, encoding="utf-8") as handle:
    report = json.load(handle)
assert report["suite"] == suite, report
assert report["config"] == config, report
assert report["passed"] == expected, report
assert report["divergences"] == 0, report
assert report["unsupported"] == 0, report
assert report["errors"] == 0, report
assert len(report["cases"]) == expected, report
for case in report["cases"]:
    assert case["verdict"] == {"type": "pass"}, case
PY
}

REPORTS=()

run_compare() {
  local suite="$1"
  local config="$2"
  local expected="$3"
  local report="$TMP/phase2-$suite-$config.json"

  local output code
  set +e
  output="$(cargo run --locked -q -p magick-harness -- compare \
    --suite "$suite" --config "$config" --candidate "$CAND" \
    --report "$report" 2>&1)"
  code=$?
  set -e
  printf '%s\n' "$output"
  if [ "$code" -ne 0 ]; then
    echo "FAIL: compare suite $suite config $config exited $code (expected 0)" >&2
    exit 1
  fi
  if [ ! -f "$report" ]; then
    echo "FAIL: compare suite $suite config $config wrote no report at $report" >&2
    exit 1
  fi
  assert_report "$suite" "$config" "$expected" "$report"
  REPORTS+=("$suite:$config:$report")
}

echo "== phase2 coverage: full-suite compares (no --filter) =="
run_compare png-basic q16 5
run_compare jpeg-basic q16 3
run_compare identify q8 1
run_compare identify q16 1
run_compare identify q16-hdri 1

RESULTS="$TMP/phase2-results.json"
python3 - "$RESULTS" "${REPORTS[@]}" <<'PY'
import json
import sys

out_path = sys.argv[1]
entries = sys.argv[2:]

# Suite-level feature/variant mapping as recorded in suites/<suite>/suite.json.
# Reports omit feature/variant metadata (CaseReport skips them on serialise), so
# the mapping is explicit here and every case must be Pass.
mapping = {
    "png-basic": ("PNG*", "decode"),
    "jpeg-basic": ("JPEG*", "decode"),
    "identify": ("-identify", "invoke"),
}

results = []
seen = set()
for item in entries:
    suite, config, path = item.split(":", 2)
    feature, variant = mapping[suite]
    with open(path, encoding="utf-8") as handle:
        report = json.load(handle)
    assert report["suite"] == suite, report
    assert report["config"] == config, report
    assert report["divergences"] == 0, report
    assert report["unsupported"] == 0, report
    assert report["errors"] == 0, report
    for case in report["cases"]:
        assert case["verdict"] == {"type": "pass"}, case
        key = (feature, case["id"], config, variant)
        assert key not in seen, key
        seen.add(key)
        results.append(
            {
                "feature": feature,
                "fixture_id": case["id"],
                "config": config,
                "variant": variant,
                "verdict": {"type": "pass"},
                "sha256_checked": True,
            }
        )

assert len(results) == 11, len(results)
with open(out_path, "w", encoding="utf-8") as handle:
    json.dump(results, handle, indent=2)
    handle.write("\n")
print(f"phase2 coverage: wrote {len(results)} verified Pass results to {out_path}")
PY

echo "== phase2 coverage: applying ruling E via coverage-gen =="
apply_output="$(cargo run --locked -q -p magick-harness --bin coverage-gen -- apply \
  --results "$RESULTS" --coverage inventory/coverage.json 2>&1)"
printf '%s\n' "$apply_output"
expected_line="coverage: 529 entries, 2 partial, 1 diff_validated"
if ! printf '%s\n' "$apply_output" | grep -Fxq "$expected_line"; then
  echo "FAIL: coverage-gen output did not contain '$expected_line'" >&2
  exit 1
fi

if [ -n "$(git status --porcelain -- 'suites/*/fixtures.json')" ]; then
  echo "FAIL: suite fixtures.json changed or untracked after coverage run" >&2
  git status --porcelain -- 'suites/*/fixtures.json' >&2
  exit 1
fi

echo "== phase2 coverage: OK =="
