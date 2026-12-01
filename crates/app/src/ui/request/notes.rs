//! The Notes sub-tab: the request's description, read-only.

use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, Window, div};
use gpui_component::input::{Textarea, TextareaState};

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

/// Wrapped, read-only text in a multi-line input: selectable and copyable,
/// never parsed, so no markup or link can form.
pub fn render(state: &Entity<TextareaState>) -> AnyElement {
    div()
        .p(SPACE_3)
        .size_full()
        .child(Textarea::new(state).readonly(true).h_full())
        .into_any_element()
}

/// Make `state` hold what the Notes tab shows for `description`.
pub fn sync(state: &Entity<TextareaState>, description: &str, window: &mut Window, cx: &mut App) {
    let text = notes_text(description);
    if state.read(cx).value().as_ref() != text {
        state.update(cx, |s, cx| s.set_value(text.to_string(), window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext as _;

    #[test]
    fn empty_description_shows_the_empty_text() {
        assert_eq!(notes_text(""), "No notes for this request");
        assert_eq!(notes_text("  \n"), "No notes for this request");
    }

    #[test]
    fn description_is_shown_verbatim() {
        assert_eq!(notes_text("Run after login"), "Run after login");
    }

    fn shown(description: &str, cx: &mut gpui::TestAppContext) -> String {
        cx.update(gpui_component::init);
        let cx = cx.add_empty_window();
        let state = cx.update(|window, cx| cx.new(|cx| TextareaState::new(window, cx)));
        cx.update(|window, cx| sync(&state, description, window, cx));
        cx.update(|_, cx| state.read(cx).value().to_string())
    }

    #[gpui::test]
    fn sync_puts_the_description_into_the_input_verbatim(cx: &mut gpui::TestAppContext) {
        let d = "  # Title\n\n    **bold** [link](https://a.test)\n\n\n";
        assert_eq!(shown(d, cx), d);
    }

    #[gpui::test]
    fn sync_shows_the_empty_text_for_an_empty_description(cx: &mut gpui::TestAppContext) {
        assert_eq!(shown("", cx), "No notes for this request");
        assert_eq!(shown(" \n", cx), "No notes for this request");
    }
}
