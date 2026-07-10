<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# scx_simple

`scx_simple` is the single reference policy for `scx-supervisor`. It
demonstrates:

- sched_ext BPF compilation through a policy-local `third_party/scx`
  snapshot, so the policy can be built on its own after export.
- configuration through `--config <FILE>`.
- graceful `SIGTERM` and `SIGINT` handling.
- Policy Contract v1 status-file readiness.
- periodic policy metrics.

Build:

```bash
cargo build --locked --manifest-path Cargo.toml
```

`compatibility.toml` declares the required kernel config capabilities and the
four directly used sched_ext kfuncs, including exact return and parameter
types. Run `tools/check_policy.py policies/scx-simple` for source validation
and `tools/check_kernel_compat.py policies/scx-simple` on a target host.

Run standalone:

```bash
sudo policies/scx-simple/target/debug/scx_simple \
    --config policies/scx-simple/simple.toml
```

Create release archives:

```bash
packaging/scripts/package_policy.sh policies/scx-simple dist
```

This crate combines original MulanPSL-2.0 code with GPL-2.0-only sched_ext
components. Check the SPDX identifier on each file.
