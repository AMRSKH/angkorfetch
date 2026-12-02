Author: AI Agent (OpenCode)
Date: 2026-12-02
Task: TASK-014
Status: Completed

# TASK-014: Detect Jupyter Environments From Their Real Markers

## Objective

Make the Linux `Environment` row detect a Jupyter container in the managed Jupyter/Kubernetes
environment used for integration testing, where the only Jupyter signals are
`JUPYTER_SERVER_URL`, `JUPYTER_SERVER_ROOT`, and `JUPYTER_PORT`.

## Background

TASK-013 shipped environment detection with two Jupyter markers only:
`JUPYTER_RUNTIME_DIR` and `JPY_PARENT_PID`. A real test run (2026-12-02) in a managed
Jupyter pod produced:

```text
 ● Environment  ❯ Kubernetes
```

while `env` showed `JUPYTER_SERVER_URL`, `JUPYTER_SERVER_ROOT`, `JUPYTER_PORT`,
`JUPYTER_TOKEN`, `JUPYTER_SERVER_ROOT`, and `KUBERNETES_SERVICE_HOST`. The environment is a
Jupyter container on Kubernetes, so the row should read `Kubernetes / Jupyter`.

Everything else in that run matched the cgroup data (`cpu.max 15000 100000` -> `0.15 vCPU`,
`memory.max 536870912` -> `512 MiB`, `memory.current 392114176` -> `372.5 MiB / 512 MiB
(72.7%)`, `NoNewPrivs: 1` -> `Restricted (NoNewPrivs)`, `Uid 1000` -> `UID 1000`).

## Requirements

1. Treat the presence of any of `JUPYTER_RUNTIME_DIR`, `JPY_PARENT_PID`, `JUPYTER_SERVER_URL`,
   `JUPYTER_SERVER_ROOT`, or `JUPYTER_PORT` as a Jupyter marker.
2. Read marker names only. Never read `JUPYTER_TOKEN` or any marker's value.
3. Keep `Kubernetes / Jupyter` combined when both are detected; keep `WSL2 / Docker` and the
   existing precedence unchanged.
4. Windows and macOS output unchanged; Linux-only `cfg` gate.
5. No new crate, subprocess, telemetry, or permission change.

## Scope

- `src/main.rs`: replace the inline two-variable Jupyter check with a pure, testable
  `jupyter_marker_present` helper over the five marker names, called from `collect_limits`.
- Unit tests for the helper: each single marker alone is enough; no marker is false; the
  `JUPYTER_SERVER_URL`-only case is the regression test.
- `docs/DEVELOPMENT.md`: add the new marker names to the Linux data-source list.
- `CHANGELOG.md`: extend the unreleased 1.2.2 entry.

## Out of Scope

- Changing how Docker/Podman/LXC/Kubernetes are detected.
- Any new output row, flag, or version bump (1.2.2 is still unreleased).
- Reading or logging any marker value.

## Assigned Roles

- Advisor: skipped for this small, fully specified fix (recorded in Notes).
- Dev: main session (small change).
- QA Review: subagent `qa-review` if available; otherwise main session, recorded as
  not independent.
- Docs: main session.

## Implementation Plan

1. Add `jupyter_marker_present<F: Fn(&str) -> bool>(has: F) -> bool` under
   `#[cfg(any(target_os = "linux", test))]`, iterating a five-name constant.
2. In `collect_limits`, call it with `|name| env::var_os(name).is_some()`.
3. Tests: `test_jupyter_marker_accepts_any_known_marker`,
   `test_jupyter_marker_rejects_empty_environment`.
4. Docs and changelog wording.

## Dependencies

None. `std::env` only.

## Acceptance Criteria

- [ ] A Jupyter container with only `JUPYTER_SERVER_URL` reports `Jupyter` in `Environment`.
- [ ] `Kubernetes` + Jupyter reports `Kubernetes / Jupyter`.
- [ ] No marker value is read; `JUPYTER_TOKEN` is never touched.
- [ ] Windows/macOS rows unchanged; no new crate, subprocess, or sleep.
- [ ] `cargo fmt --check`, clippy `-D warnings`, `cargo test --locked`,
      `cargo build --release --locked` pass.
- [ ] Docs and changelog updated; QA accepted.

## Testing Requirements

- Unit tests for the helper (five markers, empty set, server-url-only regression).
- Existing `detect_environment` tests keep passing (`Kubernetes / Jupyter` combination).
- Host checks as above; real Jupyter verification is repeated by the maintainer in the managed
  container after the fix.

## Dev Validation

Run on Windows (2026-12-02), branch `fix/jupyter-env-detection`:

| Check | Result |
|---|---|
| `cargo fmt --check` | pass |
| `cargo clippy --all-targets --all-features -- -D warnings` | pass |
| `cargo test --locked` | 60 passed, 0 failed |
| `cargo build --release --locked` | pass |
| `python -m unittest discover -s scripts -p "test_*.py"` | 35 tests, OK |
| `python scripts/sync_package_manifests.py --check` | pass (v1.2.1 shape) |

Change summary: one pure `jupyter_marker_present` helper over the five marker names, called from
`collect_limits`; two new tests plus a `Kubernetes / Jupyter` assertion in the existing test.

## QA Results

### Round 2 — 2026-12-02 (docs-only re-check, independent `qa-review` subagent)

Verdict (docs): Accepted

Re-checked `git diff -- CHANGELOG.md` only. The sole new change is the closing paragraph of the
1.2.2 entry (`+7/−3`); `src/main.rs` and `docs/DEVELOPMENT.md` are unchanged from Round 1, so the
Round 1 Rust/script check results still stand and no re-run was needed.

**Parity check:** the paragraph now reads "…was confirmed once in a live Kubernetes/Jupyter pod on
2026-12-02 (`cpu.max 15000 100000` -> `0.15 vCPU`, `memory.max 536870912` -> `512 MiB`)". Both
figures match the task file's Background section exactly, the claim that Docker, Podman, LXC/LXD,
WSL2, and bare-metal runs were not performed is accurate, and it no longer contradicts the task
record. It stays concise (four lines), sits directly under the Jupyter Fixed bullet, and does not
overstate what was verified.

**Findings:** none. The Round 1 Low finding is resolved. Status remains `In Review`.

### Round 1 — 2026-12-02 (independent `qa-review` subagent)

Verdict: Accepted

This review ran as an independent OpenCode subagent (`qa-review`); the reviewer did not write the
code under review. Scope reviewed: full `git diff` (3 files, +52/−3: `src/main.rs`,
`docs/DEVELOPMENT.md`, `CHANGELOG.md`) and the new task file. Nothing was staged; the new task file
is untracked.

**Commands re-run by QA (Windows host, branch `fix/jupyter-env-detection`):**

| Command | Result |
|---|---|
| `cargo fmt --check` | pass (exit 0, no diff) |
| `cargo clippy --all-targets --all-features -- -D warnings` | pass (exit 0, no warnings) |
| `cargo test --locked` | pass: 60 passed, 0 failed; `test_jupyter_marker_accepts_any_known_marker`, `test_jupyter_marker_rejects_empty_environment`, `test_detect_environment_appends_jupyter` all ok |
| `cargo build --release --locked` | pass (`Finished release profile`, exit 0) |
| `python -m unittest discover -s scripts -p "test_*.py"` | pass: 35 tests, OK |
| `python scripts/sync_package_manifests.py --check` | pass: formula shape matches (v1.2.1) |
| `git status --short` | `M CHANGELOG.md`, `M docs/DEVELOPMENT.md`, `M src/main.rs`, `?? team/Tasks/TASK-014-jupyter-environment-detection.md` |

**Findings:**

| Severity | Location | Finding |
|---|---|---|
| Low | CHANGELOG.md:47-50 | Pre-existing paragraph still says "no live Docker, Podman, Kubernetes, LXC/LXD, WSL2, or bare-metal Linux run was performed for this release", but TASK-014 Background records a real Kubernetes/Jupyter pod run on 2026-12-02. Not introduced by this diff and out of TASK-014 scope; worth a Docs follow-up so the section does not contradict the task record. Non-blocking. |

**Acceptance criteria — verified against the diff and the output above:**

- Marker set is exactly the five names in a `MARKERS: [&str; 5]` constant; `jupyter_marker_present`
  is pure and testable (`src/main.rs:1554-1564`), called once from `collect_limits`
  (`src/main.rs:2083`) with `|name| env::var_os(name).is_some()`.
- `JUPYTER_SERVER_URL`-only is covered by `test_jupyter_marker_accepts_any_known_marker`, which
  asserts each marker alone is sufficient — the reported defect.
- `Kubernetes / Jupyter` order confirmed: `detect_environment` pushes `Kubernetes` before `Jupyter`
  (`src/main.rs:1598-1603`) and the new assertion in `test_detect_environment_appends_jupyter`
  checks the exact string. `Docker / Jupyter` and `WSL2 / Docker` tests still pass.
- Security: no marker value is inspected, formatted, or logged. `JUPYTER_TOKEN` appears only in a
  doc comment, the docs sentence, and a negative assertion — it is never passed to `env::var*`.
  `var_os(...).is_some()` is the only std presence API; the value is dropped unread.
- No `.unwrap()`, no new crate, no subprocess, no telemetry, no permission or CI change.
- Platform parity: helper and `collect_limits` are `cfg`-gated to Linux (plus `test`), so Windows
  and macOS release builds neither compile nor call it; macOS has nothing referencing it outside
  `cfg(test)`, so it cannot cause a dead-code or unresolved-symbol error there.
- Docs and changelog match the new behaviour and the Linux-only gate; no `[Pending]` package
  claims were altered.
- Diff contains no unrelated refactors or reformatting, and no changes to installers, workflows,
  formula shapes, or checksums.

**Could not verify on this host:** live output from the managed Jupyter/Kubernetes pod and any
macOS/Linux runtime behaviour — reviewed by code path and `cfg` reasoning only. The maintainer's
repeat run in the container is still the final live confirmation.

## Documentation Updates

- `docs/DEVELOPMENT.md`: Linux marker list now names all five Jupyter markers, states that only
  names are read, and that `JUPYTER_TOKEN` is never touched.
- `CHANGELOG.md`: new 1.2.2 Fixed bullet for Jupyter server markers; closing caveat updated to
  record the live Kubernetes/Jupyter run instead of claiming no live run happened.
- `README.md` needed no change: it does not enumerate individual markers.

## Git Commit

- Commit Message: `fix(linux): detect Jupyter server markers [TASK-014]`
- Commit Hash: `ffea185`

## Final Report

The `Environment` row reported `Kubernetes` in the managed Jupyter pod because detection only
looked for `JUPYTER_RUNTIME_DIR` and `JPY_PARENT_PID`, while that pod exports
`JUPYTER_SERVER_URL`, `JUPYTER_SERVER_ROOT`, and `JUPYTER_PORT`. Detection now goes through a
pure `jupyter_marker_present` helper that checks the five marker names and never reads a value,
so the row becomes `Kubernetes / Jupyter`. Existing combinations (`Docker / Jupyter`,
`WSL2 / Docker`) and all Windows/macOS output are unchanged.

Validation: `cargo fmt --check`, clippy `-D warnings`, 60 unit tests, release build, 35 script
tests, and the manifest shape check all pass. QA accepted in two rounds (code, then the
CHANGELOG wording fix), both independent `qa-review` subagent runs.

## Notes and Limitations

- Advisor stage skipped: the defect and the fix are fully specified by the live test output;
  there is no design choice to make.
- The live Jupyter run is the first real Linux/container integration test for TASK-013; it
  confirmed the cgroup parsers and exposed only this marker gap.
- **Live confirmation (2026-12-02):** after rebuilding `dev` at `552eb5e` in the managed
  Kubernetes/Jupyter pod, both `angkorfetch` and `angkorfetch --hinfo` printed
  `Environment ❯ Kubernetes / Jupyter`, with `CPU Limit ❯ 0.15 vCPU`, `RAM Limit ❯ 512 MiB`, and
  `RAM Usage ❯ 362.8 MiB / 512 MiB (70.9%)`. This closes the only item QA could not verify.
