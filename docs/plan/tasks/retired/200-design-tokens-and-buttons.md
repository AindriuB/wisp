# 200 — Add the 0.6.0 design tokens, spacing and radius scale, button system and icon set

**Repo:** .
**Round:** 0
**Depends on:** none
**Owns:**
- crates/app/src/theme.json
- crates/app/src/theme.rs
- crates/app/src/ui/style.rs (new)
- crates/app/src/ui/mod.rs (`pub mod style;` only)
- crates/app/src/assets.rs (the `icons!` list only)
- crates/app/assets/icons/** (new SVGs and the NOTICE line for them)

## Goal
Give the app the landing-site palette in both themes, one named spacing and
radius scale, a button system and every icon the 0.6.0 features need. Wave-2
and later tasks style against `ui::style` and never edit the theme, the scale
or the icon set.

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 1", "Feature 6" (button system), Q2 (system fonts), Q7 (light theme).
- ~/workspace/wisp-site/styles.css:1 — the tokens: dark `--bg #1b1d24`, `--panel #16181e`, `--raised #23262f`, `--fg #e4e6ee`, `--muted #9ba1b2`, `--border #323644`, `--accent #aab6ff`, `--green`, `--gold`, `--code-string`; the light set under `html[data-theme=light]`. Radii there: 4, 5, 6, 7, 10 px.
- crates/app/src/theme.rs:190-444 — the theme tests (`defines_every_key`, `dark_has_no_near_black_background`, `contrast_meets_wcag`, `highlights_are_distinguishable`); extend these, do not weaken them.
- crates/app/src/assets.rs:20-40 — the `icons!` list; its walk test fails on any `IconName` used in app sources that is not embedded. Icons come from gpui-kit-assets 0.8.1 (Lucide, Apache-2.0); keep the NOTICE.
- Worktree: `git worktree add` (`.claude/scripts/wt-new.sh` is absent); `export CARGO_TARGET_DIR=/Users/Andrew/workspace/wisp/target/wt-200`, removed after record. Foreground commands only; never `pkill` or `killall`.

## Acceptance
- [ ] AC1 The dark theme in `theme.json` takes the mock's values: background `#1b1d24`, panel-type surfaces (sidebar, tab bar, status areas) `#16181e`, raised surfaces (popovers, inputs, secondary buttons) `#23262f`, foreground `#e4e6ee`, muted foreground `#9ba1b2`, border `#323644`, accent `#aab6ff`. The light theme takes the light set from the same file. The mapping from mock token to theme key is a table in the `style.rs` module doc.
- [ ] AC2 Both themes define app tokens that later tasks read through `ui::style` accessors, never by hex:
  - method colours: GET green, POST gold, PUT purple, DELETE red, PATCH, HEAD and OPTIONS (implementer's pick, distinct);
  - scope-chip colours: request, folder, environment, collection, and secret;
  - `highlight.syntax` keys for JSON (property, string, number, boolean, null, punctuation) and XML/HTML (tag, attribute, attribute value, comment, doctype);
  - resolved-URL "filled-in" text, and the unsaved dot.

  Where gpui-component's `ThemeConfig` rejects unknown colour keys, the app tokens live in a separate per-theme object that `theme.rs` parses; a bad or missing app token falls back to a default, as `install_keeps_defaults_on_bad_json` does today.
- [ ] AC3 `contrast_meets_wcag` covers every new token in both themes: method, chip, filled-in and syntax colours reach 4.5:1 against background, panel and editor background; the accent reaches 3:1 as a focus ring against both. `highlights_are_distinguishable` also covers the four chip colours and the method colours. Three new tests: `app_tokens_meet_contrast`, `chip_and_method_colours_are_distinguishable`, `bad_app_tokens_fall_back_to_defaults` (7 `theme::` tests exist at 7936a29, so at least 10 in all).
- [ ] AC4 `ui::style` defines the scale as named constants: spacing (4, 8, 12, 16, 24, 32 px) and radius (4, 6, 8, 10 px plus a pill), button heights 32 and 26 px, and a focus-ring width. A unit test asserts both scales are strictly increasing.
- [ ] AC5 `ui::style` provides a button system on top of gpui-component `Button`: `primary`, `secondary`, `quiet`, `destructive`, each in `Regular` (32 px) and `Small` (26 px), with hover, active, disabled, selected and a visible keyboard focus ring. `icon_button(id, icon, name, shortcut: Option<&str>)` always sets a tooltip reading `name` or `name (shortcut)`.
- [ ] AC6 `ui::style` provides `ConfirmInPlace`, a pure state for destructive actions: first press arms it and the label becomes the confirm text; a second press returns "run"; Escape, focus loss or a 5 s timeout disarms. Tests cover arm, run, disarm by each cause, and that a disarmed press only re-arms.
- [ ] AC7 The icon set embeds at least: settings, menu (hamburger), folder-plus, file-plus, lock, download (save to file), info, circle-check, circle-x, history, import (or the closest Lucide name), clipboard-copy is already `copy`. The list of added names is in the PR body. The asset walk test still passes.
- [ ] AC8 No visible screen changes beyond colours: no existing view is restyled in this task. Fonts stay system fonts (Q2).
- [ ] AC9 No file outside Owns changes. No new dependency. fmt, clippy and the workspace suite pass.

## Checks
- `theme-tests` command — AC2, AC3
  run: `cargo test -p wisp-app --locked theme:: 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `style-tests` command — AC4, AC5, AC6
  run: `cargo test -p wisp-app --locked ui::style 2>&1 | tee /dev/stderr | grep -E 'test result: ok\. ([7-9]|[1-9][0-9]+) passed; 0 failed; 0 ignored'`
- `scope` command — AC9
  run: `test "$(git diff --name-only main...HEAD | grep -v -e '^crates/app/src/theme\.json$' -e '^crates/app/src/theme\.rs$' -e '^crates/app/src/ui/style\.rs$' -e '^crates/app/src/ui/mod\.rs$' -e '^crates/app/src/assets\.rs$' -e '^crates/app/assets/icons/' -e '^docs/plan/tasks/200-' | wc -l | tr -d ' ')" = 0`
- `suite-and-lint` command — AC7, AC9
  run: `cargo test --workspace --locked && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
- `tokens-read` read — AC1, AC5, AC8
  how: the reviewer compares the dark and light values with `styles.css:1`, checks every button variant has distinct hover, disabled and focus styling, and that no view file other than Owns changed.

## Out of scope
- Restyling any view (sidebar 207, request bar 205, response 204, top and status bar 211).
- Bundled fonts (Q2 decided: system fonts).
- New `Settings` fields (zoom, layout).

## Outcome
Merged in PR #172 (merge e6ba7af, head 2e26e2e, one review round). The landing-site palette is in both themes with app tokens read through `ui::style` accessors, the spacing and radius scales and the button system (`primary`, `secondary`, `quiet`, `destructive`, `icon_button`) are in `ui/style.rs`, `ConfirmInPlace` is a pure state, and the icon set gained the 0.6.0 names. Open follow-up: `parse_hex` accepts a leading `+` (172-1, in PLAN).
