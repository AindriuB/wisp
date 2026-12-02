# 216 — Raise the Windows GUI size limit in the release workflow to 18,000,000 bytes

**Repo:** .
**Depends on:** none
**Owns:**
- .github/workflows/release.yml

## Goal
The 0.6.0 spec makes size a goal, not a gate, but the release workflow's "Check
Windows exe size" step still fails above 16,000,000 bytes; the 0.6.0 `wisp.exe`
is 16,416,768 B, so release dry run 46961796838 failed there. By the user's
decision, raise the limit to 18,000,000 bytes rather than remove the step.

## Context
- .github/workflows/release.yml:171-180 — the "Check Windows exe size" step; lines 177 and 178 carry the limit.
- docs/plan/specs/2026-11-21-wisp-0-6-0.md:19 — size is a goal, not a gate.
- 214's AC3 release dry run depends on this change.

## Acceptance
- [ ] AC1 The "Check Windows exe size" step fails when `wisp.exe` is over 18000000 bytes (`-gt 18000000`), and its `::error::` message names the 18000000 limit.
- [ ] AC2 `release.yml` no longer contains `16000000`.
- [ ] AC3 Nothing else in the workflow changes: the diff touches only the limit in the comparison and in the error message (two lines removed, two added), and no other file but this task file changes.

## Checks
- `limit` command — AC1, AC2
  run: `rg -q -- '-gt 18000000' .github/workflows/release.yml && rg -q '18000000 limit' .github/workflows/release.yml && ! rg -q 16000000 .github/workflows/release.yml`
- `scope` command — AC3
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^\.github/workflows/release\.yml$' -e '^docs/plan/tasks/216-' | wc -l | tr -d ' ')" = 0 && test "$(git diff -U0 main...HEAD -- .github/workflows/release.yml | grep -c -e '^+[^+]' -e '^-[^-]')" = 4`

## Out of scope
- Removing the size step, or adding any other size check or budget.
- Any other change to `release.yml`, `measure.yml` or the measure budgets.
- Dispatching the release dry run (214's AC3).

## Outcome

Merged at c8b913951bca. The "Check Windows exe size" step in `.github/workflows/release.yml` now fails above 18000000 bytes and its message names that limit; 16000000 no longer appears. Nothing else in the workflow changed.
