#!/usr/bin/env bash
# Record the Phase 2 extra differential cases (suites/phase2-extra) from the
# pinned ImageMagick reference containers, then validate all suites.
#
# REQUIRES:
#   - docker + GHCR login with packages:read on the private package
#     ghcr.io/hermespromox/magick-rs-ref
#   - suites/phase2-extra/suite.json in place (created in the follow-up branch
#     from docs/phase2-new-cases.md; this task deliberately does not add it).
#
# Never fabricates fixtures: every recorded output comes from `record
# --engine ref` running the pinned reference digest.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1090
  . "$HOME/.cargo/env"
fi

suite_dir="suites/phase2-extra"
suite_json="$suite_dir/suite.json"
digests_file="docker/pin/digests.txt"

if [ ! -f "$suite_json" ]; then
  echo "error: $suite_json not found; create the suite from docs/phase2-new-cases.md before recording (no fixture is fabricated)." >&2
  exit 2
fi

if ! command -v docker >/dev/null 2>&1; then
  echo "error: docker is required to record against the pinned reference containers." >&2
  exit 2
fi

ref_for() {
  local config="$1" ref
  ref="$(awk -v c="7.1.2-38-$config" '$1==c {print $2}' "$digests_file")"
  if [ -z "$ref" ]; then
    echo "error: no pinned digest for 7.1.2-38-$config in $digests_file" >&2
    exit 2
  fi
  case "$ref" in
    *@sha256:*) ;;
    *)
      echo "error: reference for 7.1.2-38-$config is not an OCI digest: $ref" >&2
      exit 2
      ;;
  esac
  printf '%s\n' "$ref"
}

for c in q8 q16 q16-hdri; do
  ref_for "$c" >/dev/null
done

ref_q16="$(ref_for q16)"
if ! docker manifest inspect "$ref_q16" >/dev/null 2>&1; then
  cat >&2 <<EOF
error: cannot access the private reference package $ref_q16.
Authenticate to GHCR with packages:read first, e.g.:
  echo "\$GHCR_TOKEN" | docker login ghcr.io -u <user> --password-stdin
Then re-run this script. Nothing was recorded.
EOF
  exit 3
fi

for c in q8 q16 q16-hdri; do
  echo "recording $suite_dir config $c (engine ref, digest $(ref_for "$c"))"
  cargo run --locked -p magick-harness -- record \
    --suite "$suite_dir" --config "$c" --engine ref
done

cargo run --locked -p magick-harness -- validate --suites suites
