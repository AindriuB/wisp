//! Colour spans for response and request bodies: a small in-crate language
//! interface with JSON, XML and HTML tokenizers. Text in, spans out; nothing
//! here reads anything but the text.

use std::ops::Range;

use super::ContentKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenKind {
    Property,
    String,
    Number,
    Boolean,
    Null,
    Punctuation,
    Tag,
    Attribute,
    AttributeValue,
    Comment,
    Doctype,
    /// Text between spans; no tokenizer lists it.
    #[allow(dead_code)]
    Plain,
}

impl TokenKind {
    /// The `highlight.syntax` key of the theme that colours this kind.
    pub(crate) fn theme_name(self) -> Option<&'static str> {
        match self {
            Self::Property => Some("property"),
            Self::String | Self::AttributeValue => Some("string"),
            Self::Number => Some("number"),
            Self::Boolean => Some("boolean"),
            Self::Null => Some("constant"),
            Self::Punctuation => Some("punctuation"),
            Self::Tag => Some("tag"),
            Self::Attribute => Some("attribute"),
            Self::Comment => Some("comment"),
            Self::Doctype => Some("tag.doctype"),
            Self::Plain => None,
        }
    }
}

/// A tokenizer. Spans are sorted, do not overlap, lie on UTF-8 boundaries and
/// leave unlisted text plain. It never panics, whatever the input.
pub(crate) trait Language: Send + Sync {
    fn spans(&self, text: &str) -> Vec<(Range<usize>, TokenKind)>;
}

/// The tokenizer for a response's content kind, if there is one.
pub(crate) fn for_kind(kind: ContentKind) -> Option<&'static dyn Language> {
    match kind {
        ContentKind::Json => Some(&Json),
        ContentKind::Xml => Some(&Markup { html: false }),
        ContentKind::Html => Some(&Markup { html: true }),
        ContentKind::Text | ContentKind::Binary => None,
    }
}

/// The tokenizer for an editor language name (`json`, `xml`, `html`).
pub(crate) fn for_name(name: &str) -> Option<&'static dyn Language> {
    match name {
        "json" => for_kind(ContentKind::Json),
        "xml" => for_kind(ContentKind::Xml),
        "html" => for_kind(ContentKind::Html),
        _ => None,
    }
}

/// Keeps only spans that are in range, non-empty, on char boundaries and
/// after the previous span.
fn finish(text: &str, spans: Vec<(Range<usize>, TokenKind)>) -> Vec<(Range<usize>, TokenKind)> {
    let mut out: Vec<(Range<usize>, TokenKind)> = Vec::with_capacity(spans.len());
    let mut at = 0;
    for (r, k) in spans {
        if r.start >= r.end
            || r.start < at
            || r.end > text.len()
            || !text.is_char_boundary(r.start)
            || !text.is_char_boundary(r.end)
        {
            continue;
        }
        at = r.end;
        out.push((r, k));
    }
    out
}

struct Json;

impl Language for Json {
    fn spans(&self, text: &str) -> Vec<(Range<usize>, TokenKind)> {
        let b = text.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'"' => {
                    let start = i;
                    i += 1;
                    while i < b.len() && b[i] != b'"' {
                        i += if b[i] == b'\\' { 2 } else { 1 };
                    }
                    i = (i + 1).min(b.len());
                    let mut j = i;
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    let kind = if b.get(j) == Some(&b':') {
                        TokenKind::Property
                    } else {
                        TokenKind::String
                    };
                    out.push((start..i, kind));
                }
                b'-' | b'0'..=b'9' => {
                    let start = i;
                    while i < b.len()
                        && matches!(b[i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                    {
                        i += 1;
                    }
                    out.push((start..i, TokenKind::Number));
                }
                b't' | b'f' | b'n' => {
                    let start = i;
                    while i < b.len() && b[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    match &b[start..i] {
                        b"true" | b"false" => out.push((start..i, TokenKind::Boolean)),
                        b"null" => out.push((start..i, TokenKind::Null)),
                        _ => {}
                    }
                }
                b'{' | b'}' | b'[' | b']' | b',' | b':' => {
                    out.push((i..i + 1, TokenKind::Punctuation));
                    i += 1;
                }
                _ => i += 1,
            }
        }
        finish(text, out)
    }
}

struct Markup {
    html: bool,
}

fn is_name_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b':' | b'.') || c >= 0x80
}

/// Index of `needle` in `hay` at or after `from`, or the end of `hay`.
fn find_or_end(hay: &[u8], from: usize, needle: &[u8]) -> usize {
    if from >= hay.len() {
        return hay.len();
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map_or(hay.len(), |p| from + p)
}

/// Index of the first `</name` (any case) at or after `from`, or the end.
fn find_close(hay: &[u8], from: usize, name: &[u8]) -> usize {
    let mut i = from;
    while i + 2 + name.len() <= hay.len() {
        if hay[i] == b'<'
            && hay[i + 1] == b'/'
            && hay[i + 2..i + 2 + name.len()].eq_ignore_ascii_case(name)
        {
            return i;
        }
        i += 1;
    }
    hay.len()
}

impl Language for Markup {
    fn spans(&self, text: &str) -> Vec<(Range<usize>, TokenKind)> {
        let b = text.as_bytes();
        let n = b.len();
        let mut out = Vec::new();
        let mut i = 0;
        while i < n {
            if b[i] != b'<' {
                i += 1;
                continue;
            }
            let rest = &b[i..];
            if rest.starts_with(b"<!--") {
                let end = (find_or_end(b, i + 4, b"-->") + 3).min(n);
                out.push((i..end, TokenKind::Comment));
                i = end;
            } else if rest.starts_with(b"<![CDATA[") {
                let end = (find_or_end(b, i + 9, b"]]>") + 3).min(n);
                out.push((i..end, TokenKind::String));
                i = end;
            } else if rest.starts_with(b"<!") || rest.starts_with(b"<?") {
                let close: &[u8] = if rest[1] == b'?' { b"?>" } else { b">" };
                let end = (find_or_end(b, i + 2, close) + close.len()).min(n);
                out.push((i..end, TokenKind::Doctype));
                i = end;
            } else {
                let closing = rest.get(1) == Some(&b'/');
                let name_at = i + 1 + usize::from(closing);
                if !b.get(name_at).is_some_and(|c| is_name_byte(*c)) {
                    i += 1;
                    continue;
                }
                let mut j = name_at;
                while j < n && is_name_byte(b[j]) {
                    j += 1;
                }
                let name = &b[name_at..j];
                out.push((i..j, TokenKind::Tag));
                i = self.attributes(b, j, &mut out);
                let raw = self.html
                    && !closing
                    && (name.eq_ignore_ascii_case(b"script")
                        || name.eq_ignore_ascii_case(b"style"));
                if raw {
                    i = find_close(b, i, name);
                }
            }
        }
        finish(text, out)
    }
}

impl Markup {
    /// Scans attributes and the tag's end from `i`; returns where scanning stops.
    fn attributes(
        &self,
        b: &[u8],
        mut i: usize,
        out: &mut Vec<(Range<usize>, TokenKind)>,
    ) -> usize {
        let n = b.len();
        while i < n {
            let c = b[i];
            if c == b'>' {
                out.push((i..i + 1, TokenKind::Tag));
                return i + 1;
            } else if c == b'/' && b.get(i + 1) == Some(&b'>') {
                out.push((i..i + 2, TokenKind::Tag));
                return i + 2;
            } else if c == b'<' {
                return i;
            } else if c == b'=' {
                out.push((i..i + 1, TokenKind::Punctuation));
                i += 1;
                while i < n && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                let start = i;
                match b.get(i) {
                    Some(&q @ (b'"' | b'\'')) => {
                        i = (find_or_end(b, i + 1, &[q]) + 1).min(n);
                    }
                    _ => {
                        while i < n
                            && !b[i].is_ascii_whitespace()
                            && b[i] != b'>'
                            && b[i] != b'<'
                            && !(b[i] == b'/' && b.get(i + 1) == Some(&b'>'))
                        {
                            i += 1;
                        }
                    }
                }
                out.push((start..i, TokenKind::AttributeValue));
            } else if is_name_byte(c) {
                let start = i;
                while i < n && is_name_byte(b[i]) {
                    i += 1;
                }
                out.push((start..i, TokenKind::Attribute));
            } else {
                i += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lang: &dyn Language, text: &str) -> Vec<(String, TokenKind)> {
        lang.spans(text)
            .into_iter()
            .map(|(r, k)| (text[r].to_string(), k))
            .collect()
    }

    fn json(text: &str) -> Vec<(String, TokenKind)> {
        kinds(for_kind(ContentKind::Json).unwrap(), text)
    }

    fn has(v: &[(String, TokenKind)], s: &str, k: TokenKind) -> bool {
        v.iter().any(|(t, kind)| t == s && *kind == k)
    }

    fn assert_valid(text: &str, spans: &[(Range<usize>, TokenKind)]) {
        let mut at = 0;
        for (r, _) in spans {
            assert!(r.start >= at && r.start < r.end && r.end <= text.len());
            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
            at = r.end;
        }
    }

    #[test]
    fn json_property_vs_string() {
        let v = json(r#"{"a": "x"}"#);
        assert!(has(&v, "\"a\"", TokenKind::Property));
        assert!(has(&v, "\"x\"", TokenKind::String));
    }

    #[test]
    fn json_number_boolean_null_punctuation() {
        let v = json(r#"[1, -2.5e3, true, false, null]"#);
        assert!(has(&v, "1", TokenKind::Number));
        assert!(has(&v, "-2.5e3", TokenKind::Number));
        assert!(has(&v, "true", TokenKind::Boolean));
        assert!(has(&v, "false", TokenKind::Boolean));
        assert!(has(&v, "null", TokenKind::Null));
        assert!(has(&v, "[", TokenKind::Punctuation));
        assert!(has(&v, ",", TokenKind::Punctuation));
    }

    #[test]
    fn json_escaped_quote_stays_in_string() {
        let v = json(r#"["a\"b"]"#);
        assert!(has(&v, r#""a\"b""#, TokenKind::String));
    }

    #[test]
    fn json_unknown_words_are_plain() {
        let v = json("nope tru");
        assert!(v.is_empty());
    }

    #[test]
    fn json_unterminated_and_truncated() {
        for t in [
            "\"abc", "\"abc\\", "{\"a\":", "[1, tru", "-", "\"é\\é", "\\",
        ] {
            assert_valid(t, &Json.spans(t));
        }
        let v = json("\"abc");
        assert!(has(&v, "\"abc", TokenKind::String));
    }

    #[test]
    fn json_deeply_nested() {
        let t = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
        let s = Json.spans(&t);
        assert_eq!(s.len(), 20_000);
        assert_valid(&t, &s);
    }

    #[test]
    fn json_multibyte_spans() {
        let t = "{\"héllo\": \"wörld→\", \"k\": 1}";
        let s = Json.spans(t);
        assert_valid(t, &s);
        let v = json(t);
        assert!(has(&v, "\"héllo\"", TokenKind::Property));
        assert!(has(&v, "\"wörld→\"", TokenKind::String));
    }

    #[test]
    fn xml_tags_attributes_values() {
        let v = kinds(
            for_kind(ContentKind::Xml).unwrap(),
            r#"<a id="1" b='x'><b/></a>"#,
        );
        assert!(has(&v, "<a", TokenKind::Tag));
        assert!(has(&v, "id", TokenKind::Attribute));
        assert!(has(&v, "\"1\"", TokenKind::AttributeValue));
        assert!(has(&v, "'x'", TokenKind::AttributeValue));
        assert!(has(&v, "=", TokenKind::Punctuation));
        assert!(has(&v, "/>", TokenKind::Tag));
        assert!(has(&v, "</a", TokenKind::Tag));
    }

    #[test]
    fn xml_comment_doctype_and_declaration() {
        let v = kinds(
            for_kind(ContentKind::Xml).unwrap(),
            "<?xml version=\"1.0\"?><!DOCTYPE a><!-- hi --><a/>",
        );
        assert!(has(&v, "<?xml version=\"1.0\"?>", TokenKind::Doctype));
        assert!(has(&v, "<!DOCTYPE a>", TokenKind::Doctype));
        assert!(has(&v, "<!-- hi -->", TokenKind::Comment));
    }

    #[test]
    fn html_sample_with_script_body_left_plain() {
        let t = "<!doctype html><html lang=en><script>if (a < b) { x = \"<p>\"; }</script></html>";
        let v = kinds(for_kind(ContentKind::Html).unwrap(), t);
        assert!(has(&v, "<!doctype html>", TokenKind::Doctype));
        assert!(has(&v, "lang", TokenKind::Attribute));
        assert!(has(&v, "en", TokenKind::AttributeValue));
        assert!(has(&v, "<script", TokenKind::Tag));
        assert!(has(&v, "</script", TokenKind::Tag));
        assert!(!v.iter().any(|(s, _)| s == "<p" || s == "<p>"));
    }

    #[test]
    fn markup_malformed_input_never_panics() {
        for t in [
            "<",
            "<a",
            "<a b=",
            "<a b=\"x",
            "<!--",
            "<!",
            "<?",
            "<![CDATA[",
            "< a>",
            "a < b",
            "<<<<",
            "<a <b>",
            "<é",
            "<a é=\"→",
            "</",
            "<a/",
            "<script>",
        ] {
            for k in [ContentKind::Xml, ContentKind::Html] {
                assert_valid(t, &for_kind(k).unwrap().spans(t));
            }
        }
    }

    #[test]
    fn markup_multibyte() {
        let t = "<título é=\"ñ→\">ü</título>";
        let s = for_kind(ContentKind::Xml).unwrap().spans(t);
        assert_valid(t, &s);
        let v = kinds(for_kind(ContentKind::Xml).unwrap(), t);
        assert!(has(&v, "<título", TokenKind::Tag));
        assert!(has(&v, "\"ñ→\"", TokenKind::AttributeValue));
    }

    #[test]
    fn for_kind_mapping() {
        assert!(for_kind(ContentKind::Json).is_some());
        assert!(for_kind(ContentKind::Xml).is_some());
        assert!(for_kind(ContentKind::Html).is_some());
        assert!(for_kind(ContentKind::Text).is_none());
        assert!(for_kind(ContentKind::Binary).is_none());
        assert!(
            for_name("json").is_some() && for_name("xml").is_some() && for_name("html").is_some()
        );
        assert!(for_name("rust").is_none());
    }

    #[test]
    fn theme_names_exist_for_every_coloured_kind() {
        assert_eq!(TokenKind::Plain.theme_name(), None);
        assert_eq!(TokenKind::Property.theme_name(), Some("property"));
        assert_eq!(TokenKind::Doctype.theme_name(), Some("tag.doctype"));
    }

    #[test]
    fn json_every_kind_is_covered() {
        let v = json(r#"{"k": ["s", 1, true, null]}"#);
        for k in [
            TokenKind::Property,
            TokenKind::String,
            TokenKind::Number,
            TokenKind::Boolean,
            TokenKind::Null,
            TokenKind::Punctuation,
        ] {
            assert!(v.iter().any(|(_, kind)| *kind == k), "{k:?}");
        }
    }

    #[test]
    fn finish_drops_bad_spans() {
        let t = "aé";
        let s = finish(
            t,
            vec![
                (0..1, TokenKind::Tag),
                (0..1, TokenKind::Tag),
                (2..2, TokenKind::Tag),
                (1..2, TokenKind::Tag),
                (1..9, TokenKind::Tag),
                (1..3, TokenKind::Tag),
            ],
        );
        assert_eq!(s, vec![(0..1, TokenKind::Tag), (1..3, TokenKind::Tag)]);
    }
}
