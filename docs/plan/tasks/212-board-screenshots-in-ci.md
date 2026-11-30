# 212 — Capture one screenshot per design board in CI, in both themes

**Repo:** .
**Round:** 0
**Depends on:** 201, 211
**Owns:**
- crates/app/src/main.rs (the screen hook only)
- crates/app/src/workspace.rs (insertions only, reached only through the screen hook)
- scripts/screens/** (new: driver script and fixture collection)
- .github/workflows/measure.yml (the Linux screenshot steps only)
- .github/workflows/screens.yml (new, only if 201 chose a separate job)

## Goal
Q8: the macOS hand test stays the release check, and CI adds a screenshot of each
board's screen where the Linux Xvfb job can take it, so the look can be reviewed
on every change without a Mac. Boards: 1 main window, 2 Variables view, 3 URL bar
states, 4 buttons, toolbar and menus.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md Q8, "Per-user and security invariants" (no secret in a screenshot fixture), Risk 5; "Spike outcome (201)" AC6 for the hook and cost.
- .github/workflows/measure.yml:112-117 the Xvfb measure step (`SCREENSHOT`); scripts/measure/measure.sh (the existing capture; its silent-failure residual is in intake `m0-budget-measurement-questions`, t-6wrt, and stays there).
- crates/app/src/main.rs:34-35, :83 and crates/app/src/workspace.rs:~1357 — the existing `WISP_*` env hooks to follow.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-212`. Foreground commands only; stop only a pid you launched; never `pkill` or `killall`.

## Acceptance
- [ ] AC1 A `WISP_SCREEN=<board>` hook (`main`, `variables`, `url-states`, `menus`) opens the fixture collection from `scripts/screens/fixture/`, puts the window in that board's state by dispatching existing actions, and stays inert when the variable is unset. It reads no user settings: it runs against a temporary settings and data directory. Tests named `screen_hook_*` cover: unset is inert; each board name parses; an unknown name is refused with a message.
- [ ] AC2 The fixture collection has requests with request, folder, environment and collection variables, one missing variable and one file-store secret whose value is the canary `wisp-screens-not-a-secret`; no real credential is in it.
- [ ] AC3 The CI Linux leg captures 8 PNGs (4 boards × light and dark) at 1280×800 and uploads them as one artifact named `screens-<sha>`. A capture that fails or produces an empty file fails the step with the board's name.
- [ ] AC4 In the `variables` and `url-states` shots the canary is masked (checked by the reviewer on the artifact).
- [ ] AC5 The added job time is stated in the PR from a green run.
- [ ] AC6 No file outside Owns changes; no new dependency; fmt, clippy, shellcheck on the new scripts and the workspace suite pass.

## Checks
- `screens-run` command — AC3
  run: `gh run list --workflow measure.yml --branch "$(git branch --show-current)" --limit 1 --json conclusion -q '.[0].conclusion' | grep -x success`
- `hook-inert` command — AC1
  run: `cargo test -p wisp-app --locked screen_hook 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([2-9]|[1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `scope` command — AC6
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/main\.rs$' -e '^crates/app/src/workspace\.rs$' -e '^scripts/screens/' -e '^\.github/workflows/measure\.yml$' -e '^\.github/workflows/screens\.yml$' -e '^docs/plan/tasks/212-' | wc -l | tr -d ' ')" = 0`
- `lint` command — AC6
  run: `shellcheck scripts/screens/*.sh && cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `shots-read` read — AC2, AC4, AC5
  how: the reviewer opens the artifact, finds each board in both themes, and confirms the canary is masked and the fixture holds no real credential.

## Out of scope
- Image diffing or golden screenshots; macOS or Windows captures.
- Changing what `measure.sh` measures.
