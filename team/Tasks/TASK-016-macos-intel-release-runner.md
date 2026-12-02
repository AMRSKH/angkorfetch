Author: AngkorFetch maintenance
Date: 2026-12-03
Task: TASK-016
Status: In Review

# TASK-016: Route the macOS Intel release build to an Intel runner

## Background

The v1.2.2 release run `46946539322` could not acquire a GitHub-hosted runner
for the Intel build after retries. The job timed out before any build step
started. GitHub lists `macos-latest` as ARM64 and `macos-15-intel` as Intel.

## Scope

Change only the Intel macOS matrix entry to `macos-15-intel`. Leave all targets,
artifact names, checks, workflow triggers, permissions, and publishing steps
unchanged. Document the runner selection in `docs/RELEASING.md`.

## Testing Requirements

- Verify the runner label against the GitHub-hosted runner reference.
- Inspect the workflow diff and check whitespace locally.
- Confirm the tagged workflow completes and the release includes both macOS
  archives and `checksums.txt`.

## Local Validation

Formatting, Clippy, 67 Rust tests, release build, 35 Python tests, formula
check, installer syntax checks, and `git diff --check` passed.

## QA Results

### Round 1
Verdict: Accepted

- This review ran as an independent OpenCode subagent. No findings.
- Reviewed the unstaged and staged diffs on `fix/macos-intel-release-runner`; nothing was staged. The sole workflow change is the `x86_64-apple-darwin` runner label (`.github/workflows/release.yml:150`). All other matrix entries, triggers, permissions, gates, artifact names, checksum generation, and publishing steps are unchanged.
- The [official GitHub-hosted runners reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#standard-github-hosted-runners-for-public-repositories) lists `macos-15-intel` as Intel and `macos-latest` as ARM64, matching `docs/RELEASING.md:41`.
- `git diff --check` and `git diff --cached --check` both exited 0; Git reported only working-copy LF-to-CRLF notices.
- Local acceptance only: the tagged workflow and the presence of both macOS archives and `checksums.txt` remain to be verified after the external run. No push, tag, release, or workflow dispatch was performed.

## Git Commit

- Commit Message:
- Commit Hash:
