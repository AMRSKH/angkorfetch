# Changelog

Notable changes to AngkorFetch, newest first. Each release lists what was added, changed, and
fixed; user-facing detail lives in [README.md](README.md) and the data sources are in
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## [1.2.2] - 2026-12-02

### Added

- Linux environment detection from several independent signals (files, cgroup layout, kernel
  strings, DMI, `/proc/cpuinfo`, and named markers). Values: `Docker`, `Podman`, `Kubernetes`,
  `LXC/LXD`, `WSL`/`WSL2`, `Virtual Machine (<vendor>)`, `VPS (<vendor>)`, `Jupyter`, `Physical`,
  `N/A`, combined when true (`Docker / Kubernetes`, `WSL2 / Docker`, `Docker / Jupyter`).
- cgroup v2 and v1 CPU reporting: `cpu.max` and `cpu.cfs_quota_us`/`cpu.cfs_period_us` quotas,
  `cpuset.cpus.effective`/`cpuset.cpus` affinity, fractional allocations such as `0.15 vCPU`,
  and the `Host CPU` / `CPU Limit` rows.
- Container-scoped `CPU Usage` from `cpu.stat` / `cpuacct.usage` sampled around the existing
  200 ms reading window (`50.0% of 0.15 vCPU`, or `7.5% of a core` without a quota).
- Memory limit, usage, free, and swap rows from `memory.max`/`memory.current` and
  `memory.limit_in_bytes`/`memory.usage_in_bytes` (v1 and v2), plus `memory.swap.max`/
  `memory.swap.current` and the `memory.memsw.*` pair.
- `User` (`jovyan (UID 1000)`, plus `EUID` when it differs) and `Privileges` (`root`,
  `Restricted (NoNewPrivs)`, or `Normal`) rows. A `Disk Quota` row is shown only when a quota
  value is actually known; it is omitted rather than printed as unknown.
- ` (no device access)` note on a detected `GPU` when a container cannot see `/dev/dri` or `/dev/nvidia0`.

### Changed

- Version bumped to 1.2.2 in `Cargo.toml` and the `angkorfetch` entry of `Cargo.lock`; no
  dependency was added, removed, or upgraded.
- `Environment` is printed directly after `OS` on Linux, and inserted after `Serial` with
  `--hinfo`. No new command-line flags.
- README and `docs/DEVELOPMENT.md` document the new rows and data sources.
- Every user-visible `Unknown` is now `N/A`, on all platforms, so missing values use one word.
- On Linux, GPU detection falls back to a sysfs PCI scan when `lspci` provides no adapter name.
  A complete scan with no visible display adapter reports `None`; unavailable data reports `N/A`.

### Fixed

- A container with swap disabled shows no `Swap` row instead of a bogus `0 B / 0 B`, and a zero
  memory limit is reported without a percentage instead of dividing by zero.
- Hyper-V and Azure guests are detected from SMBIOS (`Microsoft Corporation` + `Virtual Machine`)
  or an x86 `hypervisor` CPU flag instead of falling back to `Physical`.
- Cloud providers are labelled `VPS (vendor)` rather than `Virtual Machine (vendor)`.
- A Jupyter container that only sets `JUPYTER_SERVER_URL`, `JUPYTER_SERVER_ROOT`, or
  `JUPYTER_PORT` is now detected as `Jupyter` instead of a plain container or Kubernetes
  environment. Marker names are read, never their values.

Aside from `Unknown` becoming `N/A`, Windows and macOS output is unchanged. Linux container and
cgroup behaviour is covered by unit tests with fixtures on Windows, and was confirmed once in a
live Kubernetes/Jupyter pod on 2026-12-02 (`cpu.max 15000 100000` -> `0.15 vCPU`,
`memory.max 536870912` -> `512 MiB`). Docker, Podman, LXC/LXD, WSL2, and bare-metal Linux runs
were not performed for this release, so those rows are the code's documented behaviour, not
captured output.

## [1.2.1]

Previous release, published before this changelog existed; no release notes were recorded.
