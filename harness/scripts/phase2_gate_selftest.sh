#!/usr/bin/env bash
set -euo pipefail
# Negative self-tests for the phase2 gate.
#
# Works on temporary copies of the committed suites (under mktemp), never on
# suites/ in the repository. Every negative case must make compare exit exactly
# 1 with divergences > 0, unsupported == 0 and errors == 0, leave an "open"
# regression fixture in the temporary suite, and leave repository suite
# fixtures.json checksums unchanged.

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

echo "== phase2 selftest: building harness (locked) =="
cargo build --locked -p magick-harness

TMP="$(mktemp -d "${TMPDIR:-/tmp}/phase2-selftest.XXXXXX")"
cleanup() {
  rm -rf "$TMP"
}
trap cleanup EXIT

BIN="$TMP/bin"
mkdir -p "$BIN"

for suite in identify errors png-basic; do
  cp -R "suites/$suite" "$TMP/$suite"
  rm -f "$TMP/$suite/fixtures.json"
done

repo_fixture_sha() {
  local name="$1"
  if [ -f "suites/$name/fixtures.json" ]; then
    sha256sum "suites/$name/fixtures.json" | awk '{print $1}'
  else
    echo "ABSENT"
  fi
}

cat > "$BIN/identify-newline.sh" <<'SH'
#!/bin/sh
# Correct identify stdout plus a trailing newline: process stream divergence.
printf 'PNG 17x13 sRGB 16\n'
exit 0
SH

cat > "$BIN/identify-extra-file.sh" <<'SH'
#!/bin/sh
# Correct identify stdout but writes an unexpected extra file in cwd.
printf 'PNG 17x13 sRGB 16'
: > extra.tmp
exit 0
SH

cat > "$BIN/identify-exit2.sh" <<'SH'
#!/bin/sh
# Correct identify stdout but wrong exit code (2 instead of 0).
printf 'PNG 17x13 sRGB 16'
exit 2
SH

cat > "$BIN/identify-bad-stderr.sh" <<'SH'
#!/bin/sh
# Correct identify stdout but unexpected stderr.
printf 'PNG 17x13 sRGB 16'
printf 'error: bad\n' >&2
exit 0
SH

cat > "$BIN/errors-truncated-extra.sh" <<'SH'
#!/bin/sh
# Exact truncated-png error stream and exit 1, but also creates out.png.
printf 'magick: insufficient image data in file `%s'"'"' @ error/png.c/ReadPNGImage/3998.\n' "$1" >&2
: > out.png
exit 1
SH

cat > "$BIN/png-wrong-raster.sh" <<SH
#!/bin/sh
# Copies the gray recorded out.png where an RGBA out.png is expected.
cp "$ROOT/suites/png-basic/recorded/png-gray-to-png@q16/out.png" out.png
exit 0
SH

chmod +x "$BIN"/*.sh

run_expect_divergence() {
  local suite_dir="$1"
  local script="$2"
  local filter="$3"
  local expect_substr="$4"
  local name
  name="$(basename "$suite_dir")"
  local report="$TMP/report-$name.json"
  local before after
  before="$(repo_fixture_sha "$name")"
  rm -f "$report" "$suite_dir/fixtures.json"

  local -a filter_args=()
  if [ "$filter" != "all" ]; then
    filter_args=(--filter "$filter")
  fi

  local output code
  set +e
  output="$(cargo run --locked -q -p magick-harness -- compare \
    --suite "$suite_dir" --config q16 --candidate "$script" \
    "${filter_args[@]}" --report "$report" 2>&1)"
  code=$?
  set -e

  if [ "$code" -ne 1 ]; then
    echo "FAIL [$name/$filter]: expected compare exit 1, got $code" >&2
    printf '%s\n' "$output" >&2
    exit 1
  fi
  if [ ! -f "$report" ]; then
    echo "FAIL [$name/$filter]: missing report $report" >&2
    printf '%s\n' "$output" >&2
    exit 1
  fi

  python3 - "$report" "$expect_substr" "$name" "$filter" <<'PY'
import json
import sys

path, expect, name, filt = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
with open(path, encoding="utf-8") as handle:
    report = json.load(handle)
assert report["divergences"] > 0, report
assert report["unsupported"] == 0, report
assert report["errors"] == 0, report
text = json.dumps(report)
assert expect in text, (expect, text)
print(
    f"selftest ok [{name}/{filt}]: {report['divergences']} divergence(s), "
    f"0 errors, expected substring {expect!r} found"
)
PY

  if [ ! -f "$suite_dir/fixtures.json" ]; then
    echo "FAIL [$name/$filter]: missing $suite_dir/fixtures.json" >&2
    exit 1
  fi
  if ! grep -q '"open"' "$suite_dir/fixtures.json"; then
    echo "FAIL [$name/$filter]: $suite_dir/fixtures.json has no \"open\" fixture" >&2
    cat "$suite_dir/fixtures.json" >&2
    exit 1
  fi

  after="$(repo_fixture_sha "$name")"
  if [ "$before" != "$after" ]; then
    echo "FAIL [$name/$filter]: repo suites/$name/fixtures.json changed ($before -> $after)" >&2
    exit 1
  fi
}

echo "== phase2 selftest: negative cases on temporary suites =="
run_expect_divergence "$TMP/identify" "$BIN/identify-newline.sh" all "stdout differs"
run_expect_divergence "$TMP/identify" "$BIN/identify-extra-file.sh" all "unexpected output file"
run_expect_divergence "$TMP/identify" "$BIN/identify-exit2.sh" all "exit code differs"
run_expect_divergence "$TMP/identify" "$BIN/identify-bad-stderr.sh" all "stderr differs"
run_expect_divergence "$TMP/errors" "$BIN/errors-truncated-extra.sh" "truncated-png" "unexpected output file"
run_expect_divergence "$TMP/png-basic" "$BIN/png-wrong-raster.sh" "png-rgba-to-png@q16" "raster shape mismatch"

echo "== phase2 selftest: all 6 negative cases detected =="
