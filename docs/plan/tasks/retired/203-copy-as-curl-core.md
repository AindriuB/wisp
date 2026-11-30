# 203 — Render a prepared request as a curl command, secrets masked by default

**Repo:** .
**Round:** 0
**Depends on:** none
**Owns:**
- crates/core/src/curl.rs (new)
- crates/core/src/lib.rs (`pub mod curl;` only)

## Goal
"Copy as curl" is the one new capability in 0.6.0 (spec Feature 6, Q6: in, cut
first if needed). This task adds the pure function that turns a
`PreparedRequest` into a POSIX-shell curl command, with secrets masked unless the
caller asks to reveal them. The menu and copy wiring is task 209.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 6", "Per-user and security invariants".
- crates/core/src/model.rs:46-62 `PreparedRequest`, :65-86 redaction helpers (`redact_query`, `redact_userinfo`), :111-140 `PreparedBody`, `PreparedPart`.
- crates/core/src/auth/mod.rs:17-30 `EngineAuth` (Digest, AwsSigV4: applied at send time, no header in `headers`).
- crates/core/src/redact.rs:41-48 `contains_credential_fragment`, `is_credential_name`.
- Worktree: `git worktree add`; `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-203`. Foreground commands only.

## Acceptance
- [ ] AC1 `wisp_core::curl::to_curl(req: &PreparedRequest, secrets: &[&str], reveal: bool) -> String` is public. Output is one `curl` command, lines joined with ` \` newline, every argument single-quoted with `'` written as `'\''`.
- [ ] AC2 It emits: `--head` for HEAD, otherwise `-X <METHOD>` unless the method is GET with no body; `--url '<url>'`; one `-H 'Name: value'` per header in order; the body as `--data-raw '<text>'` for UTF-8 bytes, `--data-binary @'<path>'` for a file, `--form-string 'name=value'` per multipart text part and `-F 'name=@<path>'` per multipart file part; `--max-time <secs>` when a timeout is set. A non-UTF-8 byte body is not emitted; a `# body: N bytes of binary data omitted` line precedes the command.
- [ ] AC3 Engine auth: Digest emits `--digest --user '<user>:<password>'`; SigV4 emits `--aws-sigv4 'aws:amz:<region>:<service>' --user '<access>:<secret>'` and, with a session token, `-H 'x-amz-security-token: <token>'`.
- [ ] AC4 With `reveal = false`, no value in `secrets` appears anywhere in the output (each occurrence becomes `<secret>`), and these are `<redacted>` whatever their source: the value of any header whose name `is_credential_name` or is `Authorization`, `Proxy-Authorization` or `Cookie`; URL userinfo; the value of a query parameter whose name `is_credential_name`; the Digest password; the SigV4 secret key and session token. A test puts one known secret value in each of URL path, query, header, body, multipart text and both engine auths, and asserts it is absent.
- [ ] AC5 With `reveal = true` the output carries the real values, and a test runs the generated command's arguments back through a POSIX word splitter (a test helper) to show quoting round-trips a value holding `'`, `"`, `$`, a space and a newline.
- [ ] AC6 Masking never panics on an empty secret, overlapping secrets or a secret that is a substring of another; longer secrets are replaced first.
- [ ] AC7 At least 12 tests in `curl::tests`. No file outside Owns changes; no new dependency; fmt, clippy and the workspace suite pass.
- [ ] AC8 A test shows a text body and a multipart text part whose values start with `@` render literally (`--data-raw '@…'`, `--form-string 'name=@…'`), and a test shows HEAD renders `--head` with no `-X`.

## Checks
- `curl-tests` command — AC1, AC2, AC3, AC4, AC5, AC6, AC7, AC8
  run: `cargo test -p wisp-core --locked curl::tests 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. (1[2-9]|[2-9][0-9]|[1-9][0-9]{2,}) passed; 0 failed; 0 ignored'`
- `scope` command — AC7
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/core/src/curl\.rs$' -e '^crates/core/src/lib\.rs$' -e '^docs/plan/tasks/203-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC7
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`

## Out of scope
- Windows `cmd` or PowerShell quoting; curl import (exists in storage).
- The menu item, the copy action and the "reveal" confirmation (209).
- A CLI `--curl` flag.

## Amendments
- 2026-11-30, after code review (user decision):
  1. f-gc3v — text bodies use `--data-raw`, multipart text parts `--form-string`; file parts keep `-F 'name=@path'`. Reason: curl reads a value starting with `@` or `<` as a local file path, so a shared collection could make a pasted command upload local files. AC2 changed, AC8 added.
  2. f-jy15 — HEAD renders as `--head`, not `-X HEAD`. Reason: `-X HEAD` makes curl wait for a body and hang. AC2 changed, AC8 added.
  3. f-06an (in scope, no AC change): masking must also cover the percent-encoded and form-encoded forms of each secret, because resolve encodes path params, query params and form bodies. Add a test with a secret containing `@` and a space, used in the path, the query and a form body.

## Outcome
Merged in PR #174 (merge 343723e, head 6c24bde, three review rounds). `wisp_core::curl::to_curl(req, secrets, reveal)` renders a prepared request as a curl command with secrets masked by default, including their percent-encoded and form-encoded forms (f-06an); text bodies use `--data-raw`, multipart text parts `--form-string` and HEAD uses `--head`. Not covered, and in PLAN: OAuth2 auth (f-cja9), `verify_tls`, `follow_redirects` and the proxy (f-fgzd), the JSON-form mask trim (f-hx4d), empty headers (f-pedt) and `;` in multipart paths (f-6tx5).
