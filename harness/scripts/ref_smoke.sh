#!/usr/bin/env bash
set -euo pipefail
c="${1:?config}"
ref="$(awk -v c="7.1.2-38-$c" '$1==c {print $2}' docker/pin/digests.txt)"
[ -n "$ref" ] || { echo "no digest pinned for $c"; exit 2; }
case "$ref" in *@sha256:*) ;; *) echo "reference is not an OCI digest: $ref"; exit 2 ;; esac
out="$(docker run --rm "$ref" -version)"
echo "$out" | grep -q 'Version: ImageMagick 7.1.2-38'
case "$c" in
  q8) echo "$out" | grep -q 'Q8 ' ;;
  q16) echo "$out" | grep -q 'Q16 ' ;;
  q16-hdri) echo "$out" | grep -q 'Q16-HDRI ' ;;
  *) echo "unknown config $c"; exit 2 ;;
esac
