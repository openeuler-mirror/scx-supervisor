<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# Policy Template

This is the smallest Rust policy process that implements Policy Contract v1.
It intentionally contains no BPF code. Copy it when starting a policy, rename
the package and binary, then replace the marked section in `src/main.rs` with
the scheduler load and attach logic.

Build and run:

```bash
cargo build --locked --manifest-path Cargo.toml
target/debug/scx_policy_template --config policy.toml
```

The unmodified template deliberately exits with code `2` and reports an
`error` status because it has not attached a scheduler. It never reports
`ready`. Replace `load_and_attach_scheduler()` before registering the policy
with `scx-supervisord`.

Create a renamed independent policy workspace with
`tools/new_policy.sh scx-my-policy`. No root workspace change is required.

Before registering the policy with `scx-supervisord`:

1. Keep the `--config <FILE>` command-line interface.
2. Publish `ready` only after BPF is attached.
3. Detach BPF and exit when receiving `SIGTERM`.
4. Preserve the exit codes and readiness behavior in Policy Contract v1.

Use `policies/scx-simple` when a complete sched_ext BPF example is required.
