#!/usr/bin/env python3
# SPDX-License-Identifier: MulanPSL-2.0

from pathlib import Path
import re
import sys


ROOT = Path(__file__).resolve().parent.parent.parent
CHECKED_SUFFIXES = {
    ".c",
    ".h",
    ".md",
    ".py",
    ".rs",
    ".service",
    ".sh",
    ".spec",
    ".toml",
    ".yaml",
    ".yml",
}
SKIP_DIRS = {".git", ".codex", "target", "output"}
SKIP_FILES = {"Cargo.lock", "LICENSE"}
LICENSE_IDS = {"MulanPSL-2.0", "GPL-2.0-only", "BSD-2-Clause"}
SPDX_RE = re.compile(
    r"SPDX-License-Identifier:\s*(.+?)\s*(?:\*/|-->|$)",
    re.MULTILINE,
)


def candidates():
    for path in ROOT.rglob("*"):
        if not path.is_file():
            continue
        if any(part in SKIP_DIRS for part in path.relative_to(ROOT).parts):
            continue
        if path.name in SKIP_FILES or "LICENSES" in path.parts:
            continue
        if path.suffix in CHECKED_SUFFIXES:
            yield path


def main() -> int:
    errors = []
    used_ids = set()

    for path in candidates():
        try:
            head = "\n".join(path.read_text(errors="replace").splitlines()[:8])
        except OSError as err:
            errors.append(f"{path.relative_to(ROOT)}: cannot read: {err}")
            continue

        match = SPDX_RE.search(head)
        if not match:
            errors.append(f"{path.relative_to(ROOT)}: missing SPDX identifier")
            continue

        expression = match.group(1)
        used_ids.update(
            token
            for token in re.findall(r"[A-Za-z0-9.+-]+", expression)
            if token not in {"AND", "OR", "WITH"}
        )

    for license_id in sorted(used_ids):
        if license_id not in LICENSE_IDS:
            errors.append(f"unsupported SPDX identifier in repository: {license_id}")
            continue
        license_path = ROOT / "LICENSES" / f"{license_id}.txt"
        if not license_path.is_file():
            errors.append(f"missing license text: {license_path.relative_to(ROOT)}")

    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1

    print(f"SPDX check passed for {sum(1 for _ in candidates())} files")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
