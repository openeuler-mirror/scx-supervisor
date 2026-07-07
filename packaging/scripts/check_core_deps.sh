#!/bin/bash
# SPDX-License-Identifier: MulanPSL-2.0

set -euo pipefail

tree=$(cargo tree -p scx_supervisord -p scx_policyctl --prefix none)
for forbidden in scx_utils scx_cargo libbpf-rs libbpf-cargo libbpf-sys; do
    if grep -Eq "^${forbidden} v" <<<"$tree"; then
        echo "Core dependency check failed: found ${forbidden}" >&2
        exit 1
    fi
done

echo "Core dependency check passed"
