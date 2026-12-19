#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1090
  . "$HOME/.cargo/env"
fi

cargo run --quiet -p magick-harness --bin coverage-gen -- init \
  --formats inventory/formats.json \
  --commands inventory/commands.json \
  --out inventory/coverage.json
