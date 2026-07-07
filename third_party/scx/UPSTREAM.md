<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# sched-ext/scx Repository-level Record

Upstream project: <https://github.com/sched-ext/scx>

The repository-level `third_party/scx` directory does not provide build-time
path dependencies to policies. It is reserved for repository-wide provenance,
license material and downstream patch records.

Every policy owns its build inputs. A policy that carries sched-ext/scx source
must record the version, tag, commit, imported paths, local changes and license
information below its own `third_party/scx/UPSTREAM.md`. Its
`third_party/scx/SNAPSHOT.toml` explains why each imported component is kept,
and `FILES.sha256` makes the snapshot content auditable.

The current reference snapshot is maintained under
`policies/scx-simple/third_party/scx/`. Its declared crate version is 1.0.21;
the original import did not record an exact upstream commit, and that gap is
explicitly preserved instead of inventing provenance.
