# 217 — Trim debug info in the dev profile to cut target/ disk use

**Repo:** .
**Release:** next release (dev tooling; not a 0.6.0 feature)
**Depends on:** none
**Owns:**
- Cargo.toml (new `[profile.dev]` sections only)

## Goal
Each worktree's `target/` is several GB, mostly debug info, and has filled
the disk before. Add a dev profile that keeps line tables for the workspace
crates and drops debug info for dependencies, which typically cuts 40-60%
of dev-build size while keeping file:line in panic backtraces. The release
profile must not change: the measured shipped sizes depend on it.

## Context
- Cargo.toml:11-28 — the existing `[profile.release*]` sections; leave untouched
- User decision (this session): exact values below

Add to the workspace root `Cargo.toml`:

```toml
[profile.dev]
debug = "line-tables-only"

[profile.dev.package."*"]
debug = 0
```

## Acceptance
- [ ] AC1 `Cargo.toml` has a `[profile.dev]` section with
      `debug = "line-tables-only"` and a `[profile.dev.package."*"]` section
      with `debug = 0`.
- [ ] AC2 No added or removed line in `git diff main...HEAD -- Cargo.toml`
      contains `profile.release`, and no file other than `Cargo.toml` changes
      (no `Cargo.lock` change).
- [ ] AC3 `cargo test --workspace --locked` passes.

## Checks
- `scope` command — AC2
  run: `test "$(git diff --name-only main...HEAD)" = "Cargo.toml" && ! git diff -U0 main...HEAD -- Cargo.toml | rg '^[+-][^+-].*profile\.release'`
- `dev-profile` command — AC1
  run: `rg -U --multiline '^\[profile\.dev\]\ndebug = "line-tables-only"$' Cargo.toml && rg -U --multiline '^\[profile\.dev\.package\."\*"\]\ndebug = 0$' Cargo.toml`
- `workspace-tests` command — AC3
  run: `cargo test --workspace --locked`
  (Rust test harness writes no JUnit XML here; exit code only, as in prior tasks.)
- `release-untouched` read — AC2
  how: the diff only adds the two dev sections; every `[profile.release*]`
  line and value is byte-identical to main.

## Out of scope
- Any change to `[profile.release*]`, `strip`, `lto`, `opt-level` or `panic`.
- `Cargo.lock`, CI workflows, `.cargo/config.toml`, split-debuginfo settings.
- Cleaning existing `target/` directories or measuring the saving.

## Outcome

Merged at 4d3afc9d8ec9. `Cargo.toml` gained `[profile.dev] debug = "line-tables-only"` and `[profile.dev.package."*"] debug = 0`; only `Cargo.toml` changed and no `[profile.release*]` line did. After a full `cargo test --workspace` the task worktree's `target/` was 2.5 GB.
