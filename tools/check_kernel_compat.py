#!/usr/bin/env python3
# SPDX-License-Identifier: MulanPSL-2.0

"""Check a policy's declared kernel config and kfunc ABI against this host."""

from __future__ import annotations

import argparse
import gzip
import re
import subprocess
import sys
import tomllib
from pathlib import Path


HEADER_RE = re.compile(r"^\[(\d+)\] ([A-Z_]+) '([^']*)'(.*)$")
TYPE_ID_RE = re.compile(r"type_id=(\d+)")
RETURN_ID_RE = re.compile(r"ret_type_id=(\d+)")
PARAMETER_RE = re.compile(r"^\s+'([^']*)' type_id=(\d+)")


def normalize_type(value: str) -> str:
    value = " ".join(value.strip().split())
    return re.sub(r"\s*\*\s*", " *", value)


def read_kernel_config(path: Path | None) -> dict[str, str]:
    candidates = [path] if path else [Path("/proc/config.gz"), Path(f"/boot/config-{Path('/proc/sys/kernel/osrelease').read_text().strip()}")]
    for candidate in candidates:
        if candidate is None or not candidate.is_file():
            continue
        if candidate.suffix == ".gz":
            with gzip.open(candidate, "rt") as stream:
                lines = stream.readlines()
        else:
            lines = candidate.read_text().splitlines()
        result = {}
        for line in lines:
            if line.startswith("CONFIG_") and "=" in line:
                name, value = line.strip().split("=", 1)
                result[name] = value
        return result
    raise FileNotFoundError("kernel config not found; pass --config /path/to/kernel.config")


def read_btf(path: Path) -> dict[int, dict]:
    command = ["bpftool", "btf", "dump", "file", str(path), "format", "raw"]
    output = subprocess.run(command, check=True, text=True, capture_output=True).stdout
    entries: dict[int, dict] = {}
    current = None
    for line in output.splitlines():
        match = HEADER_RE.match(line)
        if match:
            type_id = int(match.group(1))
            current = {
                "kind": match.group(2),
                "name": match.group(3),
                "details": match.group(4),
                "parameters": [],
            }
            entries[type_id] = current
            continue
        parameter = PARAMETER_RE.match(line)
        if current is not None and parameter:
            current["parameters"].append((parameter.group(1), int(parameter.group(2))))
    return entries


def referenced_type(entry: dict) -> int:
    match = TYPE_ID_RE.search(entry["details"])
    if not match:
        raise ValueError(f"missing type_id for {entry}")
    return int(match.group(1))


def render_type(entries: dict[int, dict], type_id: int) -> str:
    if type_id == 0:
        return "void"
    entry = entries[type_id]
    kind = entry["kind"]
    name = entry["name"]
    if kind in {"TYPEDEF", "INT", "FLOAT"}:
        return name
    if kind == "STRUCT":
        return f"struct {name}"
    if kind == "UNION":
        return f"union {name}"
    if kind == "ENUM" or kind == "ENUM64":
        return f"enum {name}"
    if kind == "PTR":
        return normalize_type(f"{render_type(entries, referenced_type(entry))} *")
    if kind == "CONST":
        return normalize_type(f"const {render_type(entries, referenced_type(entry))}")
    if kind == "VOLATILE":
        return normalize_type(f"volatile {render_type(entries, referenced_type(entry))}")
    if kind == "RESTRICT":
        return render_type(entries, referenced_type(entry))
    raise ValueError(f"unsupported BTF type kind {kind} for id {type_id}")


def kernel_kfuncs(entries: dict[int, dict]) -> dict[str, tuple[str, list[tuple[str, str]]]]:
    result = {}
    for entry in entries.values():
        if entry["kind"] != "FUNC" or not entry["name"].startswith("scx_bpf_"):
            continue
        prototype_id = referenced_type(entry)
        prototype = entries[prototype_id]
        return_match = RETURN_ID_RE.search(prototype["details"])
        if not return_match:
            continue
        return_type = render_type(entries, int(return_match.group(1)))
        parameters = [
            (name, render_type(entries, type_id))
            for name, type_id in prototype["parameters"]
        ]
        result[entry["name"]] = (return_type, parameters)
    return result


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("policy", type=Path)
    parser.add_argument("--config", type=Path)
    parser.add_argument("--btf", type=Path, default=Path("/sys/kernel/btf/vmlinux"))
    args = parser.parse_args()

    compatibility = tomllib.loads((args.policy / "compatibility.toml").read_text())
    errors = []
    try:
        config = read_kernel_config(args.config)
    except (OSError, EOFError) as error:
        errors.append(str(error))
        config = {}
    for name in compatibility["kernel"]["required_configs"]:
        if config.get(name) != "y":
            errors.append(f"required kernel config is not enabled: {name}")
    for name in compatibility["kernel"]["recommended_configs"]:
        if config and config.get(name) != "y":
            print(f"WARNING: recommended kernel config is not enabled: {name}", file=sys.stderr)

    try:
        available = kernel_kfuncs(read_btf(args.btf))
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError) as error:
        errors.append(f"cannot inspect kernel BTF: {error}")
        available = {}

    for declaration in compatibility["bpf"].get("kfuncs", []):
        name = declaration["name"]
        expected = (
            normalize_type(declaration["return_type"]),
            [(item["name"], normalize_type(item["type"])) for item in declaration["parameters"]],
        )
        actual = available.get(name)
        if actual is None:
            errors.append(f"required BPF kfunc is absent: {name}")
        elif actual != expected:
            errors.append(f"BPF kfunc prototype differs: {name}: expected={expected}, kernel={actual}")

    if errors:
        for error in errors:
            print(f"ERROR: {error}", file=sys.stderr)
        return 1
    print(f"Compatible: {args.policy}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
