//! The Notes sub-tab: the request's description, read-only.

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div};
use gpui_component::ActiveTheme as _;

use crate::ui::style::SPACE_3;

/// Shown when the request has no description.
pub const EMPTY_TEXT: &str = "No notes for this request";

/// The text the Notes tab shows for `description`.
pub fn notes_text(description: &str) -> &str {
    if description.trim().is_empty() {
        EMPTY_TEXT
    } else {
        description
    }
}

/// The lines of `text`, each shown as its own element; nothing is parsed,
/// so no markup or link can form.
pub fn note_lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

/// Wrapped, read-only plain text. Links never open: nothing is parsed.
pub fn render(description: &str, cx: &gpui::App) -> AnyElement {
    let empty = description.trim().is_empty();
    let mut body = div().p(SPACE_3).w_full().flex().flex_col();
    if empty {
        body = body.text_color(cx.theme().muted_foreground);
    }
    for line in note_lines(notes_text(description)) {
        // An empty line keeps its height as a blank row.
        body = body.child(div().w_full().min_h(gpui::px(16.0)).child(line.to_string()));
    }
    body.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_description_shows_the_empty_text() {
        assert_eq!(notes_text(""), "No notes for this request");
        assert_eq!(notes_text("  \n"), "No notes for this request");
    }

    #[test]
    fn lines_are_kept_verbatim() {
        assert_eq!(note_lines("a_b *x*\n# Setup"), vec!["a_b *x*", "# Setup"]);
        assert_eq!(
            note_lines("[d](file:///x)\n\\"),
            vec!["[d](file:///x)", "\\"]
        );
        assert_eq!(note_lines("Hello\n\n"), vec!["Hello", ""]);
    }

    #[test]
    fn description_is_shown_verbatim() {
        assert_eq!(notes_text("Run after login"), "Run after login");
    }
}
