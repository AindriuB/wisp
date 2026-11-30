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
- crates/app/src/ui/sidebar.rs (one public delete-with-confirm entry point only)

## Goal
Every palette command is reachable from a full menu bar, and the palette still
finds all of them. macOS gets a native menu bar; Windows and Linux get the same
menus in the window, as 201 decided. Copy as curl ships here, masked by default.
Send asks first when the request uses a variable with no value.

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
- [ ] AC3 **Windows and Linux.** The same menus render in the window as gpui-component's `AppMenuBar`, fed by `GlobalState::set_app_menus` alongside `cx.set_menus`, keyboard-openable (Alt or F10), until 211 places it in the top bar. There is no hamburger fallback.
- [ ] AC4 **Exhaustive.** A test asserts every `CommandId` maps to a menu item and every menu item with an action (except the Edit clipboard items and the environment list) has a `CommandId`, so the palette finds it.
- [ ] AC5 **Copy as curl.** Builds the active request's prepared request through the Send path (`prepare`), then `to_curl` with the environment's secret values, `reveal = false`. "Copy as curl with secrets…" asks first ("This copies secret values to the clipboard") and copies with `reveal = true` only on confirm. A test with a known secret asserts the masked clipboard text lacks it.
- [ ] AC6 **Send asks first.** When `list_vars` for the active request has a used row with no winner, Send shows "No value for: a, b. Send anyway?" with Send, Cancel and Open Variables. The decision is a pure function with tests; an existing guard confirmation still runs after it.
- [ ] AC7 **Wiring.** Root subscribes to `UrlBarEvent::OpenVariables` and calls `open_variables(name)`. Explain selects the response's Explain sub-tab. Delete… confirms before deleting the active request. Save and close tab saves, then closes only on success.
- [ ] AC8 Tests: at least 6 in `menu::`; the `actions::` binding tests cover every new binding; at least 3 new `ui::root` tests (send-ask decision: none missing, one missing, dynamic names ignored). No file outside Owns changes; no new dependency; fmt, clippy and the workspace suite pass.
- [ ] AC9 Not in this task (open question to the user): Recent › (211 adds it with the recent list), Duplicate, Find in response, Compare with previous and Zoom, which have no capability today.

## Checks
- `menu-tests` command — AC1, AC2, AC4
  run: `cargo test -p wisp-app --locked menu:: 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([6-9]|[1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `root-tests` command — AC5, AC6, AC8
  run: `cargo test -p wisp-app --locked ui::root 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (1[2-9]|[2-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `scope` command — AC8
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/main\.rs$' -e '^crates/app/src/menu\.rs$' -e '^crates/app/src/actions\.rs$' -e '^crates/app/src/palette\.rs$' -e '^crates/app/src/ui/palette\.rs$' -e '^crates/app/src/ui/root\.rs$' -e '^crates/app/src/workspace\.rs$' -e '^crates/app/src/ui/response/mod\.rs$' -e '^crates/app/src/ui/sidebar\.rs$' -e '^docs/plan/tasks/209-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC8
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `menus-read` read — AC2, AC3, AC7
  how: the reviewer compares the menu data with the spec table and AC9, checks the non-macOS path renders the same model, and that `workspace.rs`, `response/mod.rs` and `sidebar.rs` gained insertions only.

## Out of scope
- The top bar, status bar, tab dots and first-run state (211); a settings window.
- The items in AC9 unless the user adds them.

## Amendments
- 2026-11-30, before wave 2 (user decision):
  1. Depends: 201 removed, leaving 203, 204, 205, 206, 207. Reason: 201 was a research spike; it is retired with its outcome on main, and rig will never mark it merged.
  2. AC3 (spike fit): the Windows/Linux in-window menu is gpui-component `AppMenuBar`, fed by `GlobalState::set_app_menus` alongside `cx.set_menus`, with no hamburger fallback. Reason: the 201 outcome chose `AppMenuBar`, so the "menu bar or hamburger" choice is settled.
