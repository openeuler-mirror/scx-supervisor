#!/usr/bin/env python3
# SPDX-License-Identifier: MulanPSL-2.0

"""Validate that a policy is standalone and declares its BPF ABI exactly."""

from __future__ import annotations

import argparse
import hashlib
import re
import sys
import tomllib
from pathlib import Path


CONFIG_RE = re.compile(r"^CONFIG_[A-Z0-9_]+$")
KFUNC_CALL_RE = re.compile(r"\b(scx_bpf_[A-Za-z0-9_]+)\s*\(")


def normalized_type(value: str) -> str:
    value = " ".join(value.strip().split())
    value = re.sub(r"\s*\*\s*", " *", value)
    return value


def strip_c_comments(value: str) -> str:
    value = re.sub(r"/\*.*?\*/", "", value, flags=re.DOTALL)
    return re.sub(r"//.*", "", value)


def parse_parameter(value: str) -> tuple[str, str]:
    value = value.strip()
    match = re.match(r"^(.*?)([A-Za-z_][A-Za-z0-9_]*)$", value)
    if not match:
        raise ValueError(f"cannot parse parameter: {value}")
    return match.group(2), normalized_type(match.group(1))


def read_kfunc_prototype(path: Path, name: str) -> tuple[str, list[tuple[str, str]]]:
    text = path.read_text()
    pattern = re.compile(
        rf"(?m)^\s*([^\n;]+?)\s+{re.escape(name)}\s*\(([^;]*)\)\s*__ksym\s*;"
    )
    match = pattern.search(text)
    if not match:
        raise ValueError(f"prototype for {name} not found in {path}")
    return_type = normalized_type(match.group(1))
    raw_parameters = match.group(2).strip()
    parameters = []
    if raw_parameters and raw_parameters != "void":
        parameters = [parse_parameter(item) for item in raw_parameters.split(",")]
    return return_type, parameters


def validate(policy: Path, repository: Path) -> list[str]:
    errors: list[str] = []
    required = [
        "Cargo.toml",
        "Cargo.lock",
        "README.md",
        "compatibility.toml",
        "src/policy_contract.rs",
    ]
    for relative in required:
        if not (policy / relative).is_file():
            errors.append(f"missing {relative}")
    if errors:
        return errors

    cargo = tomllib.loads((policy / "Cargo.toml").read_text())
    if "workspace" not in cargo:
        errors.append("Cargo.toml must define [workspace] for an independent lock file")
    package = cargo.get("package", {})
    rust_version = package.get("rust-version")
    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        for dependency, declaration in cargo.get(section, {}).items():
            if not isinstance(declaration, dict) or "path" not in declaration:
                continue
            dependency_path = (policy / declaration["path"]).resolve()
            if not dependency_path.is_relative_to(policy):
                errors.append(f"{section}.{dependency} escapes the policy directory")
    hub = package.get("metadata", {}).get("scx-hub", {})
    config = hub.get("config")
    if not config or not (policy / config).is_file():
        errors.append("[package.metadata.scx-hub].config must name an existing file")

    canonical_contract = repository / "packaging/templates/policy_contract.rs"
    if canonical_contract.is_file():
        if (policy / "src/policy_contract.rs").read_bytes() != canonical_contract.read_bytes():
            errors.append("src/policy_contract.rs is not the canonical Policy Contract snapshot")

    compatibility = tomllib.loads((policy / "compatibility.toml").read_text())
    if compatibility.get("schema_version") != 1:
        errors.append("compatibility.toml schema_version must be 1")
    if compatibility.get("build", {}).get("rust_min") != rust_version:
        errors.append("build.rust_min must equal Cargo.toml package.rust-version")

    kernel = compatibility.get("kernel", {})
    for field in ("required_configs", "recommended_configs"):
        values = kernel.get(field)
        if not isinstance(values, list):
            errors.append(f"kernel.{field} must be an array")
            continue
        for value in values:
            if not isinstance(value, str) or not CONFIG_RE.fullmatch(value):
                errors.append(f"invalid kernel config name in kernel.{field}: {value!r}")
    if "minimum" in kernel or "min_version" in kernel:
        errors.append("kernel compatibility must be capability based, not a release minimum")

    bpf = compatibility.get("bpf", {})
    source_files = bpf.get("source_files", [])
    calls: set[str] = set()
    for relative in source_files:
        source = policy / relative
        if not source.is_file():
            errors.append(f"BPF source does not exist: {relative}")
            continue
        calls.update(KFUNC_CALL_RE.findall(strip_c_comments(source.read_text())))

    declarations = bpf.get("kfuncs", [])
    if bpf.get("kfunc_count") != len(declarations):
        errors.append("bpf.kfunc_count does not equal the number of [[bpf.kfuncs]] entries")
    declared_names = {item.get("name") for item in declarations}
    if calls != declared_names:
        errors.append(
            "direct scx kfunc calls do not match compatibility.toml: "
            f"source={sorted(calls)}, declared={sorted(str(x) for x in declared_names)}"
        )
    if source_files:
        if hub.get("requires_sched_ext") is not True:
            errors.append("a BPF policy must set requires_sched_ext = true")
        if hub.get("requires_btf") is not True:
            errors.append("a BPF policy must set requires_btf = true")

    for item in declarations:
        name = item.get("name", "")
        prototype_source = item.get("prototype_source", "")
        source = policy / prototype_source
        if not source.is_file():
            errors.append(f"{name}: prototype source does not exist: {prototype_source}")
            continue
        try:
            actual_return, actual_parameters = read_kfunc_prototype(source, name)
        except ValueError as error:
            errors.append(str(error))
            continue
        declared_return = normalized_type(item.get("return_type", ""))
        declared_parameters = [
            (parameter.get("name", ""), normalized_type(parameter.get("type", "")))
            for parameter in item.get("parameters", [])
        ]
        if declared_return != actual_return:
            errors.append(
                f"{name}: return type differs: declared={declared_return}, source={actual_return}"
            )
        if declared_parameters != actual_parameters:
            errors.append(
                f"{name}: parameters differ: declared={declared_parameters}, "
                f"source={actual_parameters}"
            )

    if (policy / "third_party/scx").is_dir():
        snapshot = policy / "third_party/scx"
        for relative in ("UPSTREAM.md", "SNAPSHOT.toml", "FILES.sha256"):
            if not (policy / "third_party/scx" / relative).is_file():
                errors.append(f"third_party/scx must contain {relative}")
        checksums = snapshot / "FILES.sha256"
        if checksums.is_file():
            for line in checksums.read_text().splitlines():
                digest, separator, relative = line.partition("  ")
                candidate = snapshot / relative.removeprefix("./")
                if not separator or not candidate.is_file():
                    errors.append(f"invalid scx snapshot checksum entry: {line}")
                    continue
                actual = hashlib.sha256(candidate.read_bytes()).hexdigest()
                if actual != digest:
                    errors.append(f"scx snapshot checksum differs: {relative}")

    return errors


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("policies", nargs="+", type=Path)
    args = parser.parse_args()
    repository = Path(__file__).resolve().parent.parent
    failed = False
    for policy in args.policies:
        policy = policy.resolve()
        errors = validate(policy, repository)
        if errors:
            failed = True
            print(f"{policy}:", file=sys.stderr)
            for error in errors:
                print(f"  ERROR: {error}", file=sys.stderr)
        else:
            print(f"OK: {policy}")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
