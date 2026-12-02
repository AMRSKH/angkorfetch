# AngkorFetch Development Guide

This guide covers building, testing, linting, and contributing to the AngkorFetch core codebase.

## Prerequisites

To develop AngkorFetch locally, you will need:

* **Rust stable** (edition 2021): Install via [rustup.rs](https://rustup.rs/)
* **Cargo**: Included with standard Rust toolchain
* **Git**: Required for version control
* **Python 3.x**: Required for running the package manifest sync tests and verification checks

## Project Structure

```text
angkorfetch/
├── src/
│   └── main.rs                  # Core CLI logic, OS detection, hardware queries, banner rendering
├── Cargo.toml                   # Project metadata and release profile configuration
├── Cargo.lock                   # Pinned dependency graph
├── Formula/
│   └── angkorfetch.rb           # Homebrew formula (generated from template)
├── flatpak/
│   ├── io.github.AMRSKH.angkorfetch.yml           # Flatpak build manifest
│   └── io.github.AMRSKH.angkorfetch.metainfo.xml  # AppStream metainfo
├── linux/
│   ├── arch/
│   │   ├── PKGBUILD             # Arch Linux / AUR package specification
│   │   └── build-arch.sh        # Arch Linux makepkg helper
│   ├── deb/
│   │   └── build-deb.sh         # Debian/Ubuntu .deb package generation script
│   └── rpm/
│       ├── angkorfetch.spec     # RPM package specification
│       └── build-rpm.sh         # Fedora/RHEL .rpm build helper
├── snap/
│   └── snapcraft.yaml           # Snapcraft manifest
├── winget-pkgs/
│   └── manifests/a/AMRSKH/AngkorFetch/
│       └── <version>/           # WinGet YAML manifests (version, installer, locale)
├── scripts/
│   ├── sync_package_manifests.py       # Syncs package checksums and manifests post-release
│   └── test_sync_package_manifests.py  # Unit test suite for manifest automation
├── docs/
│   ├── DEVELOPMENT.md           # This development guide
│   ├── PACKAGING.md             # Package management & distribution guide
│   ├── RELEASING.md             # Release procedures and CI architecture
│   └── MAINTAINING.md           # Repository owner operational guide
├── CONTRIBUTING.md               # External contributor guidelines
└── README.md                    # Primary user-facing documentation
```

## Build

### Debug Build
```bash
cargo build
```
The binary will be located at `target/debug/angkorfetch` (`target/debug/angkorfetch.exe` on Windows).

### Optimized Release Build
```bash
cargo build --release
```
The optimized binary will be located at `target/release/angkorfetch` (`target/release/angkorfetch.exe` on Windows).
The release profile activates:
- `opt-level = 3` (maximum speed)
- `lto = true` (link-time optimization across all crates)
- `codegen-units = 1` (maximum whole-program optimization)
- `strip = true` (removes debug symbols to minimize binary size)

## Testing

AngkorFetch maintains automated unit tests covering logo layout, ANSI color gradient calculations, terminal width wrapping, and packaging synchronizations.

### Run Rust Test Suite
```bash
cargo test --locked
```

### Run Package Manifest Automation Tests
```bash
python -m unittest discover -s scripts -p "test_*.py"
```

### Validate Homebrew Formula Shape
```bash
python scripts/sync_package_manifests.py --check
```

## Formatting & Code Quality

Before opening a pull request, verify that the code satisfies formatting and static analysis rules:

### Code Formatting
```bash
cargo fmt --check
```
To reformat automatically:
```bash
cargo fmt
```

### Clippy Linting
```bash
cargo clippy --all-targets --all-features -- -D warnings
```

### Pre-commit Hook
`.githooks/pre-commit` runs the checks above (and the package manifest checks) for the
files you stage, and aborts the commit on failure. Enable it once per clone:
```bash
git config core.hooksPath .githooks
```

## Platform-Specific Architecture

AngkorFetch reads native OS APIs directly rather than querying external shells or interpreters whenever possible:

1. **Windows**:
   - Query OS metrics via Windows Registry (`SOFTWARE\Microsoft\Windows NT\CurrentVersion`).
   - Query hardware, motherboard, BIOS, and GPU through Windows CIM / WMI calls (`Get-CimInstance`).
   - Screen resolution determined via GDI `GetDeviceCaps`.
   - Power state determined via Win32 `GetSystemPowerStatus`.

2. **Linux**:
   - Query `/sys/class/dmi/id/` for BIOS, product name, board vendor, and chassis data.
   - Query `/sys/class/power_supply/` for battery status and capacity.
   - Query `/sys/block/` for physical disks and NVMe/SATA models.
   - Display resolution queried via `xrandr` (X11), then `wlr-randr` (Wayland), then the kernel DRM mode list in `/sys/class/drm`.
   - Packages queried across native package managers (`dpkg`, `rpm`, `pacman`, `apk`, `flatpak`, `snap`).
   - Environment and cgroup limits:
     - `/proc/self/cgroup` for the cgroup path of the current process.
     - `/sys/fs/cgroup` for cgroup v2 (`cpu.max`, `cpuset.cpus.effective`, `memory.max`, `memory.current`, `memory.swap.max`, `cpu.stat`) and cgroup v1 (`cpu.cfs_quota_us` + `cpu.cfs_period_us`, `cpuset.cpus`, `memory.limit_in_bytes`, `memory.usage_in_bytes`, `memory.memsw.limit_in_bytes` + `memory.memsw.usage_in_bytes`, `cpuacct.usage`).
     - `/proc/self/status` for `Uid` (real and effective UID) and `NoNewPrivs`.
     - `/proc/sys/kernel/osrelease` + `/proc/version` for WSL/WSL2, and `/proc/cpuinfo` for the `hypervisor` flag (the CPU model row comes from `sysinfo`), with `/sys/class/dmi/id/sys_vendor` and `product_name` for VM/VPS detection.
     - `/proc/self/mountinfo` for container and Kubernetes markers.
     - `/sys/bus/pci/devices` (display class `0x03`) as the GPU fallback when `lspci` provides no adapter name. A complete scan with no visible display adapter reports `None`; an incomplete scan with no match reports `N/A`. `/dev/dri` and `/dev/nvidia0` are used as container GPU-access signals.
     - Marker files `/.dockerenv` and `/run/.containerenv`; marker variables `KUBERNETES_SERVICE_HOST`, the Jupyter markers `JUPYTER_RUNTIME_DIR`, `JPY_PARENT_PID`, `JUPYTER_SERVER_URL`, `JUPYTER_SERVER_ROOT`, and `JUPYTER_PORT` (names only, never values, and `JUPYTER_TOKEN` is never read), plus `USER`/`LOGNAME` for the `User` row when available.

3. **macOS**:
   - Query sysctl (`hw.model`, `machdep.cpu.brand_string`).
   - Query `system_profiler` for graphics display, memory topology, and hardware IDs.
   - Query `pmset` and `ioreg` for battery cycles, power status, and Wi-Fi interface.

### Environment and Resource Limits (Linux)

Environment detection and resource limits are Linux-only and `cfg`-gated. Missing values are labelled `N/A` across all platforms.

- **I/O stays in two small readers.** `collect_limits()` is the one collector for detection and limits, reading the files listed above with `std::fs`; `cgroup_cpu_sample()` is the single reader behind the two `cpu.stat`/`cpuacct.usage` samples taken around the existing 200 ms window in `main()`. Neither adds a subprocess or a crate, and `nvidia-smi` remains the only optional probe it already was.
- **Parsers are pure.** Every format is handled by a `parse_*` helper that takes a `&str` or a slice of values and returns an `Option`, so every `parse_*` parser and formatter is unit-tested on every host; the Linux file I/O itself is not executed by the test suite on Windows.
- **One row planner.** `resource_rows()` decides the `Host`/`Limit` rows and emits a limit row only when the limit is finite and smaller than the host value, so a physical machine or a full VPS never shows duplicate Host/Limit pairs.
- **Best-effort, no panics.** A missing, unreadable, or malformed file (or an unknown vendor string) leaves the field empty, which drops the row or reports `N/A`; nothing aborts the run.

## Core Design Principles

- **Zero runtime overhead**: Only 3 dependencies allowed: `sysinfo`, `colored`, and `terminal_size`. Do not add heavy crates.
- **Graceful degradation**: Never crash or panic on missing hardware or permission denials. If a field cannot be determined, output `N/A`.
- **Preserve terminal adaptability**: Maintain the adaptive banner logic that selects 24-bit truecolor or 16-color gradients and adjusts ASCII width based on terminal size.
