Author: AI Agent (OpenCode)
Date: 2026-12-02
Task: TASK-013
Status: Completed

# TASK-013: Accurate System & Container Resource Detection

## Objective

Make AngkorFetch report the resources the current environment actually has, instead of
always reporting host hardware. Add environment detection (physical, VM/VPS, Docker,
Podman, Kubernetes, LXC/LXD, WSL2, Jupyter) and cgroup v1/v2 CPU, memory, disk-quota, GPU
visibility, and privilege reporting, while keeping the existing logo, colours, layout,
flags, and cross-platform behaviour.

## Background

`src/main.rs` reads host data only:

- `get_cpu_info` prints `sys.cpus()` count and brand (host, ignores cgroup quota/affinity).
- `get_memory` prints `sys.total_memory()` / `sys.used_memory()` (host, ignores
  `memory.max` / `memory.current`).
- `get_disk` sums all `Disks` totals, so a container reports the whole node disk and no
  storage quota.
- `get_gpu` reports the host adapter even when the container has no device access.
- No environment, privilege, or container-limit rows exist.

A container therefore shows a 30 GiB / 8 vCPU machine when it really has 512 MiB and
0.15 vCPU. The release target is v1.2.2.

## Requirements

1. Environment detection using several independent signals (files, cgroup layout, kernel
   interfaces, env markers). Never classify from hostname alone. Values: Physical,
   Virtual Machine, VPS/VM, Docker, Podman, Kubernetes, LXC/LXD, WSL/WSL2, Jupyter,
   Unknown; combined where true (e.g. `Linux Container / Jupyter`).
2. Linux cgroup v2 and v1 support:
   - CPU: host model and logical cores; cgroup `cpu.max` (v2) / `cpu.cfs_quota_us` +
     `cpu.cfs_period_us` (v1) quota; `cpuset.cpus.effective` affinity; effective
     allocation; fractional values such as `0.15 vCPU`.
   - Memory: host total; `memory.max`/`memory.current` (v2),
     `memory.limit_in_bytes`/`memory.usage_in_bytes` (v1); available inside the limit;
     swap (`memory.swap.max`/`memory.swap.current`, v1 equivalents); `max` / very large
     values mean unlimited.
   - Disk: mounted filesystem usage from `Disks`; quota shown only when reliably
     detectable, otherwise `Unknown`.
   - GPU: host info vs accessible devices (`/dev/dri`, `/dev/nvidia*`, `nvidia-smi`).
   - Security: current user, effective UID, `NoNewPrivs` from `/proc/self/status`,
     restricted-privilege summary. Read-only; never escalate or modify anything.
3. Output: keep logo, colours, `● Label ❯ value` layout. Add `Environment`, `Host CPU`,
   `CPU Limit`, `CPU Usage`, `Host RAM`, `RAM Limit`, `RAM Usage`, `Disk Quota`, `User`,
   `Privileges` only when meaningful. Physical machines and full VPS must not show
   duplicate Host/Limit rows.
4. Windows and macOS keep their current output; Linux-only additions are `cfg`-gated.
5. No new crates. No root/sudo. No package installs. No telemetry. Graceful degradation on
   missing/malformed files.
6. Version bump to 1.2.2 after validation; README, docs, and a CHANGELOG update.

## Scope

- `src/main.rs`: pure `parse_*` helpers for cgroup files and `/proc` data, a Linux
  environment/limits collector, and conditional output rows in `main()` (and `--hinfo`
  where it helps).
- `Cargo.toml`, `Cargo.lock` version bump to 1.2.2.
- Release version pins for the packaging sources that TASK-011 established, so the v1.2.2 tree is
  internally consistent: `linux/arch/PKGBUILD` (`pkgver`), `linux/deb/build-deb.sh` and
  `linux/rpm/build-rpm.sh` (`VERSION`), `linux/rpm/angkorfetch.spec` (`Version:` + one 1.2.2
  `%changelog` entry), `snap/snapcraft.yaml` (`version` + `source-tag`),
  `flatpak/io.github.AMRSKH.angkorfetch.yml` (`tag`), and
  `flatpak/io.github.AMRSKH.angkorfetch.metainfo.xml` (newest `<release>`). Version literals only;
  `pkgrel`, `sha256sums=('SKIP')` and every historical entry stay as they are.
- `README.md`, `docs/DEVELOPMENT.md` (data sources), `CHANGELOG.md`.
- Unit tests for every new parser, including the regression fixture:
  `cpu.max = 15000 100000`, `memory.max = 536870912`, `memory.current = 185069568`
  => `0.15 vCPU`, `512 MiB`, `176.5 MiB / 512 MiB (34.5%)`.

## Out of Scope

- New CLI flags, JSON output, config files, plugins.
- Windows/macOS container detection beyond WSL2 and Jupyter markers.
- Changing logo, colours, layout width, packaging, installers, or CI workflows.
- Reading environment variables that could hold secrets (only well-known
  container/Jupyter markers).
- Publishing, tagging, or pushing.

## Assigned Roles

- Advisor: subagent `advisor` (planned)
- Dev: subagent `dev` (planned)
- QA Review: subagent `qa-review` (planned, independent)
- Docs: subagent `docs` (planned)

## Implementation Plan

Author: Advisor subagent · Date: 2026-12-02 · Decision frozen; Dev implements it as written.

### Decision

Linux-only, standard-library-only, file-driven detection. Read `/proc` and `/sys/fs/cgroup`
directly with `std::fs` (no new crates, no new subprocesses), keep every decision in a pure
function, and gate all of it behind `cfg`. Windows and macOS code paths and every literal row
they print stay byte-identical.

Rejected alternatives:

| Approach | Why not |
|---|---|
| `sysinfo` only (refresh memory/CPU and hope) | `sysinfo` reports host totals; it has no cgroup quota API in 0.39. Cannot produce `0.15 vCPU` / `512 MiB`. |
| Spawn `cat`/`lscpu`/`df`/`docker inspect` through `run_stdout` | Adds processes to the hot path (the tool prints in <200 ms), breaks on minimal images (no coreutils), and widens the attack surface. `nvidia-smi` stays the only optional probe it already was. |
| New crate (`cgroups-rs`, `libc`) | Forbidden by the three-crate limit; also unnecessary, these files are plain text. |

One rule drives the output: **a limit row is emitted only when the value is finite and smaller
than what the host already reports.** That is what prevents duplicate Host/Limit rows on
physical machines and full VPSes.

### Files read (exact paths)

| Purpose | cgroup v2 | cgroup v1 |
|---|---|---|
| CPU quota | `/sys/fs/cgroup/<rel>/cpu.max`, then `/sys/fs/cgroup/cpu.max` | `/sys/fs/cgroup/cpu/<rel>/cpu.cfs_quota_us`, `/sys/fs/cgroup/cpu,cpuacct/<rel>/cpu.cfs_quota_us`, then the same under the controller dir root |
| CPU affinity | `cpuset.cpus.effective` (fallback `cpuset.cpus`) | `cpuset/cpuset.cpus.effective` (fallback `cpuset.cpus`) |
| Memory limit | `memory.max` | `memory/memory.limit_in_bytes` |
| Memory usage | `memory.current` | `memory/memory.usage_in_bytes` |
| Swap limit/usage | `memory.swap.max` / `memory.swap.current` | `memory/memory.memsw.limit_in_bytes` / `memory.memsw.usage_in_bytes` minus the RAM values |
| cgroup path `<rel>` | `/proc/self/cgroup` line `0::/path` | `/proc/self/cgroup` line whose controller list contains `cpu` / `memory` |
| Identity | `/proc/self/status` (`Uid:`, `NoNewPrivs:`) | same |
| Container markers | `/.dockerenv`, `/run/.containerenv`, `/proc/self/cgroup`, `/proc/1/cgroup`, `/proc/self/mountinfo` | same |
| WSL / VM | `/proc/sys/kernel/osrelease`, `/proc/version`, `/sys/class/dmi/id/product_name`, `/sys/class/dmi/id/sys_vendor`, `/sys/class/dmi/id/board_vendor`, `/proc/cpuinfo` | same |
| GPU access | `read_dir("/dev/dri")` non-empty, or `/dev/nvidia0` exists | same |

`<rel>` never contains a leading `/` (root becomes the empty string, so `Path::join` is a no-op).
Both v2 and v1 `<rel>` are passed to the reader and file existence decides which layout is live,
so hybrid hosts need no extra flag.

### New items in `src/main.rs` (exact signatures)

Pure, `#[cfg(any(target_os = "linux", test))]` — compiles and is tested on Windows:

```rust
fn parse_cgroup_v2_path(text: &str) -> Option<String>;              // "0::/docker/abc" -> Some("docker/abc"), "0::/" -> Some("")
fn parse_cgroup_v1_path(text: &str, controller: &str) -> Option<String>; // "4:cpu,cpuacct:/x" + "cpu" -> Some("x")
fn parse_cpu_max(text: &str) -> Option<(u64, u64)>;                // "15000 100000" -> Some((15000,100000)); "max ..." / bad period -> None
fn parse_cpu_quota_v1(quota: &str, period: &str) -> Option<(u64, u64)>; // quota "-1" -> None; missing period -> 100000
fn parse_cpuset_count(text: &str) -> Option<usize>;                // "0-3,8" -> Some(5)
fn parse_cgroup_limit_bytes(text: &str) -> Option<u64>;            // "max" / 9223372036854771712 / 0 -> None
fn parse_u64_field(text: &str) -> Option<u64>;                     // "185069568" -> Some(..); "max" -> None
fn parse_proc_uid(text: &str) -> Option<(u32, u32)>;               // (real, effective)
fn parse_no_new_privs(text: &str) -> Option<bool>;
fn parse_wsl_marker(kernel: &str) -> Option<&'static str>;         // "WSL2" | "WSL"
fn parse_virt_vendor(product: &str, vendor: &str, cpuinfo: &str) -> Option<&'static str>; // "KVM" | "VMware" | "VirtualBox" | ... | "Amazon EC2"
fn parse_container_runtime(cgroup: &str, mountinfo: &str, docker_file: bool, podman_file: bool) -> Option<&'static str>; // "Docker" | "Podman" | "LXC/LXD"
fn parse_kubernetes_marker(cgroup: &str, mountinfo: &str, service_env: bool) -> bool;
```

Composition and formatting, same cfg gate, so the whole Linux output is unit-tested on Windows:

```rust
struct EnvSignals<'a> { wsl: Option<&'a str>, runtime: Option<&'a str>, kubernetes: bool,
                        jupyter: bool, virt: Option<&'a str>, proc_readable: bool }
fn detect_environment(s: &EnvSignals) -> String;   // "Docker / Kubernetes", "WSL2", "Virtual Machine (KVM)", "Physical", "Unknown"

#[derive(Default, Debug)]
struct ResourceLimits { environment: Option<String>, container: bool, cpu: Option<(u64, u64)>,
                        cpuset: Option<usize>, mem_limit: Option<u64>, mem_used: Option<u64>,
                        swap_limit: Option<u64>, swap_used: Option<u64>, uid: Option<(u32, u32)>,
                        user: Option<String>, no_new_privs: Option<bool>,
                        gpu_accessible: Option<bool>, disk_quota: Option<String> }
struct HostView<'a> { cpu: &'a str, cpu_usage: &'a str, gpu: &'a str, gpu_usage: &'a str,
                      ram: &'a str, disk: &'a str, cores: usize, total_mem: u64 }
fn fmt_bytes_short(bytes: u64) -> String;                        // 536870912 -> "512 MiB", 185069568 -> "176.5 MiB"
fn fmt_mem_usage(used: u64, limit: u64) -> String;               // "176.5 MiB / 512 MiB (34.5%)"
fn fmt_cpu_limit(quota: Option<(u64, u64)>, cpuset: Option<usize>) -> Option<String>; // Some("0.15 vCPU")
fn resource_rows(host: &HostView, limits: &ResourceLimits) -> Vec<(&'static str, String)>;
```

Linux I/O only, `#[cfg(target_os = "linux")]` (never compiled on Windows, so no dead code):

```rust
fn read_trimmed(path: &str) -> Option<String>;                  // read_to_string().ok(), trim, drop empty
fn read_cgroup(v2_rel: Option<&str>, v1_dirs: &[&str], v1_rel: Option<&str>, name: &str) -> Option<String>;
fn gpu_device_present() -> bool;
fn collect_limits() -> ResourceLimits;                          // the only I/O collector; fills every field above
```

`collect_limits()` reads roughly 16 small files, spawns nothing, and never unwraps: every read is
`.ok()`, every parser returns `Option`, missing data leaves the field `None` and the row disappears.

### Detection order (one row, `Environment`)

1. `parse_wsl_marker` → `WSL2` (kernel contains `microsoft-standard`/`wsl2`) or `WSL`.
2. `parse_container_runtime` → `Docker` / `Podman` / `LXC/LXD`; `parse_kubernetes_marker` appends
   ` / Kubernetes` when a `kubepods`/`kubelet` marker or `KUBERNETES_SERVICE_HOST` is present
   (`Docker / Kubernetes`).
3. `jupyter_env` (`JUPYTER_RUNTIME_DIR` or `JPY_PARENT_PID` set) appends ` / Jupyter`.
4. No container: `parse_virt_vendor` → `Virtual Machine (KVM)`; cloud vendors
   (`Amazon EC2`, `Google Compute Engine`, `DigitalOcean`, `Microsoft Azure`) → `VPS (vendor)`.
5. Nothing matched but `/proc/self/cgroup` was readable → `Physical`; not readable → `Unknown`.

Only these env vars are read: `KUBERNETES_SERVICE_HOST`, `JUPYTER_RUNTIME_DIR`, `JPY_PARENT_PID`,
plus `USER`/`LOGNAME` for the user row. No hostname, no `environ` dump, no secrets.

### Output rows

`Environment` is stored as `None` when the result is `Physical`, so a normal Linux host prints
no new row at all and physical/VPS output keeps its current rows.

| Situation | Rows printed (replacing today's `CPU`/`Memory` block) |
|---|---|
| Unlimited (default) | `CPU`, `CPU Usage`, `GPU`, `GPU Usage`, `Memory`, `Disk` — unchanged, no new rows |
| VM / WSL only | same six rows + `Environment` |
| CPU quota < host cores, or cpuset < host cores | `Environment` (if any), `Host CPU`, `CPU Limit`, `CPU Usage`, `GPU`, `GPU Usage`, then the memory block |
| `memory.max` finite and < host total | `Host RAM`, `RAM Limit: "512 MiB (335.5 MiB free)"`, `RAM Usage: "176.5 MiB / 512 MiB (34.5%)"` instead of `Memory` |
| Swap limit known and bounded | adds `Swap: "used / limit (pct)"` (or `Swap: "limit"` when usage is unknown) |
| Container | adds `Disk Quota: Unknown`, `User: "name (uid 1000)"` (plus `, euid 0` when it differs), `Privileges` |
| `Privileges` value | `root` (euid 0), `Restricted (NoNewPrivs)`, `Normal` inside a container; row omitted otherwise |

- `GPU` gets ` (no device access)` appended only inside a container when the host adapter was
  detected but `/dev/dri` / `/dev/nvidia0` are absent. `GPU Usage` is untouched.
- `CPU Limit` text: `0.15 vCPU`, `1.5 vCPU`, `2 vCPU`, `0.15 vCPU (2 cores)` when a cpuset caps it,
  `2 cores (cpuset)` when only affinity is known.
- `CPU Usage` keeps its current name and meaning (host-wide `sysinfo` sample) because the required
  row list names it `CPU Usage`; container-scoped usage is explicitly out of scope (see below).
- Labels stay short (`Environment` 11, `Disk Quota` 10, `Privileges` 10) so `max_label` grows from
  9 to 11 columns at most. The padding loop, dot palette, logo, colours and flags are not touched.
- `--hinfo`: insert only `Environment` at index 3 (after `Serial`) when it is `Some`. Nothing else.

### Wiring (exact shape)

`main()` keeps every existing variable and replaces only the `entries` construction:

```rust
#[cfg(target_os = "linux")]
let limits = collect_limits();

let mut entries: Vec<(&'static str, String)> = vec![
    ("OS", os), ("Host", hostname), ("Model", model), ("Uptime", uptime),
];

#[cfg(target_os = "linux")]
entries.extend(resource_rows(&HostView { cpu: &cpu_info, cpu_usage: &cpu_usage, gpu: &gpu,
    gpu_usage: &gpu_usage, ram: &memory, disk: &disk, cores: sys.cpus().len(),
    total_mem: sys.total_memory() }, &limits));

#[cfg(not(target_os = "linux"))]
entries.extend([("CPU", cpu_info), ("CPU Usage", cpu_usage), ("GPU", gpu),
    ("GPU Usage", gpu_usage), ("Memory", memory), ("Disk", disk)]);

entries.extend([("Display", display), ("Shell", shell), ("Terminal", terminal), ("DE", de),
    ("Packages", packages), ("Battery", battery), ("Local IP", ip)]);
```

The label/value printing loop below it is unchanged. `resource_rows` emits `Environment` first,
owns the Host/Limit decision, and ends with `User`/`Privileges`, so no second branch can drift.

### Verbatim rules that make the arithmetic exact

- `fmt_cpu_limit` uses u128 integer maths, never floats: `h = (quota*100 + period/2) / period`
  (hundredths of a vCPU). `15000/100000` → `h = 15` → `"0.15 vCPU"`; `h % 100 == 0` prints as a
  whole number (`2 vCPU`), otherwise trailing zero is trimmed (`150` → `1.5 vCPU`). A finite
  `cpuset` lowers `h` to `min(h, cpuset*100)` and is appended as ` (N cores)`.
- `fmt_bytes_short` uses binary units, one decimal, trailing `.0` trimmed:
  `536870912 / 1048576 = 512.0` → `"512 MiB"`; `185069568 / 1048576 = 176.499` → `"176.5 MiB"`;
  `351801344 / 1048576 = 335.499` → `"335.5 MiB"`; `0` → `"0 B"`.
- `fmt_mem_usage(185069568, 536870912)` → used `176.5 MiB`, limit `512 MiB`, percent
  `34.4726…` formatted `{:.1}` → `"176.5 MiB / 512 MiB (34.5%)"`. Limit `0` never reaches it.
- Unlimited detection: `parse_cgroup_limit_bytes` returns `None` for `max`, for `0`, and for any
  value `>= 1 << 60` (covers the v1 sentinel `9223372036854771712`).
- Row gate: show the Host/Limit split only when `quota < cores * period` (integer compare), or
  `cpuset < cores`, or `mem_limit < total_mem`. Equality means the host report already reflects
  the limit, so no duplicate row is printed even if a future `sysinfo` becomes cgroup-aware.

### Explicitly out of scope for this task

- Container CPU usage percentage from `cpu.stat` deltas (needs two samples around `main()`'s
  existing 200 ms sleep and cannot be proven on this Windows host). `CPU Usage` stays host-wide.
- Real disk-quota numbers: `std` has no `statfs`, so `Disk Quota` is `Unknown` in containers.
- Capability decoding (`CapEff`), root escalation, new flags, JSON, Windows/macOS detection.

### Risks and mitigations

| Risk | Mitigation |
|---|---|
| Windows/macOS output changes | Every new item is `cfg`-gated; the non-Linux `entries` fragment is the exact current literal. Dev captures `cargo run --` and `cargo run -- --hinfo` output before and after and diffs it — must be identical. |
| Unused-code warnings on Windows break `clippy -D warnings` | I/O helpers are `#[cfg(target_os = "linux")]`; parsers/formatters are `#[cfg(any(target_os = "linux", test))]` and are used by tests. No `#[allow(dead_code)]` added. |
| cgroup v1 sentinel treated as a real limit | `parse_cgroup_limit_bytes` rejects `>= 1 << 60`; test pins `9223372036854771712 → None`. |
| `max` keyword leaking into output | Every parser returns `None` for `max`; the owning row is simply omitted. |
| Missing or malformed files | `.ok()` only, no `unwrap`/`expect`, parsers use `?`, `split_whitespace`, `split_once` and `parse().ok()`. Partial data drops single rows, never the program. |
| `NoNewPrivs` absent on old kernels | `Option<bool>`; `Privileges` falls back to `root`, then `Normal` in a container, then no row. |
| Performance regression | Zero new subprocesses; ~16 file reads of a few KiB, no sleeps added. `nvidia-smi` is still called once, by the existing `get_gpu_usage`. |
| Clippy pedantry (`single_char_pattern`, `uninlined_format_args`, `needless_borrow`, `redundant_field_names`, `manual_range_contains`) | Use `split(',')`, inline format args (`format!("{name}")`) as the file already does, pass `&str` without extra `&`, rely on `#[derive(Default)]`. Run clippy before reporting. |
| Terminal width / layout | Values are not wrapped today, so keep new values short; longest new label is 11 columns. Check output at 80 columns and in a narrow window. |
| Windows host cannot prove Linux paths | Fixture-driven unit tests cover every parser and the row planner; the task file and final report must say "simulated, not run on real Docker/K8s/LXC". |
| Version bump breaks `--locked` | Edit `Cargo.toml` **and** the `angkorfetch` entry in `Cargo.lock` (lines 6-7) together, then `cargo build --release --locked`. `sync_package_manifests.py --check` re-renders from the formula's own URL and stays green. `Formula/`, `winget-pkgs/`, `linux/`, `snap/`, `flatpak/` are release-generated: do not touch. |
| Duplicate Host/Limit rows | One planner (`resource_rows`) owns the decision and two tests assert the exact label list for limited and unlimited inputs. |

### Test plan

Add to `#[cfg(test)] mod tests` (fixtures inline; names follow the house `test_<fn>` style):

| Test | Fixture / assertion |
|---|---|
| `test_parse_cgroup_v2_path` | `"0::/docker/3f2b1c\n"` → `Some("docker/3f2b1c")`; `"0::/\n"` → `Some("")`; `"1:name=systemd:/x\n"` → `None` |
| `test_parse_cgroup_v1_path` | `"12:cpuset:/d\n4:cpu,cpuacct:/docker/3f2b1c\n6:memory:/d\n"` → cpu → `Some("docker/3f2b1c")`, `"swap"` → `None` |
| `test_parse_cpu_max_reads_quota_and_period` | `"15000 100000"` → `Some((15000, 100000))`; trailing newline tolerated |
| `test_parse_cpu_max_treats_max_as_unlimited` | `"max 100000"` → `None`; `"15000 0"` → `None`; `""` → `None` |
| `test_parse_cpu_quota_v1_defaults_period_and_rejects_unlimited` | `("-1", "100000")` → `None`; `("50000", "")` → `Some((50000, 100000))` |
| `test_parse_cpuset_count_expands_ranges` | `"0-3,8"` → `Some(5)`; `"0"` → `Some(1)`; `"0-0"` → `Some(1)` |
| `test_parse_cpuset_count_rejects_garbage` | `""`, `"a-b"`, `"3-1"` → `None` |
| `test_parse_cgroup_limit_bytes_rejects_max_and_v1_sentinel` | `"max"`, `"9223372036854771712"`, `"0"` → `None` |
| `test_parse_cgroup_limit_bytes_accepts_plain_values` | `"536870912"` → `Some(536870912)` |
| `test_parse_u64_field_rejects_text` | `"185069568"` → `Some(..)`; `"max"` → `None` |
| `test_parse_proc_uid_reads_real_and_effective` | `"Uid:\t1000\t1001\t1000\t1000\n"` → `Some((1000, 1001))`; empty → `None` |
| `test_parse_no_new_privs_reads_flag` | `"NoNewPrivs:\t1\n"` → `Some(true)`; `"\t0"` → `Some(false)`; absent → `None` |
| `test_parse_wsl_marker_distinguishes_v1_and_v2` | `"5.15.153.1-microsoft-standard-WSL2"` → `Some("WSL2")`; `"4.4.0-19041-Microsoft"` → `Some("WSL")`; `"6.8.0"` → `None` |
| `test_parse_virt_vendor_names_hypervisor_and_cloud` | `("KVM", "", "")` / `("VirtualBox", "innotek", "")` / `("", "Amazon EC2", " hypervisor")` |
| `test_parse_container_runtime_detects_docker_podman_lxc` | `/.dockerenv` flag; `"libpod"`; `mountinfo` containing `lxc` |
| `test_parse_kubernetes_marker_uses_cgroup_and_env` | `kubepods` in cgroup → `true`; env flag alone → `true`; plain `docker` → `false` |
| `test_detect_environment_combines_runtime_and_orchestrator` | Docker + k8s → `"Docker / Kubernetes"` |
| `test_detect_environment_reports_physical_without_markers` | empty signals, `proc_readable: true` → `"Physical"` |
| `test_detect_environment_prefers_wsl` | WSL2 + KVM vendor → `"WSL2"` |
| `test_detect_environment_appends_jupyter` | Docker + jupyter → `"Docker / Jupyter"` |
| `test_fmt_bytes_short_uses_binary_units` | `536870912 → "512 MiB"`, `185069568 → "176.5 MiB"`, `0 → "0 B"`, `1073741824 → "1 GiB"` |
| `test_fmt_mem_usage_matches_container_fixture` | `fmt_mem_usage(185069568, 536870912) == "176.5 MiB / 512 MiB (34.5%)"` |
| `test_fmt_cpu_limit_matches_container_fixture` | `fmt_cpu_limit(Some((15000, 100000)), None) == Some("0.15 vCPU")` |
| `test_fmt_cpu_limit_handles_whole_and_half_cores` | `(Some((200000, 100000)), None) → "2 vCPU"`; `(Some((150000, 100000)), None) → "1.5 vCPU"`; `(None, Some(2)) → "2 cores (cpuset)"`; `(None, None) → None` |
| `test_resource_rows_keep_default_output_when_unlimited` | empty `ResourceLimits`, cores 8: labels exactly `["CPU","CPU Usage","GPU","GPU Usage","Memory","Disk"]` |
| `test_resource_rows_report_container_limits` | fixture limits + `container: true` → labels exactly `["Environment","Host CPU","CPU Limit","CPU Usage","GPU","GPU Usage","Host RAM","RAM Limit","RAM Usage","Disk","Disk Quota","User","Privileges"]`, `CPU Limit == "0.15 vCPU"`, `RAM Usage == "176.5 MiB / 512 MiB (34.5%)"`, `RAM Limit == "512 MiB (335.5 MiB free)"`, no `"CPU"`/`"Memory"` labels |
| `test_resource_rows_add_privileges_only_when_meaningful` | `uid (1000,1000)`, no NNP, not container → no `User`/`Privileges`; euid 0 → `Privileges: root` |

Host checks on this Windows machine (all must pass, real output pasted into the task file):

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --release --locked
cargo run -- --hinfo
cargo run --
python -m unittest discover -s scripts -p "test_*.py"
python scripts/sync_package_manifests.py --check
```

### Approvals

None. No new crate, no CI change, no installer or packaging edit, no push or tag. The version
bump in `Cargo.toml`/`Cargo.lock` is inside the approved task scope.

### Implemented (Dev, 2026-12-02)

The Advisor decision is unchanged: Linux-only, standard-library-only, file-driven detection, all
parsers pure and `cfg`-gated, one row planner (`resource_rows`). Where the maintainer's output spec
and the Advisor row table differ, the maintainer's spec wins (see "Spec corrections" below).

Built as specified:

- All parsers and helpers with the planned names and signatures, plus `parse_cpu_stat_usage`,
  `parse_cpuacct_usage`, `fmt_container_cpu_usage`, `detect_environment`, `EnvSignals`,
  `ResourceLimits`, `HostView`, `fmt_bytes_short`, `fmt_mem_usage`, `fmt_cpu_limit`, `user_row`,
  `privilege_summary`, `resource_rows`.
- Linux I/O: `read_trimmed`, `cgroup_path`, `read_cgroup`, `gpu_device_present`,
  `cgroup_cpu_sample`, `collect_limits`.
- Container CPU usage: `cgroup_cpu_sample()` is sampled once immediately before the existing
  200 ms `sleep` in `main()` and once after the second `sys.refresh_cpu_specifics` call. The delta
  is divided by the elapsed reading time and stored in `limits.cpu_usage` as a formatted string.
  No extra sleep, no subprocess, no new crate.
- `main()` uses the planned `entries.extend(...)` split; `--hinfo` inserts only `Environment` at
  index 3 on Linux.
- Gates are exactly `#[cfg(any(target_os = "linux", test))]` for pure code and
  `#[cfg(target_os = "linux")]` for I/O, so no `#[allow(dead_code)]` was added (the five existing
  ones are untouched).
- Version bumped to 1.2.2 in `Cargo.toml` and in the `angkorfetch` entry of `Cargo.lock`; no
  dependency version was touched.

#### Spec corrections (maintainer's spec over the Advisor row table)

1. **Container CPU usage is implemented**, not deferred. Row order in the limited view is now
   `CPU` (model only), `Host CPU` (`N vCPU`, plus ` [M of N CPUs available]` when
   `available_parallelism` differs from `sys.cpus().len()`), `CPU Limit`, then `CPU Usage` from the
   cgroup sample. On an unlimited Linux host `CPU`/`CPU Usage` are exactly the old host values.
2. **`CPU` stays visible in the limited view.** `HostView` gained `cpu_model: &'a str`;
   `Host CPU` carries only the whole-vCPU count.
3. **`Host RAM` is the host total** (`fmt_bytes_short(host.total_mem)`, e.g. `32 GiB`); the used
   figure appears only in `RAM Usage` against the limit.
4. **`Environment` moved out of the row planner**: `main()` emits it directly after the `OS` entry
   on Linux (one owner). `ResourceLimits` therefore no longer has an `environment` field;
   `collect_limits()` returns `(ResourceLimits, Option<String>)` instead. `--hinfo` is unchanged and
   still inserts it after `Serial`.
5. **`User` text uses `UID`/`EUID`**: `jovyan (UID 1000)`, plus `, EUID 0` when the effective UID
   differs.

Other small deviations:

- `HostView` also has `avail_cores: Option<usize>`, used only for the `Host CPU` suffix.
- `parse_cpu_max` rejects a `0` quota as well as `max` and a `0` period, so a nonsense `0 100000`
  can never print `0 vCPU`.
- `test_parse_no_new_privs_reads_flag` uses `"NoNewPrivs:\t0\n"` for the false case (the plan wrote
  `"\t0"`, which has no key); a bare `"\t0"` is asserted to be `None`.
- `--hinfo` shadows `entries` inside the Linux `cfg` block instead of declaring it `mut`, otherwise
  the Windows build warns `unused_mut` (and clippy runs with `-D warnings`).
- Tests beyond the plan table: `test_resource_rows_omit_duplicate_limit_when_equal_to_host`,
  `test_resource_rows_note_cpu_availability_on_host_row`, and the five container-CPU tests listed
  under Testing Requirements.

Jupyter label: the plan's test table pins `Docker / Jupyter`, so that is what `detect_environment`
emits; the maintainer's example `Linux Container / Jupyter` was not adopted because it would drop
the already-detected runtime name. Flagged again for QA/Advisor.

#### QA Round 1 fixes (Dev, 2026-12-02)

Fixes for the Round 1 findings only; the QA text above is untouched.

| # | Finding | Fix |
|---|---|---|
| 1 | v1 swap with `memsw.limit == memory.limit` printed `0 B / 0 B (NaN%)` | `collect_limits` drops a computed v1 swap limit of `0` (`.filter(\|swap\| *swap > 0)`), and `resource_rows` only renders `Swap` for `limit > 0`. `fmt_mem_usage(used, 0)` now omits the percentage entirely (`"176.5 MiB / 0 B"`), so no other caller can divide by zero. |
| 2 | Hyper-V / Azure guests reported `Physical` | `parse_virt_vendor` gained `("microsoft corporation", "Hyper-V")` and `("virtual machine", "Hyper-V")`, plus a final `hypervisor` cpuinfo-flag fallback returning `Some("Hypervisor")`. |
| 3 | Cloud vendors rendered `Virtual Machine (vendor)` | New pure `is_cloud_vendor()`; `detect_environment` now emits `VPS (Amazon EC2)`, `VPS (Google Compute Engine)`, `VPS (DigitalOcean)`, `VPS (Microsoft Azure)`, and keeps `Virtual Machine (...)` for hypervisors. |
| 4 | Docker in WSL2 reported only `WSL2` | `detect_environment` pushes WSL and runtime independently, so the value is `WSL2 / Docker` while a WSL-only host still shows `WSL2`. |
| 5 | `high - low + 1` could overflow | `parse_cpuset_count` uses `checked_sub`/`checked_add` for both the range size and the running total; `"0-18446744073709551615"` now returns `None`. |
| 6 | `[M of N CPUs available]` could print `M > N` | Guard is now `avail > 0 && avail < host.cores`. |
| 7 | `u64::is_multiple_of` needs Rust 1.87 | Replaced with plain division/remainder in `fmt_cpu_limit` (`whole`, `rest`, `tenths * 10 == rest`), no newer API. |
| 8 | Untested `EUID`, zero-limit and `Swap` paths | Added `test_user_row_reports_effective_uid`, `test_fmt_mem_usage_handles_zero_limit`, `test_resource_rows_render_bounded_swap`, `test_resource_rows_omit_zero_swap_limit`. |
| 9 | `mountinfo` lowered twice per run | `collect_limits` lowercases `/proc/self/mountinfo` once; `parse_container_runtime` and `parse_kubernetes_marker` go through `ascii_lower()`, which borrows when the text is already lowercase (and still lowercases mixed-case input, so their tests were unchanged). |

Also in this round: `test_parse_kubernetes_marker_is_case_insensitive` covers the borrowed-string path,
and `test_detect_environment_labels_cloud_and_hypervisors` covers items 2 and 3.

#### Post-Round-2 hardening (Dev, 2026-12-02)

Two follow-ups after Round 2 was accepted, plus the Round 3 Low fix; QA text is untouched.

1. **No overflow panic on hostile cgroup values.** `resource_rows` now compares
   `(quota as u128) < (host.cores as u128) * (period as u128)`, so `cpu.max` with
   `period = u64::MAX` cannot overflow `cores * period` in a debug build. `fmt_cpu_limit` uses
   `saturating_mul(100)` / `saturating_add(period / 2)` on u128, and `fmt_container_cpu_usage`
   uses `saturating_mul` for its numerator, so quota/period near `u64::MAX` only clamp the
   figure, never panic. Covered by `test_cpu_limits_are_overflow_safe` (plans `CPU Limit: 0 vCPU`
   instead of panicking, and `fmt_cpu_limit(Some((u64::MAX, 1)), None)` / `(u64::MAX, u64::MAX)`
   both return `Some`).
2. **Microsoft DMI no longer implies Hyper-V on its own.** `("microsoft corporation", "Hyper-V")`
   and `("virtual machine", "Hyper-V")` left the unconditional marker table. The pair
   `microsoft corporation` + `virtual machine` is the Azure/Hyper-V guest signature and returns
   `Hyper-V` unconditionally; the cpuid `hypervisor` flag also yields `Hyper-V` for Microsoft DMI
   and `Hypervisor` for an unknown vendor. A bare-metal Surface (`Microsoft Corporation`,
   `Surface Laptop`, no flag) returns `None`, i.e. `Physical`. Covered by
   `test_parse_virt_vendor_microsoft_guests_and_surfaces`.
3. **Round 3 (Low): arm64 Microsoft guests.** arm64 `/proc/cpuinfo` has no `hypervisor` token, so
   requiring the flag sent those guests to `Physical`. The `microsoft corporation` +
   `virtual machine` pair now returns `Hyper-V` without the flag — safe for bare metal because a
   physical Surface's `product_name` is not `Virtual Machine`. The same test covers
   `("Virtual Machine", "Microsoft Corporation", "")` -> `Hyper-V`,
   `("Surface Laptop", "Microsoft Corporation", "")` -> `None`, the two x86 flag cases, and
   `("", "", "… hypervisor")` -> `Hypervisor`.

### Files changed

| File | Change |
|---|---|
| `src/main.rs` | New container/environment section (parsers, planner, Linux I/O, CPU sampling), Linux `main()` wiring, `--hinfo` row, 42 new unit tests |
| `Cargo.toml` | `version = "1.2.2"` |
| `Cargo.lock` | `angkorfetch` package `version = "1.2.2"` |
| `linux/arch/PKGBUILD` | `pkgver=1.2.2` (1 line; `pkgrel`, `sha256sums=('SKIP')` untouched) |
| `linux/deb/build-deb.sh` | `VERSION="1.2.2"` (1 line) |
| `linux/rpm/build-rpm.sh` | `VERSION="1.2.2"` (1 line) |
| `linux/rpm/angkorfetch.spec` | `Version:  1.2.2` + one `%changelog` entry dated `Wed Dec 02 2026` (`- 1.2.2-1`, container/environment detection summary) |
| `snap/snapcraft.yaml` | `version: "1.2.2"` and `source-tag: v1.2.2` (2 lines) |
| `flatpak/io.github.AMRSKH.angkorfetch.yml` | `tag: v1.2.2` (1 line) |
| `flatpak/io.github.AMRSKH.angkorfetch.metainfo.xml` | Newest `<release version="1.2.2" date="2026-12-02" />` (1 line added) |
| `team/Tasks/TASK-013-container-resource-detection.md` | This record |

## Dependencies

- **No new crates and no version changes to existing ones.** `std::fs`, `std::path`, `std::env` and
  the three current dependencies are enough. No `libc`, no `nix`, no `cgroups-rs`.
- Requires the Linux files above to exist; absent files degrade to `None` rows by design, so no
  runtime dependency on a particular kernel, cgroup layout, or container runtime.
- `Cargo.toml` and `Cargo.lock` are edited together for the 1.2.2 bump; `Formula/`, `winget-pkgs/`,
  `linux/`, `snap/`, `flatpak/` are regenerated by the release process and must not be edited.
- Docs depend on the verified row names and values, so Docs work starts after QA acceptance.
- No external service, credential, or secret is involved; the only env vars read are the
  documented container/Jupyter markers plus `USER`/`LOGNAME`.

## Acceptance Criteria

- [x] Environment detected from multiple signals; hostname alone never decides.
- [x] Linux cgroup v2 and v1 CPU quota, affinity, and fractional vCPU reported.
- [x] Container CPU usage reported as a share of the allocated vCPU (`50.0% of 0.15 vCPU`) or of
      one core (`7.5% of a core`).
- [x] Limited view keeps `CPU` (model only), `Host CPU` (`N vCPU`), and `Environment` sits directly
      after `OS`; `Host RAM` is the host total and `User` uses `UID`/`EUID`.
- [x] Memory limit/usage/available and swap limit/usage reported for cgroup v1 and v2,
      with unlimited/inherited limits handled as specified.
- [x] Disk shows mounted filesystem usage; quota `Unknown` when not reliably detectable.
- [x] GPU distinguishes host device from environment-accessible device.
- [x] User, effective UID, and NoNewPrivs reported; restricted privileges shown without
      escalation.
- [x] Physical/VPS output keeps the current rows with no duplicate Host/Limit fields.
- [x] Regression fixture passes exactly: `0.15 vCPU`, `512 MiB`, `176.5 MiB (34.5%)`.
- [x] `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`,
      `cargo test --locked`, `cargo build --release --locked` all pass.
- [x] Version is 1.2.2 in `Cargo.toml` (and `Cargo.lock`).
- [x] README, `docs/DEVELOPMENT.md`, and CHANGELOG describe the verified behaviour.
- [x] QA accepted; no unrelated files changed; no secrets.

## Testing Requirements

### Unit tests added (42 new; suite total 58, all passing)

`test_parse_cgroup_v2_path`, `test_parse_cgroup_v1_path`,
`test_parse_cpu_max_reads_quota_and_period`, `test_parse_cpu_max_treats_max_as_unlimited`,
`test_parse_cpu_quota_v1_defaults_period_and_rejects_unlimited`,
`test_parse_cpu_stat_usage_reads_usage_usec` (`usage_usec` line, `max`, empty),
`test_parse_cpuacct_usage_converts_nanoseconds` (ns / 1000, malformed),
`test_parse_cpuset_count_expands_ranges` (`0-3,8-9` -> 6),
`test_parse_cpuset_count_rejects_garbage` (also `"0-18446744073709551615"` -> `None`),
`test_parse_cgroup_limit_bytes_rejects_max_and_v1_sentinel` (`max`, `9223372036854771712`, `0`,
empty, malformed), `test_parse_cgroup_limit_bytes_accepts_plain_values`,
`test_parse_u64_field_rejects_text`, `test_parse_proc_uid_reads_real_and_effective`,
`test_parse_no_new_privs_reads_flag`, `test_parse_wsl_marker_distinguishes_v1_and_v2`,
`test_parse_virt_vendor_names_hypervisor_and_cloud` (Microsoft `Virtual Machine` DMI needs the
cpuinfo `hypervisor` flag to become `Hyper-V`; a bare flag -> `Hypervisor`),
`test_parse_virt_vendor_microsoft_guests_and_surfaces`
(`("Virtual Machine", "Microsoft Corporation", "")` without a cpuinfo flag -> `Hyper-V` (arm64);
`Surface Laptop` + `Microsoft Corporation` -> `None`; the same pair and bare `Microsoft
Corporation` with the flag -> `Hyper-V`; unknown vendor + flag -> `Hypervisor`),
`test_parse_container_runtime_detects_docker_podman_lxc`,
`test_parse_kubernetes_marker_uses_cgroup_and_env`,
`test_parse_kubernetes_marker_is_case_insensitive` (`KUBEPODS`, `Docker` mixed case),
`test_detect_environment_combines_runtime_and_orchestrator`,
`test_detect_environment_reports_physical_without_markers`,
`test_detect_environment_prefers_wsl` (WSL-only -> `WSL2`, WSL + Docker -> `WSL2 / Docker`),
`test_detect_environment_appends_jupyter`,
`test_detect_environment_labels_cloud_and_hypervisors` (`VPS (Amazon EC2)`,
`VPS (Google Compute Engine)`, `VPS (DigitalOcean)`, `VPS (Microsoft Azure)`,
`Virtual Machine (Hypervisor)`),
`test_fmt_bytes_short_uses_binary_units`, `test_fmt_mem_usage_matches_container_fixture`,
`test_fmt_mem_usage_handles_zero_limit` (`"176.5 MiB / 0 B"`, no percentage),
`test_fmt_cpu_limit_matches_container_fixture`, `test_fmt_cpu_limit_handles_whole_and_half_cores`,
`test_fmt_container_cpu_usage_reports_share_of_quota` (15 ms over 200 ms against a
`15000/100000` quota -> `50.0% of 0.15 vCPU`),
`test_fmt_container_cpu_usage_falls_back_to_one_core` (same delta, no quota -> `7.5% of a core`),
`test_fmt_container_cpu_usage_rejects_zero_elapsed` (0 elapsed -> `None`, with and without quota),
`test_resource_rows_keep_default_output_when_unlimited`,
`test_resource_rows_report_container_limits` (CPU model row, `Host CPU == "8 vCPU"`, container
CPU Usage, `Host RAM == "32 GiB"`, `User == "jovyan (UID 1000)"`, no `Environment` row),
`test_resource_rows_add_privileges_only_when_meaningful`,
`test_resource_rows_omit_duplicate_limit_when_equal_to_host`,
`test_resource_rows_note_cpu_availability_on_host_row` (`8 vCPU [2 of 8 CPUs available]`, and no
note when `M > N`),
`test_resource_rows_render_bounded_swap` (`256 MiB / 1 GiB (25.0%)`),
`test_resource_rows_omit_zero_swap_limit` (limit `0`, usage `0` and `1 MiB` -> no `Swap` row),
`test_user_row_reports_effective_uid` (`jovyan (UID 1000), EUID 0`),
`test_cpu_limits_are_overflow_safe` (`cpu: Some((1, u64::MAX))` with 8 cores plans
`CPU Limit: 0 vCPU` instead of panicking; `fmt_cpu_limit(Some((u64::MAX, 1)), None)` and
`Some((u64::MAX, u64::MAX))` return `Some`).

Regression fixtures pass exactly: `cpu.max "15000 100000"` -> `0.15 vCPU`,
`memory.max 536870912` -> `512 MiB`, `memory.current 185069568` ->
`176.5 MiB / 512 MiB (34.5%)`, `RAM Limit` -> `512 MiB (335.5 MiB free)`,
container CPU usage -> `50.0% of 0.15 vCPU`, bounded swap -> `256 MiB / 1 GiB (25.0%)`,
zero swap limit -> row omitted.

### Commands run on this Windows host (2026-12-02, real output)

| Command | Result |
|---|---|
| `cargo fmt` | clean, no output |
| `cargo fmt --check` | exit 0, no diff |
| `cargo clippy --all-targets --all-features -- -D warnings` | `Finished dev profile [unoptimized + debuginfo] target(s) in 0.94s`, 0 warnings |
| `cargo test --locked` | `running 58 tests` -> `test result: ok. 58 passed; 0 failed; 0 ignored` |
| `cargo build --release --locked` | `Finished release profile [optimized] target(s) in 10.99s` |
| `cargo run -- --version` | banner `AngkorFetch v1.2.2  •  Fast Cross-Platform System Fetch  •  by AMSDev` |
| `cargo run -- --hinfo` | rows unchanged: Motherboard, BIOS, Serial, CPU, GPU, Memory, RAM, Disk, Disk Model, Disk Type, Display, Ports, WiFi, Battery |
| `cargo run --` | rows unchanged: OS, Host, Model, Uptime, CPU, CPU Usage, GPU, GPU Usage, Memory, Disk, Display, Shell, Terminal, DE, Packages, Battery, Local IP |
| `cargo clippy --target x86_64-unknown-linux-gnu --all-targets --all-features --locked -- -D warnings` | `Finished dev profile ... in 0.94s`: the Linux-only code (including `cgroup_cpu_sample`, the sampling in `main`, and the lowered `mountinfo`) type-checks and is lint-clean |
| `cargo run --` before/after diff (first pass) | structure, labels, logo, colours identical; only dynamic values (uptime, CPU %, RAM, disk, battery, WiFi signal) and the version string differ |
| `python -m unittest discover -s scripts -p "test_*.py"` | `Ran 35 tests in 0.315s` -> `OK` (first Dev pass; no script file changed since) |
| `python scripts/sync_package_manifests.py --check` | `Formula/angkorfetch.rb matches the generated shape (v1.2.1)` (formula is release-generated, so it still names 1.2.1) |

`bash -n get.sh` / `bash -n install.sh` were not run: no shell file was touched by this task.

### Simulated vs real

This workstation is Windows. Every Linux runtime path (`/proc`, `/sys/fs/cgroup`, `/dev/dri`,
`/.dockerenv`, DMI files, WSL markers, `cpu.stat`/`cpuacct.usage`, disabled-swap `memsw` values,
Hyper-V / Azure DMI strings) is **simulated**: it is exercised only through inline fixtures in the
unit tests above. The Linux code was additionally type-checked and linted by
`cargo clippy --target x86_64-unknown-linux-gnu`, but it never ran, so no real Docker, Podman,
Kubernetes, LXC, WSL2, Hyper-V, Jupyter, or bare-metal Linux output has been observed, and the
container CPU-usage percentage has never been measured against a live cgroup. Windows output was
captured before and after the change and differs only in dynamic values and the version string.

## QA Results

### Round 6 (docs)

Verdict (docs): Accepted

**Not independent.** The `qa-review` subagent was invoked twice for this documentation re-check
and failed both times with a provider infrastructure error (`Insufficient Balance`), so the
main OpenCode session performed this review instead. The code rounds (1-4) and the first docs
round (5) were reviewed by the independent `qa-review` subagent; only this delta re-check is
non-independent, and it is recorded as such rather than claimed as delegated.

Scope: only the five Round 5 (docs) fixes. `git diff --numstat src/main.rs` is still `1504/6`
and no other file moved.

| Round 5 finding | Resolved in |
|---|---|
| Medium: "one collector" false, `cgroup_cpu_sample()` is a second reader | `docs/DEVELOPMENT.md:150` now says two small readers: `collect_limits()` for detection/limits and `cgroup_cpu_sample()` for the two `cpu.stat`/`cpuacct.usage` samples around the existing 200 ms window |
| Low: "whole Linux path is unit-tested" overstated | `docs/DEVELOPMENT.md:151` now limits the claim to `parse_*` parsers/formatters and states the Linux file I/O is not executed by the suite on Windows |
| Low: README `Host RAM 30.6 GiB` not the fixture | `README.md:150` now `32 GiB`, matching `test_resource_rows_report_container_limits` |
| Low: README implied only `Physical` omits the row | `README.md:15` now: row omitted for `Physical`, `Unknown` printed when cgroup information cannot be read at all |
| Low: `USER`/`LOGNAME` missing from data sources | `docs/DEVELOPMENT.md:139` lists them for the `User` row |

Verified in the code, not only in prose:

- `src/main.rs` Linux reads outside `collect_limits()` are only `read_trimmed` (line 1880) and
  `gpu_device_present` (line 1930), both reached from `collect_limits`, plus `cgroup_cpu_sample`;
  the two-reader statement is accurate.
- `USER` (line 2059) and `LOGNAME` (line 2061) are the only identity variables read, matching
  the docs.
- README container block: every row's `❯` sits at column index 16 (`max_label = 11`), all
  fixture values unchanged, banner still `v1.2.2`.
- `python scripts/sync_package_manifests.py --check` -> `Formula/angkorfetch.rb matches the
  generated shape (v1.2.1)`, exit 0.
- `python -m unittest discover -s scripts -p "test_*.py"` -> `Ran 35 tests`, `OK`.
- `cargo test --locked` -> 58 passed (unchanged).
- `git status --short` still lists only the 11 modified files plus untracked `CHANGELOG.md` and
  this task file; no workflow, installer, `Formula/`, or `winget-pkgs/` change.

No new findings. Remaining unverified items are unchanged: no live Linux/arm64/container/macOS
run; Linux rows are fixture-tested only; `docs/PACKAGING.md` correctly still describes the
published 1.2.1 release.

### Round 5 (docs)

Verdict (docs): Changes requested

Review ran as an **independent OpenCode subagent** (`qa-review`); only this file was edited.
Scope was the Docs-stage delta only: `README.md`, `docs/DEVELOPMENT.md`, the new untracked
`CHANGELOG.md`, and the seven release pin files. `src/main.rs` is still `1504/6` in
`git diff --numstat`, i.e. the last source change is the Round 4 delta and no Rust code moved.

#### Commands and checks run (real results, this Windows host, 2026-12-02)

| Check | Result |
|---|---|
| `git status --short` | 11 tracked files modified (`Cargo.toml`, `Cargo.lock`, `README.md`, `docs/DEVELOPMENT.md`, 2 flatpak, 3 linux, 1 snap, `src/main.rs`) plus untracked `CHANGELOG.md` and this task file. No workflow, installer, `Formula/` or `winget-pkgs/` path. |
| `git diff --numstat` | `README.md 29/1`, `docs/DEVELOPMENT.md 17/0`, metainfo `1/0`, flatpak yml `1/1`, PKGBUILD `1/1`, build-deb `1/1`, spec `4/1`, build-rpm `1/1`, snapcraft `2/2`, `src/main.rs 1504/6` — no whole-file rewrite. |
| EOL scan (CRLF vs bare LF) | `README.md` 287/0, `DEVELOPMENT.md` 159/0, metainfo 30/0, flatpak yml 25/0, PKGBUILD 37/0, spec 48/0, snapcraft 32/0 (all-CRLF, no mixed endings); `build-deb.sh` 0/37 and `build-rpm.sh` 0/18 (LF, matching `.gitattributes` `*.sh text eol=lf`). |
| `python scripts/sync_package_manifests.py --check` | `Formula/angkorfetch.rb matches the generated shape (v1.2.1)`, exit 0 |
| `python -m unittest discover -s scripts -p "test_*.py"` | `Ran 35 tests in 0.193s` -> `OK`, exit 0 |
| `cargo test --locked` | `test result: ok. 58 passed; 0 failed; 0 ignored` |
| `bash -n linux/deb/build-deb.sh` / `bash -n linux/rpm/build-rpm.sh` | exit 0 both (run through Git Bash; `bash` is not on this shell's PATH) |
| Flatpak metainfo XML parse | well-formed; releases ordered `1.2.2` (2026-12-02), `1.2.1`, `1.1.1`, `1.1.0`, `1.0.1` |
| README layout scan | banner box lines all 73 columns (same as before the version bump); every row in the container example has `❯` at column 16, matching `max_label = 11`; no new flag mentioned in added lines |
| Data-source token scan | every file, variable and helper name listed in `docs/DEVELOPMENT.md` (34 tokens) exists in `src/main.rs` |

#### Verified

- **Pins:** `PKGBUILD pkgver=1.2.2` (source and `sha256sums=('SKIP')` need no hash edit),
  `build-deb.sh VERSION="1.2.2"`, `angkorfetch.spec Version: 1.2.2` (Source0 uses
  `%{version}`), `build-rpm.sh VERSION="1.2.2"`, `snapcraft.yaml version: "1.2.2"` +
  `source-tag: v1.2.2`, Flatpak `tag: v1.2.2`, metainfo `1.2.2 / 2026-12-02`. No SHA256 or
  checksum line was touched anywhere.
- **rpm changelog:** `* Wed Dec 02 2026 AMRSKH <...> - 1.2.2-1` matches the previous entry's
  shape exactly, and 2026-12-02 is a Wednesday.
- **Remaining `1.2.1` strings are all justified:** `linux/rpm/angkorfetch.spec:38` (old
  changelog entry) and `flatpak/...metainfo.xml:22` (previous release), plus
  `Formula/angkorfetch.rb` and `winget-pkgs/**` (release-generated, regenerated by
  `sync_package_manifests.py` after the release), and `docs/PACKAGING.md`,
  `RELEASING.md`, `Formula/README.md` (statements about the currently published 1.2.1
  release, correct until 1.2.2 is published). No stale pin.
- **README example values:** `0.15 vCPU`, `50.0% of 0.15 vCPU`,
  `512 MiB (335.5 MiB free)`, `176.5 MiB / 512 MiB (34.5%)`, `Disk Quota ❯ Unknown`,
  `jovyan (UID 1000)`, `Restricted (NoNewPrivs)`, `Environment ❯ Docker / Kubernetes`,
  `8 vCPU`, `N/A`, `100.0 GiB / 500.0 GiB (20%)` all match the unit-test fixtures and the
  row order of `resource_rows`; the block is labelled "Simulated container example", says
  the OS/host/model/CPU/GPU names are illustrative, lists the omitted rows, and does not
  claim a live capture.
- **README statements:** banner is `v1.2.2` and matches `Cargo.toml`; "Windows and macOS
  output is unchanged" is true (Linux-only `cfg` items, no non-Linux literal touched); no
  new flag documented; the Host/Limit suppression rule is described correctly.
- **CHANGELOG.md:** version `1.2.2` and date `2026-12-02` match `Cargo.toml` and the metainfo;
  every listed row and value exists in the code and tests; "no dependency was added, removed,
  or upgraded" matches the `Cargo.*` diff; the closing paragraph explicitly says no live
  Docker/Podman/Kubernetes/LXC/WSL2/bare-metal run was performed and that the rows are
  fixture-tested; the `## [1.2.1]` line invents no features (`Previous release, published
  before this changelog existed`) and the file is valid Markdown with a final newline.
- **DEVELOPMENT.md architecture:** pure `parse_*` helpers, `resource_rows` as the single row
  planner, no new crate (three dependencies unchanged), no new subprocess (`nvidia-smi` is
  the pre-existing one) — all true of the code.

#### Findings

| Severity | Location | Finding |
|---|---|---|
| Medium | `docs/DEVELOPMENT.md:150` | "**I/O stays in one collector.** `collect_limits()` reads the files listed above" is not what the code does: `cgroup_cpu_sample()` (`src/main.rs:1939`, called twice from `main` at `2617`/`2621`) is a second reader and reads `/proc/self/cgroup` plus `cpu.stat`/`cpuacct.usage`, which line 134 lists as part of the `collect_limits` sources. This is the implemented CPU-usage sampling recorded in the task file's spec corrections; the plan's "one collector" no longer holds. Fix: say there are two entry points — `collect_limits()` for the one-shot snapshot and `cgroup_cpu_sample()` for the two samples around the existing 200 ms window. |
| Low | `docs/DEVELOPMENT.md:151` | "…so the whole Linux path is unit-tested on every host" overstates coverage: only the pure parsers and formatters are tested; `read_trimmed`, `read_cgroup`, `collect_limits` and `cgroup_cpu_sample` are Linux-only and never execute in the suite (the task record's "Simulated vs real" says exactly that). Suggest "every format is parsed by a pure helper that is unit-tested on every host". |
| Low | `README.md:150` | The caption at line 136 says the resource values are the unit-test fixtures, but `Host RAM ❯ 30.6 GiB` is not one: `test_resource_rows_report_container_limits` asserts `32 GiB` for `total_mem = 34_359_738_368`. Use `32 GiB` or exempt the host total in the caption. |
| Low | `README.md:15` | "when no signature can be read the `Environment` row is omitted (the host is treated as physical)": only a `Physical` result is omitted (`src/main.rs:1598-1602` and `2096-2100`); if `/proc/self/cgroup` itself is unreadable the value is `Unknown` and the row is printed. Rare in practice, but the sentence describes the wrong mechanism. |
| Low | `docs/DEVELOPMENT.md:139` | The data-source list omits `USER`/`LOGNAME`, which `src/main.rs:2059` reads for the `User` row; add them to the marker-variable line so the documented sources are complete. |

#### Could not be verified

- No live Linux, arm64, container or macOS run exists on this host; the docs describe
  fixture-verified behaviour only, which is what they claim.
- `docs/PACKAGING.md`, `RELEASING.md` and `Formula/README.md` still describe 1.2.1 as the
  published release. That is correct today; updating them belongs to the post-release
  package publication, not this task.
- The 2026-12-02 release date is editorial (today's date), not derived from a tagged release.

### Round 4

Verdict: Accepted

Review ran as an **independent OpenCode subagent** (`qa-review`); only this file was edited.
This round re-checked the arm64-Microsoft-VM delta only. `git diff --numstat` is now
`1504/6` for `src/main.rs` (Round 3 was `1485/6`), `1/1` each for `Cargo.toml` /
`Cargo.lock`; the six deletions are still exactly the old `entries` declaration plus
`OS`/`Host`/`Model`/`Uptime` and its `];`. Diffing the Round 3 patch against the current one
shows the delta is confined to `parse_virt_vendor` (`1460-1499`) and its test
(`3100-3129`, renamed and expanded); every other hunk is unchanged, only shifted.

#### Commands re-run (real results, this Windows host, 2026-12-02)

| Command | Result |
|---|---|
| `cargo fmt --check` | exit 0, no output |
| `cargo clippy --all-targets --all-features -- -D warnings` | exit 0, `Finished dev profile ... in 0.08s`, 0 warnings |
| `cargo test --locked` | `test result: ok. 58 passed; 0 failed; 0 ignored` |
| `cargo build --release --locked` | exit 0, `Finished release profile [optimized] ... in 0.11s` |
| `cargo clippy --target x86_64-unknown-linux-gnu --all-targets --all-features --locked -- -D warnings` | exit 0, `Finished dev profile ... in 0.22s` |
| `cargo run --quiet -- --version` | exit 0, `AngkorFetch v1.2.2  •  Fast Cross-Platform System Fetch  •  by AMSDev` |
| `cargo run --quiet --` / `--hinfo` | rows identical to Rounds 2 and 3: no `Environment` row on Windows, nothing added or moved |

#### Code review of the delta

`parse_virt_vendor` now computes `microsoft = hay.contains("microsoft corporation")` and
`virtual_machine = hay.contains("virtual machine")` (`1485-1486`), returns `Hyper-V` when
both hold (`1487-1489`), and keeps the x86 CPUID path: with `hypervisor` present, Microsoft
DMI still yields `Hyper-V` and any other flag yields the generic `Hypervisor` (`1490-1497`);
otherwise `None` -> `Physical`. The 12 vendor markers are unchanged and still evaluated
first.

- **arm64 fix confirmed.** `("Virtual Machine", "Microsoft Corporation", "")` -> `Hyper-V`
  (`test_parse_virt_vendor_microsoft_guests_and_surfaces`), which is the arm64 Azure/Hyper-V
  signature with no `/proc/cpuinfo` flag. This closes Round 3 finding 1.
- **Physical false positive closed.** `("Surface Laptop", "Microsoft Corporation", "")` ->
  `None` -> `Physical`; the pair needs the SMBIOS product string, not just the vendor.
- **Could a real physical machine carry product_name `Virtual Machine`?** No realistic case:
  OEMs ship model names (`Latitude 5490`, `PowerEdge R750`, `Default string`,
  `System Product Name`); `Virtual Machine` is the Hyper-V/Azure SMBIOS product string, and
  the rule additionally requires the Microsoft vendor, so a third-party board with that
  product string would still not match. Microsoft-branded bare metal (Surface, Surface Pro X)
  reports real product names. No false positive path found.
- **Marker ordering regression?** None. VMware, VirtualBox, KVM, QEMU, Xen, EC2, GCE and
  DigitalOcean are still matched by the loop before the Microsoft pair, and a nested case
  (e.g. VMware under Hyper-V) still resolves to the inner guest's own DMI marker.
- **Did dropping the `||` leave anything undetected?** No. Round 3 detected three shapes:
  Microsoft + flag (still `Hyper-V`), non-Microsoft `Virtual Machine` + flag (still detected,
  now labelled `Hypervisor` instead of being guessed as `Hyper-V`, which is more accurate),
  and flag alone (still `Hypervisor`). The delta only adds a shape (Microsoft pair, no flag)
  and removes a wrong vendor guess.
- **Windows/macOS parity.** The changed function is `cfg(any(target_os = "linux", test))` and
  is not referenced from the non-Linux `entries` literal; deletion set and both live runs are
  unchanged.

#### Findings

| Severity | Location | Finding |
|---|---|---|
| Low | `src/main.rs:1485-1489` | Residual, pre-existing and not caused by this delta: a non-Microsoft arm64 guest with SMBIOS product `Virtual Machine` and no cpuinfo `hypervisor` token (e.g. some KubeVirt/bhyve/Cloud Hypervisor guests with generic DMI and no vendor marker) still has no DMI pair to match, so it reports `Physical`. Detection is best-effort by design; Docs should say so rather than claim exact arm64 coverage. |
| Low | `src/main.rs:1482` | The comment says the pair "holds on arm64, where /proc/cpuinfo has no `hypervisor` token" — accurate, but it only holds when the guest's SMBIOS is exposed; arm64 guests that hide DMI or expose generic strings still fall through. Comment-level nuance only. |

No High or Medium findings. Round 1, 2 and 3 items that were fixed stay fixed; the test
suite is 58 and the added lines still contain no `.unwrap()`, `.expect()`,
`#[allow(dead_code)]`, `unsafe` or subprocess call.

#### Could not be verified

- Still a Windows host: no live Linux/arm64, Azure, Hyper-V, Docker, Podman, Kubernetes,
  LXC, WSL2 or Jupyter run. The arm64 reasoning above is from the platform's SMBIOS and
  `/proc/cpuinfo` formats, exercised only through fixtures.
- macOS output not run; parity rests on the untouched non-Linux literal and deletion set.
- README, `docs/DEVELOPMENT.md` and CHANGELOG remain pending (Docs stage); `CHANGELOG.md`
  still does not exist.

### Round 3

Verdict: Accepted

Review ran as an **independent OpenCode subagent** (`qa-review`); only this file was edited.
This round re-checked the post-acceptance delta only. `git diff --numstat` is now
`1485/6` for `src/main.rs` (Round 2 was `1436/6`), `1/1` each for `Cargo.toml` /
`Cargo.lock`; the six deletions are still exactly the old `entries` declaration plus
`OS`/`Host`/`Model`/`Uptime` and its `];`, so Windows and macOS rows cannot have moved.
Diffing the Round 2 patch against the current one shows the delta is confined to four
functions — `parse_virt_vendor` (`1460-1491`), `fmt_cpu_limit` (`1667-1703`),
`fmt_container_cpu_usage` (`1709-1729`) and the `resource_rows` quota gate (`1769-1771`) —
plus one updated test and two new tests. Nothing else moved.

#### Commands re-run (real results, this Windows host, 2026-12-02)

| Command | Result |
|---|---|
| `cargo fmt --check` | exit 0, no output |
| `cargo clippy --all-targets --all-features -- -D warnings` | exit 0, `Finished dev profile ... in 0.18s`, 0 warnings |
| `cargo test --locked` | `test result: ok. 58 passed; 0 failed; 0 ignored` |
| `cargo build --release --locked` | exit 0, `Finished release profile [optimized] ... in 0.22s` |
| `cargo clippy --target x86_64-unknown-linux-gnu --all-targets --all-features --locked -- -D warnings` | exit 0, `Finished dev profile ... in 0.15s` |
| `cargo run --quiet -- --version` | exit 0, `AngkorFetch v1.2.2  •  Fast Cross-Platform System Fetch  •  by AMSDev` |
| `cargo run --quiet --` / `--hinfo` | rows identical to Round 2: no `Environment` row, no new/moved rows on Windows |

Added lines still contain no `.unwrap()`, `.expect()`, `#[allow(dead_code)]`, `unsafe`,
`is_multiple_of` or `Command::new` (scan count 0); `Cargo.toml`/`Cargo.lock` still show only
the `1.2.1` -> `1.2.2` bump and no dependency change.

#### Delta review

1. **Overflow safety.** `resource_rows` compares in u128
   (`(quota as u128) < (host.cores as u128) * (period as u128)`), `fmt_cpu_limit` uses
   `u128` `saturating_mul`/`saturating_add` around the same rounding formula, and
   `fmt_container_cpu_usage` uses `saturating_mul` for the numerator while the denominator
   (`elapsed as u128 * quota as u128`) is a product of two `u64`s, which always fits `u128`.
   `fmt_container_cpu_usage` still rejects `elapsed == 0` and `quota == 0` / `period == 0`
   before dividing. `test_cpu_limits_are_overflow_safe` runs in the debug profile (overflow
   checks on) with `period = u64::MAX` and now passes instead of panicking; the fixtures
   (`0.15`, `1.5`, `2 vCPU`, `50.0% of 0.15 vCPU`) are unchanged and still exact.
2. **`CPU Limit: 0 vCPU`** (pinned by the new test) is a genuine rounding of a pathological
   `quota = 1, period = u64::MAX`, i.e. < 0.005 vCPU. My view: acceptable and better left as
   is. No container runtime can produce it (the smallest practical setting,
   `--cpus=0.01`, is `1000/100000` -> `0.01 vCPU`), and suppressing the row when the value
   rounds to zero would leave `Host CPU` with no limit row at all, which is more confusing
   than a rounded `0 vCPU`. Truthful number, impossible input, tested.
3. **Hyper-V / Azure.** `parse_virt_vendor` no longer matches Microsoft DMI on its own; the
   `hypervisor` cpuinfo token is required, and only then does `microsoft corporation` /
   `virtual machine` upgrade the label from `Hypervisor` to `Hyper-V`. Verified for the
   realistic x86_64 cases: `("Virtual Machine", "Microsoft Corporation", flags…hypervisor)`
   -> `Hyper-V`, `("", "Microsoft Corporation", flags…hypervisor)` -> `Hyper-V`, bare-metal
   `("Surface Laptop", "Microsoft Corporation", "")` -> `None` -> `Physical`
   (`test_parse_virt_vendor_requires_hypervisor_flag_for_microsoft_dmi`). Azure/Hyper-V
   x86_64 guests do expose the CPUID hypervisor bit in `/proc/cpuinfo`, and no bare-metal
   x86 machine does, so on x86_64 the split is now better than in Round 2 (the false
   positive is gone, the true positive stays); on arm64 it is worse (finding 1). No other
   marker (VMware/VBox/KVM/QEMU/Xen/EC2/GCE/DO) changed or moved.
4. **Windows/macOS parity.** Non-Linux `entries` literal untouched, the `cfg` block still
   excludes every new item, and both live runs match the pre-change row list. macOS not
   runnable (see below).

#### Findings

| Severity | Location | Finding |
|---|---|---|
| Low | `src/main.rs:1484-1489` | Requiring the `hypervisor` token regresses Microsoft guests on **arm64**, a release target (`aarch64-unknown-linux-gnu`): arm64 `/proc/cpuinfo` has no `hypervisor` token (it is an x86 CPUID bit), so an Azure/Hyper-V ARM64 VM with DMI `Virtual Machine` / `Microsoft Corporation` now returns `None` -> `Physical` (Round 2 matched the product string alone). x86_64 guests are unaffected, and a missing row is safer than the Round 2 bare-metal false positive, so this does not block. A one-line fix if wanted: treat the SMBIOS product `virtual machine` as proof on its own (bare-metal hardware does not use it) or also check `/sys/hypervisor`. Docs should say `Environment` is best-effort. |
| Low | `src/main.rs:1718-1724` | With a hostile `cpu.max` the saturating numerator can now reach `u128::MAX`, which prints a nonsense figure in the `1844674407370955161…%` range instead of panicking. Only reachable from a corrupted cgroup file; no panic, NaN or division by zero is possible any more, so this is acceptable defensive behaviour. |

No High or Medium findings; the Round 1 and Round 2 items that were fixed stay fixed.

#### Could not be verified

- Still a Windows host: every Linux and container path is fixture-only; the Linux code is
  type-checked/linted for `x86_64-unknown-linux-gnu` but never linked or run, and no live
  Hyper-V, Azure, Docker, Podman, Kubernetes, LXC, WSL2 or Jupyter output was observed.
- arm64 behaviour (finding 1) is reasoned from the platform's `/proc/cpuinfo` format, not
  observed here.
- macOS output not run; parity rests on the untouched non-Linux literal and deletion set.
- README, `docs/DEVELOPMENT.md` and CHANGELOG remain pending (Docs stage); `CHANGELOG.md`
  still does not exist.

### Round 2

Verdict: Accepted

Review ran as an **independent OpenCode subagent** (`qa-review`) on the fresh working tree;
the reviewer changed nothing but this file. Round 1 findings were re-checked in the code and
by running the checks, not from Dev's summary. `git diff --numstat` is now
`1436/6` for `src/main.rs` (was `1270/6`), `1/1` each for `Cargo.toml` and `Cargo.lock`;
`git status --short` still lists only those three modified files plus this untracked task
file, and nothing is staged. The 6 deletions in `src/main.rs` are still exactly the old
`entries` declaration, `("OS", os)`, `("Host", hostname)`, `("Model", model)`,
`("Uptime", uptime)` and its closing `];`.

#### Commands re-run (real results, this Windows host, 2026-12-02)

| Command | Result |
|---|---|
| `cargo fmt --check` | exit 0, no output |
| `cargo clippy --all-targets --all-features -- -D warnings` | exit 0, `Finished dev profile ... in 0.09s`, 0 warnings |
| `cargo test --locked` | `test result: ok. 56 passed; 0 failed; 0 ignored` |
| `cargo build --release --locked` | exit 0, `Finished release profile [optimized] ... in 0.22s` |
| `cargo run --quiet -- --version` | exit 0, `AngkorFetch v1.2.2  •  Fast Cross-Platform System Fetch  •  by AMSDev` |
| `cargo run --quiet -- --hinfo` | exit 0, rows: Motherboard, BIOS, Serial, CPU, GPU, Memory, RAM, Disk, Disk Model, Disk Type, Display, Ports, WiFi, Battery — unchanged, no `Environment` on Windows |
| `cargo run --quiet --` | exit 0, rows: OS, Host, Model, Uptime, CPU, CPU Usage, GPU, GPU Usage, Memory, Disk, Display, Shell, Terminal, DE, Packages, Battery, Local IP — unchanged |
| `cargo clippy --target x86_64-unknown-linux-gnu --all-targets --all-features --locked -- -D warnings` | exit 0, `Finished dev profile ... in 0.11s` |
| `python -m unittest discover -s scripts -p "test_*.py"` | `Ran 35 tests in 0.727s` -> `OK`, exit 0 (re-run for completeness; no script file changed) |
| `python scripts/sync_package_manifests.py --check` | `Formula/angkorfetch.rb matches the generated shape (v1.2.1)`, exit 0 |

For the behaviours without a unit test, the pure functions were copied with the file into a
throwaway crate under the approved temp directory (repo untouched) and executed in a debug
test build; those outputs are quoted as "probe" below.

#### Round 1 findings — verified fixed

| # | Finding | Evidence |
|---|---|---|
| 1 | v1 swap 0 produced `NaN%`/`inf%` | `collect_limits` now drops a computed v1 swap limit of `0` (`2025`: `.filter(\|swap\| *swap > 0)`), `resource_rows` renders `Swap` only for `limit > 0` (`1826`), and `fmt_mem_usage` returns without any division when `limit == 0` (`1650-1656`). Probe: `swap_limit: Some(0)` with `swap_used: Some(1 MiB)` gives labels `["CPU","CPU Usage","GPU","GPU Usage","Memory","Disk"]` — no `Swap` row. Tests `test_resource_rows_omit_zero_swap_limit`, `test_fmt_mem_usage_handles_zero_limit`, `test_resource_rows_render_bounded_swap` pass (`256 MiB / 1 GiB (25.0%)`). |
| 2 | Hyper-V / Azure guests reported `Physical` | `MARKERS` gained `("microsoft corporation", "Hyper-V")` (`1475`) and `("virtual machine", "Hyper-V")` (`1476`), plus a `hypervisor` cpuinfo fallback (`1485`). Probe: `parse_virt_vendor("Virtual Machine", "Microsoft Corporation", "")` -> `Some("Hyper-V")`, `detect_environment` -> `"Virtual Machine (Hyper-V)"`. |
| 3 | Cloud vendors rendered `Virtual Machine (vendor)` | New `is_cloud_vendor` (`1555`) used by `detect_environment`; tests assert `VPS (Amazon EC2)`, `VPS (Google Compute Engine)`, `VPS (DigitalOcean)`, `VPS (Microsoft Azure)`, and `Virtual Machine (Hypervisor)` for the generic flag. |
| 4 | Docker in WSL2 showed only `WSL2` | `detect_environment` pushes `wsl` and `runtime` independently; `test_detect_environment_prefers_wsl` asserts `WSL2` for WSL alone and `WSL2 / Docker` for both. |
| 5 | cpuset arithmetic could overflow | `parse_cpuset_count` uses `checked_sub`/`checked_add` for the range size and the running total (`1382-1383`); probe: `"0-18446744073709551615"` -> `None` in a debug build with no panic; `"3-1"` still `None`. |
| 6 | `[M of N]` could print M > N | Guard is `*avail > 0 && *avail < host.cores` (`1771`); test asserts `16` yields plain `8 vCPU`. |
| 7 | `is_multiple_of` needed Rust 1.87 | `fmt_cpu_limit` now uses `/` and `%` (`1665-1691`); a scan of all added lines finds no `is_multiple_of`; fixtures still exact (`0.15 vCPU`, `1.5 vCPU`, `2 vCPU`, `2 cores (cpuset)`). |
| 8 | EUID / zero-limit / swap rows untested | `test_user_row_reports_effective_uid`, `test_fmt_mem_usage_handles_zero_limit`, `test_resource_rows_render_bounded_swap`, `test_resource_rows_omit_zero_swap_limit` all exist and pass; suite is 56. |
| 9 | Hygiene | No `.unwrap()`/`.expect()`/`#[allow(dead_code)]`/`unsafe`/`Command::new` in added lines; deps unchanged (only the two version lines in `Cargo.*`); the live Windows run matches the pre-change row list byte for byte. |

Also confirmed: `parse_cpu_stat_usage` compares the whole first token, so a key such as
`usage_usec_extra` cannot match; `ascii_lower` returns `Cow<'_, str>` tied to its single
input lifetime, borrows when the text is already lowercase, and still lowercases mixed case
(`test_parse_kubernetes_marker_is_case_insensitive`); `collect_limits` lowercases
`mountinfo` once and the parsers borrow it.

#### Findings (all Low, none blocking)

| Severity | Location | Finding |
|---|---|---|
| Low | `src/main.rs:1475` | Any Microsoft-branded bare-metal machine is classified as a VM: probe `parse_virt_vendor("Surface Laptop 5", "Microsoft Corporation", "")` -> `Some("Hyper-V")` -> `Environment ❯ Virtual Machine (Hyper-V)`. The Dev note in *Notes and Limitations* ("accepted as the cost of detecting the Hyper-V family from DMI alone") is **half honest**: it discloses the false positive, but the stated cause is wrong, because the same change adds the `hypervisor` cpuinfo fallback that distinguishes guests from bare metal; the reach is also wider than "a bare-metal Surface" (any Microsoft-branded physical hardware). One-line tightening if the maintainer wants it: require `virtual machine` or the `hypervisor` flag before the Microsoft marker. Accepted as a narrow, disclosed limitation; the note should be reworded and Docs must not promise exact Physical/VM separation. |
| Low | `src/main.rs:1476,1485` | `("virtual machine", ...)` labels any unknown hypervisor as `Hyper-V`, and Azure guests read `Virtual Machine (Hyper-V)` rather than `VPS (Microsoft Azure)`; the note "which also covers Azure guests" is true only for detecting a VM, not for the VPS label. |
| Low | `src/main.rs:1764` | `quota < host.cores as u64 * period` still multiplies unchecked: probe with `period = u64::MAX` panicked with `attempt to multiply with overflow` in a debug build (release wraps silently). Only reachable from a corrupted `cpu.max`, same class as the cpuset overflow that was fixed; `saturating_mul` or a u128 compare would close it. |
| Low | `src/main.rs:1808-1822` | With `mem_limit` set and `mem_used` missing, probe labels are `CPU, CPU Usage, GPU, GPU Usage, Host RAM, RAM Limit, Disk`: no `RAM Usage` and no `Memory`, so host RAM usage disappears when `memory.current` is unreadable. Truthful and untested; consider keeping `Memory` alongside the limit rows. |
| Low | `src/main.rs:2602-2606`, `2635-2645` | A CPU counter reset between the two samples is flattened by `saturating_sub` to `0.0% of 0.15 vCPU` (probe), i.e. a reset is reported as idle; missing counters do fall back correctly to the host figure. |
| Low | `src/main.rs:1876-1884` | `cgroup_path` does not defend against an absolute `rel`; `PathBuf::push` replaces the base (probe -> `/etc/passwd\memory.max`). Unreachable today because both parsers strip leading `/`, but a `trim_start_matches('/')` in the helper would make it safe by construction. |

#### Could not be verified

- Same as Round 1: no Linux or container runtime here, so every `/proc`, `/sys/fs/cgroup`,
  `/dev/dri`, `/.dockerenv`, DMI, WSL, `cpu.stat`/`cpuacct.usage` and disabled-swap path is
  **fixture/probe only**; the Linux code is type-checked and linted for
  `x86_64-unknown-linux-gnu` but never linked or run.
- macOS output could not be run; parity rests on the `cfg(not(target_os = "linux"))` literal
  and the unchanged deletion set.
- The Surface / Hyper-V / Azure DMI values are documented firmware strings, not observed on
  this host.
- README, `docs/DEVELOPMENT.md` and CHANGELOG remain pending (Docs stage); `CHANGELOG.md`
  still does not exist. Docs must describe `Environment` as best-effort detection, including
  the known Microsoft-hardware ambiguity.

### Round 1

Verdict: Changes requested

Review ran as an **independent OpenCode subagent** (`qa-review`); the code was written by
the Dev subagent and this reviewer changed nothing outside this file. Reviewed the full
working-tree diff of `src/main.rs` (1270 insertions, 6 deletions), `Cargo.toml`,
`Cargo.lock`, and the untracked task file. `git status --short` shows only those four
paths; no file was staged.

#### Commands re-run (real results, this Windows host, 2026-12-02)

| Command | Result |
|---|---|
| `cargo fmt --check` | exit 0, no output |
| `cargo clippy --all-targets --all-features -- -D warnings` | exit 0, `Finished dev profile ... in 0.27s`, 0 warnings |
| `cargo test --locked` | `test result: ok. 50 passed; 0 failed; 0 ignored` |
| `cargo build --release --locked` | exit 0, `Finished release profile [optimized] ... in 0.07s` |
| `cargo run --quiet -- --version` | exit 0, `AngkorFetch v1.2.2  •  Fast Cross-Platform System Fetch  •  by AMSDev` |
| `cargo run --quiet -- --hinfo` | exit 0, rows: Motherboard, BIOS, Serial, CPU, GPU, Memory, RAM, Disk, Disk Model, Disk Type, Display, Ports, WiFi, Battery — no `Environment` row on Windows |
| `cargo run --quiet --` | exit 0, rows: OS, Host, Model, Uptime, CPU, CPU Usage, GPU, GPU Usage, Memory, Disk, Display, Shell, Terminal, DE, Packages, Battery, Local IP — no new rows on Windows |
| `cargo clippy --target x86_64-unknown-linux-gnu --all-targets --all-features --locked -- -D warnings` | exit 0, `Finished dev profile ... in 0.33s` |
| `python -m unittest discover -s scripts -p "test_*.py"` | `Ran 35 tests in 0.239s` -> `OK`, exit 0 |
| `python scripts/sync_package_manifests.py --check` | `Formula/angkorfetch.rb matches the generated shape (v1.2.1)`, exit 0 |
| local `rustc` snippet mirroring the `Swap` format (`0.0/0.0`, `n/0.0`) | `0 B / 0 B (NaN%)` and `inf%` — evidence for finding 1 |

`bash -n` not run: no shell file changed. `git diff -U0` confirms the only deleted lines in
`src/main.rs` are the old `entries` declaration, `("OS", os)`, `("Host", hostname)`,
`("Model", model)`, `("Uptime", uptime)` and its closing `];` — i.e. the Windows/macOS row
list and every literal value are source-identical, and the run output matches the row list
recorded by Dev.

#### Findings

| Severity | Location | Finding |
|---|---|---|
| Medium | `src/main.rs:1982,1990,1790-1800` | cgroup v1 swap can print a fabricated number: `memsw.limit_in_bytes - limit_in_bytes` and `memsw.usage_in_bytes - usage_in_bytes` use `saturating_sub`, so a container with swap disabled (`--memory-swap` equal to `--memory`) yields `Some(0)` for both and the row prints `Swap ❯ 0 B / 0 B (NaN%)` (or `inf%` when usage is nonzero against a zero limit). Formatting verified locally: `{:.1}` of `0.0/0.0` is `NaN`, of `n/0.0` is `inf`. Fix: treat a v1 swap limit of 0 as "no swap" (omit the row) and guard the percentage against `limit == 0`; add a test. |
| Medium | `src/main.rs:1462-1478` | The Hyper-V family is undetectable: `MARKERS` has `microsoft azure`, but Azure/Hyper-V guests expose DMI `sys_vendor = "Microsoft Corporation"`, `product_name = "Virtual Machine"` and a physical CPU brand, so no marker matches and the host is classified `Physical` with no `Environment` row. Requirement 1 ("VM/VPS" distinguishable) and the plan's Azure entry are not met for a mainstream provider. Fix: match `microsoft corporation` + `virtual machine` (-> Hyper-V/Azure) and/or treat the `/proc/cpuinfo` `hypervisor` flag as generic VM evidence. |
| Low | `src/main.rs:1462-1478`, `1538-1554` | Every virt result renders as `Virtual Machine (vendor)`; the plan's `VPS (vendor)` label for cloud vendors is never produced. Distinguishable, but a plan deviation with no test. |
| Low | `src/main.rs:1538-1556` | Docker inside WSL2 reports `Environment ❯ WSL2` (WSL wins) while `limits.container` is true, so `Disk Quota`/`User`/`Privileges` still print; a combined `WSL2 / Docker` would match "combined where true". Current order is the plan's, hence Low. |
| Low | `src/main.rs:1385` | `total += high - low + 1` is unchecked; an absurd cpuset such as `0-18446744073709551615` overflows and panics a debug build. Theoretical for kernel-written files, but the repo rule is "no panics on system data". Use `checked_add`/`saturating_add`. |
| Low | `src/main.rs:1690-1703`, `1618-1626` | The `, EUID N` branch of `user_row` (effective != real) and `fmt_mem_usage` with a zero limit have no test, and no test covers a `Swap` row at all (which is why the first finding slipped through). |
| Low | `src/main.rs:1494-1495`, `1519` | `/proc/self/mountinfo` (~100 KB) is lowercased in `parse_container_runtime` and again via `format!` + `to_lowercase` in `parse_kubernetes_marker` on every Linux run: three large transient allocations. No measurable cost next to the existing subprocess calls, but easy to halve. |
| Low | `src/main.rs:1733-1742` | The `Host CPU` bracket guard only rejects `avail == cores`, so `[16 of 8 CPUs available]` could print if `available_parallelism` ever exceeds `sys.cpus().len()`; use `avail < cores`. |
| Low | `src/main.rs:1649-1651` | `u64::is_multiple_of` needs Rust >= 1.87. No `rust-version` is declared and CI uses `dtolnay/rust-toolchain@stable`, so this only affects older local toolchains. |
| Low | `src/main.rs:1538-1556` | The Jupyter label is `Docker / Jupyter`, not the brief's `Linux Container / Jupyter` (documented by Dev; cosmetic). |

#### Criteria that passed

- Environment uses independent signals (files, cgroup, DMI, cpuinfo, kernel strings, env
  markers); hostname is never consulted for detection.
- cgroup v2 and v1 code paths exist for cpu.max / cfs quota + period, cpuset, memory.max /
  memory.current, memory.limit_in_bytes / memory.usage_in_bytes, swap, `max`, `0` and the
  v1 sentinel (rejected at `>= 1 << 60`); missing/malformed files degrade to `None`.
- Regression fixture is exact: `0.15 vCPU`, `512 MiB`, `176.5 MiB / 512 MiB (34.5%)`,
  `512 MiB (335.5 MiB free)`, and `50.0% of 0.15 vCPU`.
- Limited view order is `CPU` (model) -> `Host CPU` -> `CPU Limit` -> `CPU Usage` ->
  `GPU`/`GPU Usage` -> `Host RAM` -> `RAM Limit` -> `RAM Usage` -> `Disk` -> `Disk Quota` ->
  `User` -> `Privileges`; `Environment` is emitted by `main()` directly after `OS` and at
  index 3 (after `Serial`) in `--hinfo`; equality with host data suppresses the split (tested).
- Disk uses `Disks` mounted-filesystem usage and `Disk Quota: Unknown` in containers; no
  quota number is invented.
- GPU appends ` (no device access)` only when the container lacks `/dev/dri`/`/dev/nvidia0`
  and the host adapter is not `Unknown`/`N/A`.
- Security: reads only `/proc`, `/sys/fs/cgroup`, DMI files and five named env vars; no
  writes, no privilege change, no secret/env dump, no new subprocess, no new crate.
- No `.unwrap()`/`.expect()` added, no new `#[allow(dead_code)]`, no `unsafe`; 34 new parser
  and formatter tests (suite total 50); version is 1.2.2 in `Cargo.toml` and only the
  `angkorfetch` entry of `Cargo.lock`.
- Performance: one existing 200 ms `sleep` (no second sleep), two `cpu.stat`/`cpuacct.usage`
  samples around it, one `collect_limits()` per run (~16 small reads plus `mountinfo`).

#### Could not be verified

- No Linux or container runtime is available here, so every `/proc`, `/sys/fs/cgroup`,
  `/dev/dri`, `/.dockerenv`, DMI, WSL and `cpu.stat`/`cpuacct.usage` path is **fixture-only**,
  and the container CPU percentage was never measured against a live cgroup. The Linux code
  was only type-checked/linted with `--target x86_64-unknown-linux-gnu` (no link, no run).
- macOS output could not be run; parity rests on the `cfg(not(target_os = "linux"))`
  literal plus the source diff (no other deletions).
- The Hyper-V/Azure DMI strings in finding 2 are cited from the platform's documented
  firmware values, not observed on this host.
- README, `docs/DEVELOPMENT.md` and CHANGELOG are not updated yet (`CHANGELOG.md` does not
  exist); that is Docs work after QA, not a defect of this diff.

## Documentation Updates

Author: Docs subagent · Date: 2026-12-02

| File | Change |
|---|---|
| `README.md` | Added one Features bullet for Linux environment/limit detection (cgroup v1/v2, Docker/Podman/Kubernetes/LXC/WSL2/VM/VPS/Jupyter, best-effort); added a clearly labelled *simulated* container example using the verified fixture rows and values, with a note that unrelated rows are omitted; added one sentence that Windows/macOS output is unchanged and limit rows appear only when smaller than the host value; sample banner version is now v1.2.2. Flags table unchanged (no new flags) and package status markers untouched. |
| `docs/DEVELOPMENT.md` | Linux bullets now list the new sources: `/proc/self/cgroup`, `/sys/fs/cgroup` (v2 and v1 controllers, `cpu.stat`/`cpuacct.usage`), `/proc/self/status`, `/proc/sys/kernel/osrelease` + `/proc/version`, `/proc/cpuinfo`, DMI vendor/product, `/proc/self/mountinfo`, `/dev/dri` + `/dev/nvidia0`, and the container/Jupyter marker files and variables. Added a short "Environment and Resource Limits (Linux)" note: `cfg`-gated I/O, pure `parse_*` parsers tested on every host, the single `resource_rows` Host/Limit planner, no new subprocess or crate, and missing/malformed files degrade to omitted rows or `Unknown`. |
| `CHANGELOG.md` | New file: header line, `## [1.2.2] - 2026-12-02` with Added/Changed/Fixed bullets covering only the verified behaviour, an explicit note that Linux container/cgroup paths are fixture-tested on Windows and were not run live, and a one-line `[1.2.1]` previous-release entry without invented detail. |

Deliberately not changed: the README flags table (no new flags), the package status table and
`docs/PACKAGING.md` markers (no packaging change), `CONTRIBUTING.md`, `AGENTS.md`, and the
`/task` command docs (no workflow change), and the README "Supported Platforms" table (its Linux
summary `/sys`, DMI, `lspci`, `dmidecode` is still accurate).

## Git Commit

- Commit Message: feat(linux): detect environment and cgroup resource limits [TASK-013]
- Commit Hash: db7fd3c

## Final Report

**Root cause.** Every collector read host data only: `sysinfo` totals for CPU/RAM, all mounted
disks for disk usage, and the host display adapter for GPU. Nothing read `/proc/self/cgroup`,
`/sys/fs/cgroup`, `/proc/self/status`, or container markers, so a container with 0.15 vCPU and
512 MiB printed the 8-core / 30 GiB node it happened to run on.

**Implemented.** Linux-only, standard-library detection in `src/main.rs`:

- Environment from independent signals: Docker, Podman, Kubernetes, LXC/LXD, WSL/WSL2, VM/VPS
  (hypervisor and cloud vendor), Jupyter, Physical, Unknown, combined when true.
- cgroup v2 and v1: CPU quota (`cpu.max`, `cpu.cfs_quota_us`/`cpu.cfs_period_us`), affinity
  (`cpuset.*`), fractional limits (`0.15 vCPU`), container-scoped CPU usage from
  `cpu.stat`/`cpuacct.usage` sampled around the existing 200 ms window.
- Memory limit/usage/free and swap for v2 and v1, with `max` and the v1 sentinel treated as
  unlimited; disk from mounted filesystems with `Disk Quota: Unknown` in containers; GPU host
  vs accessible (`no device access`); `User (UID/EUID)`, `NoNewPrivs`, `Privileges`.
- One `resource_rows` planner prints a Host/Limit pair only when the limit is finite and smaller
  than the host value, so physical machines and full VPSes keep their existing rows.

Windows and macOS output is byte-identical in structure to v1.2.1.

**Before / after (regression fixture, simulated).** Before: `CPU ❯ AMD EPYC 7R13 (8 cores) @
2.45 GHz`, `Memory ❯ … / 30.6 GiB`, no limit rows. After: `CPU ❯ AMD EPYC 7R13`,
`Host CPU ❯ 8 vCPU`, `CPU Limit ❯ 0.15 vCPU`, `CPU Usage ❯ 50.0% of 0.15 vCPU`,
`Host RAM ❯ 32 GiB`, `RAM Limit ❯ 512 MiB (335.5 MiB free)`,
`RAM Usage ❯ 176.5 MiB / 512 MiB (34.5%)`, `Disk Quota ❯ Unknown`, `User ❯ jovyan (UID 1000)`,
`Privileges ❯ Restricted (NoNewPrivs)`. On this Windows host the default and `--hinfo` output
keeps exactly the v1.2.1 row list (only the version and dynamic values differ).

**Validation.** `cargo fmt --check` (0), `cargo clippy --all-targets --all-features -- -D
warnings` (0), `cargo test --locked` (58 passed), `cargo build --release --locked` (0), Linux
cross-target clippy (0), 35 script tests (`OK`), manifest `--check` (OK), `--version`/`--hinfo`/
default runs on Windows (0). `bash -n` could not run (no bash on this host); no shell file
changed.

**Performance.** No new subprocess, no new crate, no added sleep. Linux adds ~16 small file
reads (a few KiB) plus one extra `cpu.stat` sample reusing the existing 200 ms window.

**Known limitations.** Linux, arm64, and container paths are fixture-tested only — no live
Docker/Podman/Kubernetes/LXC/WSL2/Jupyter/macOS run was performed. `Disk Quota` is `Unknown`
inside containers because `std` has no `statfs`. Container CPU usage is a 200 ms sample, not an
average. Jupyter inside a container prints the detected runtime (`Docker / Jupyter`) rather than
the generic `Linux Container / Jupyter` from the illustrative example, because the requirement
asks Docker and Podman to be distinguished. Hyper-V detection is best-effort for exotic
non-Microsoft arm64 guests.

**Release readiness.** Code, tests, docs, changelog, and version pins are at 1.2.2 and validated
locally. Nothing is pushed, tagged, or published; that needs maintainer approval.

## Notes and Limitations

- Stage delegation: Advisor, Dev, QA Review, and Docs ran as separate `advisor`, `dev`,
  `qa-review`, and `docs` subagents; final validation and commits stayed in the main session.
  QA Rounds 1-5 were independent. QA Round 6 (docs re-check) could not run as a subagent: the
  `qa-review` subagent failed twice with a provider `Insufficient Balance` error, so the main
  session performed that delta re-check and recorded it as **not independent**.
- No real Docker/Kubernetes/LXC host is available on this Windows workstation; those paths
  are validated with fixtures and clearly reported as simulated.
- A CHANGELOG.md does not exist yet; Docs creates one if a changelog update is required.
- Advisor plan (2026-12-02) freezes the parser set, the row table, and the label names; the
  maintainer's output spec overrides the row table where they differ (see "Spec corrections"):
  container CPU usage is now implemented from `cpu.stat`/`cpuacct.usage` deltas sampled around the
  existing 200 ms sleep. The one remaining deliberate exclusion is a real disk quota: `std` has no
  `statfs`, so `Disk Quota` reports `Unknown` inside containers.
- Dev (2026-12-02): `collect_limits()` returns `(ResourceLimits, Option<String>)` because
  `Environment` is emitted by `main()` (single owner) and never by `resource_rows`.
- Dev (2026-12-02): the container CPU-usage percentage is computed from a 200 ms sample, so it is
  a short-window figure, not an average; on very idle or very busy containers it will be noisy.
- Linux file paths are read but never executed in CI; only fixtures and unit tests prove them on
  this Windows host, so the final report must label Linux container output as simulated.
- Dev (2026-12-02): the Linux `cfg` code was also cross-checked with
  `cargo clippy --target x86_64-unknown-linux-gnu ... -D warnings` (type-check only, no link or
  run), which is what keeps the Linux-only helpers free of warnings instead of `#[allow(dead_code)]`.
- Dev (2026-12-02): `detect_environment` emits the plan's `Docker / Jupyter`, not the brief's
  `Linux Container / Jupyter`; see the Implemented subsection under Implementation Plan.
- Dev (QA Round 1): no `u64::is_multiple_of` anywhere, so no Rust 1.87+ requirement; `fmt_cpu_limit`
  uses plain division/remainder. `parse_cpuset_count` is overflow-free (`checked_*`), a v1 swap
  limit of `0` (swap disabled) and any zero memory limit never divide by zero, and
  `/proc/self/mountinfo` is lowercased once per run (parsers borrow it via `ascii_lower`).
- Dev (QA Round 1): DMI `sys_vendor = "Microsoft Corporation"` now classifies as `Hyper-V`, which
  also covers Azure guests; a bare-metal Surface would be mislabelled, accepted as the cost of
  detecting the Hyper-V family from DMI alone.
- Dev (post Round 2): Microsoft DMI alone is never proof (a bare-metal Surface reports the same
  vendor). The guest signature is `Microsoft Corporation` + `product_name = "Virtual Machine"`,
  which needs no cpuinfo flag (arm64 has none); on x86 the `hypervisor` flag still maps Microsoft
  DMI to `Hyper-V` and an unknown vendor to `Hypervisor`.
- Dev (post Round 2): every CPU-limit arithmetic path is u128 and saturating
  (`resource_rows` quota gate in u128, `fmt_cpu_limit`, `fmt_container_cpu_usage`), so hostile
  cgroup values at `u64::MAX` cannot panic a debug build; they clamp or report `0 vCPU`.
- Dev (final, 2026-12-02): packaging version pins bumped to 1.2.2 for PKGBUILD, deb/rpm build
  scripts, the RPM spec (+ one changelog entry), snapcraft, Flatpak manifest and metainfo. Only
  version literals changed: `git diff --numstat` shows 1/1 per file, 4/1 for the spec and 1/0 for
  metainfo, with no whole-file rewrite and the working-tree line endings unchanged
  (`w/crlf` for PKGBUILD/spec/snapcraft/Flatpak, `w/lf` for the two `eol=lf` shell scripts).
  `python scripts/sync_package_manifests.py --check` and
  `python -m unittest discover -s scripts -p "test_*.py"` (35 tests) still pass.
  `grep -rn "1\.2\.1" linux/ snap/ flatpak/` leaves only two justified historical strings:
  `linux/rpm/angkorfetch.spec:38` (previous changelog entry) and
  `flatpak/io.github.AMRSKH.angkorfetch.metainfo.xml:22` (previous `<release>`). `Formula/`,
  `winget-pkgs/`, workflows and installers were not touched, and no SHA256 was edited. The Flatpak
  metainfo entry uses the repo's existing `<release ... />` spacing rather than `.../>`.
  `bash -n` was not run because bash is unavailable on this host.
- Docs (2026-12-02): `CHANGELOG.md` now exists (1.2.2 entry plus a one-line 1.2.1 marker); the
  stale "does not exist yet" notes above are kept only as the QA record.
