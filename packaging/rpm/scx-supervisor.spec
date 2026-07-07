# SPDX-License-Identifier: MulanPSL-2.0

Name:           scx-supervisor
Version:        0.2.0
Release:        1%{?dist}
Summary:        Process supervisor for Linux sched_ext policies

License:        MulanPSL-2.0
Source0:        %{name}-%{version}.tar.gz

%define debug_package %{nil}

BuildRequires:  rust
BuildRequires:  cargo
BuildRequires:  clang
BuildRequires:  llvm
BuildRequires:  bpftool
BuildRequires:  elfutils-libelf-devel
BuildRequires:  zlib-devel
BuildRequires:  systemd-rpm-macros

Recommends:     %{name}-policy-simple%{?_isa} = %{version}-%{release}

%description
scx-supervisor manages sched_ext policy processes. The core package contains
the scx-supervisord service, the scx-policyctl client, configuration, and the
versioned control and policy-process contracts. It does not contain BPF policy
implementations.

%package policy-simple
Summary:        Reference sched_ext policy for scx-supervisor
License:        MulanPSL-2.0 AND GPL-2.0-only
Requires:       %{name}%{?_isa} = %{version}-%{release}

%description policy-simple
The scx_simple reference policy demonstrates Policy Contract v1 and the
sched_ext BPF build flow. It includes code derived from sched-ext/scx.

%prep
%autosetup -n %{name}-%{version}

%build
# Core build: no BPF, clang, libbpf, or kernel BTF is required.
cargo build --release

# Reference policy build: requires the sched_ext BPF toolchain.
cargo build --release --locked --manifest-path policies/scx-simple/Cargo.toml

%install
install -d -m 0755 %{buildroot}%{_libexecdir}/scx-supervisor
install -d -m 0755 %{buildroot}%{_bindir}
install -d -m 0755 %{buildroot}%{_unitdir}
install -d -m 0755 %{buildroot}%{_sysconfdir}/scx-supervisor

install -p -m 0755 target/release/scx-supervisord \
    %{buildroot}%{_libexecdir}/scx-supervisor/
install -p -m 0755 target/release/scx-policyctl \
    %{buildroot}%{_bindir}/
install -p -m 0755 policies/scx-simple/target/release/scx_simple \
    %{buildroot}%{_libexecdir}/scx-supervisor/

install -p -m 0644 service/scx-supervisor.toml \
    %{buildroot}%{_sysconfdir}/scx-supervisor/
install -p -m 0644 policies/scx-simple/simple.toml \
    %{buildroot}%{_sysconfdir}/scx-supervisor/
install -p -m 0644 service/scx-supervisord.service \
    %{buildroot}%{_unitdir}/

%post
%systemd_post scx-supervisord.service

%preun
%systemd_preun scx-supervisord.service

%postun
%systemd_postun_with_restart scx-supervisord.service

%files
%license LICENSE LICENSES/MulanPSL-2.0.txt
%{_libexecdir}/scx-supervisor/scx-supervisord
%{_bindir}/scx-policyctl
%{_unitdir}/scx-supervisord.service
%dir %{_sysconfdir}/scx-supervisor
%config(noreplace) %{_sysconfdir}/scx-supervisor/scx-supervisor.toml

%files policy-simple
%license LICENSE LICENSES/GPL-2.0-only.txt LICENSES/BSD-2-Clause.txt
%{_libexecdir}/scx-supervisor/scx_simple
%config(noreplace) %{_sysconfdir}/scx-supervisor/simple.toml

%changelog
* Thu Jun 11 2026 yusj86 <yusj86@chinaunicom.cn> - 0.2.0-1
- Split the core supervisor and reference policy packages
- Add Control Protocol v1 and Policy Contract v1

* Mon Apr 20 2026 yusj86 <yusj86@chinaunicom.cn> - 0.1.0-1
- Initial package
