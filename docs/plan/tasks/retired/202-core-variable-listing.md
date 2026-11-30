# 202 — List a request's variables with winning and shadowed values in core

**Repo:** .
**Round:** 0
**Depends on:** none
**Owns:**
- crates/core/src/resolve/listing.rs (new)
- crates/core/src/resolve/listing_tests.rs (new)
- crates/core/src/resolve/mod.rs (the `mod` and `pub use` lines for listing only)
- crates/core/src/resolve/engine.rs (visibility of existing items only; no behaviour change)

## Goal
Add the one core function the Variables view (206) and the token cards (205)
read: for a request in its scope, every variable name it uses with the value that
will be sent, where that value comes from, and the values it overrides; plus the
names that are set but unused. Pure, without GPUI, and with no resolver change.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Shape", "Feature 5", Q9 (precedence stays request › folder (innermost first) › environment secrets › environment variables › collection).
- crates/core/src/resolve/engine.rs:46-80 `lookup` (precedence), :82-105 `lookup_all` (every layer, winner first), :107-114 `VarSource`, :118-135 `VarLookup`, :155 `lookup_var` (expanded value and the `secret` taint), :280 `resolve_with`.
- crates/core/src/resolve/mod.rs:16-24 `Location` (including `Var(parent)` for a name reached through another variable's value).
- crates/core/src/resolve/report.rs — `explain` already walks every field of a request; reuse its walk or the engine's template scan, do not write a third.
- docs/conventions.md "Logging": a secret-bearing type gets a hand-written Debug and a `debug_redacts_*` test.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-202`. Foreground commands only.

## Acceptance
- [ ] AC1 `wisp_core::resolve::list_vars(request: &Request, scope: &Scope) -> VarListing` is public. Its types carry every field the consumers need:
  ```
  VarListing { rows: Vec<VarRow> }
  VarRow     { name: String, used_at: Vec<Location>, winner: Option<VarEntry>, shadowed: Vec<VarEntry> }
  VarEntry   { source: VarSource, raw: String, sent: Option<String>, secret: bool }
  ```
  `raw` is the value as written in that layer; `sent` is set on the winner only and equals the expanded value `lookup_var` returns; `secret` is true for `VarSource::Secret` and, on the winner, when the expansion used a secret. `Folder(i)` indexes `Scope::folders` (outermost 0), as `VarSource` does today.
- [ ] AC2 Rows: names the request uses come first, in first-use order (URL, path params, query params, headers, auth, body); then names set in any layer but unused, sorted by name, with empty `used_at`. A used name with no value has `winner: None`. `$uuid`, `$timestamp` and other dynamic names are not rows.
- [ ] AC3 `used_at` lists each place the name appears, once per place; a name used only through another variable's value has `Location::Var(<that name>)`. A variable cycle yields rows, not a hang or panic.
- [ ] AC4 For every used name, `winner.source` equals the source `lookup_var` reports and `shadowed` is `lookup_all` minus the winner, in precedence order. A test asserts this agreement over a fixture with the name set in all five layers, and in each subset of request, folder, environment and collection.
- [ ] AC5 An environment secret and an environment variable of the same name: the secret wins, the variable is in `shadowed` (Q9). A collection default below an environment variable is shadowed (the spec's stated order).
- [ ] AC6 `VarEntry` and `VarRow` have hand-written Debug that prints `<redacted>` for `raw` and `sent`; `debug_redacts_var_entry` checks `{:?}` and `{:#?}` with a known secret value.
- [ ] AC7 No resolver behaviour changes: the existing `resolve` tests pass unchanged and `engine.rs` differs only in visibility keywords.
- [ ] AC8 At least 12 tests in `resolve::listing_tests`. No file outside Owns changes; no new dependency; fmt, clippy and the workspace suite pass.

## Checks
- `listing-tests` command — AC1, AC2, AC3, AC4, AC5, AC6, AC8
  run: `cargo test -p wisp-core --locked resolve::listing_tests 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (1[2-9]|[2-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `engine-visibility-only` command — AC7
  run: `test "$(git diff -U0 main...HEAD -- crates/core/src/resolve/engine.rs | grep -E '^[-+][^-+]' | sed -E 's/^[-+]//; s/pub(\((crate|super)\))? //' | sort | uniq -u | wc -l | tr -d ' ')" = 0`
- `scope` command — AC8
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/core/src/resolve/listing\.rs$' -e '^crates/core/src/resolve/listing_tests\.rs$' -e '^crates/core/src/resolve/mod\.rs$' -e '^crates/core/src/resolve/engine\.rs$' -e '^docs/plan/tasks/202-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC7, AC8
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`

## Out of scope
- Any change to precedence, `VarSource`, `Scope`, `Request` or file formats (spec "Frozen types touched"; a need for one stops the task).
- App code (205, 206) and per-variable descriptions.

## Outcome
Merged in PR #173 (merge 5a967ea, head a62e4f4). `wisp_core::resolve::list_vars` returns a `VarListing` with winning and shadowed values per name and the places each name is used, with redacting Debug; the resolver itself is unchanged apart from visibility. Follow-ups in PLAN: stale path entries (173-1, f-3cjh), the secret flag after an errored expansion (173-2), and f-jh7b and f-xc4q.
