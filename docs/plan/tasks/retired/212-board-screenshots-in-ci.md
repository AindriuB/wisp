# 212 — Capture one screenshot per design board in CI, in both themes

**Repo:** .
**Round:** 0
**Depends on:** 211
**Owns:**
- crates/app/src/main.rs (the screen hook only)
- crates/app/src/workspace.rs (insertions only, reached only through the screen hook)
- scripts/screens/** (new: driver script and fixture collection)
- .github/workflows/measure.yml (only to remove this branch's capture steps; it must end unchanged from main)
- .github/workflows/screens.yml (new)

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
- [ ] AC1 A `WISP_SCENE=<scene>` hook (`main`, `variables`, `url-states`, `menus`, `buttons`) opens the fixture collection from `scripts/screens/fixture/`, puts the window in that scene's state by dispatching existing actions, and stays inert when the variable is unset. It reads no user settings: it runs against a temporary settings and data directory. Tests named `screen_hook_*` cover: unset is inert; each scene name parses; an unknown name is refused with a message.
- [ ] AC2 The fixture collection has requests with request, folder, environment and collection variables, one missing variable and one file-store secret whose value is the canary `wisp-screens-not-a-secret`; no real credential is in it.
- [ ] AC3 A new workflow `.github/workflows/screens.yml`, triggered on `pull_request` (paths filter: `crates/app/**`, `scripts/screens/**`, `.github/workflows/screens.yml`) and on `workflow_dispatch`, runs a Linux Xvfb job that captures 10 PNGs (5 scenes × light and dark) at 1280×800 and uploads them as one artifact named `screens-<sha>`. A capture that fails or produces an empty file fails the step with the scene's name. `.github/workflows/measure.yml` is unchanged from main.
- [ ] AC4 In the `variables` and `url-states` shots the canary is masked (checked by the reviewer on the artifact).
- [ ] AC5 The added job time is stated in the PR from a green run.
- [ ] AC6 No file outside Owns changes; no new dependency; fmt, clippy, shellcheck on the new scripts and the workspace suite pass.

## Checks
- `screens-run` command — AC3
  run: `git diff --exit-code main...HEAD -- .github/workflows/measure.yml && gh run list --branch "$(git branch --show-current)" --commit "$(git rev-parse HEAD)" --json workflowName,conclusion,databaseId -q '[.[] | select(.workflowName == "Screens")][0].conclusion' | grep -x success`
- `hook-inert` command — AC1
  run: `cargo test -p wisp-app --locked screen_hook 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([3-9]|[1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `scope` command — AC6
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/main\.rs$' -e '^crates/app/src/workspace\.rs$' -e '^scripts/screens/' -e '^\.github/workflows/screens\.yml$' -e '^docs/plan/tasks/212-' | wc -l | tr -d ' ')" = 0`
- `lint` command — AC6
  run: `shellcheck scripts/screens/*.sh && cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `shots-read` read — AC2, AC4, AC5
  how: the reviewer opens the artifact, finds each of the 5 scenes in both themes, and confirms the canary is masked and the fixture holds no real credential.

## Out of scope
- Image diffing or golden screenshots; macOS or Windows captures.
- Changing what `measure.sh` measures.

## Amendments
- 2026-11-30, before wave 2 (user decision):
  1. Depends: 201 removed, leaving 211. Reason: 201 was a research spike; it is retired with its outcome on main, and rig will never mark it merged.
  2. AC1, AC3, `shots-read` (171-1): `WISP_SCREEN` renamed `WISP_SCENE`; 5 scenes (main, variables, url-states, menus, buttons) captured as 10 PNGs in light and dark. Reason: align with the spec's spike outcome.
  3. `hook-inert` (171-3): the regex lower bound `[2-9]` becomes `[3-9]`. Reason: AC1 names at least three `screen_hook_*` tests, so a gate of 2 let one be missing.
- 2026-12-02, settling review finding f-g75z (user decision):
  4. Owns, AC3, `screens-run`, `scope`: the capture moves from `measure.yml` to a new `.github/workflows/screens.yml` triggered on `pull_request` (paths: `crates/app/**`, `scripts/screens/**`, the workflow itself) and `workflow_dispatch`; `measure.yml` must end unchanged from main, so `scope` no longer allows it and `screens-run` asserts it and reads the `screens.yml` run. Reason: `measure.yml` runs only on `workflow_dispatch`, so capture there missed the Goal's "on every change"; the multi-OS size jobs stay in `measure.yml` and do not run on every PR. Deviation: the spec (docs/plan/specs/2026-11-21-wisp-0-6-0.md:236) names `measure.yml`; this task supersedes that line and the spec is not edited.
- 2026-12-02, follow-up to entry 4: `screens-run` finds the run by branch, head commit and workflow name `Screens` instead of `--workflow screens.yml`. Reason: `gh run list --workflow screens.yml` returns 404 until the file is on the default branch, so the check could never pass before merge.

## Outcome
Merged at 8a643b8 (verified, reviewer APPROVE). The `WISP_SCENE` hook, the fixture collection and the capture script are in, and a new `.github/workflows/screens.yml` captures 10 PNGs (5 scenes, light and dark) at 1280x800 on `pull_request` (paths filter) and `workflow_dispatch`. User decision 2026-12-02: the capture moved out of `measure.yml` into `screens.yml`, which deviates from spec :236 (f-g75z, n-yzkf); `measure.yml` is unchanged. The `screens-run` check finds the run by branch and head commit because `gh run list --workflow` 404s before the file is on main (f-y0ww, n-2wjb). Evidence: Screens run 46838324255, green, 10 PNGs, canary masked in the variables and url-states shots; job time 18m15s (AC5). Carried to PLAN: f-zxga, f-987q, f-may6, apt caching.
