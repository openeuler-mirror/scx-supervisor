<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# scx-supervisor

`scx-supervisor` manages Linux
[sched_ext](https://github.com/sched-ext/scx) schedulers as independent policy
processes. The supervisor does not load BPF or depend on a specific policy
implementation.

## Components

- `scx-supervisord`: process lifecycle, readiness, recovery, and switching.
- `scx-policyctl`: official client for Control Protocol v1.
- `scx_control_protocol`: typed protocol shared with clients such as
  `scx_hub`.
- `scx_policy_sdk`: core-side Rust reference and compatibility tests for Policy Contract v1.
- `policies/template`: minimal buildable policy process template.
- `scx_simple`: the single reference sched_ext policy.

Each policy package carries its own Rust dependency choices and is published
as a complete source package.

```text
scx-policyctl / scx_hub
          |
          | JSON Lines over a Unix socket
          v
  scx-supervisord
          |
          | --config, signals, exit codes, readiness file
          v
   policy processes
          |
          | optional implementation dependency
          v
 scx_utils / libbpf / BPF
```

Policies may be written in any language. Rust policies carry a local
`policy_contract.rs` snapshot, so exported policy sources never depend on a
path in this repository.

## Build

Build and test the core without a BPF toolchain:

```bash
cargo build
cargo test
```

Build the reference policy:

```bash
cargo build --locked --manifest-path policies/scx-simple/Cargo.toml
```

The reference policy requires `clang`, `libbpf`, `bpftool`, and readable
kernel BTF at `/sys/kernel/btf/vmlinux`. A generated header can be supplied
instead:

```bash
VMLINUX_H=/path/to/vmlinux.h \
  cargo build --locked --manifest-path policies/scx-simple/Cargo.toml
```

Validate all policy declarations independently:

```bash
tools/check_policy.py policies/template policies/scx-simple
```

## Run

The example configuration starts the supervisor in `idle` state, so the core
can be installed without a policy:

```bash
sudo target/debug/scx-supervisord --config service/scx-supervisor.toml
sudo target/debug/scx-policyctl status
```

After installing or building `scx_simple`, update its binary path in
`service/scx-supervisor.toml` and run:

```bash
sudo target/debug/scx-policyctl start simple
```

## Documentation

- [架构、控制协议与策略契约](docs/ARCHITECTURE.md)
- [策略与开发者指南](docs/POLICY_DEVELOPMENT.md)
- [scx_hub设计与包格式](docs/SCX_HUB.md)
- [Contributing](CONTRIBUTING.md)
- [Security Policy](SECURITY.md)

## Repository Layout

```text
crates/             core server, client, protocol, and contract reference
policies/           developer template and reference policies
third_party/scx/    repository-level provenance and patch references only
service/            daemon configuration and systemd unit
packaging/          RPM files and build/package scripts
```

## Policy Development

Start with the minimal template when implementing Policy Contract v1:

```bash
tools/new_policy.sh scx-my-policy
cargo build --locked --manifest-path policies/scx-my-policy/Cargo.toml
```

Use `policies/scx-simple` when a complete sched_ext BPF build example is
required.

Policy compatibility is capability based. Check the source declaration and a
target host without relying on a kernel release number:

```bash
tools/check_policy.py policies/scx-simple
sudo tools/check_kernel_compat.py policies/scx-simple
```

Create binary and self-contained source archives for a policy:

```bash
packaging/scripts/package_policy.sh policies/scx-simple dist
(cd dist && sha256sum -c scx_simple-0.2.0.sha256)
```

Add `--vendor` to include crates.io dependencies for a genuinely offline
source build. Each package set also includes a draft
[scx_hub Manifest](docs/SCX_HUB.md).

## License

Licensing is declared per file with SPDX identifiers.

- Original core components: `MulanPSL-2.0`.
- Code copied or derived from sched-ext/Linux: `GPL-2.0-only` or the
  dual-license expression retained in each file.

The core supervisor and client do not link to the GPL policy implementation
libraries. See `LICENSE`, `LICENSES/`, and
[`third_party/scx/UPSTREAM.md`](third_party/scx/UPSTREAM.md).
