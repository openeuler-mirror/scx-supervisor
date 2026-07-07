#!/bin/bash
# SPDX-License-Identifier: MulanPSL-2.0

set -euo pipefail

usage() {
    echo "Usage: $0 [--vendor] <policy-directory> [output-directory]" >&2
    echo "Example: $0 --vendor policies/scx-simple dist" >&2
}

VENDOR_DEPS=no
if [ "${1:-}" = "--vendor" ]; then
    VENDOR_DEPS=yes
    shift
fi

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    usage
    exit 2
fi

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
PROJECT_ROOT=$(cd "${SCRIPT_DIR}/../.." && pwd)
POLICY_INPUT=$1
OUTPUT_INPUT=${2:-dist}

case "$POLICY_INPUT" in
    /*) POLICY_DIR=$POLICY_INPUT ;;
    *) POLICY_DIR="${PROJECT_ROOT}/${POLICY_INPUT}" ;;
esac

case "$OUTPUT_INPUT" in
    /*) OUTPUT_DIR=$OUTPUT_INPUT ;;
    *) OUTPUT_DIR="${PROJECT_ROOT}/${OUTPUT_INPUT}" ;;
esac

POLICY_DIR=$(realpath "$POLICY_DIR")
OUTPUT_DIR=$(realpath -m "$OUTPUT_DIR")
MANIFEST="${POLICY_DIR}/Cargo.toml"
COMPATIBILITY="${POLICY_DIR}/compatibility.toml"
if [ ! -f "$MANIFEST" ]; then
    echo "Error: policy manifest not found: ${MANIFEST}" >&2
    exit 1
fi
if [ ! -f "${POLICY_DIR}/README.md" ]; then
    echo "Error: policy README not found: ${POLICY_DIR}/README.md" >&2
    exit 1
fi
if [ ! -f "$COMPATIBILITY" ]; then
    echo "Error: policy compatibility declaration not found: ${COMPATIBILITY}" >&2
    exit 1
fi

python3 "${PROJECT_ROOT}/tools/check_policy.py" "$POLICY_DIR"

METADATA=$(
    cargo metadata --no-deps --format-version 1 --manifest-path "$MANIFEST" |
        python3 -c '
import json
import sys

data = json.load(sys.stdin)
manifest = sys.argv[1]
package = next(pkg for pkg in data["packages"] if pkg["manifest_path"] == manifest)
binaries = [
    target["name"] for target in package["targets"] if "bin" in target["kind"]
]
if len(binaries) != 1:
    raise SystemExit("policy package must define exactly one binary target")
hub = package.get("metadata", {}).get("scx-hub")
required = {
    "config",
    "readiness",
    "min_supervisor",
    "requires_sched_ext",
    "requires_btf",
}
if not isinstance(hub, dict) or not required.issubset(hub):
    missing = sorted(required - set(hub or {}))
    raise SystemExit(
        "missing [package.metadata.scx-hub] values: " + ", ".join(missing)
    )
if hub["readiness"] not in {"process", "status-file"}:
    raise SystemExit("scx-hub readiness must be process or status-file")
result = {
    "name": package["name"],
    "version": package["version"],
    "description": package.get("description") or "",
    "license": package.get("license") or "",
    "repository": package.get("repository") or "",
    "binary": binaries[0],
    "target_directory": data["target_directory"],
    "hub": hub,
}
if not result["license"]:
    raise SystemExit("policy package must declare an SPDX license expression")
print(json.dumps(result, separators=(",", ":")))
' "$(realpath "$MANIFEST")"
)

readarray -t PACKAGE_VALUES < <(
    python3 -c '
import json
import sys

data = json.loads(sys.argv[1])
print(data["name"])
print(data["version"])
print(data["binary"])
print(data["hub"]["config"])
print(data["target_directory"])
' "$METADATA"
)

PACKAGE_NAME=${PACKAGE_VALUES[0]}
PACKAGE_VERSION=${PACKAGE_VALUES[1]}
BINARY_NAME=${PACKAGE_VALUES[2]}
CONFIG_NAME=${PACKAGE_VALUES[3]}
TARGET_DIRECTORY=${PACKAGE_VALUES[4]}
if [ ! -f "${POLICY_DIR}/${CONFIG_NAME}" ]; then
    echo "Error: declared policy config not found: ${POLICY_DIR}/${CONFIG_NAME}" >&2
    exit 1
fi

ARCH=$(uname -m)
TARGET=$(rustc -vV | sed -n 's/^host: //p')
CARGO_VERSION=$(cargo -V)
RUSTC_VERSION=$(rustc -V)
CLANG_VERSION=$(clang --version 2>/dev/null | sed -n '1p' || true)
BPFTOOL_VERSION=$(bpftool version 2>/dev/null | sed -n '1p' || true)
SOURCE_REVISION=${SOURCE_REVISION:-}
BUILD_ID="${PACKAGE_NAME}-${PACKAGE_VERSION}"

mkdir -p "$OUTPUT_DIR"
WORK_DIR=$(mktemp -d)
trap 'rm -rf "$WORK_DIR"' EXIT

SOURCE_CARGO_HOME="${CARGO_HOME:-${HOME}/.cargo}"
PACKAGE_CARGO_HOME="${WORK_DIR}/package-cargo-home"
mkdir -p "${PACKAGE_CARGO_HOME}/registry/src"
for registry_part in cache index; do
    if [ -e "${SOURCE_CARGO_HOME}/registry/${registry_part}" ]; then
        ln -s "${SOURCE_CARGO_HOME}/registry/${registry_part}" \
            "${PACKAGE_CARGO_HOME}/registry/${registry_part}"
    fi
done

echo "==> Building ${PACKAGE_NAME} ${PACKAGE_VERSION}"
cargo build --release --locked --manifest-path "$MANIFEST"

BINARY_PATH="${TARGET_DIRECTORY}/release/${BINARY_NAME}"
if [ ! -x "$BINARY_PATH" ]; then
    echo "Error: expected binary not found: ${BINARY_PATH}" >&2
    exit 1
fi

SOURCE_ROOT="${WORK_DIR}/${BUILD_ID}-source"
mkdir -p "$SOURCE_ROOT"
cp -a "${POLICY_DIR}/." "$SOURCE_ROOT/"
# The policy build above creates this directory inside its standalone
# workspace. Build outputs are never source-package inputs.
rm -rf "${SOURCE_ROOT}/target"
cp "${PROJECT_ROOT}/LICENSE" "${SOURCE_ROOT}/"
cp -a "${PROJECT_ROOT}/LICENSES" "${SOURCE_ROOT}/"

cat >"${SOURCE_ROOT}/BUILD.md" <<EOF
<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# Build ${PACKAGE_NAME}

\`\`\`bash
cargo build --release --locked -p ${PACKAGE_NAME}
\`\`\`

The resulting binary is \`target/release/${BINARY_NAME}\`.
EOF

if [ "$VENDOR_DEPS" = "yes" ]; then
    echo "==> Vendoring registry dependencies"
    mkdir -p "${SOURCE_ROOT}/.cargo"
    (
        cd "$SOURCE_ROOT"
        CARGO_HOME="$SOURCE_CARGO_HOME" \
            cargo vendor --locked vendor >>.cargo/config.toml
    )
    cat >>"${SOURCE_ROOT}/BUILD.md" <<'EOF'

Registry dependencies are included in `vendor/`. The `.cargo/config.toml`
file directs Cargo to those sources, so the package can be built offline with
an empty Cargo cache.
EOF
else
    cat >>"${SOURCE_ROOT}/BUILD.md" <<'EOF'

This archive contains the policy workspace but does not vendor crates.io
dependencies. `--offline` builds require those dependencies to be present in
the local Cargo cache. Generate a fully offline archive with
`package_policy.sh --vendor`.
EOF
fi

echo "==> Verifying standalone source package"
if [ "$VENDOR_DEPS" = "yes" ]; then
    mkdir -p "${WORK_DIR}/empty-cargo-home"
    (
        cd "$SOURCE_ROOT"
        CARGO_HOME="${WORK_DIR}/empty-cargo-home" \
        CARGO_TARGET_DIR="${WORK_DIR}/source-target" \
            cargo build --release --locked --offline -p "$PACKAGE_NAME"
    )
else
    CARGO_HOME="$PACKAGE_CARGO_HOME" \
    CARGO_TARGET_DIR="${WORK_DIR}/source-target" \
        cargo build --release --locked --offline \
            --manifest-path "${SOURCE_ROOT}/Cargo.toml" -p "$PACKAGE_NAME"
fi

SOURCE_ARCHIVE="${OUTPUT_DIR}/${BUILD_ID}-source.tar.gz"
tar -C "$WORK_DIR" -czf "$SOURCE_ARCHIVE" "${BUILD_ID}-source"

BINARY_ROOT="${WORK_DIR}/${BUILD_ID}-${ARCH}"
mkdir -p "${BINARY_ROOT}/bin" "${BINARY_ROOT}/config" "${BINARY_ROOT}/LICENSES"
install -m 0755 "$BINARY_PATH" "${BINARY_ROOT}/bin/${BINARY_NAME}"
cp "${POLICY_DIR}/${CONFIG_NAME}" "${BINARY_ROOT}/config/"
cp "${PROJECT_ROOT}/LICENSES/"*.txt "${BINARY_ROOT}/LICENSES/"
cp "${POLICY_DIR}/README.md" "${BINARY_ROOT}/README.md"

BINARY_ARCHIVE="${OUTPUT_DIR}/${BUILD_ID}-${ARCH}.tar.gz"
tar -C "$WORK_DIR" -czf "$BINARY_ARCHIVE" "${BUILD_ID}-${ARCH}"

HUB_MANIFEST="${OUTPUT_DIR}/${BUILD_ID}.manifest.json"
RENDER_ARGS=(
    --metadata "$METADATA"
    --binary-archive "$BINARY_ARCHIVE"
    --source-archive "$SOURCE_ARCHIVE"
    --architecture "$ARCH"
    --target "$TARGET"
    --cargo-version "$CARGO_VERSION"
    --rustc-version "$RUSTC_VERSION"
    --clang-version "$CLANG_VERSION"
    --bpftool-version "$BPFTOOL_VERSION"
    --source-revision "$SOURCE_REVISION"
    --compatibility "$COMPATIBILITY"
    --output "$HUB_MANIFEST"
)
if [ "$VENDOR_DEPS" = "yes" ]; then
    RENDER_ARGS+=(--vendored)
fi
python3 "${SCRIPT_DIR}/render_policy_manifest.py" "${RENDER_ARGS[@]}"

CHECKSUM_FILE="${OUTPUT_DIR}/${BUILD_ID}.sha256"
(
    cd "$OUTPUT_DIR"
    sha256sum \
        "$(basename "$BINARY_ARCHIVE")" \
        "$(basename "$SOURCE_ARCHIVE")" \
        "$(basename "$HUB_MANIFEST")" \
        >"$(basename "$CHECKSUM_FILE")"
)

echo "==> Created:"
echo "    ${BINARY_ARCHIVE}"
echo "    ${SOURCE_ARCHIVE}"
echo "    ${HUB_MANIFEST}"
echo "    ${CHECKSUM_FILE}"
echo "==> Verify with:"
echo "    (cd ${OUTPUT_DIR} && sha256sum -c ${BUILD_ID}.sha256)"
