Author: AI Agent (OpenCode)
Date: 2026-12-02
Task: TASK-015
Status: Completed

# TASK-015: Use N/A Everywhere, Detect Linux GPUs Without lspci, and Hide Unmeasurable Disk Quota

## Objective

Three output-quality fixes requested after the live Kubernetes/Jupyter run:

1. Replace every user-visible `Unknown` with `N/A` on all platforms, so the tool never prints
   two different words for the same idea (`GPU Usage` already prints `N/A`).
2. Detect a Linux GPU from sysfs PCI devices when `lspci` is unavailable (the usual case in
   containers), and print `None` when the machine genuinely has no display adapter.
3. Stop printing `Disk Quota ❯ Unknown` inside a container. Print the row only when a quota
   value is actually known.

## Background

The live run (2026-12-02) in a managed Kubernetes/Jupyter pod printed:

```text
 ● GPU          ❯ Unknown
 ● Disk Quota   ❯ Unknown
```

`lspci` is not installed in the pod, so `get_gpu()` had no way to look at hardware, even though
`/sys/bus/pci/devices` is readable. The node is an `m6a.2xlarge`, which has no GPU at all, so the
honest answer is `None`, not `Unknown`. `Disk Quota` can never be measured with `std` alone in a
container, so the row is noise.

## Requirements

1. All user-visible fallbacks print `N/A`, on Windows, Linux, and macOS. This includes values
   produced inside embedded PowerShell and `sh` commands.
2. Comparisons and filters that treated the literal `Unknown` as "no value" must still reject a
   value that arrives as `Unknown` from an external tool, while accepting the new `N/A`.
3. Linux GPU detection order: match the controller class in `lspci`, then run a sysfs PCI scan
   (`/sys/bus/pci/devices/*/class` starting `0x03`, with the vendor id for the name). A complete
   scan with no visible display adapter reports `None`; an incomplete scan with no match reports
   `N/A`.
4. Container GPU note `(no device access)` stays, but only for a real adapter.
5. `Disk Quota` row is pushed only when `ResourceLimits::disk_quota` is `Some`.
6. No new crate, subprocess, telemetry, or permission change. No version bump (1.2.2 is still
   unreleased).

## Scope

- `src/main.rs`:
  - Replace `"Unknown"` fallbacks with `"N/A"` and keep the sentinel filters working.
  - Add `parse_pci_gpu_class`, `pci_gpu_vendor_name`, and `scan_pci_gpu` under
    `#[cfg(any(target_os = "linux", test))]`; use the scan in `get_gpu()`.
  - Push the `Disk Quota` row only for `Some`.
  - Tests: PCI class parsing, vendor mapping, `None` when no display device, `N/A` fallbacks,
    and the Disk Quota row rule.
- `README.md`: wording and the container example.
- `docs/DEVELOPMENT.md`: Linux GPU data source and fallback wording.
- `CHANGELOG.md`: update the 1.2.2 entry.

## Out of Scope

- Reading PCI device ids to name an exact GPU model (no id database without a crate); the vendor
  name is the fallback.
- Real filesystem quotas (XFS project quota, Kubernetes ephemeral storage); they are not exposed
  without root or extra tools.
- Any layout, colour, logo, flag, or installer change.

## Assigned Roles

- Advisor: skipped; the user chose the exact behaviour and the change is mechanical.
- Dev: main session.
- QA Review: subagent `qa-review`.
- Docs: main session.

## Implementation Plan

1. Add `const NA: &str = "N/A";` and replace fallback literals with it. Update the two sentinel
   filters (`ram_vendor`, `ram_vendor_linux`) to reject both `N/A` and `Unknown`.
2. Add the PCI helpers and the `get_gpu` fallback.
3. Gate the Disk Quota row on `Some`.
4. Update tests, README, docs, changelog.
5. Run the full validation set and ask QA to review.

## Dependencies

No new dependencies. The PCI fallback uses `std::fs`; `lspci` is now called directly and
`nvidia-smi` is unchanged.

## Acceptance Criteria

- [x] Missing-value fallbacks use `N/A` on all platforms.
- [x] A complete PCI scan with no visible display adapter prints `GPU ❯ None`; a detected GPU
      without `/dev` access in a container prints
      `<vendor> (no device access)`.
- [x] `Disk Quota` is absent when no quota is known, and present when a value is supplied.
- [x] Windows missing-value output uses `N/A`.
- [x] No new crate, subprocess, or permission change.
- [x] `cargo fmt --check`, clippy `-D warnings`, `cargo test --locked`,
      `cargo build --release --locked`, script tests, and the manifest check pass.
- [x] QA accepted; docs and changelog updated.

## Testing Requirements

- Unit tests for `parse_pci_gpu_class` (VGA, 3D, other display, non-display, malformed).
- Unit test for `pci_gpu_vendor_name` (known vendors and the generic fallback).
- Unit test that `resource_rows` omits `Disk Quota` when `None` and includes it when `Some`.
- Existing tests updated from `Unknown` to `N/A`.
- Live re-run by the maintainer in the managed Jupyter pod after push.

## Dev Validation

Run on Windows (2026-12-02), branch `feat/na-labels-and-gpu-detection`:

| Check | Result |
|---|---|
| `cargo fmt --check` | pass |
| `cargo clippy --all-targets --all-features -- -D warnings` | pass |
| `cargo clippy --target x86_64-unknown-linux-gnu --all-targets --all-features -- -D warnings` | pass |
| `cargo test --locked` | 63 passed, 0 failed |
| `cargo build --release --locked` | pass |
| `python -m unittest discover -s scripts -p "test_*.py"` | 35 tests, OK |
| `python scripts/sync_package_manifests.py --check` | pass (v1.2.1 shape) |
| Windows release run | no `Unknown` printed; `GPU ❯ Intel(R) UHD Graphics 620`, `GPU Usage ❯ N/A` |

Implementation: all fallback literals use `N/A` (sentinel filters still reject an external
`Unknown`), Linux GPU falls back to a sysfs PCI scan and reports `None` when no display-class
device exists, and the `Disk Quota` row is pushed only for `Some`.

## QA Results

### Round 2

Verdict: Accepted

This re-review ran as an independent OpenCode subagent on Windows. Reviewed the full
tracked diff, the task and both untracked PCI fixtures, and the empty staged diff.
No blocking findings; the Round 1 findings are resolved.

| Check | Independent result |
|---|---|
| `cargo fmt --check` | Passed |
| `cargo clippy --all-targets --all-features -- -D warnings` | Passed |
| `cargo clippy --target x86_64-unknown-linux-gnu --all-targets --all-features -- -D warnings` | Passed |
| `cargo test --locked` | 67 passed, 0 failed |
| `cargo build --release --locked` | Passed |
| `cargo run -- --hinfo` and Windows release binary without flags | Both exited 0; neither printed `Unknown` or `Disk Quota`; default output included `N/A` |
| `python -m unittest discover -s scripts -p "test_*.py"` | 35 passed |
| `python scripts/sync_package_manifests.py --check` | Passed (v1.2.1 formula shape) |
| `bash -n get.sh`, `bash -n install.sh`, `git diff --check`, `git diff --cached --check` | Passed |
| `cargo package --list --allow-dirty --locked` | Both PCI fixtures are included in the package file list |

- The `lspci` parser no longer treats an Ethernet bus address containing `3d` as a GPU and
  skips placeholder names. Independent scratch fixtures also verified that a usable controller
  name wins, a missing class yields `N/A` with no match, and a detected display class still
  gives a generic or vendor GPU name when another entry is incomplete.
- The fixture files verify `None` for a complete no-display scan and `N/A` for a malformed
  class. Row tests confirm that only known adapters gain the access note, and that a measured
  quota is shown even outside containers while an unmeasured quota is omitted.
- Reviewed the fallback labels and sentinel filters across platforms, including the embedded
  PowerShell and shell output. The README, developer guide, and changelog reflect the
  verified behaviour. Direct `lspci` invocation replaces the shell pipeline; there are no
  new probes, dependencies, telemetry, permission changes, or version bumps.
- Native Linux/macOS and the managed Jupyter pod were not run; Linux coverage here is the
  cross-target lint and fixtures. No commit was created. Include both untracked fixture files
  in the eventual work commit.

### Round 1

Verdict: Changes requested

This review ran as an independent OpenCode subagent on Windows. Reviewed the full tracked
diff, the untracked task file, and the empty staged diff.

| Check | Independent result |
|---|---|
| `cargo fmt --check` | Passed |
| `cargo clippy --all-targets --all-features -- -D warnings` | Passed |
| `cargo clippy --target x86_64-unknown-linux-gnu --all-targets --all-features -- -D warnings` | Passed (cross-target, not a Linux run) |
| `cargo test --locked` | 64 passed, 0 failed |
| `cargo build --release --locked` | Passed |
| `cargo run -- --hinfo` and Windows release binary without flags | Both exited 0; neither printed `Unknown` or `Disk Quota`; default output contained `N/A` |
| `python -m unittest discover -s scripts -p "test_*.py"` | 35 passed |
| `python scripts/sync_package_manifests.py --check` | Passed (v1.2.1 formula shape) |
| `bash -n get.sh`, `bash -n install.sh`, `git diff --check`, `git diff --cached --check` | Passed |

Scratch fixtures ran the exact `lspci` pipeline with stubbed output, and compiled unchanged
scan and row-planning functions from `src/main.rs`. Empty and complete non-display scans
returned `None`; missing or malformed class files returned `N/A`; an NVIDIA display adapter
was identified even when another entry lacked a class file. Container rows annotated NVIDIA but not
`None` or `N/A`, and omitted unmeasured quota while showing a supplied `10 GiB`.

| Severity | File:line | Finding |
|---|---|---|
| High | `src/main.rs:591` | The inherited `lspci` filter can prevent the new fallback on a GPU-less system. A fixture containing only `3d:00.0 Ethernet controller: Intel Corporation Ethernet Controller` matched the bus address and emitted the Ethernet name as the GPU. Match the PCI class field, not the whole line, so this reaches sysfs. |
| High | `src/main.rs:594`, `src/main.rs:1889` | The probe accepts exact external `Unknown` as a GPU name. The renderer used to exclude it from annotation; the fixture now produces `Unknown (no device access)`. Reject placeholder names before falling back, and ensure sentinels cannot gain the annotation. The RAM vendor filters still reject `Unknown` and `N/A`. |
| Medium | `src/main.rs:1933` | A supplied `Some("10 GiB")` is omitted when `container` is false, contrary to the acceptance criterion that a supplied value is shown. Move the quota check outside the container-only block; current collectors still leave quota unset. |
| Medium | `src/main.rs:519` | A malformed class value `0x+20000` parses as `Some(false)` because Rust accepts a leading plus. It can turn an incomplete scan into `None`; require six ASCII hex digits. |
| Medium | `src/main.rs:3566` | The committed scan test only exercises a failed directory open; it does not lock down `None` for a successful no-match scan or `N/A` for a missing/malformed class inside a readable directory. Add those fixtures and cover annotation of known versus absent GPU values. |
| Low | `src/main.rs:516` | The PCI helpers are not gated to Linux and tests as scoped; gate the helpers and the corresponding call together if retaining the planned platform boundary. |
| Low | `CHANGELOG.md:26`, `docs/DEVELOPMENT.md:148` | The changelog should say the access note requires a detected adapter, and the developer guide should qualify its unchanged Windows/macOS output claim with the `N/A` change. The README's simulated container example correctly omits unmeasured quota. |

Reviewed Windows, Linux, and macOS fallback literals, including the embedded PowerShell and
shell commands. No dependency, version, CI, installer, telemetry, or permission changes.
Native Linux and macOS runs were not available (WSL is not installed); the managed Jupyter
pod rerun remains for the maintainer. No commit was created.

- First independent review attempt could not start because the provider reported its free usage
  limit. No QA verdict was issued.
- Follow-up implementation (2026-12-03): distinguish an incomplete PCI scan from a complete scan
  with no adapter, and cover the unavailable scan with a regression test. Formatting, Windows
  Clippy, all 64 Rust tests, release build, all 35 Python tests, manifest check, and
  `git diff --check` passed after the update.

### Dev follow-up

- Match the controller class in `lspci`; reject placeholder names in GPU probes and rendering.
- Require six hexadecimal digits in PCI class files. Added fixtures for complete no-match and
  malformed scans, plus tests for Ethernet false positives and missing GPU annotations.
- Render a supplied disk quota regardless of container status. Linux-only PCI helpers are gated
  for Linux and tests. Updated the changelog and developer guide.
- `cargo fmt --check`, 67 Rust tests, Windows and Linux-target Clippy, release build, and
  `git diff --check` passed.

## Documentation Updates

- Updated `README.md`, `docs/DEVELOPMENT.md`, and `CHANGELOG.md` for missing values, GPU
  detection and the omission of unavailable disk quotas.

## Git Commit

- Commit Message: `fix(cli): improve GPU detection and missing resource labels [TASK-015]`
- Commit Hash: `598b8a5`

## Final Report

- Independent QA accepted Round 2. The release build, Clippy on Windows and the Linux target,
  67 Rust tests, and 35 Python tests passed. The managed Jupyter pod has not rerun this change.

## Notes and Limitations

- Vendor-only GPU names come from PCI vendor ids; exact models need a PCI id database.
- `Disk Quota` will effectively never appear on current Linux systems, because no quota source is
  readable without root or extra tooling. That is intentional: no misleading row.
