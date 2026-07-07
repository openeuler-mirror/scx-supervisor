#!/usr/bin/env python3
# SPDX-License-Identifier: MulanPSL-2.0

import argparse
import json
import tomllib
from pathlib import Path


def artifact(kind: str, path: Path) -> dict:
    import hashlib

    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return {
        "kind": kind,
        "filename": path.name,
        "size": path.stat().st_size,
        "sha256": digest.hexdigest(),
    }


def nullable(value: str):
    return value or None


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--metadata", required=True)
    parser.add_argument("--binary-archive", required=True, type=Path)
    parser.add_argument("--source-archive", required=True, type=Path)
    parser.add_argument("--architecture", required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--cargo-version", required=True)
    parser.add_argument("--rustc-version", required=True)
    parser.add_argument("--clang-version", default="")
    parser.add_argument("--bpftool-version", default="")
    parser.add_argument("--compatibility", required=True, type=Path)
    parser.add_argument("--source-revision", default="")
    parser.add_argument("--vendored", action="store_true")
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()

    metadata = json.loads(args.metadata)
    compatibility = tomllib.loads(args.compatibility.read_text())
    hub = metadata["hub"]
    kernel = compatibility["kernel"]
    bpf = compatibility["bpf"]
    scx = compatibility["scx"]
    userspace = compatibility["userspace"]
    build_requirements = compatibility["build"]
    document = {
        "schema_version": 1,
        "package": {
            "name": metadata["name"],
            "version": metadata["version"],
            "description": metadata["description"],
            "license": metadata["license"],
        },
        "policy": {
            "binary": metadata["binary"],
            "config": hub["config"],
            "readiness": hub["readiness"],
            "contract_version": 1,
            "min_supervisor": hub["min_supervisor"],
        },
        "platform": {
            "os": "linux",
            "architecture": args.architecture,
            "target": args.target,
            "requires_sched_ext": hub["requires_sched_ext"],
            "requires_btf": hub["requires_btf"],
            "required_kernel_configs": kernel["required_configs"],
            "recommended_kernel_configs": kernel["recommended_configs"],
            "bpf_kfuncs": bpf.get("kfuncs", []),
            "struct_ops_callbacks": bpf.get("struct_ops_callbacks", []),
        },
        "source": {
            "kind": hub["source_kind"],
            "repository": nullable(
                hub.get("upstream_repository", metadata.get("repository", ""))
            ),
            "revision": nullable(args.source_revision),
            "upstream_tag": nullable(hub.get("upstream_tag", "")),
            "adapter": (
                {
                    "name": hub["adapter_name"],
                    "version": hub["adapter_version"],
                }
                if hub.get("adapter_name")
                else None
            ),
            "vendored_dependencies": args.vendored,
        },
        "build": {
            "cargo": args.cargo_version,
            "rustc": args.rustc_version,
            "clang": nullable(args.clang_version),
            "bpftool": nullable(args.bpftool_version),
            "toolchain": {
                "scx_version": scx["version"],
                "scx_tag": scx["tag"],
                "scx_commit": scx["commit"],
                "libbpf_rs": userspace["libbpf_rs"],
                "rust_min": build_requirements["rust_min"],
            },
        },
        "artifacts": [
            artifact("binary", args.binary_archive),
            artifact("source", args.source_archive),
        ],
    }
    args.output.write_text(json.dumps(document, indent=2) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
