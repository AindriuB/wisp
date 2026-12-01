# 206 — Replace the secrets panel and Vars tab with one Variables view

**Repo:** .
**Round:** 0
**Depends on:** 200, 202
**Owns:**
- crates/app/src/ui/variables.rs (new)
- crates/app/src/ui/variables/** (new)
- crates/app/src/ui/mod.rs (`pub mod variables;` added, `pub mod env_secrets;` removed)
- crates/app/src/ui/env_secrets.rs (deleted)
- crates/app/src/ui/request/vars.rs
- crates/app/src/ui/root.rs
- crates/app/src/actions.rs
- crates/app/src/palette.rs
- crates/app/src/ui/palette.rs
- crates/app/src/workspace.rs
- crates/app/src/vault.rs

## Goal
One Variables view lets a first-time user find and edit any variable or secret
without reading docs. It opens on the variables this request uses, shows where
each value comes from and what it overrides, and for the first time edits
environment variables and folder and collection defaults in the app. It
replaces the environment secrets panel and absorbs the request's Vars tab.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 5" (behaviour, precedence, "No file-format change"), Q3 (mixed storage), Q5 (placement), Q9 (order), "Per-user and security invariants".
- Task 202: `wisp_core::resolve::list_vars` → `VarRow { name, used_at, winner, shadowed }`.
- crates/app/src/ui/env_secrets.rs:85-210 — every action the old panel offers (set, delete, move to keychain, move to file, import file, bind/rebind/share prompts); none may be lost.
- crates/app/src/vault.rs:642-667 `EnvAction`, `panel_model`, `PromptSpec`.
- crates/storage: `environment::save_environment_locked` (:549), `collection::save_collection_defaults` (:194), `save_folder_defaults` (:415).
- crates/app/src/ui/root.rs:237-250 `toggle_secrets`, :1160 the `ShowEnvSecrets` handler; crates/app/src/actions.rs:35; crates/app/src/palette.rs:31, :89, :117; crates/app/src/ui/palette.rs:52.
- crates/app/src/workspace.rs:3081-3082 uses `ui::request::vars::duplicate_var_rows`; keep it.
- Baseline at 7936a29: 101 `workspace::`, 3 `ui::request::vars`, 9 `ui::root`, 8 `palette` tests.
- Intake `fu-174-per-request-variables-editor` (t-gxsa): if `VarsEditor`'s table goes, its P3s lapse; say so in the close-out.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-206`. Tests never touch the real keychain or the user's settings. Foreground commands only.

## Acceptance
- [ ] AC1 **Placement (Q5).** The view fills the main area in place of the request and response, titled "Variables — <request name>", closed by its close button or Escape, which restores the previous focus. `ShowEnvSecrets` is replaced by `ShowVariables`, bound to ⌘⇧V (Ctrl+Shift+V elsewhere); the palette command is "Variables…". `WorkspaceView::open_variables(name: Option<String>, window, cx)` is public and preselects `name` (task 209 calls it for the token card). The request's Variables sub-tab (`vars.rs`) shows the request's own variables read-only with "Open in Variables"; `VarsEditor::new`'s signature is unchanged.
- [ ] AC2 **Rows.** One row per name from `list_vars`: name, the value that will be sent, and a source chip (request, folder name, environment name, collection) in its token colour. Secrets show masked with a lock and their store (Keychain or file). Above the list, the rule line reads exactly "The closest value wins: request › folder › environment › collection".
- [ ] AC3 **Expand.** Expanding a row lists the other layers that set the name, values struck through (masked when secret), and where it is used (`used_at`). Missing names are red rows with "Set". Set-but-unused names sit in a collapsed "Not used by this request" section. A toggle "Show everything in <env>" lists every environment variable and secret.
- [ ] AC4 **Edit panel.** Value; a Secret checkbox labelled "Hidden on screen, never written to collection files or history"; "Change it for: every request in <env> / only this request", with "More places: folder, collection" as a secondary choice. Checking Secret limits the choice to the environment (secrets are per environment) and says so.
- [ ] AC5 **Saving.** Edits are pending until Save; changed rows show "unsaved". Save writes through the existing functions only: environment variables via `save_environment_locked`, secrets via `EnvAction::SetValue` / `DeleteValue`, folder and collection defaults via `save_folder_defaults` / `save_collection_defaults`, request variables via the tab draft and the normal request save. A plain value made secret is written to the secret store first and removed from the plain file second; a failure stops and reports, leaving no value lost. Unchecking Secret confirms in place: "This value will be written to <file> in plain text".
- [ ] AC6 **Secret storage (Q3).** One line per environment: "Secrets in <env> are kept in: <store> ▾", showing "mixed" when they are split, with "Move all to…". Switching runs the existing `MoveToKeychain` / `MoveToFile { allow_drop: false }` logic; nothing new is persisted. Import file and the bind, rebind and share prompts stay reachable from the view.
- [ ] AC7 **No format change.** No file format, `format = 1`, `Request`, `Scope` or `VarSource` change; a need for one stops the task (spec "No file-format change").
- [ ] AC8 **Secret safety.** With a known secret value: absent from row text, expanded rows, the "show everything" list, every `tracing` call in owned files, and any collection file after a save; tests cover each. Tests use the existing test vault, never the real keychain.
- [ ] AC9 Tests: at least 15 in `ui::variables` (pure model: rows, rule line, edit plan per scope choice, Secret limiting scope, plain→secret order and failure, mixed state; one gpui test opening the view and finding a row). The 101 `workspace::`, 3 `ui::request::vars` and 9 `ui::root` tests still pass. No file outside Owns changes; no new dependency; fmt, clippy and the workspace suite pass.

## Checks
- `variables-tests` command — AC2, AC3, AC4, AC5, AC6, AC8, AC9
  run: `cargo test -p wisp-app --locked ui::variables 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (1[5-9]|[2-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `no-format-change` command — AC7
  run: `git diff --exit-code main...HEAD -- crates/core crates/storage`
- `scope` command — AC9
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/ui/variables\.rs$' -e '^crates/app/src/ui/variables/' -e '^crates/app/src/ui/mod\.rs$' -e '^crates/app/src/ui/env_secrets\.rs$' -e '^crates/app/src/ui/request/vars\.rs$' -e '^crates/app/src/ui/root\.rs$' -e '^crates/app/src/actions\.rs$' -e '^crates/app/src/palette\.rs$' -e '^crates/app/src/ui/palette\.rs$' -e '^crates/app/src/workspace\.rs$' -e '^crates/app/src/vault\.rs$' -e '^docs/plan/tasks/206-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC1, AC9
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `ux-read` read — AC1, AC4, AC6
  how: the reviewer checks every old panel action has a home in the view, the Secret checkbox's promise holds on each write path, and focus returns on close.

## Out of scope
- The top-bar Variables button (211), the menu items and the token-card subscription (209).
- Per-variable descriptions, a precedence change or any new persisted field.
- Restyling the request sub-tab strip (207).

## Outcome
Merged by the user on origin in PR #182 (merge 72f49d0, head bacc259) on 2026-12-01, after four review rounds past the cap without converging. It was merged with P1 f-1xe3 and several P2s still open; task 215 fixed them. rig keeps the task `stopped` (no route to merged), so the docs are the record. Still open and in PLAN: f-51tf, f-br65.
