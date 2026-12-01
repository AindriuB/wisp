# 209 — Give every command a menu home, add Copy as curl, and ask before sending with missing values

**Repo:** .
**Round:** 0
**Depends on:** 203, 204, 205, 206, 207
**Owns:**
- crates/app/src/main.rs
- crates/app/src/menu.rs (new; declared from `main.rs`)
- crates/app/src/actions.rs
- crates/app/src/palette.rs
- crates/app/src/ui/palette.rs
- crates/app/src/ui/root.rs
- crates/app/src/workspace.rs (insertions only)
- crates/app/src/ui/response/mod.rs (one public `select_sub_tab` method only)
- crates/app/src/ui/sidebar.rs (one public delete-with-confirm entry point, and `begin_create` made `pub(crate)`, only)
- crates/app/src/ui/variables.rs (expose the Save-guarded `env_action` entry, or add one guarded entry beside it, only)
- crates/app/src/ui/variables/tests.rs (the AC10 refusal test only)

## Goal
Every palette command is reachable from a full menu bar, and the palette still
finds all of them. macOS gets a native menu bar; Windows and Linux get the same
menus in the window, as 201 decided. Copy as curl ships here, masked by default.
Send refuses, and offers Open Variables, when the request uses a variable with no value.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 6" (menu table, Copy as curl), "Feature 4" ("Send asks first"), Q4, Q6; "Spike outcome (201)" for the Windows/Linux menu component.
- crates/app/src/main.rs:141-151 `install_menus` (macOS app menu only); crates/app/src/actions.rs:5-42 actions and `bind_keys`; crates/app/src/palette.rs:66-91 `CommandId::ALL`.
- crates/app/src/ui/root.rs:452-562 `on_send`, `ask`, `confirm_send`; :1111-1200 the action handlers.
- Task 203 `wisp_core::curl::to_curl`; task 204 `BodyEditor::format`; task 205 `UrlBar::copy_resolved`, `UrlBarEvent::OpenVariables`; task 206 `WorkspaceView::open_variables`, `ShowVariables`; task 207 `RequestPane::body_editor`.
- crates/service/src/plan.rs:353 `prepare` (the Send path; Copy as curl uses the same prepared request).
- Baseline at 7936a29: 6 `actions::`, 8 `palette`, 9 `ui::root` tests (re-measure after 206 merges; it changes palette and root).
- Intake `carry-forward-crates-app` (t-64md): no About item (GPUI limit) stays as is.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-209`. Foreground commands only; stop only a pid you launched.

## Acceptance
- [ ] AC1 **One model.** `menu.rs` holds the menus as data (menu, item label, action, enabled rule) and both the macOS `set_menus` call and the Windows/Linux in-window menu render from it. Shortcut hints come from the key bindings.
- [ ] AC2 **Menus.** As in the spec's table, except the items in AC9:
  - File: New request, New folder, New collection…, Open collection…, Import…, Reload from disk, Close collection.
  - Edit: Undo, Redo, Cut, Copy, Paste (the gpui-component input actions), Format body.
  - Request: Send, Save, Save and close tab, Explain, Copy resolved URL, Copy as curl, Copy as curl with secrets…, Delete….
  - Environment: the environments with ⌘1…⌘9 (Ctrl elsewhere) for the first nine, Variables…, New environment…, Secrets storage › (Keychain, File: the same switch as 206's setting line).
  - View: Sidebar (show/hide), Layout, History, Cookies, Theme › (System, Light, Dark).
  - Wisp ›: Settings… › system trust, choose and clear CA file, confirm before send, history bodies, clear history.
- [ ] AC3 **Windows and Linux.** The same menus render in the window as gpui-component's `AppMenuBar`, fed by `GlobalState::set_app_menus` alongside `cx.set_menus`, reachable from the keyboard with Tab, its buttons opening with Enter or Space, until 211 places it in the top bar. There is no hamburger fallback. Opening it with Alt or F10 is deferred (see Amendments, 2026-12-01).
- [ ] AC4 **Exhaustive.** A test asserts every `CommandId` maps to a menu item and every menu item with an action (except the Edit clipboard items, the environment list and the OS-standard Quit Wisp, Hide Wisp, Hide Others and Show All) has a `CommandId`, so the palette finds it. The test enumerates the real menu model that `set_menus` and `AppMenuBar` render, not a copy, and fails if a non-exempt item lacks a `CommandId`.
- [ ] AC5 **Copy as curl.** Builds the active request's prepared request through the Send path (`prepare`), then `to_curl` with the environment's secret values, `reveal = false`. "Copy as curl with secrets…" asks first ("This copies secret values to the clipboard") and copies with `reveal = true` only on confirm. A test with a known secret asserts the masked clipboard text lacks it.
- [ ] AC6 **Send stops on missing values.** When `list_vars` for the active request has a used row with no winner, Send shows "No value for: a, b" with two buttons only, Open Variables and Cancel. Nothing is sent and no "Cannot send" error follows. The decision is a pure function with tests; the existing guard confirmation still runs for requests where every variable has a value.
- [ ] AC7 **Wiring.** Root subscribes to `UrlBarEvent::OpenVariables` and calls `open_variables(name)`. Explain selects the response's Explain sub-tab. Delete… confirms before deleting the active request. Save and close tab saves, then closes only on success.
- [ ] AC8 Tests: at least 6 in `menu::`; the `actions::` binding tests cover every new binding; at least 3 new `ui::root` tests (send-ask decision: none missing, one missing, dynamic names ignored). No file outside Owns changes; no new dependency; fmt, clippy and the workspace suite pass.
- [ ] AC9 Not in this task (open question to the user): Recent › (211 adds it with the recent list), Duplicate, Find in response, Compare with previous and Zoom, which have no capability today.
- [ ] AC10 **Secrets storage guard.** Environment › Secrets storage › Keychain/File and the `SecretsKeychain`/`SecretsFile` palette commands go through the same Save-guarded entry as the Variables view's "Move all to…" buttons (`VariablesView::env_action`, `crates/app/src/ui/variables.rs:491`) and never call `request_env_action` directly. A test asserts a store move requested from the menu or palette while a Save is in flight is refused.

## Checks
- `menu-tests` command — AC1, AC2, AC4
  run: `cargo test -p wisp-app --locked menu:: 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([6-9]|[1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `root-tests` command — AC5, AC6, AC8
  run: `cargo test -p wisp-app --locked ui::root 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (1[2-9]|[2-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `scope` command — AC8
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/main\.rs$' -e '^crates/app/src/menu\.rs$' -e '^crates/app/src/actions\.rs$' -e '^crates/app/src/palette\.rs$' -e '^crates/app/src/ui/palette\.rs$' -e '^crates/app/src/ui/root\.rs$' -e '^crates/app/src/workspace\.rs$' -e '^crates/app/src/ui/response/mod\.rs$' -e '^crates/app/src/ui/sidebar\.rs$' -e '^crates/app/src/ui/variables\.rs$' -e '^crates/app/src/ui/variables/tests\.rs$' -e '^docs/plan/tasks/209-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC8, AC10
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `menus-read` read — AC2, AC3, AC4, AC7, AC10
  how: the reviewer compares the menu data with the spec table and AC9, checks the non-macOS path renders the same model, that the AC4 test walks the real menu model, that no menu or palette path calls `request_env_action` directly and the AC10 refusal test exists, that `workspace.rs` and `response/mod.rs` gained insertions only, that `sidebar.rs` gained insertions plus `begin_create` turned `pub(crate)`, that `variables.rs` changed only to expose or add the guarded entry, and that `variables/tests.rs` changed only to add the AC10 refusal test.

## Out of scope
- The top bar, status bar, tab dots and first-run state (211); a settings window.
- The items in AC9 unless the user adds them.

## Amendments
- 2026-11-30, before wave 2 (user decision):
  1. Depends: 201 removed, leaving 203, 204, 205, 206, 207. Reason: 201 was a research spike; it is retired with its outcome on main, and rig will never mark it merged.
  2. AC3 (spike fit): the Windows/Linux in-window menu is gpui-component `AppMenuBar`, fed by `GlobalState::set_app_menus` alongside `cx.set_menus`, with no hamburger fallback. Reason: the 201 outcome chose `AppMenuBar`, so the "menu bar or hamburger" choice is settled.
- 2026-12-01, after code review (user decision):
  1. Owns + AC10 (f-52dm): Owns gains `crates/app/src/ui/variables.rs`, only to expose `VariablesView::env_action` (the Save guard around `variables.rs:491-497`) or add one guarded entry beside it; AC10 added, and the `scope` check allows the file. Reason: the Secrets storage menu items and palette commands called `request_env_action` directly, so they could move the store while a Save was in flight; the guard lives in a file the task did not own.
  2. AC3 (f-z88c): on Windows and Linux the in-window menu bar is reached with Tab and its buttons open with Enter or Space; Alt/F10 opening is deferred. Reason: gpui-component 0.8.1's `AppMenuBar` has no public API for it (`set_selected_index` is private). Follow-up: add Alt/F10 opening once gpui-component exposes a way to select a menu.
  3. AC4 (f-xd8k): the OS-standard Quit Wisp, Hide Wisp, Hide Others and Show All are exempt from needing a `CommandId`, and the test must enumerate the real menu model so it can fail. Reason: those items are platform actions with no palette meaning, and a test over a copied list could never catch a missing `CommandId`.
  4. Owns (f-2qgd): `sidebar.rs` may also make `begin_create` `pub(crate)`. Reason: the New folder palette command needs to reach it, and it is private today.
- 2026-12-01, after full-branch re-review (user decision):
  1. AC6 + Goal (f-x8c3): "Send anyway" is dropped. A used variable with no winner shows "No value for: a, b" with Open Variables and Cancel only; nothing is sent and no "Cannot send" error follows. The guard confirmation still runs when every variable has a value. Reason: the core resolver refuses any unresolved variable (`crates/core/src/resolve/engine.rs` around :297-302 and :406), so "Send anyway" could never send.
  2. Owns (f-d480): Owns gains `crates/app/src/ui/variables/tests.rs`, only for the AC10 refusal test, and the `scope` check allows it. Reason: `VariablesView`'s tests live in that file, so the AC10 test belongs there and it was outside Owns.

## Outcome
Merged at a9e680e (verified, reviewer APPROVE after 1 review round). The menu bar and command registry landed with AC1-AC10 as amended: no "Send anyway" (AC6), Tab/Enter/Space access to the in-window menu with Alt/F10 deferred (AC3), and Secrets storage routed through `VariablesView::env_action` (AC10). Hand checks of the menu, prompt and clipboard flows, and any run of the Windows and Linux in-window menu, are still owed. See HISTORY "0.6.0 menu bar and commands (task 209)".
