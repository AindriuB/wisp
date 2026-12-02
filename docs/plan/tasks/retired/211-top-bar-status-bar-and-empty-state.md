# 211 — Add the top bar, status bar, unsaved-tab dots and the first-run empty state

**Repo:** .
**Round:** 0
**Depends on:** 209
**Owns:**
- crates/app/src/ui/root.rs
- crates/app/src/ui/shell.rs (new)
- crates/app/src/ui/shell/** (new)
- crates/app/src/ui/mod.rs (`pub mod shell;` only)
- crates/app/src/menu.rs (the Recent › submenu and the in-window menu placement only)
- crates/app/src/settings.rs (one additive field, `recent_collections`)
- crates/app/src/workspace.rs (insertions only)
- crates/app/src/assets.rs (test module's `used!(...)` icon list only: add `Settings,` so `every_icon_variant_named_in_app_sources_resolves` covers `IconName::Settings`)
- crates/app/Cargo.toml (the `chrono` dependency line only; see AC7)
- Cargo.lock (only the `wisp-app` dependency-list change adding `chrono`)

## Goal
The window frame takes the board-1 layout: a top bar that gives the main commands
a visible home, a status bar that says what state the app is in, a dot on tabs
with unsaved changes, and, with no collection open, a "Start with a collection"
screen with recent collections.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 1" (top bar, tabs, status bar), "Feature 7", Q4 (hamburger fallback), "Frozen types touched" (Settings may gain fields additively).
- crates/app/src/ui/root.rs:905-1110 `render` (tab bar :~935-960, "No request open" :~998), :205 `open_palette`, :225 `toggle_history`, :215 `open_import`.
- crates/app/src/settings.rs:48-63 `Settings` fields, :55 `open_collections`; tests never use the user's settings file.
- Task 209 `menu.rs` (one menu model; Windows/Linux in-window menu); task 206 `open_variables`; task 200 `ui::style`.
- Baseline at 7936a29: 26 `settings::` tests; re-measure `ui::root` after 209 merges.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-211`. Foreground commands only; stop only a pid you launched.

## Acceptance
- [ ] AC1 **Top bar.** Left to right: on Windows and Linux the 209 menu (hamburger or menu bar); the collection switcher and the environment switcher as buttons showing the current names; Variables, History and Import buttons; a search field reading "Search commands ⌘K" (Ctrl+K elsewhere) that opens the palette; a settings `icon_button` that opens the Wisp › Settings items as a popup menu. Each runs the existing action.
- [ ] AC2 **Tabs.** A tab with unsaved changes shows a dot in the unsaved-dot token colour in place of its close button until hovered; the tooltip says "Unsaved changes".
- [ ] AC3 **Status bar.** Shows the environment name (or "No environment"), trust state (system trust on/off, CA file name), history state (on, off, bodies off), the active request's last saved time in local time, not UTC ("Saved 14:02", or "Not saved"), and `Wisp <version>` from `CARGO_PKG_VERSION`. No secret or URL appears in it.
- [ ] AC4 **Empty state.** With no collection open, the main area shows "Start with a collection" with New collection, Open folder and Import (Postman or OpenAPI) as buttons running the existing actions, and up to 10 recent collections; one primary button only. The sidebar is hidden while it shows.
- [ ] AC5 **Recent.** `Settings.recent_collections: Vec<PathBuf>` is additive (a settings file without it loads, and saving keeps other keys and comments). Opening a collection moves it to the front, deduplicated by path, capped at 10. A missing path shows as "Not found" with Remove. File › Recent › lists the same entries; 209's exhaustive menu test still holds, with Recent excluded like the environment list.
- [ ] AC6 Styles come from `ui::style`; magic numbers in owned files move onto the scale. Hit targets in the top bar are at least 26 px high.
- [ ] AC7 Tests: at least 8 in `ui::shell` (status text for each history and trust state; saved-time text; empty state shown only without a collection; recent update order, dedupe and cap; missing-path entry; tab dot only when dirty). At least 28 `settings::` tests (26 exist). No file outside Owns changes; no new dependency, with one exception: `wisp-app` may take `chrono` as a direct dependency, pinned to the 0.4.45 already in Cargo.lock and with no features beyond those the build already enables, so AC3 can show local time (user decision 2026-12-01, review finding f-y93m; chrono is already built through gpui-component with its clock and iana-time-zone features, so no new crate enters the build); fmt, clippy and the workspace suite pass.

## Checks
- `shell-tests` command — AC1, AC2, AC3, AC4, AC5, AC7
  run: `cargo test -p wisp-app --locked ui::shell 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([8-9]|[1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `settings-tests` command — AC5, AC7
  run: `cargo test -p wisp-app --locked settings:: 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (2[8-9]|[3-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `scope` command — AC7
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/ui/root\.rs$' -e '^crates/app/src/ui/shell\.rs$' -e '^crates/app/src/ui/shell/' -e '^crates/app/src/ui/mod\.rs$' -e '^crates/app/src/menu\.rs$' -e '^crates/app/src/settings\.rs$' -e '^crates/app/src/workspace\.rs$' -e '^crates/app/src/assets\.rs$' -e '^crates/app/Cargo\.toml$' -e '^Cargo\.lock$' -e '^docs/plan/tasks/211-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC7
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `layout-read` read — AC1, AC4, AC6
  how: the reviewer checks the top bar order and one primary per area, and that the empty state and top bar call existing actions rather than new code paths.

## Out of scope
- Zoom, Duplicate, Find in response and Compare with previous (open question).
- Screenshots (212), docs (213).

## Outcome
Merged at a2c1ccb (verified, reviewer APPROVE) after two rounds. The top bar, status bar, unsaved-tab dot, empty state and `Settings.recent_collections` are in. User decisions: `chrono` is allowed as a direct `wisp-app` dependency for the local saved time (AC3 and AC7 amended; f-y93m, n-vjtt). The 24 px `AppMenuBar` buttons on Windows and Linux are accepted as a known residual under AC6 (f-2188, n-7vh6). Carried to PLAN: f-c1r2, f-22xz, f-sd9c, f-t615 and the 24 px menu-bar residual. Hand check owed: on a dirty tab, hover the dot and the close button and confirm the "Unsaved changes" tooltip shows.
