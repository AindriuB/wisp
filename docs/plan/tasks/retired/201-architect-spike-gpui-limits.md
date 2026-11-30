# 201 — Spike: decide the highlighter, body wrapping, in-window menus, hover cards and screen captures

**Repo:** .
**Round:** 0
**Role:** architect (no code merges from this task)
**Depends on:** none
**Owns:**
- none in the repository. Prototypes live on a throwaway branch `spike/201-*` that is never merged. The outcome returns to the orchestrator; the `scribe` records it in the spec as "Spike outcome (201)".

## Goal
Settle, with measurements, the GPUI questions that wave-2 and wave-3 tasks build
on: the highlighting engine (Q1), how bodies wrap with line numbers, the
in-window menu bar on Windows and Linux (Q4), keyboard-reachable token cards, and
how CI can capture one screenshot per design board (Q8).

## Context
- docs/plan/specs/2026-11-21-wisp-0-6-0.md "Feature 2", "Feature 3", "Feature 4", "Feature 6", Risks 2, Q1, Q4, Q8.
- gpui-component 0.8.1 (`Cargo.toml:53`, `default-features = false`): `src/highlighter/` (syntect backend), `src/input/` (`EditorState`), `src/native_menu/`, `src/menu/`, `src/hover_card.rs`, `src/popover.rs`.
- crates/app/src/ui/request/body.rs:180-216 — the three `EditorState`s; crates/app/src/ui/response/body.rs:515-590 — the paged line list and its 4 MB display cap.
- crates/app/src/main.rs:141-151 — today's macOS-only menu.
- .github/workflows/measure.yml:112-117 and scripts/measure/measure.sh — the Linux Xvfb screenshot step; `WISP_*` env hooks in crates/app/src/main.rs:34-35, :83.
- Baseline sizes: `scripts/measure/results/v0.5.0-wave-3-size.json` (Windows GUI 15,823,872 B).

## Acceptance
- [ ] AC1 **Q1 highlighter.** The report gives the Windows GUI byte delta (or a macOS release delta with a stated ratio) of enabling gpui-component's highlighter for JSON, XML and HTML, against a prototype in-crate JSON tokenizer behind `trait Language { fn spans(&self, text: &str) -> Vec<(Range<usize>, TokenKind)> }`. It names the choice and the reason, consistent with the user's lean (in-crate JSON with a trait) unless a figure contradicts it.
- [ ] AC2 **Body wrapping.** It states whether `EditorState` can soft-wrap with a line-number gutter for the request body, and how the response view (today a uniform line list) can show wrapped rows of different heights with line numbers and no horizontal scroll at 4 MB. Each answer names the API (type and method) or the fallback, with a prototype commit on the spike branch.
- [ ] AC3 **Q4 menus.** It states whether GPUI 0.3.10 / gpui-component 0.8.1 can render an in-window menu bar on Windows and Linux, or whether the top-bar hamburger fallback is used, and which component renders nested submenus with shortcut hints.
- [ ] AC4 **Token cards.** It names the component for a card shown on hover and on keyboard focus of a `{{token}}` inside the URL input, and how keyboard focus reaches and leaves it (key, focus handle). If a token inside an `Input` cannot take focus, it gives the fallback (for example a chip row under the URL).
- [ ] AC5 **Find and format.** It states whether `EditorState` offers search (for "Find in response") and whether the response view could reuse it.
- [ ] AC6 **Screens.** It proposes how CI captures one PNG per board (main window, Variables view, URL bar states, menus and buttons) under the existing Xvfb job: the env hook or fixture that puts the app in each state, and its cost in job time.
- [ ] AC7 No frozen type changes: it confirms the Variables view needs only the read-only core function of task 202 (spec "Frozen types touched").
- [ ] AC8 Nothing is merged; no file on `main` changes.

## Checks
- `nothing-merged` command — AC8
  run: `test -z "$(git log main --oneline --grep='^201:')"`
- `spike-report` read — AC1, AC2, AC3, AC4, AC5, AC6, AC7
  how: the orchestrator reads the report: each question has an answer, a named API or fallback, and the size figures have a run id or a stated local method.

## Out of scope
- Building any feature; the decisions feed 204, 205, 209, 211 and 212.
- Any dependency bump of gpui or gpui-component (its own task by convention).

## Outcome
Research only; nothing merged. The spike's findings are in the 0.6.0 spec under "Spike outcome (201)": Q1 is an in-crate JSON tokenizer behind `trait Language` (+16,528 B against +1,107,088 B for syntect), response bodies keep the virtual list with per-row heights, `AppMenuBar` serves Windows and Linux menus, token cards use `InlineToken` and a `Popover`, and CI screens come from a `WISP_SCENE` hook. The prototypes sit on the local branch `spike/201-gpui-limits`, which is never merged.
