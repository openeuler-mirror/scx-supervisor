#!/bin/bash
# SPDX-License-Identifier: MulanPSL-2.0

set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
SOURCE="${ROOT}/packaging/templates/policy_contract.rs"
MODE=sync
if [ "${1:-}" = "--check" ]; then
    MODE=check
    shift
fi

if [ "$#" -eq 0 ]; then
    mapfile -t POLICIES < <(find "${ROOT}/policies" -mindepth 1 -maxdepth 1 -type d \( -name 'scx-*' -o -name template \))
else
    POLICIES=("$@")
fi

failed=0
for policy in "${POLICIES[@]}"; do
    case "$policy" in
        /*) destination="${policy}/src/policy_contract.rs" ;;
        *) destination="${ROOT}/${policy}/src/policy_contract.rs" ;;
    esac
    if [ "$MODE" = check ]; then
        if ! cmp -s "$SOURCE" "$destination"; then
            echo "Policy Contract snapshot differs: ${destination}" >&2
            failed=1
        fi
    else
        cp "$SOURCE" "$destination"
        echo "Updated ${destination}"
    fi
done
exit "$failed"
