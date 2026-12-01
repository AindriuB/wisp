//! The resolved-URL line: exactly what Send will use, split into pieces so a
//! secret is never shown or copied unless the user chose the reveal path.

use std::borrow::Cow;
use std::fmt;
use std::time::Duration;

use wisp_core::request::Request;
use wisp_core::resolve::{
    DynamicSource as _, Placeholder, Problem, Scope, VarListing, VarLookup, list_vars, lookup_var,
    resolve_with,
};
use wisp_core::template;

use crate::url_sync::display_url;

/// What a secret part shows in the preview and the token card.
pub(crate) const MASK: &str = "••••";
/// The note the line shows while secrets are revealed.
pub(crate) const REVEAL_NOTE: &str = "Secrets shown — Copy includes them";
/// How long a reveal lasts before the line re-masks on its own.
pub(crate) const REVEAL_TIMEOUT: Duration = Duration::from_secs(30);

/// A secret's name and value. Debug never prints the value.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SecretText {
    pub name: String,
    value: String,
}

impl SecretText {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }

    /// The real value. Only the reveal path may show or copy it.
    pub fn reveal(&self) -> &str {
        &self.value
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretText")
            .field("name", &self.name)
            .field("value", &format_args!("<redacted>"))
            .finish()
    }
}

/// One run of the resolved URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    /// Literal text the user typed.
    Text(String),
    /// Text a variable filled in.
    Filled { name: String, text: String },
    /// A `{{$uuid}}`-style value, shown as its placeholder.
    Dynamic(String),
    /// Text that holds a secret.
    Secret(SecretText),
    /// A `{{name}}` with no value.
    Missing(String),
}

/// The resolved URL as pieces. `sendable` is false when resolving failed, so the
/// line shows the draft's text with the missing tokens in place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Preview {
    pub pieces: Vec<Piece>,
    pub sendable: bool,
}

fn token(name: &str) -> String {
    format!("{{{{{name}}}}}")
}

impl Preview {
    fn join(&self, f: impl Fn(&Piece) -> Cow<'_, str>) -> String {
        self.pieces.iter().map(f).collect()
    }

    fn plain(piece: &Piece) -> Option<Cow<'_, str>> {
        match piece {
            Piece::Text(t) | Piece::Filled { text: t, .. } | Piece::Dynamic(t) => {
                Some(Cow::Borrowed(t))
            }
            Piece::Missing(n) => Some(Cow::Owned(token(n))),
            Piece::Secret(_) => None,
        }
    }

    /// The line as shown: each secret part is `••••`.
    #[cfg(test)]
    pub fn displayed(&self) -> String {
        self.join(|p| Self::plain(p).unwrap_or(Cow::Borrowed(MASK)))
    }

    /// What the copy button writes: each secret part is `{{name}}`.
    pub fn masked_copy(&self) -> String {
        self.join(|p| match p {
            Piece::Secret(s) => Cow::Owned(token(&s.name)),
            p => Self::plain(p).unwrap_or_default(),
        })
    }

    /// The real URL, secrets included. Only the reveal path may use it.
    pub fn unmasked(&self) -> String {
        self.join(|p| match p {
            Piece::Secret(s) => Cow::Borrowed(s.reveal()),
            p => Self::plain(p).unwrap_or_default(),
        })
    }

    pub fn has_secret(&self) -> bool {
        self.pieces.iter().any(|p| matches!(p, Piece::Secret(_)))
    }
}

/// The preview and the resolve problems, from one `resolve_with` call.
pub(crate) struct Resolved {
    pub preview: Preview,
    pub problems: Vec<Problem>,
    pub listing: VarListing,
}

/// Resolve `draft` once with `Placeholder` dynamics (the same call the problem lines use)
/// and split the URL into pieces.
pub(crate) fn resolve(draft: &Request, scope: &Scope) -> Resolved {
    let listing = list_vars(draft, scope);
    let text = display_url(&draft.url, &draft.params);
    let secrets = secret_forms(&listing, scope);
    let (preview, problems) = match resolve_with(draft, scope, &mut Placeholder) {
        Ok(prepared) => {
            let composed = mask(compose(&text, draft, scope), &secrets);
            let pieces = if (Preview {
                pieces: composed.clone(),
                sendable: true,
            })
            .unmasked()
                == prepared.url
            {
                composed
            } else {
                scan(&prepared.url, &listing, &secrets)
            };
            (
                Preview {
                    pieces,
                    sendable: true,
                },
                Vec::new(),
            )
        }
        Err(e) => (
            Preview {
                pieces: mask(compose(&text, draft, scope), &secrets),
                sendable: false,
            },
            e.problems,
        ),
    };
    Resolved {
        preview,
        problems,
        listing,
    }
}

fn push_text(out: &mut Vec<Piece>, s: &str) {
    if !s.is_empty() {
        out.push(Piece::Text(s.to_string()));
    }
}

/// One `lookup_var` per `{{name}}` in the URL text.
fn compose(text: &str, draft: &Request, scope: &Scope) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut rest = 0;
    for r in template::var_refs(text) {
        push_text(&mut out, &text[rest..r.range.start]);
        if !r.terminated {
            rest = r.range.start;
            break;
        }
        rest = r.range.end;
        let name = r.name.trim().to_string();
        out.push(match lookup_var(draft, scope, &name) {
            VarLookup::Found {
                value,
                secret: true,
                ..
            } => Piece::Secret(SecretText::new(name, value)),
            VarLookup::Found { value, .. } => Piece::Filled { name, text: value },
            VarLookup::Dynamic => Piece::Dynamic(
                Placeholder
                    .generate(name.trim_start_matches('$'))
                    .unwrap_or_default(),
            ),
            VarLookup::Unresolved | VarLookup::Error(_) => Piece::Missing(name),
        });
    }
    push_text(&mut out, &text[rest..]);
    out
}

/// RFC 3986 unreserved characters stay; everything else is percent-encoded, as Send does.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Every form a secret can take in the sent URL, longest first: raw, percent-encoded,
/// form-encoded, and each path segment of a value that holds a `/`.
fn secret_forms(listing: &VarListing, scope: &Scope) -> Vec<SecretText> {
    let mut values: Vec<(String, String)> = Vec::new();
    if let Some(env) = scope.environment {
        values.extend(
            env.secrets
                .iter()
                .map(|v| (v.name.clone(), v.value.clone())),
        );
    }
    for row in &listing.rows {
        if let Some(w) = &row.winner
            && w.secret
            && let Some(sent) = &w.sent
        {
            values.push((row.name.clone(), sent.clone()));
        }
    }
    let mut out: Vec<SecretText> = Vec::new();
    for (name, value) in values {
        let mut forms = vec![
            value.clone(),
            encode(&value),
            encode(&value).replace("%20", "+"),
        ];
        if value.contains('/') {
            forms.extend(
                value
                    .split('/')
                    .filter(|s| s.chars().count() >= 3)
                    .flat_map(|s| [s.to_string(), encode(s)]),
            );
        }
        for f in forms {
            if !f.is_empty() && !out.iter().any(|s| s.reveal() == f) {
                out.push(SecretText::new(name.clone(), f));
            }
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.reveal().len()));
    out
}

/// Split every non-secret piece at each occurrence of `needles`, longest first.
fn split(pieces: Vec<Piece>, needles: &[(&str, Piece)]) -> Vec<Piece> {
    let mut pieces = pieces;
    for (needle, marked) in needles {
        if needle.is_empty() {
            continue;
        }
        let mut next = Vec::with_capacity(pieces.len());
        for p in pieces {
            let (text, filled_name) = match &p {
                Piece::Text(t) => (t.as_str(), None),
                Piece::Filled { name, text } => (text.as_str(), Some(name.as_str())),
                Piece::Dynamic(t) if matches!(marked, Piece::Secret(_)) => (t.as_str(), None),
                _ => {
                    next.push(p);
                    continue;
                }
            };
            if !text.contains(needle) {
                next.push(p);
                continue;
            }
            let rebuild = |s: &str| match (&p, filled_name) {
                (Piece::Filled { .. }, Some(n)) => Piece::Filled {
                    name: n.to_string(),
                    text: s.to_string(),
                },
                (Piece::Dynamic(_), _) => Piece::Dynamic(s.to_string()),
                _ => Piece::Text(s.to_string()),
            };
            let mut parts = text.split(needle).peekable();
            while let Some(part) = parts.next() {
                if !part.is_empty() {
                    next.push(rebuild(part));
                }
                if parts.peek().is_some() {
                    next.push(marked.clone());
                }
            }
        }
        pieces = next;
    }
    pieces
}

/// Mark every secret form that still sits in a non-secret piece.
fn mask(pieces: Vec<Piece>, secrets: &[SecretText]) -> Vec<Piece> {
    let needles: Vec<(&str, Piece)> = secrets
        .iter()
        .map(|s| (s.reveal(), Piece::Secret(s.clone())))
        .collect();
    split(pieces, &needles)
}

/// Split the prepared URL by the values `list_vars` reports, secrets first. Used when the
/// composed pieces do not add up to the URL (path parameters, encoded query values, auth).
fn scan(url: &str, listing: &VarListing, secrets: &[SecretText]) -> Vec<Piece> {
    let pieces = mask(vec![Piece::Text(url.to_string())], secrets);
    let mut filled: Vec<(String, String)> = Vec::new();
    for row in &listing.rows {
        if let Some(w) = &row.winner
            && !w.secret
            && let Some(sent) = &w.sent
            && !sent.is_empty()
        {
            filled.push((sent.clone(), row.name.clone()));
            let enc = encode(sent);
            if enc != *sent {
                filled.push((enc, row.name.clone()));
            }
        }
    }
    filled.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
    let uuid = Placeholder.generate("uuid").unwrap_or_default();
    let mut needles: Vec<(&str, Piece)> = filled
        .iter()
        .map(|(v, n)| {
            (
                v.as_str(),
                Piece::Filled {
                    name: n.clone(),
                    text: v.clone(),
                },
            )
        })
        .collect();
    needles.push((uuid.as_str(), Piece::Dynamic(uuid.clone())));
    split(pieces, &needles)
}

/// What a press of "Copy with secrets" does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RevealStep {
    /// The line now shows the secrets; re-mask when generation `0` expires.
    Shown(u64),
    /// Copy the real URL; the line is masked again.
    Copy,
}

/// The reveal state of the line. Each change bumps the generation, so a stale timer
/// cannot re-mask a later reveal.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Reveal {
    shown: bool,
    generation: u64,
}

impl Reveal {
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// The first press reveals; the second copies and re-masks.
    pub fn press(&mut self) -> RevealStep {
        self.generation += 1;
        self.shown = !self.shown;
        if self.shown {
            RevealStep::Shown(self.generation)
        } else {
            RevealStep::Copy
        }
    }

    /// Re-mask without copying (Escape, blur, an edit). True if it was shown.
    pub fn hide(&mut self) -> bool {
        let was = self.shown;
        if was {
            self.shown = false;
            self.generation += 1;
        }
        was
    }

    /// The timer for `generation` ran out. True if that re-masked the line.
    pub fn expire(&mut self, generation: u64) -> bool {
        generation == self.generation && self.hide()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wisp_core::request::{CollectionDefaults, Environment, FolderDefaults, Var};

    fn var(n: &str, v: &str) -> Var {
        Var {
            name: n.into(),
            value: v.into(),
        }
    }

    const SECRET: &str = "s3cr/et value";

    #[test]
    fn debug_redacts_secret_text() {
        let s = SecretText::new("tok", SECRET);
        for text in [format!("{s:?}"), format!("{s:#?}")] {
            assert!(!text.contains("s3cr"), "{text}");
            assert!(text.contains("tok"), "{text}");
            assert!(text.contains("<redacted>"), "{text}");
        }
        let p = Piece::Secret(s);
        for text in [format!("{p:?}"), format!("{p:#?}")] {
            assert!(!text.contains("s3cr"), "{text}");
        }
    }

    #[test]
    fn secret_in_a_path_param_and_query_is_masked_by_scan() {
        let col = CollectionDefaults::default();
        let env = Environment {
            name: "dev".into(),
            vars: vec![],
            secrets: vec![var("tok", SECRET)],
        };
        let scope = Scope {
            collection: &col,
            folders: vec![],
            environment: Some(&env),
        };
        let mut req = Request {
            url: "https://h.test/{id}".into(),
            ..Request::default()
        };
        req.path.push(var("id", "{{tok}}"));
        req.params.push(wisp_core::request::KeyValue {
            name: "k".into(),
            value: "{{tok}}".into(),
            enabled: true,
        });
        let r = resolve(&req, &scope);
        assert!(r.preview.sendable);
        let shown = r.preview.displayed();
        assert!(!shown.contains("s3cr"), "{shown}");
        assert!(!shown.contains("et%20value"), "{shown}");
        assert!(!r.preview.masked_copy().contains("s3cr"));
        assert!(!format!("{:?}", r.preview).contains("s3cr"));
    }

    #[test]
    fn missing_and_dynamic_tokens_show_in_place() {
        let col = CollectionDefaults::default();
        let scope = Scope {
            collection: &col,
            folders: vec![],
            environment: None,
        };
        let req = Request {
            url: "https://h.test/{{$uuid}}/{{gone}}".into(),
            ..Request::default()
        };
        let r = resolve(&req, &scope);
        assert!(!r.preview.sendable);
        assert!(!r.problems.is_empty());
        assert_eq!(
            r.preview.displayed(),
            "https://h.test/00000000-0000-4000-8000-000000000000/{{gone}}"
        );
        assert!(r.preview.pieces.contains(&Piece::Missing("gone".into())));
    }

    #[test]
    fn filled_parts_are_marked_with_their_name() {
        let mut col = CollectionDefaults::default();
        col.vars.push(var("host", "api.test"));
        let mut folder = FolderDefaults::default();
        folder.vars.push(var("v", "2"));
        let scope = Scope {
            collection: &col,
            folders: vec![&folder],
            environment: None,
        };
        let req = Request {
            url: "https://{{host}}/v{{v}}".into(),
            ..Request::default()
        };
        let r = resolve(&req, &scope);
        assert_eq!(
            r.preview.pieces,
            vec![
                Piece::Text("https://".into()),
                Piece::Filled {
                    name: "host".into(),
                    text: "api.test".into()
                },
                Piece::Text("/v".into()),
                Piece::Filled {
                    name: "v".into(),
                    text: "2".into()
                },
            ]
        );
    }

    #[test]
    fn reveal_needs_a_second_press_and_stale_timers_do_nothing() {
        let mut r = Reveal::default();
        let RevealStep::Shown(g1) = r.press() else {
            panic!("first press reveals")
        };
        assert!(r.is_shown());
        assert_eq!(r.press(), RevealStep::Copy);
        assert!(!r.is_shown());
        let RevealStep::Shown(g2) = r.press() else {
            panic!()
        };
        assert!(!r.expire(g1), "an old timer must not re-mask a new reveal");
        assert!(r.is_shown());
        assert!(r.expire(g2));
        assert!(!r.is_shown());
        assert!(!r.hide());
    }
}
