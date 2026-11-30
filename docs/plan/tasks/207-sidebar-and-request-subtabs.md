# 207 — Restyle the sidebar and the request sub-tabs, with counts and a Notes tab

**Repo:** .
**Round:** 0
**Depends on:** 200
**Owns:**
- crates/app/src/ui/sidebar.rs
- crates/app/src/ui/request/mod.rs
- crates/app/src/ui/request/notes.rs (new)

## Goal
The sidebar and the request's sub-tab strip take the 0.6.0 look from the design
boards: a method colour on every request, visible new-request and new-folder
buttons, an accent-tinted selection, in-place delete confirmation, and sub-tabs
that say how much each holds.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 1" (sidebar, request sub-tabs), "Feature 6" (button system: destructive actions confirm in place).
- crates/app/src/ui/sidebar.rs:47 method labels, :203 `delete_message`, :213 `TextOp::NewFolder`, :530 `delete`, :554 the method colour match, :595-623 folder rows, :922 the root new-folder entry.
- crates/app/src/ui/request/mod.rs:25-60 `SUB_TABS`, `is_dirty`, `RequestPane`.
- crates/core/src/request.rs:333 `Request.description` (the Notes text; today no UI shows it).
- `ui::style` (task 200): method colours, `icon_button`, `ConfirmInPlace`, the scale.
- Baseline at 7936a29: 9 `ui::sidebar` tests.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-207`. Foreground commands only.

## Acceptance
- [ ] AC1 **Sidebar rows.** Every request row shows its method in the method colour from `ui::style` (GET green, POST gold, PUT purple, DELETE red; others their own token). The selected row has the accent tint background and keeps readable text in both themes; hover and keyboard focus are visible.
- [ ] AC2 **Sidebar buttons.** The sidebar header has `icon_button`s "New request" and "New folder" with tooltips, running the existing create paths (`TextOp` new request and `TextOp::NewFolder` at the root, or in the selected folder).
- [ ] AC3 **Delete in place.** Delete confirms in place with `ConfirmInPlace`, showing the existing `delete_message` text; a modal prompt is no longer used for it. Escape or focus loss cancels.
- [ ] AC4 **Sub-tabs.** The strip reads, in order: Params, Path, Headers, Body, Auth, Variables, Checks, Settings, Notes. "Vars" is renamed Variables and "Assertions" Checks. Params, Path, Headers, Variables and Checks show a count of their enabled entries; a tab with unsaved edits keeps its dirty marker.
- [ ] AC5 **Notes.** A Notes sub-tab shows the request's `description` as wrapped, selectable text, or "No notes for this request" when empty. It is read-only.
- [ ] AC6 `RequestPane` gains a public accessor for the body editor (`body_editor(&self) -> &Entity<BodyEditor>`) for task 209's "Format body". The `VarsEditor` and `BodyEditor` construction lines are unchanged (206 owns `vars.rs`, 204 owns `body.rs`), and so are `Sidebar::new` and `RequestPane::new` (root.rs, owned by 206).
- [ ] AC7 Tests: at least 4 new in `ui::sidebar` (method colour per method; delete arms then runs; Escape cancels; new folder target is the selected folder) and at least 3 in `ui::request::tests` or `ui::request::notes` (tab order and labels; count per tab from a fixture draft; Notes empty text). No file outside Owns changes; no new dependency; fmt, clippy and the workspace suite pass.

## Checks
- `sidebar-tests` command — AC1, AC2, AC3, AC7
  run: `cargo test -p wisp-app --locked ui::sidebar 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (1[3-9]|[2-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `subtab-tests` command — AC4, AC5, AC7
  run: `cargo test -p wisp-app --locked -- ui::request::tests ui::request::notes 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([3-9]|[1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `scope` command — AC6, AC7
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/ui/sidebar\.rs$' -e '^crates/app/src/ui/request/mod\.rs$' -e '^crates/app/src/ui/request/notes\.rs$' -e '^docs/plan/tasks/207-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC7
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `look-read` read — AC1, AC2, AC4
  how: the reviewer checks colours come from `ui::style` (no hex in owned files) and the buttons have tooltips.

## Out of scope
- Removing the Path or Settings sub-tabs, or editing notes (open question for the user).
- The Variables sub-tab's content (206), the top bar and tab bar (211).
- Sidebar residuals in intake `carry-forward-crates-app` (t-64md).
