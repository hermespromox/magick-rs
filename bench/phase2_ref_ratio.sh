#!/usr/bin/env bash
# Measure candidate vs pinned ImageMagick 7.1.2-38 q16 reference time and RSS.
#
# Usage:
#   bench/phase2_ref_ratio.sh [--write-baseline] <candidate-binary> <input-image> <operations...>
#
# Runs the candidate binary and the pinned reference container on the same
# input and operations under `/usr/bin/time -v`, then prints a JSON report with
# the wall-time and peak-RSS ratios. With `--write-baseline`, the JSON is also
# written to `bench/baselines/phase2-<input-basename>.json`.
#
# Docker is optional and non-blocking: if Docker, the daemon, the pinned q16
# reference image, `/usr/bin/time`, the input image or the digest entry is
# unavailable, the script exits 2 with a clear message.
#
# The input image must live under the current working directory so that Docker
# can mount that directory at /work. Output files are written to a temporary
# `.phase2-ratio-<pid>` directory under the current working directory and
# removed on exit.

set -euo pipefail

usage() {
  cat >&2 <<'EOF'
Usage: bench/phase2_ref_ratio.sh [--write-baseline] <candidate-binary> <input-image> <operations...>

Measures wall time and peak RSS of the candidate binary and of the pinned
ImageMagick 7.1.2-38 q16 reference container on the same input/operations,
and prints a JSON ratio report. Requires Docker (optional, non-blocking):
exits 2 with a clear message when Docker, the q16 digest, the reference image
or /usr/bin/time -v is unavailable.

Options:
  --write-baseline  also write bench/baselines/phase2-<basename>.json
  -h, --help        show this help
EOF
}

die() {
  echo "phase2_ref_ratio: $*" >&2
  exit 2
}

WRITE_BASELINE=0
ARGS=()
for arg in "$@"; do
  case "$arg" in
    --write-baseline) WRITE_BASELINE=1 ;;
    -h|--help) usage; exit 0 ;;
    --) ;;
    *) ARGS+=("$arg") ;;
  esac
done

if [ "${#ARGS[@]}" -lt 2 ]; then
  usage
  exit 2
fi

CANDIDATE="${ARGS[0]}"
INPUT="${ARGS[1]}"
OPS=()
if [ "${#ARGS[@]}" -gt 2 ]; then
  OPS=("${ARGS[@]:2}")
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd -P)"
DIGESTS_FILE="$REPO_ROOT/docker/pin/digests.txt"
PWD_REAL="$(pwd -P)"

# --- preflight guards (all non-zero exits are 2, clear message) -------------

if [ ! -x "$CANDIDATE" ]; then
  if ! command -v "$CANDIDATE" >/dev/null 2>&1; then
    die "candidate binary not found or not executable: $CANDIDATE"
  fi
fi
if [ ! -f "$INPUT" ]; then
  die "input image not found: $INPUT"
fi
if [ ! -x /usr/bin/time ]; then
  die "/usr/bin/time is not available (GNU time with -v is required)"
fi
if ! command -v docker >/dev/null 2>&1; then
  die "docker is not available; this optional ratio check is non-blocking (workflow_dispatch / local only)"
fi
if ! docker info >/dev/null 2>&1; then
  die "Docker daemon is not reachable; this optional ratio check is non-blocking"
fi
if [ ! -f "$DIGESTS_FILE" ]; then
  die "digests file not found: $DIGESTS_FILE"
fi
REF_DIGEST="$(awk '$1 == "7.1.2-38-q16" { print $2; exit }' "$DIGESTS_FILE")"
if [ -z "$REF_DIGEST" ]; then
  die "q16 reference digest ('7.1.2-38-q16') missing from $DIGESTS_FILE"
fi
if ! docker image inspect "$REF_DIGEST" >/dev/null 2>&1; then
  die "reference image $REF_DIGEST is not available locally; pull it first (GHCR packages:read required)"
fi

# Input must be visible inside the container mount ($PWD:/work).
INPUT_DIR="$(cd "$(dirname "$INPUT")" && pwd -P)"
INPUT_ABS="$INPUT_DIR/$(basename "$INPUT")"
case "$INPUT_ABS" in
  "$PWD_REAL"/*) REF_INPUT="${INPUT_ABS#"$PWD_REAL"/}" ;;
  *) die "input image must live under the current working directory ($PWD_REAL) so Docker can mount it at /work" ;;
esac

EXT="${REF_INPUT##*.}"
case "$EXT" in
  png|jpg|jpeg|ppm|pnm) ;;
  *) EXT="png" ;;
esac

OUT_REL=".phase2-ratio-$$/out.$EXT"
OUT_DIR="$PWD_REAL/.phase2-ratio-$$"
OUT_FILE="$PWD_REAL/$OUT_REL"
mkdir -p "$OUT_DIR"
cleanup() {
  rm -rf "$OUT_DIR"
}
trap cleanup EXIT

CAND_TIME_FILE="$OUT_DIR/candidate.time"
REF_TIME_FILE="$OUT_DIR/reference.time"
CAND_LOG="$OUT_DIR/candidate.log"
REF_LOG="$OUT_DIR/reference.log"
CAND_OUT="$OUT_DIR/candidate-out.$EXT"
mkdir -p "$OUT_DIR/candidate-out.tmp"
CAND_OUT="$OUT_DIR/candidate-out.tmp/out.$EXT"

# --- candidate run -----------------------------------------------------------

set +e
/usr/bin/time -v -o "$CAND_TIME_FILE" \
  "$CANDIDATE" "$INPUT_ABS" "${OPS[@]}" "$CAND_OUT" >"$CAND_LOG" 2>&1
CAND_STATUS=$?
set -e
if [ "$CAND_STATUS" -ne 0 ]; then
  echo "phase2_ref_ratio: candidate failed with exit code $CAND_STATUS" >&2
  cat "$CAND_LOG" >&2 || true
  exit 1
fi

# --- reference run -----------------------------------------------------------

set +e
/usr/bin/time -v -o "$REF_TIME_FILE" \
  docker run --rm -v "$PWD_REAL:/work" -w /work "$REF_DIGEST" \
  "$REF_INPUT" "${OPS[@]}" "$OUT_REL" >"$REF_LOG" 2>&1
REF_STATUS=$?
set -e
if [ "$REF_STATUS" -ne 0 ]; then
  echo "phase2_ref_ratio: reference container failed with exit code $REF_STATUS" >&2
  cat "$REF_LOG" >&2 || true
  exit 1
fi
if [ ! -f "$OUT_FILE" ]; then
  echo "phase2_ref_ratio: reference did not produce expected output $OUT_REL" >&2
  exit 1
fi

# --- parse /usr/bin/time -v --------------------------------------------------

parse_elapsed() {
  local file="$1"
  local value
  value="$(awk -F': ' '/Elapsed \(wall clock\) time/ { print $NF; exit }' "$file")"
  if [ -z "$value" ]; then
    die "could not parse 'Elapsed (wall clock) time' from $file"
  fi
  awk -F: -v v="$value" 'BEGIN {
    n = split(v, parts, ":");
    if (n == 3) printf "%.3f\n", parts[1] * 3600 + parts[2] * 60 + parts[3];
    else if (n == 2) printf "%.3f\n", parts[1] * 60 + parts[2];
    else printf "%.3f\n", parts[1] + 0;
  }'
}

parse_rss() {
  local file="$1"
  local value
  value="$(awk -F': ' '/Maximum resident set size/ { gsub(/[[:space:]]/, "", $NF); print $NF; exit }' "$file")"
  if [ -z "$value" ]; then
    die "could not parse 'Maximum resident set size' from $file"
  fi
  printf '%s\n' "$value"
}

CAND_TIME="$(parse_elapsed "$CAND_TIME_FILE")"
REF_TIME="$(parse_elapsed "$REF_TIME_FILE")"
CAND_RSS="$(parse_rss "$CAND_TIME_FILE")"
REF_RSS="$(parse_rss "$REF_TIME_FILE")"

# --- JSON report -------------------------------------------------------------

JSON="$(python3 - "$CANDIDATE" "$INPUT" "$REF_DIGEST" "$CAND_TIME" "$REF_TIME" \
  "$CAND_RSS" "$REF_RSS" "${OPS[@]}" <<'PY'
import datetime
import json
import sys

candidate, image, digest, c_time, r_time, c_rss, r_rss, *ops = sys.argv[1:]
c_time = float(c_time)
r_time = float(r_time)
c_rss = int(c_rss)
r_rss = int(r_rss)
report = {
    "tool": "bench/phase2_ref_ratio.sh",
    "candidate": candidate,
    "input": image,
    "operations": ops,
    "reference": {
        "config": "q16",
        "digest": digest,
    },
    "candidate_wall_time_s": round(c_time, 3),
    "reference_wall_time_s": round(r_time, 3),
    "time_ratio": round(c_time / r_time, 4) if r_time > 0 else None,
    "candidate_rss_kb": c_rss,
    "reference_rss_kb": r_rss,
    "rss_ratio": round(c_rss / r_rss, 4) if r_rss > 0 else None,
    "measured_at_utc": datetime.datetime.now(datetime.timezone.utc)
    .replace(microsecond=0)
    .isoformat()
    .replace("+00:00", "Z"),
}
print(json.dumps(report, indent=2, sort_keys=True))
PY
)"

printf '%s\n' "$JSON"

if [ "$WRITE_BASELINE" -eq 1 ]; then
  BASELINE_DIR="$REPO_ROOT/bench/baselines"
  mkdir -p "$BASELINE_DIR"
  BASE_NAME="$(basename "$INPUT")"
  BASE_NAME="${BASE_NAME%.*}"
  BASELINE_FILE="$BASELINE_DIR/phase2-${BASE_NAME}.json"
  printf '%s\n' "$JSON" >"$BASELINE_FILE"
  echo "phase2_ref_ratio: baseline written to $BASELINE_FILE" >&2
fi
