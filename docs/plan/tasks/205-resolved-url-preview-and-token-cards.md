# 205 — Show the resolved URL before Send and explain each token in a card

**Repo:** .
**Round:** 0
**Depends on:** 200, 202
**Owns:**
- crates/app/src/ui/url_bar.rs
- crates/app/src/ui/url_bar/** (new; submodules declared from `url_bar.rs`)
- crates/app/src/highlight.rs

## Goal
Under the URL field, one line shows exactly the URL Send will use, filled-in
parts brighter, secrets masked, with a copy button and a deliberate "copy with
secrets" path. Each `{{token}}` explains itself in a card on hover or keyboard
focus, and a token with no value is marked in place with a way to set it. The
request bar takes the 0.6.0 look.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 1" (request bar), "Feature 4", "Per-user and security invariants", Risk 3; "Spike outcome (201)" for the card component and keyboard path.
- crates/app/src/ui/url_bar.rs:84 `strip_text`, :144 `preview_problems`, :373-422 `refresh` (resolves through `resolve_with` and `lookup_var`); :193-240 `UrlBar::new`.
- crates/app/src/highlight.rs:31 `url_spans`, :121 `hover_text`, :160 `unresolved_names`.
- Task 202: `wisp_core::resolve::list_vars` (winner, `shadowed`, `secret`).
- crates/service/src/plan.rs:353 `prepare` → `SendPlan.prepared.url`: the Send path.
- crates/app/src/ui/request/vars.rs:89-95 — the draft edit pattern `tab.update(cx, |t, cx| t.edit(|d| d.vars = …, cx))`.
- Baseline at 7936a29: 8 `ui::url_bar` tests, 6 `highlight::` tests.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-205`. Foreground commands only; stop only a pid you launched.

## Acceptance
- [ ] AC1 **Preview.** A line under the URL field shows the resolved URL, computed in the existing `refresh` from the same `resolve_with` call (no second resolver). Text that came from a variable uses the "filled-in" token colour; a secret part shows as `••••` with a lock. Dynamic values show their placeholder, as the context strip does today.
- [ ] AC2 **Preview equals Send.** A test builds a request with request, folder, environment and collection variables (no dynamics, no secrets) and asserts the preview's unmasked text equals `prepare(...).prepared.url`. A second test with a secret asserts the same for the unmasked text and that the displayed text holds no secret byte.
- [ ] AC3 **Copy.** A copy `icon_button` writes the masked URL with each secret part as `{{name}}`. "Copy with secrets" first reveals the line with the note "Secrets shown — Copy includes them"; a second press copies the real URL and re-masks; Escape, blur or 30 s re-masks without copying. `UrlBar::copy_resolved(&mut self, reveal: bool, window, cx)` is public for task 209's menu items and runs the same path (reveal still needs the visible second press).
- [ ] AC4 **Token card.** On hover, and on keyboard focus by the path 201 named, a card shows: the value (masked with a lock and the store, Keychain or file, when secret), a source chip (request, folder name, environment name, collection) in its token colour, "also set in <scope> (overridden)" per shadowed layer with the value struck through (masked when secret), "Edit value" and "Open in Variables". Escape closes it and returns focus to the URL field. The keyboard path is `alt-enter` bound to gpui-component's `ActivateToken` action: the URL bar's root sets `key_context("UrlBar")`, the binding's context is `UrlBar Input`, and the binding is registered from `url_bar.rs` (not `actions.rs`, which 209 owns). A test `activate_token_binding` asserts the binding exists.
- [ ] AC5 **Missing token.** A token with no value has a red wavy underline (or the 201 fallback), the message "No value for {{name}}", and "Set value". "Set value", and "Edit value" on a request-scope token, edit in place and write the request's own variable into the draft (unsaved, like any edit). "Edit value" on any other scope, and "Open in Variables", emit `UrlBarEvent::OpenVariables { name: Option<String> }`; task 209 subscribes to it.
- [ ] AC6 **Request bar.** Method picker, URL field with token chips, Save (secondary, with its shortcut hint) and Send (primary, with its shortcut hint), built from `ui::style`. The auth-source and problem chips sit on the resolved-URL line. Magic numbers in owned files move onto the scale.
- [ ] AC7 **Secret safety.** With a known secret value: it is absent from the displayed preview, the masked copy, the card text and every `tracing` call site in owned files (no value is logged). Tests cover each.
- [ ] AC8 `UrlBar::new`'s signature is unchanged (root.rs, owned by 206 this wave, constructs it).
- [ ] AC9 Tests: at least 10 new `ui::url_bar` tests (at least 18 in all) and the 6 `highlight::` tests still pass. No file outside Owns changes; no new dependency; fmt, clippy and the workspace suite pass.

## Checks
- `url-bar-tests` command — AC1, AC2, AC3, AC4, AC5, AC7, AC9
  run: `cargo test -p wisp-app --locked ui::url_bar 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (1[8-9]|[2-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `activate-token-binding` command — AC4
  run: `cargo test -p wisp-app --locked activate_token_binding 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored'`
- `highlight-tests` command — AC9
  run: `cargo test -p wisp-app --locked highlight:: 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([6-9]|[1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `scope` command — AC8, AC9
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/ui/url_bar\.rs$' -e '^crates/app/src/ui/url_bar/' -e '^crates/app/src/highlight\.rs$' -e '^docs/plan/tasks/205-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC9
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `card-read` read — AC4, AC5, AC6
  how: the reviewer checks the card is reachable and dismissible by keyboard, the reveal path needs a visible second press, and no secret is formatted into any string outside the reveal path.

## Out of scope
- "Send asks first" for a missing token, the menu items and the root subscription to `OpenVariables` (209).
- The Variables view itself (206); editing non-request scopes from the card.
- Intake `fu-175-explain-metadata-and-preview` (t-m4et) P3s.

## Amendments
- 2026-11-30, before wave 2 (user decision):
  1. Depends: 201 removed, leaving 200, 202. Reason: 201 was a research spike; it is retired with its outcome on main, and rig will never mark it merged.
  2. AC4 (171-2): `alt-enter` binds gpui-component's `ActivateToken` in context `UrlBar Input` (root sets `key_context("UrlBar")`), registered from `url_bar.rs` because `actions.rs` belongs to 209; test `activate_token_binding` and Checks entry `activate-token-binding` added. Reason: the spike found `ActivateToken` has no default binding. The key is free: gpui-base 0.8.1 Input binds enter, shift-enter and cmd/ctrl-enter, and the app binds cmd/ctrl-enter to Send.
