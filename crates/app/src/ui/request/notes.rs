//! The Notes sub-tab: the request's description, read-only.

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div};
use gpui_component::ActiveTheme as _;
use gpui_component::text::TextView;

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

/// Wrapped, selectable, read-only text.
pub fn render(description: &str, cx: &gpui::App) -> AnyElement {
    let empty = description.trim().is_empty();
    let text = notes_text(description).to_string();
    let mut body = div().p(SPACE_3).w_full();
    if empty {
        body = body.text_color(cx.theme().muted_foreground);
    }
    body.child(TextView::markdown("request-notes", text).selectable(true))
        .into_any_element()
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
    fn description_is_shown_verbatim() {
        assert_eq!(notes_text("Run after login"), "Run after login");
    }
}
