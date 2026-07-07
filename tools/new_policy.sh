#!/bin/bash
# SPDX-License-Identifier: MulanPSL-2.0

set -euo pipefail

usage() {
    echo "Usage: $0 <scx-policy-name> [template|scx-simple]" >&2
}

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    usage
    exit 2
fi

NAME=$1
BASE=${2:-template}
if [[ ! "$NAME" =~ ^scx-[a-z0-9][a-z0-9-]*$ ]]; then
    echo "Policy name must match scx-[a-z0-9][a-z0-9-]*" >&2
    exit 2
fi
if [ "$BASE" != template ] && [ "$BASE" != scx-simple ]; then
    usage
    exit 2
fi

ROOT=$(cd "$(dirname "$0")/.." && pwd)
SOURCE="${ROOT}/policies/${BASE}"
DESTINATION="${ROOT}/policies/${NAME}"
if [ -e "$DESTINATION" ]; then
    echo "Destination already exists: ${DESTINATION}" >&2
    exit 1
fi

cp -a "$SOURCE" "$DESTINATION"
rm -rf "${DESTINATION}/target"
PACKAGE_NAME=${NAME//-/_}
if [ "$BASE" = template ]; then
    OLD_PACKAGE=scx_policy_template
else
    OLD_PACKAGE=scx_simple
fi

while IFS= read -r -d '' file; do
    sed -i "s/${OLD_PACKAGE}/${PACKAGE_NAME}/g; s#policies/${BASE}#policies/${NAME}#g" "$file"
done < <(find "$DESTINATION" -type f \( -name '*.rs' -o -name '*.toml' -o -name '*.md' \) -print0)

rm -f "${DESTINATION}/Cargo.lock"
if ! cargo generate-lockfile --offline --manifest-path "${DESTINATION}/Cargo.toml"; then
    cargo generate-lockfile --manifest-path "${DESTINATION}/Cargo.toml"
fi
python3 "${ROOT}/tools/check_policy.py" "$DESTINATION"

echo "Created ${DESTINATION}"
echo "Build with: cargo build --locked --manifest-path policies/${NAME}/Cargo.toml"
