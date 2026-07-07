<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# Vendored sched-ext/scx Code

Source project: <https://github.com/sched-ext/scx>
Declared upstream crate version: `1.0.21`
Local vendor import date: April 16, 2026

Vendored components:

- `scx-utils`: upstream Rust scheduler utilities.
- `scx-cargo`: upstream BPF build helper.
- `include`: sched_ext and utility BPF headers.
- `scripts/gen_enums.py`: upstream enum generation helper.

## Provenance

The imported `scx-utils` and `scx-cargo` manifests declare version `1.0.21`.
The files first entered this project on April 16, 2026. The project release
tarball intentionally contains no Git history, so this document is the
provenance record shipped to recipients.

The exact upstream Git commit was not recorded by the original import. This is
a known provenance gap: version `1.0.21` identifies the imported release, but
the repository does not claim that every file is byte-for-byte identical to a
specific upstream commit. Do not infer or invent an upstream commit SHA.

## Licensing

The vendored files retain their file-level SPDX identifiers and upstream
copyright notices. The imported Rust crates, build helper, scripts, and BPF
headers are distributed under `GPL-2.0-only`, except for files that carry a
different upstream SPDX expression in their own header. The corresponding
license texts are shipped from the repository-level `LICENSES/` directory:

- `LICENSES/GPL-2.0-only.txt`
- `LICENSES/BSD-2-Clause.txt`

The repository's `MulanPSL-2.0` license does not replace or weaken the
licenses on vendored files. A policy linking or incorporating these
components must declare the resulting applicable license expression.

## Local Changes

Local integration changes currently include:

- Relocation below `third_party/scx/`.
- Workspace-relative Cargo dependency path updates.
- SPDX headers added to the two vendored Cargo manifests.
- The `scx-utils/bpf_h` symlink targets `../include`.
- Removed `cpufreqmgr_test.rs` and `cpufreqmgr_extended_test.rs`; neither file
  was referenced by the vendored crate's module tree, so neither was compiled
  or executed.

No broad relicensing has been performed. All upstream SPDX identifiers and
copyright notices must be retained.

## Future Updates

Every future vendor update must record:

1. Upstream commit SHA.
2. Import date.
3. Paths imported or removed.
4. Local patches applied after import.
5. License changes, if any.
