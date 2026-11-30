//! Plugs the in-crate tokenizers into gpui-component's editor highlighting seam.

use std::ops::Range;
use std::rc::Rc;

use gpui::{Context, HighlightStyle, SharedString, Window};
use gpui_component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory, Rope,
};

use super::syntax::{Language, TokenKind, for_name};

/// Editors stop colouring past this much text, so a keystroke never re-scans megabytes.
pub(crate) const EDITOR_HIGHLIGHT_LIMIT: usize = 256 * 1024;

struct Adapter {
    lang: &'static dyn Language,
    name: SharedString,
    spans: Vec<(Range<usize>, TokenKind)>,
}

impl InputHighlighter for Adapter {
    fn language(&self) -> SharedString {
        self.name.clone()
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        self.spans = if text.len() <= EDITOR_HIGHLIGHT_LIMIT {
            self.lang.spans(&text.to_string())
        } else {
            Vec::new()
        };
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        style_runs(&self.spans, range, |k| {
            k.theme_name()
                .and_then(|n| resolver.style(n))
                .unwrap_or_default()
        })
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// Ordered runs that fully cover `range`, unstyled between spans.
fn style_runs<S: Default>(
    spans: &[(Range<usize>, TokenKind)],
    range: &Range<usize>,
    style: impl Fn(TokenKind) -> S,
) -> Vec<(Range<usize>, S)> {
    let mut out = Vec::new();
    let mut at = range.start;
    let first = spans.partition_point(|(r, _)| r.end <= range.start);
    for (r, kind) in &spans[first..] {
        if r.start >= range.end {
            break;
        }
        let (s, e) = (r.start.max(range.start), r.end.min(range.end));
        if s > at {
            out.push((at..s, S::default()));
        }
        out.push((s..e, style(*kind)));
        at = e;
    }
    if at < range.end {
        out.push((at..range.end, S::default()));
    }
    out
}

pub(crate) fn factory() -> InputHighlighterFactory {
    Rc::new(|name| {
        for_name(name).map(|lang| {
            Box::new(Adapter {
                lang,
                name: SharedString::from(name.to_string()),
                spans: Vec::new(),
            }) as Box<dyn InputHighlighter>
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_cover_the_range_and_clip_spans() {
        let spans = vec![(2..5, TokenKind::String), (7..9, TokenKind::Number)];
        let runs = style_runs(&spans, &(3..8), |k| k == TokenKind::String);
        assert_eq!(
            runs,
            vec![(3..5, true), (5..7, false), (7..8, false)]
        );
        let runs = style_runs(&spans, &(0..2), |_| true);
        assert_eq!(runs, vec![(0..2, false)]);
    }
}
