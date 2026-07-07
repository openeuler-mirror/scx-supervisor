#!/bin/bash
# SPDX-License-Identifier: MulanPSL-2.0

set -euo pipefail

if [ "$#" -ne 1 ]; then
    echo "Usage: $0 <policy-directory>" >&2
    exit 2
fi

ROOT=$(cd "$(dirname "$0")/.." && pwd)
case "$1" in
    /*) POLICY=$1 ;;
    *) POLICY="${ROOT}/$1" ;;
esac
SNAPSHOT="${POLICY}/third_party/scx"
if [ ! -f "${SNAPSHOT}/SNAPSHOT.toml" ]; then
    echo "Not an scx snapshot: ${SNAPSHOT}" >&2
    exit 1
fi

(
    cd "$SNAPSHOT"
    find . -type f ! -name FILES.sha256 -print0 |
        sort -z |
        xargs -0 sha256sum >FILES.sha256
)
echo "Updated ${SNAPSHOT}/FILES.sha256"
