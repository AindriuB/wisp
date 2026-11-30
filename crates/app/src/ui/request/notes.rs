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

/// `text` as markdown source that renders as exactly `text`: every ASCII
/// punctuation character is backslash-escaped (CommonMark allows it) and
/// each line break is a hard break, so no heading, emphasis, link or image
/// can form.
pub fn verbatim_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        for c in line.chars() {
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(c);
        }
        if lines.peek().is_some() {
            out.push_str("\\\n");
        }
    }
    out
}

/// Wrapped, selectable, read-only text.
pub fn render(description: &str, cx: &gpui::App) -> AnyElement {
    let empty = description.trim().is_empty();
    let text = verbatim_markdown(notes_text(description));
    let mut body = div().p(SPACE_3).w_full();
    if empty {
        body = body.text_color(cx.theme().muted_foreground);
    }
    body.child(
        TextView::markdown("request-notes", text)
            .selectable(true)
            // Never open a link from a description.
            .on_link_click(|_, _, _, _| {}),
    )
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
    fn render_input_escapes_markdown() {
        assert_eq!(
            verbatim_markdown("a_b *x*\n# Setup"),
            "a\\_b \\*x\\*\\\n\\# Setup"
        );
        let link = verbatim_markdown("[d](file:///x) ![i](https://h/p.png)");
        assert!(link.starts_with("\\[d\\]\\(file"));
        assert!(link.contains("\\!\\[i\\]"));
    }

    #[test]
    fn description_is_shown_verbatim() {
        assert_eq!(notes_text("Run after login"), "Run after login");
    }
}
