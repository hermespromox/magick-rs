#!/usr/bin/env bash
# Build, publish by digest and verify the pinned reference images.
#
#   docker/ref/build.sh build [config...]     # build locally (default: all three)
#   docker/ref/build.sh publish               # build + push to GHCR + pin digests
#   docker/ref/build.sh verify                # pull pinned digests and smoke-test them
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

REPO="ghcr.io/hermespromox/magick-rs-ref"
VERSION="7.1.2-38"
CONFIGS=(q8 q16 q16-hdri)
DIGESTS="$ROOT/docker/pin/digests.txt"

usage() {
    echo "usage: $0 {build [config...]|publish|verify}" >&2
    exit 2
}

build_one() {
    local c="$1"
    case "$c" in q8|q16|q16-hdri) ;; *) echo "unknown config: $c" >&2; exit 2 ;; esac
    docker buildx build --load --provenance=false --sbom=false \
        --progress=plain \
        --build-arg CONFIG="$c" \
        -f "$ROOT/docker/ref/Dockerfile" \
        -t "magick-rs-ref:${VERSION}-${c}" \
        "$ROOT/docker/ref"
}

ghcr_login() {
    # Never echo the token.
    gh auth token | docker login ghcr.io -u hermespromox --password-stdin >/dev/null
}

cmd_build() {
    local configs=("$@")
    if [ "${#configs[@]}" -eq 0 ]; then configs=("${CONFIGS[@]}"); fi
    for c in "${configs[@]}"; do
        build_one "$c"
    done
}

cmd_publish() {
    ghcr_login
    local tmp
    tmp="$(mktemp)"
    trap 'rm -f "$tmp"' EXIT

    for c in "${CONFIGS[@]}"; do
        build_one "$c"
        local local_tag="${REPO}:${VERSION}-${c}"
        docker tag "magick-rs-ref:${VERSION}-${c}" "$local_tag"

        local push_out digest
        push_out="$(docker push "$local_tag")"
        echo "$push_out"
        digest="$(printf '%s\n' "$push_out" \
            | sed -n 's/.*digest: \(sha256:[0-9a-f]\{64\}\).*/\1/p' | tail -1)"
        if [ -z "$digest" ]; then
            echo "could not read pushed manifest digest for $c" >&2
            exit 1
        fi

        # Confirm the registry resolves the digest returned by the push.
        docker buildx imagetools inspect "${REPO}@${digest}" >/dev/null

        printf '%s-%s %s@%s\n' "$VERSION" "$c" "$REPO" "$digest" >> "$tmp"
    done

    mkdir -p "$(dirname "$DIGESTS")"
    mv "$tmp" "$DIGESTS"
    trap - EXIT
    chmod 644 "$DIGESTS"
    echo "wrote $DIGESTS:"
    cat "$DIGESTS"
}

cmd_verify() {
    [ -f "$DIGESTS" ] || { echo "missing $DIGESTS" >&2; exit 2; }
    while read -r label ref; do
        [ -n "${label:-}" ] || continue
        case "$label" in \#*) continue ;; esac
        case "$ref" in
            *@sha256:*) ;;
            *) echo "reference is not a digest: $ref" >&2; exit 2 ;;
        esac
        docker pull "$ref" >/dev/null
        local resolved
        resolved="$(docker image inspect "$ref" \
            --format '{{range .RepoDigests}}{{println .}}{{end}}' \
            | grep -Fx "$ref" | head -1 || true)"
        if [ "$resolved" != "$ref" ]; then
            echo "digest did not resolve as pinned for $label: got '${resolved:-none}', want $ref" >&2
            exit 1
        fi
        local config="${label#${VERSION}-}"
        bash "$ROOT/harness/scripts/ref_smoke.sh" "$config"
    done < "$DIGESTS"
}

[ "$#" -ge 1 ] || usage
case "$1" in
    build) shift; cmd_build "$@" ;;
    publish) cmd_publish ;;
    verify) cmd_verify ;;
    *) usage ;;
esac
