#!/bin/bash
# SPDX-License-Identifier: MulanPSL-2.0

set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    echo "Usage: $0 <version> [output-directory]" >&2
    exit 2
fi

VERSION=$1
OUTPUT_INPUT=${2:-dist}
SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
PROJECT_ROOT=$(cd "${SCRIPT_DIR}/../.." && pwd)
case "$OUTPUT_INPUT" in
    /*) OUTPUT_DIR=$OUTPUT_INPUT ;;
    *) OUTPUT_DIR="${PROJECT_ROOT}/${OUTPUT_INPUT}" ;;
esac
OUTPUT_DIR=$(realpath -m "$OUTPUT_DIR")
NAME="scx-supervisor-${VERSION}"
ARCHIVE="${OUTPUT_DIR}/${NAME}.tar.gz"

mkdir -p "$OUTPUT_DIR"

OUTPUT_EXCLUDE=()
case "$OUTPUT_DIR" in
    "${PROJECT_ROOT}/"*)
        OUTPUT_EXCLUDE=(--exclude="${OUTPUT_DIR#${PROJECT_ROOT}/}")
        ;;
esac

tar -C "$PROJECT_ROOT" \
    --sort=name \
    --owner=0 \
    --group=0 \
    --numeric-owner \
    --exclude=.git \
    --exclude=.agents \
    --exclude=.claude \
    --exclude=.codex \
    --exclude=target \
    --exclude=dist \
    --exclude=output \
    --exclude=tmp \
    --exclude=.idea \
    --exclude=.vscode \
    --exclude='*.swp' \
    --exclude='*.swo' \
    --exclude='*/__pycache__' \
    "${OUTPUT_EXCLUDE[@]}" \
    --transform "s,^,${NAME}/," \
    -czf "$ARCHIVE" .

ARCHIVE_LIST=$(mktemp)
trap 'rm -f "$ARCHIVE_LIST"' EXIT
tar -tzf "$ARCHIVE" >"$ARCHIVE_LIST"
if grep -Eq "/(\\.git|\\.agents|\\.claude|\\.codex|target|dist|output|tmp)(/|$)" "$ARCHIVE_LIST"; then
    echo "Error: source archive contains excluded paths" >&2
    exit 1
fi

(
    cd "$OUTPUT_DIR"
    sha256sum "$(basename "$ARCHIVE")" >"$(basename "$ARCHIVE").sha256"
)

echo "Created ${ARCHIVE}"
echo "Created ${ARCHIVE}.sha256"
