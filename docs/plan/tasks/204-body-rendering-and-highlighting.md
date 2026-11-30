# 204 — Wrap bodies with line numbers, highlight JSON, XML and HTML, and restyle the response header

**Repo:** .
**Round:** 0
**Depends on:** 200
**Owns:**
- crates/app/src/pretty.rs
- crates/app/src/pretty/** (new; the highlighter, declared from `pretty.rs`)
- crates/app/src/ui/response/mod.rs
- crates/app/src/ui/response/body.rs
- crates/app/src/ui/request/body.rs
- Cargo.toml, crates/app/Cargo.toml, Cargo.lock, THIRD-PARTY-NOTICES — only if 201 chose gpui-component's highlighter feature

## Goal
Request and response bodies show one line per row with line numbers, long values
wrap inside the panel, and nothing scrolls sideways. JSON (must), XML and HTML
(should) are colour-highlighted in the response view and the request body editor,
through a small internal language interface. The response header takes the
0.6.0 look.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 1" (response header), "Feature 2", "Feature 3"; the 201 outcome in the spec ("Spike outcome (201)") fixes the engine and the wrap API.
- crates/app/src/pretty.rs:8-22 `ContentKind`, :210 `pretty_json`.
- crates/app/src/ui/response/body.rs:35 `pretty_allowed`, :123-160 line splitting, :515-590 `lines_view` and the 4 MB cap note, :479 `save`.
- crates/app/src/ui/response/mod.rs:34-38 `SUB_TABS`, :70-83 the TLS hint, :263-269 the tab strip.
- crates/app/src/ui/request/body.rs:180-216 the `EditorState`s, :532 `format_json`.
- `ui::style` (task 200): tokens, buttons, `icon_button`; syntax colours from `theme.json` `highlight.syntax`.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-204`. Foreground commands only; stop only a pid you launched.

## Acceptance
- [ ] AC1 **Interface.** `pretty::syntax` defines `TokenKind` (at least property, string, number, boolean, null, punctuation, tag, attribute, attribute value, comment, doctype, plain) and a `Language` trait with `fn spans(&self, text: &str) -> Vec<(Range<usize>, TokenKind)>`. `for_kind(ContentKind) -> Option<&'static dyn Language>` picks JSON, XML or HTML. No loader, registry or public API beyond the crate (spec Feature 3).
- [ ] AC2 **Tokenizers.** Spans are sorted, non-overlapping, on UTF-8 boundaries, and never panic on malformed, truncated or adversarial input (unterminated strings, `<` without `>`, 10,000 nested brackets). JSON covers every `TokenKind` it names; XML and HTML cover tags, attributes, values, comments and doctype. The highlighter reads text only (spec invariant).
- [ ] AC3 **Bound.** Highlighting runs only within the response view's existing display cap and `pretty_limit`; past either, the body shows uncoloured. Spans are computed off the UI thread for bodies over 64 KiB, and a stale result never replaces a newer body.
- [ ] AC4 **Response body.** JSON shows one pretty-printed line per row with a right-aligned line-number gutter; a long line wraps inside the panel; the view never scrolls horizontally at any window width; non-JSON text wraps the same way. The view keeps `v_virtual_list`, with per-row heights computed from the monospace char width; a row's line number shows on its first display line only; the heights are recomputed when the width changes. The existing Pretty/Raw toggle, paging, keyboard jumps and Save keep working.
- [ ] AC5 **Request body.** The JSON and text body editor soft-wraps with a line-number gutter and highlights JSON and XML bodies only (by `BodyKind`, which has no HTML kind; the response view still highlights HTML per AC3/AC4), using the API 201 named. GraphQL editors are unchanged. `BodyEditor::format(&mut self, window, cx)` is public and formats JSON as the existing button does (task 209 binds "Format body" to it).
- [ ] AC6 **Response header.** Status as a coloured pill, time, size and a checks result chip; the sub-tabs (Body, Headers, Cookies, Checks, Explain) as a segmented control; copy-body and save-to-file as `icon_button`s with tooltips. Copy copies the displayed text (capped as shown). Styles use `ui::style` and theme tokens; magic numbers in owned files move onto the scale.
- [ ] AC7 Tests:
  - `pretty::syntax` — at least 15: each JSON kind; XML and HTML samples; malformed and nested input; spans on multibyte text; `for_kind` mapping.
  - `ui::response` — at least 4 new (28 exist at 7936a29, so at least 32 in all): the cap disables colouring; the wrap/line-number row model numbers wrapped rows once; the stale-result guard; header chip text for a failed check.
- [ ] AC8 Constructors used by files outside Owns keep their signatures: `BodyEditor::new` (request/mod.rs, owned by 207) and the response view's constructor (root.rs, owned by 206). Size: if a dependency or feature is added, the PR states the measured release-binary delta. No file outside Owns changes; fmt, clippy and the workspace suite pass.

## Checks
- `syntax-tests` command — AC1, AC2
  run: `cargo test -p wisp-app --locked pretty::syntax 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (1[5-9]|[2-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `response-tests` command — AC3, AC4, AC6, AC7
  run: `cargo test -p wisp-app --locked ui::response 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (3[2-9]|[4-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `scope` command — AC8
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/pretty\.rs$' -e '^crates/app/src/pretty/' -e '^crates/app/src/ui/response/mod\.rs$' -e '^crates/app/src/ui/response/body\.rs$' -e '^crates/app/src/ui/request/body\.rs$' -e '^Cargo\.toml$' -e '^crates/app/Cargo\.toml$' -e '^Cargo\.lock$' -e '^THIRD-PARTY-NOTICES$' -e '^docs/plan/tasks/204-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC8
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `render-read` read — AC4, AC5, AC6
  how: the reviewer checks no `overflow_x_scroll` or horizontal scroll handle remains in the owned views; the response view keeps `v_virtual_list` with per-row heights from the monospace char width, recomputed on a width change, and the line number on a row's first display line only; the request editor's gutter and wrap come from the 201 API; and the header uses `ui::style` buttons.

## Out of scope
- `{{var}}` highlighting inside body editors and the GraphQL items (intake `fu-193-graphql-editor`, t-614x).
- A Compare segment in the response header and Find in response (open question; see 209).
- Menu and shortcut wiring for Format body (209).

## Amendments
- 2026-11-30, before wave 2 (user decision):
  1. Depends: 201 removed, leaving 200. Reason: 201 was a research spike; it is retired with its outcome on main, and rig will never mark it merged.
  2. AC4 and `render-read` (spike fit): the response view keeps `v_virtual_list` with per-row heights computed from the monospace char width, puts the line number on a row's first display line only, and recomputes the heights when the width changes. Reason: this is how the 201 outcome fits wrapped rows to the existing virtual list.
- 2026-11-30, user decision on f-8vnh (and f-xhar): AC5 narrowed to JSON and XML; the spec makes HTML a 'should', and BodyKind has no HTML.
