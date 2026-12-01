# 210 — Measure the 0.6.0 wave-2 sizes

**Repo:** .
**Round:** 0
**Depends on:** 204, 205, 206, 207, 208
**Owns:**
- scripts/measure/results/v0.6.0-wave-2-size.json (new)

## Goal
Size is a tracked goal, not a gate (spec "Size"). Record the Windows GUI and
every CLI size at the wave-2 head against the 0.5.0 baseline, so growth is seen
per wave and any task over about 250 KB is named for its HISTORY justification.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "User decisions" (size), "Size".
- Baseline: `scripts/measure/results/v0.5.0-wave-3-size.json` (Windows GUI 15,823,872 B). CLI limits: `scripts/measure/cli-budgets.json` (7,340,032 B each, still enforced by `measure.yml`).
- docs/plan/tasks/retired/198-measure-and-release-dry-run.md — the same procedure; its result file is the shape to follow.
- `measure.yml` needs no approval. Wait with one foreground `gh run watch <id> --exit-status`. No local build.

## Acceptance
- [ ] AC1 A `measure.yml` dispatch on `main` with 204, 205, 206 and 207 merged completes green on every target; the run id and head commit are in the result file.
- [ ] AC2 The result file records per target the GUI and CLI bytes and the deltas against 0.5.0 and against `v0.6.0-wave-1-size.json`; for Windows it also gives the delta per merged wave-2 task where the run history allows, and flags any task over 250,000 B.
- [ ] AC3 No file other than the result file changes.

## Checks
- `measure-run` command — AC1
  run: `gh run view "$(jq -r .run_id scripts/measure/results/v0.6.0-wave-2-size.json)" --json conclusion -q .conclusion | grep -x success`
- `only-result` command — AC3
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^scripts/measure/results/v0\.6\.0-wave-2-size\.json$' -e '^docs/plan/tasks/210-' | wc -l | tr -d ' ')" = 0`
- `figures` read — AC2
  how: the bytes match the run log and the deltas are arithmetic on the baseline file.

## Out of scope
- Any size cut (no gate in 0.6.0); changing budgets or the measure scripts.

## Outcome
Merged at 8d5be8b (verified, reviewer APPROVE). `scripts/measure/results/v0.6.0-wave-2-size.json` records measure run 46743870383 on main with 204, 205, 206, 207 and 215 merged. Windows GUI is 16,211,968 B, +374,784 B over wave 1 and +388,096 B over 0.5.0; CLI sizes did not change. No per-task attribution was possible (no measure run between the merges); see review note f-h4tk in HISTORY.
