# 214 — Measure 0.6.0, dry-run the release and hand over the macOS checklist

**Repo:** .
**Round:** 0
**Depends on:** 204, 205, 206, 207, 209, 210, 211, 212, 216
**Owns:**
- scripts/measure/results/v0.6.0-wave-3-size.json (new)

## Goal
Record the 0.6.0 sizes (no gate), prove the release workflow still produces all
three archives with `wisp-cli` inside, and hand the user a macOS hand-test
checklist covering both themes. The version bump, tag, publishing and the
after-action report stay with the user (D-I).

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Success", "Size", "Exit criteria", Q7, Q8.
- Baselines: `scripts/measure/results/v0.5.0-wave-3-size.json`, `v0.6.0-wave-1-size.json` (208), `v0.6.0-wave-2-size.json` (210). CLI limits: `scripts/measure/cli-budgets.json`.
- docs/plan/tasks/retired/198-measure-and-release-dry-run.md — the procedure; a draft release is outward-facing: dispatch `release.yml` only after the orchestrator confirms the user approved it. `measure.yml` needs no approval.
- No local build. Wait with one foreground `gh run watch <id> --exit-status`.

## Acceptance
- [ ] AC1 A `measure.yml` dispatch on `main` at the 0.6.0 head completes green on every target; also one at 209's merge commit (the wave-3 head). Run ids and commits are recorded.
- [ ] AC2 The result file records per target GUI and CLI bytes and deltas against 0.5.0 and against waves 1 and 2, and lists every 0.6.0 task whose Windows GUI growth exceeded about 250,000 B (each needs a one-line HISTORY justification). The PR body has a release-notes paragraph stating the Windows GUI and CLI sizes.
- [ ] AC3 After approval, a `release.yml` dispatch with `draft_release=true` on the same head completes green; each archive lists `wisp-cli` (quoted in the PR) and `SHA256SUMS` lists exactly three `Wisp-*` files.
- [ ] AC4 The PR body carries a macOS hand-test checklist, each item checked in the dark and light themes:
  - first run: "Start with a collection" with no collection open; recent collections after opening two;
  - a first-time-user script: find and change an environment variable, a folder default and a secret using only the UI;
  - resolved URL equals what is sent (compare with Explain); a secret is masked in the preview, the card and Copy; "Copy with secrets" needs the second press;
  - a missing variable: wavy underline, "Set value", and Send asks first;
  - Variables view: rule line, overridden values struck through, "mixed" storage and "Move all to…";
  - a 2 MB JSON response: one line per row, wrapped, no sideways scroll, highlighted; a body past the cap shows uncoloured;
  - every menu item runs; the palette finds each; Copy as curl output pasted into Terminal reproduces the request with secrets masked;
  - contrast and focus rings visible on every button kind.
- [ ] AC5 No file other than the result file changes. The dry-run draft is left for the user to delete.

## Checks
- `measure-run` command — AC1
  run: `gh run view "$(jq -r .run_id scripts/measure/results/v0.6.0-wave-3-size.json)" --json conclusion -q .conclusion | grep -x success`
- `release-run` command — AC3
  run: `gh run view <release-run-id> --json conclusion -q .conclusion | grep -x success`
- `only-result` command — AC5
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^scripts/measure/results/v0\.6\.0-wave-3-size\.json$' -e '^docs/plan/tasks/214-' | wc -l | tr -d ' ')" = 0`
- `figures` read — AC2, AC3, AC4
  how: the bytes match the run logs, the 250 KB list is complete, and the listings and checklist are in the PR.

## Out of scope
- The version bump, tag, publishing, deleting the draft and the AAR (user's); Windows and Linux hand tests (D-I); the landing-site refresh (Feature 8, user's or with their go-ahead); any size cut.

## Outcome

Merged at f2dc51d5bb68. Measure run 46941970399 (main 3469c6c) recorded the 0.6.0 sizes in `scripts/measure/results/v0.6.0-wave-3-size.json`: Windows GUI 16,416,768 B (+592,896 B over 0.5.0), Windows CLI 4,346,880 B (unchanged). Release dry run 46970612065 on main 5bf91aa (`draft_release=true`) was green, each archive lists `wisp-cli` and `SHA256SUMS` lists three `Wisp-*` files. The draft `dryrun-46970612065` is left for the user to delete. The macOS hand-test checklist and the release notes are in the PR body.
