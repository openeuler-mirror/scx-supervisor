#!/bin/bash
# SPDX-License-Identifier: MulanPSL-2.0

# Exit on error
set -e

# Configuration
PROJECT_ROOT=$(pwd)
SPEC_FILE="${PROJECT_ROOT}/packaging/rpm/scx-supervisor.spec"
NAME="scx-supervisor"
VERSION="0.2.0"

# Check execution context
if [ ! -f "$SPEC_FILE" ]; then
    echo "Error: Spec file not found at $SPEC_FILE"
    echo "Please run this script from the project root directory."
    exit 1
fi

# Check for required tools
if ! command -v rpmbuild &> /dev/null; then
    echo "Error: 'rpmbuild' not found."
    echo "Please install required packages: sudo dnf install rpm-build rpmdevtools"
    exit 1
fi

# Setup rpmbuild directory structure
RPMBUILD_DIR=${HOME}/rpmbuild
echo "==> Setting up rpmbuild tree at ${RPMBUILD_DIR}..."
mkdir -p ${RPMBUILD_DIR}/{BUILD,RPMS,SOURCES,SPECS,SRPMS}

# Remove stale RPMs from previous builds to avoid mixing old versions
find "${RPMBUILD_DIR}/RPMS" -name "${NAME}*.rpm" -delete 2>/dev/null || true

# Create source tarball
echo "==> Creating source tarball..."
# Use --transform to prefix the directory inside tarball with name-version
# This matches the %setup -q expectation in the spec file
tar --exclude=.git \
    --exclude=.agents \
    --exclude=.claude \
    --exclude=.codex \
    --exclude=target \
    --exclude=.vscode \
    --exclude=output \
    --exclude='*/__pycache__' \
    --transform "s,^\.,${NAME}-${VERSION}," \
    -czf "${RPMBUILD_DIR}/SOURCES/${NAME}-${VERSION}.tar.gz" .

# Copy spec file
echo "==> Copying spec file..."
cp "${SPEC_FILE}" "${RPMBUILD_DIR}/SPECS/"

# Build RPM
echo "==> Building RPM..."
# -bb: Build binary package only
rpmbuild -bb "${RPMBUILD_DIR}/SPECS/$(basename ${SPEC_FILE})"

# Copy artifacts back
echo "==> Copying artifacts to ${PROJECT_ROOT}/output/ ..."
rm -rf "${PROJECT_ROOT}/output"
mkdir -p "${PROJECT_ROOT}/output"
find "${RPMBUILD_DIR}/RPMS" -name "${NAME}*.rpm" -exec cp {} "${PROJECT_ROOT}/output/" \;

echo "=========================================="
echo "Build complete!"
echo "RPMs are located in: ${PROJECT_ROOT}/output/"
ls -lh "${PROJECT_ROOT}/output/"
