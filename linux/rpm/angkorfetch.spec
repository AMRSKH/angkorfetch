Name:     angkorfetch
Version:  1.2.2
Release:  1%{?dist}
Summary:  A fast, cross-platform system fetch tool

License:  MIT
URL:      https://github.com/AMRSKH/angkorfetch
Source0:  %{url}/archive/v%{version}.tar.gz

BuildRequires: cargo
Requires:      gcc-c++

%description
AngkorFetch is a fast, cross-platform system-info ("fetch") tool for
Windows, Linux, and macOS, written in Rust. It displays system
information (OS, CPU, GPU, memory, disk, network, battery, etc.)
in a colorful terminal output.

%prep
%setup -q

%build
cargo build --release --locked

%install
install -Dm755 target/release/%{name} %{buildroot}%{_bindir}/%{name}
install -Dm644 README.md %{buildroot}%{_docdir}/%{name}/README.md

%files
%{_bindir}/%{name}
%{_docdir}/%{name}/README.md
%license LICENSE

%changelog
* Wed Dec 02 2026 AMRSKH <inforithseyhacambo@gmail.com> - 1.2.2-1
- Container and environment-aware CPU, memory, disk, GPU, and privilege detection (Linux cgroups v1/v2)

* Mon Nov 02 2026 AMRSKH <inforithseyhacambo@gmail.com> - 1.2.1-1
- Fix battery, display, GPU, and package detection on Linux, macOS, and Windows

* Thu Jul 30 2026 AMRSKH <inforithseyhacambo@gmail.com> - 1.1.1-1
- Republish release with the fixed pipeline so .deb and .rpm are attached

* Thu Jul 30 2026 AMRSKH <inforithseyhacambo@gmail.com> - 1.1.0-1
- Fix misaligned ASCII logo and add adaptive banner rendering

* Mon Jul 27 2026 AMRSKH <inforithseyhacambo@gmail.com> - 1.0.1-1
- Initial RPM package
