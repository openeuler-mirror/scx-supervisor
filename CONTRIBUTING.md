<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# Contributing

## Scope

Keep the project boundaries intact:

- `scx-supervisord` manages policy processes and must remain independent from
  BPF toolchains and GPL policy libraries.
- `scx-policyctl` and other clients use Control Protocol v1.
- Policies implement Policy Contract v1 and own their BPF implementation.

Protocol changes must update the protocol documentation and compatibility
tests. Incompatible changes require a new protocol version.

## Development

Install a stable Rust toolchain with `rustfmt` and `clippy`. Core development
does not require a BPF toolchain:

```bash
cargo fmt --all --check
cargo test
cargo clippy -p scx_control_protocol -p scx_policy_sdk \
    -p scx_supervisord -p scx_policyctl --all-targets -- -D warnings
```

The reference policy additionally requires Clang, libbpf development files,
bpftool, and kernel BTF:

```bash
cargo build --locked --manifest-path policies/scx-simple/Cargo.toml
```

Before submitting a policy, run `tools/check_policy.py <policy-directory>` and
`tools/check_kernel_compat.py <policy-directory>` on every supported kernel,
then build its source package and verify the generated checksums.

## Licensing And Provenance

New original files should use `MulanPSL-2.0` unless another license is
required. Retain upstream copyright and SPDX declarations in copied or
derived files.

Record every new third-party import in an `UPSTREAM.md` file with its source
URL, version or commit, import date, local modifications, and licenses. Do not
change an upstream license merely to match the repository default.

By submitting a contribution, the contributor confirms that they have the
right to submit it under the license declared by the changed files.
