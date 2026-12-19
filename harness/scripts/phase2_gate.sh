#!/usr/bin/env bash
set -euo pipefail
# Usage: bash harness/scripts/phase2_gate.sh [--extended]
# Run from repo root. Default: blocking q16 gate. --extended: q8/q16-hdri checks.
#
# Exit-code and JSON counter assertions are explicit: any failed compare,
# counter mismatch, non-pass verdict, changed/untracked suite fixtures.json or
# unexpected validate summary aborts the gate with a non-zero exit code.

MODE="blocking"
if [ "$#" -gt 1 ]; then
  echo "usage: bash harness/scripts/phase2_gate.sh [--extended]" >&2
  exit 2
fi
case "${1:-}" in
  "") ;;
  --extended) MODE="extended" ;;
  *)
    echo "usage: bash harness/scripts/phase2_gate.sh [--extended]" >&2
    exit 2
    ;;
esac

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

TMP="$(mktemp -d "${TMPDIR:-/tmp}/phase2-gate.XXXXXX")"
FIXTURES_BACKUP="$TMP/fixtures-backup"
mkdir -p "$FIXTURES_BACKUP"
# A diverging compare writes an `open` fixture into the suite directory. Keep
# backups of committed fixtures so the gate can always leave the repository
# untouched, including on failure (then exit non-zero).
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
    if [ -f "$FIXTURES_BACKUP/$file" ]; then
      cp -p "$FIXTURES_BACKUP/$file" "$file"
    else
      rm -f "$file"
    fi
  done < <(find suites -name fixtures.json -print 2>/dev/null)
  rm -rf "$TMP"
  exit "$code"
}
trap cleanup EXIT

echo "== phase2 gate: building release candidate (locked) =="
cargo build --release --locked -p magick-cli --bin magick-rs
CAND="$PWD/target/release/magick-rs"
if [ ! -x "$CAND" ]; then
  echo "FAIL: candidate is missing or not executable: $CAND" >&2
  exit 1
fi
case "$CAND" in
  /*) ;;
  *)
    echo "FAIL: candidate path must be absolute: $CAND" >&2
    exit 1
    ;;
esac

fixtures_snapshot() {
  find suites -name fixtures.json -print0 | sort -z | xargs -0 -r sha256sum
}
fixtures_snapshot > "$TMP/fixtures.before"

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
for case in report["cases"]:
    assert case["verdict"] == {"type": "pass"}, case
print(
    f"gate assertion ok: suite {suite} config {config}: "
    f"{expected} passed, 0 divergences, 0 unsupported, 0 errors"
)
PY
}

run_compare() {
  local suite="$1"
  local config="$2"
  local expected="$3"
  local filter="${4:-}"
  local report="$TMP/phase2-$suite-$config${filter:+-$filter}.json"

  local output code
  set +e
  if [ -n "$filter" ]; then
    output="$(cargo run --locked -q -p magick-harness -- compare \
      --suite "$suite" --config "$config" --candidate "$CAND" \
      --filter "$filter" --report "$report" 2>&1)"
  else
    output="$(cargo run --locked -q -p magick-harness -- compare \
      --suite "$suite" --config "$config" --candidate "$CAND" \
      --report "$report" 2>&1)"
  fi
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
}

echo "== phase2 gate: blocking q16 checks =="
for pair in png-basic:5 jpeg-basic:3 identify:1 errors:4; do
  suite="${pair%%:*}"
  expected="${pair##*:}"
  run_compare "$suite" q16 "$expected"
done

if [ "$MODE" = "extended" ]; then
  echo "== phase2 gate: extended q8/q16-hdri checks =="
  echo "-- jpeg-basic is documented q16-only and is intentionally NOT run on q8/q16-hdri --"
  # Single Q16 candidate (ruling A): on an 8-bit reference, ImageMagick rounds
  # resize intermediates on the u8 quantum grid while a Q16 candidate rounds on
  # the u16 grid, so `png-rgba-resize50@q8` legitimately differs by up to 1.
  # The q8 PNG checks therefore exclude that one resize case; q16 already
  # covers it with 0-diff parity and q16-hdri runs the full 5-case suite.
  for case_id in png-rgba-to-ppm png-gray-to-png png-rgba-to-png png-palette-to-png; do
    run_compare png-basic q8 1 "$case_id"
  done
  for pair in png-basic:5 identify:1 errors:4; do
    suite="${pair%%:*}"
    expected="${pair##*:}"
    run_compare "$suite" q16-hdri "$expected"
  done
  for pair in identify:1 errors:4; do
    suite="${pair%%:*}"
    expected="${pair##*:}"
    run_compare "$suite" q8 "$expected"
  done
fi

fixtures_snapshot > "$TMP/fixtures.after"
if ! diff -u "$TMP/fixtures.before" "$TMP/fixtures.after"; then
  echo "FAIL: suite fixtures.json snapshot changed during the phase2 gate" >&2
  exit 1
fi
status="$(git status --porcelain -- 'suites/*/fixtures.json')"
if [ -n "$status" ]; then
  echo "FAIL: git reports changed or untracked suite fixtures.json:" >&2
  printf '%s\n' "$status" >&2
  exit 1
fi

echo "== phase2 gate: validating suites =="
output="$(cargo run --locked -q -p magick-harness -- validate --suites suites)"
printf '%s\n' "$output"
if ! printf '%s\n' "$output" | grep -Fxq "validated 5 suite(s), 45 case(s)"; then
  echo "FAIL: validate did not report 'validated 5 suite(s), 45 case(s)'" >&2
  exit 1
fi

echo "== phase2 gate: OK ($MODE) =="
