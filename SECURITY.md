<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# Security Policy

## Supported Versions

Security fixes are provided for the latest published release. Older releases
may be asked to upgrade before a fix is prepared.

## Reporting

Do not open a public issue for a vulnerability that could permit privilege
escalation, arbitrary policy execution, unsafe file replacement, or denial of
service on systems running `scx-supervisord`.

Report it privately to the maintainers through the security reporting feature
of the project's hosting service. If that feature is unavailable, contact the
maintainer address published with the release and prefix the subject with
`[SECURITY] scx-supervisor`.

Include:

- affected version and platform;
- reproduction steps or a minimal proof of concept;
- expected impact;
- whether the issue is already public;
- suggested remediation, if known.

The maintainers will acknowledge a complete report, coordinate a fix and
release date, and credit the reporter unless anonymity is requested. No fixed
response deadline is promised by this community project.

## Trust Boundary

Policies are privileged native executables that may load BPF programs.
Installing a policy from `scx_hub` or another source is equivalent to
installing privileged software. Verify the publisher, manifest, checksums,
license, source archive, and compatibility requirements before installation.
