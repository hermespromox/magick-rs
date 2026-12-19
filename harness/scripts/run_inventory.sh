#!/usr/bin/env bash
set -euo pipefail

config="${1:-q16}"
case "$config" in
  q8) depth=8; hdri=0; lib=Q8 ;;
  q16) depth=16; hdri=0; lib=Q16 ;;
  q16-hdri) depth=16; hdri=1; lib=Q16HDRI ;;
  *) echo "unknown config: $config (expected q8, q16 or q16-hdri)" >&2; exit 2 ;;
esac

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

ref="$(awk -v c="7.1.2-38-$config" '$1==c {print $2}' docker/pin/digests.txt)"
[ -n "$ref" ] || { echo "no digest pinned for $config" >&2; exit 2; }
case "$ref" in
  *@sha256:*) ;;
  *) echo "reference is not an OCI digest: $ref" >&2; exit 2 ;;
esac

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1090
  . "$HOME/.cargo/env"
fi

raw_dir="$repo_root/inventory/raw/$config"
mkdir -p "$raw_dir"
raw_abs="$(cd "$raw_dir" && pwd)"
out_dir="$repo_root/inventory"

docker pull "$ref"

docker run --rm "$ref" -help > "$raw_dir/help.txt"
docker run --rm "$ref" -list format > "$raw_dir/formats.txt"
docker run --rm --entrypoint bash "$ref" -lc \
  "nm -D --defined-only /usr/local/lib/libMagickCore-7.$lib.so /usr/local/lib/libMagickWand-7.$lib.so" \
  > "$raw_dir/nm.txt"

cat > "$raw_dir/probe.c" <<'EOF'
#include <MagickCore/MagickCore.h>
#include <MagickWand/MagickWand.h>

int main(void) {
  return 0;
}
EOF

clang_flags=(
  "-DMAGICKCORE_QUANTUM_DEPTH=$depth"
  "-DMAGICKCORE_HDRI_ENABLE=$hdri"
  "-I/usr/local/include/ImageMagick-7"
)

docker run --rm --entrypoint clang-18 -v "$raw_abs:/probe" "$ref" \
  -Xclang -ast-dump=json -fsyntax-only "${clang_flags[@]}" /probe/probe.c \
  > "$raw_dir/ast.json"

cargo run --quiet -p magick-harness --bin inventory-gen -- \
  emit-layout-probe "$raw_abs/ast.json" > "$raw_dir/layout_probe.c"

docker run --rm --entrypoint clang-18 -v "$raw_abs:/probe" "$ref" \
  -fsyntax-only -Xclang -fdump-record-layouts "${clang_flags[@]}" /probe/layout_probe.c \
  > "$raw_dir/layout.txt"

version="$(awk -F= '$1=="version" {print $2}' "reference/version-$config.provenance")"
commit="$(awk -F= '$1=="commit" {print $2}' "reference/version-$config.provenance")"
[ -n "$version" ] && [ -n "$commit" ] || {
  echo "missing version/commit in reference/version-$config.provenance" >&2
  exit 2
}

cat > "$raw_dir/meta.json" <<EOF
{
  "reference_version": "$version",
  "commit_sha": "$commit",
  "configs": ["$config"],
  "command": "bash harness/scripts/run_inventory.sh $config"
}
EOF

cargo run --quiet -p magick-harness --bin inventory-gen -- build "$raw_abs" "$out_dir"
