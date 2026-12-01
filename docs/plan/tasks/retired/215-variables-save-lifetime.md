# 215 — 206 follow-up: Variables Save lifetime and plan-input invariants

**Repo:** .
**Round:** 0
**Depends on:** 206 (merged as #182, main 72f49d0)
**Owns:**
- crates/storage/src/environment.rs (new guarded plain-vars-only save and its tests)
- crates/app/src/ui/variables.rs
- crates/app/src/ui/variables/** (model.rs, backend.rs, tests.rs)
- crates/app/src/ui/kv.rs
- crates/app/src/workspace.rs (pending-Variables count only)
- crates/app/src/main.rs (quit guard and its tests)
- crates/app/src/save_close.rs (quit plan and its tests)

## Goal
Close the open findings on task 206 (PR #182): f-1xe3 (P1), f-j9pj, f-ncnw,
f-zgw8, f-23f8, f-nq6w (= external review 182-1) and f-j6sz. A Variables Save
must never wipe secrets when the store moves underneath it, never let an empty
input or another layer silently beat a secret, never drop or misreport edits
when a tab or the view closes, and quitting must ask before pending edits go.

## Context
- The design is settled (architect pass at main 72f49d0, invariants I1–I12):
  the fix shape per finding is in the ACs below; follow it, do not re-design.
  Line numbers are at 72f49d0.
- Findings: `rig finding list 206-variables-view --status open` (repro inputs).
- f-1xe3: backend.rs:76-85 assumes the store mode from Save start;
  environment.rs:564-604 `save_unlocked` treats `secrets: []` as the full set
  in file mode. Pattern for a re-check under the lock: vault.rs:1097-1103
  `store_mode_doc`, used at vault.rs:908, 956, 1015, 1119. Store menu
  variables.rs:1193-1243; `env_action` variables.rs:474-477; workspace.rs:1897-1943.
- f-j9pj: model.rs:984-991 (condition at :988; doc :969-971); test at model.rs:1637.
- f-zgw8: `Snapshot::existing` model.rs:131-136; `Existing` model.rs:461-466;
  `Form::open` lock model.rs:893; plan model.rs:544-556.
- f-ncnw: variables.rs:801-805 (apply_request_ops), 822-823, 836-846 (finish_save).
- f-23f8: main.rs:110 `quit_step(ws.any_dirty(cx), …)`; workspace.rs:1197
  `any_dirty`; save_close.rs:73-101 `quit_plan`; view close prompt variables.rs:395-404.
- f-nq6w: `merge_pending` model.rs:855-858; callers variables.rs:630-632
  (`remove_from_env`) and 732-736 (request remove).
- f-j6sz: variables.rs:395-404, 421-440, 1276-1306 (prompt), 1320/1334 (toolbar Discard), 644-648 (Apply guard).
- Mid-save gpui tests follow tests.rs:588-611: act after `save()`, before
  `run_until_parked()`. Fixture tests.rs:41 (test vault + bound collection).
- Baseline at 72f49d0: 65 `ui::variables` (28 model, 37 gpui), 101 `workspace::`,
  7 `main.rs`, 3 `save_close`, 25 `storage::environment` tests.
- Worktree: `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-215`.
  Tests use the existing test vault, never the real keychain or user settings.
  Foreground commands only; stop only the pid you launched.

## Acceptance
- [ ] AC1 **f-1xe3 store mode at write time (I7).** environment.rs gains a plain-vars-only save that, under the env lock, returns an error unless the plain file is in store mode and never reads or writes the secrets file. backend.rs uses it for every vars-only write when store != File. While saving, the store-menu buttons (Move all to, Import, Enable) are disabled and `env_action` refuses with "Wait for the save to finish". Tests: storage unit `a_plain_only_save_refuses_a_file_mode_environment` (secrets file byte-identical after), storage unit `a_plain_only_save_keeps_secret_names_in_store_mode`; gpui `the_backend_refuses_a_plain_write_after_the_store_moved_to_file` (keychain backend with A,B; `vault::migrate_to_file`; `set_env_var` returns Err; secrets file still holds A,B), gpui `store_actions_wait_while_a_save_runs`.
- [ ] AC2 **Storage guard first.** The environment.rs change and its two tests land as their own commit, before any commit in which the app uses the new function.
- [ ] AC3 **f-j9pj empty input (I9).** `Form::edit` refuses an empty plain value replacing a secret with `TYPE_PLAIN_VALUE` at every place, not only Environment; the doc comment says so. Test: `an_empty_input_never_blanks_a_stored_secret` extended with Request, Folder(0) and Collection, each Err(TYPE_PLAIN_VALUE).
- [ ] AC4 **f-zgw8 Secret shadowed (I8).** `Existing` records whether a folder in the chain or the collection sets the name; `Form::open` locks Secret on a request variable when the winner's layer or that flag says so, and shows a new note constant explaining why. The note never claims a collection value would win over an environment secret (collection ranks below environment). Tests: unit `secret_is_locked_when_a_folder_or_collection_sets_the_name`; gpui `a_request_variable_shadowed_by_a_folder_cannot_be_made_secret`.
- [ ] AC5 **f-ncnw tab closed mid-save (I6).** After the background run, the view checks the tab is still in `all_tabs()` before applying request ops; if it is gone, the edits that produced request ops stay pending (the run reports their indices), the message is "<title> was closed: request-variable changes were not applied", and "Saved" is never shown for them. Tests: gpui `a_tab_closed_mid_save_keeps_its_request_edits_pending`; unit `run_edits_reports_which_edits_wrote_request_ops`.
- [ ] AC6 **f-23f8 quit asks (I11).** workspace.rs holds a pending-Variables count set by one helper on every change to `pending` (commit_editor, discard, finish_save, hold). main.rs passes `dirty || count > 0` to `quit_step`. `quit_plan`'s detail adds "N unsaved Variables changes"; with no dirty tab the prompt offers Discard and Cancel. "Save all and quit" saves tabs, then stays open with "Save or discard the Variables changes first" while count > 0. Tests: unit `quit_step_prompts_for_pending_variables` (main.rs); unit `quit_plan_names_pending_variables`, `save_all_with_pending_variables_stays_open` (save_close.rs); gpui `pending_variables_count_follows_apply_discard_and_save`.
- [ ] AC7 **f-nq6w / 182-1 one pending edit per name (I10).** A pure model function merges a pending edit or says why not. Panel Apply still replaces the pending edit for that name; `remove_from_env` and request remove refuse with "<name> already has an unsaved change for <layer>: save or discard it first" when the pending edit for that name is another layer. Tests: unit `a_removal_for_another_layer_never_replaces_a_pending_edit` (both orders); gpui `remove_from_env_refuses_while_a_request_edit_is_pending`.
- [ ] AC8 **f-j6sz close during a save (I12).** While saving, `close()` shows no prompt, sets `close_after_save` and says "Closes when the save finishes"; a second `close()` clears it. `answer_close(Cancel)` clears `close_after_save`. `discard()` refuses while saving. Tests: gpui `closing_while_saving_closes_after_the_save`, `cancel_after_save_from_prompt_keeps_the_view_open`, `discard_waits_while_a_save_runs`.
- [ ] AC9 **Secret safety.** No secret value appears in any `tracing` call or user-facing message added or changed by this task; every test uses the existing test vault, never the real keychain.
- [ ] AC10 **No format change, scope, suite.** No file-format change (`format = 1`, `Request`, `Scope`, `VarSource` unchanged); no new dependency; no file outside Owns changes. fmt, clippy and the workspace suite pass. The existing `ui::variables`, `workspace::`, `save_close`, `main.rs` and `storage::environment` tests still pass, with at least 77 `ui::variables`, 101 `workspace::`, 8 `main.rs`, 5 `save_close` and 27 `environment::` tests.

## Checks
- `storage-tests` command — AC1, AC10
  run: `cargo test -p wisp-storage --locked environment:: 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (2[7-9]|[3-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `variables-tests` command — AC1, AC3, AC4, AC5, AC6, AC7, AC8, AC10
  run: `cargo test -p wisp-app --locked ui::variables 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (7[7-9]|[89][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `quit-tests` command — AC6, AC10
  run: `cargo test -p wisp-app --locked -- quit_step_prompts_for_pending_variables quit_plan_names_pending_variables save_all_with_pending_variables_stays_open 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. 3 passed; 0 failed'`
- `no-format-change` command — AC10
  run: `git diff --exit-code main...HEAD -- crates/core crates/storage/src/collection.rs crates/storage/src/request.rs Cargo.toml Cargo.lock crates/app/Cargo.toml crates/storage/Cargo.toml`
- `scope` command — AC10
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/ui/variables\.rs$' -e '^crates/app/src/ui/variables/' -e '^crates/app/src/ui/kv\.rs$' -e '^crates/app/src/workspace\.rs$' -e '^crates/app/src/main\.rs$' -e '^crates/app/src/save_close\.rs$' -e '^crates/storage/src/environment\.rs$' -e '^docs/plan/tasks/215-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC10
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `commit-order` read — AC2
  how: `git log --reverse main..HEAD`: the first commit touching environment.rs touches only it, and backend.rs adopts the new function in a later commit.
- `safety-read` read — AC4, AC9
  how: the reviewer reads every added `tracing` call and message string for a secret value, the Secret note text for a false collection-wins claim, and the test fixtures for any real-keychain backend.

## Not in scope
- Caveat: a clean tab closed (not mid-save) while edits are pending for it closes without a prompt (root.rs:56-58), and Save then refuses; collection close is the same. Follow-up.
- Caveat: quit Discard during an in-flight save exits mid-run; write order should leave a value in both places, untested. Follow-up.
- f-51tf (mark() shows a pending value whatever its place) and f-br65 (mixed-state test does not test `Store::of`): follow-ups.
- Keying pending edits by layer (f-nq6w is settled as refuse), any change to the precedence rule, or any new persisted field.
- root.rs, vault.rs and any other file outside Owns; a need for one stops the task.

## Outcome
Merged in PR #183 (merge 3977131, verified head 0abeeae, 1959 tests). One round after a design pass fixed f-1xe3, f-j9pj, f-ncnw, f-zgw8, f-23f8, f-nq6w (182-1) and f-j6sz: Save re-checks the store mode, store actions wait during a save, environment save is guarded to plain vars only, and quit asks about pending Variables edits. Carried to PLAN: f-wy34, 183-1, f-51tf, f-br65 and the two caveats (clean tab closed with pending edits; quit Discard during an in-flight save).
