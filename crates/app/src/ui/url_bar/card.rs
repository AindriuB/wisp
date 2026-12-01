//! The token card: what a `{{name}}` in the URL is, where its value comes from and what it overrides.

use gpui::{
    Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, div,
};
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _};
use wisp_core::resolve::{VarRow, VarSource};

use super::UrlBar;
use super::preview::MASK;
use crate::ui::style::{self, ButtonSize, ChipToken, RADIUS_2, SPACE_1, SPACE_2, SPACE_3};

/// The longest value the card shows before it cuts with `…`.
const VALUE_MAX: usize = 200;
/// The card's width.
const CARD_WIDTH: gpui::Pixels = gpui::px(320.);

/// The lock icon task 200 embedded.
pub(crate) const LOCK_ICON: &str = "icons/lock.svg";

/// The card's value line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CardValue {
    Plain(String),
    /// Masked; `store` is where the secret lives (Keychain or file).
    Secret {
        store: &'static str,
    },
    /// A per-send value such as `{{$uuid}}`.
    Dynamic,
    /// No layer sets the name.
    Missing,
}

/// A lower-precedence layer the winner overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shadow {
    pub scope: String,
    pub chip: ChipToken,
    /// `None` when the value is a secret (shown masked).
    pub value: Option<String>,
}

/// Everything one token card shows. Holds no secret value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CardModel {
    pub name: String,
    pub value: CardValue,
    pub source: Option<(String, ChipToken)>,
    pub shadowed: Vec<Shadow>,
}

fn cut(value: &str) -> String {
    if value.chars().count() > VALUE_MAX {
        let head: String = value.chars().take(VALUE_MAX).collect();
        format!("{head}…")
    } else {
        value.to_string()
    }
}

/// The label and chip colour of a variable's scope.
pub(crate) fn source_label(
    source: &VarSource,
    folders: &[String],
    env: Option<&str>,
) -> (String, ChipToken) {
    match source {
        VarSource::Request => ("request".into(), ChipToken::Request),
        VarSource::Folder(i) => (
            folders.get(*i).cloned().unwrap_or_else(|| "folder".into()),
            ChipToken::Folder,
        ),
        VarSource::Environment => (env.unwrap_or("environment").into(), ChipToken::Environment),
        VarSource::Secret => (env.unwrap_or("environment").into(), ChipToken::Secret),
        VarSource::Collection => ("collection".into(), ChipToken::Collection),
    }
}

impl CardModel {
    /// The card for `name`. `row` is its `list_vars` row (`None` for dynamics and names
    /// no layer sets); `store` names where the environment's secrets live.
    pub fn build(
        name: &str,
        row: Option<&VarRow>,
        folders: &[String],
        env: Option<&str>,
        store: &'static str,
    ) -> Self {
        let dynamic = matches!(name.strip_prefix('$'), Some("uuid" | "timestamp"));
        let winner = row.and_then(|r| r.winner.as_ref());
        let value = match winner {
            _ if dynamic => CardValue::Dynamic,
            None => CardValue::Missing,
            Some(w) if w.secret => CardValue::Secret { store },
            Some(w) => CardValue::Plain(cut(w.sent.as_deref().unwrap_or(&w.raw))),
        };
        let source = winner.map(|w| source_label(&w.source, folders, env));
        let shadowed = row
            .map(|r| {
                r.shadowed
                    .iter()
                    .map(|e| {
                        let (scope, chip) = source_label(&e.source, folders, env);
                        Shadow {
                            scope,
                            chip,
                            value: (!e.secret).then(|| cut(&e.raw)),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            name: name.to_string(),
            value,
            source,
            shadowed,
        }
    }

    /// The winner is the request's own variable, so "Edit value" edits in place.
    pub fn is_request_scope(&self) -> bool {
        matches!(self.source, Some((_, ChipToken::Request)))
    }

    pub fn is_missing(&self) -> bool {
        self.value == CardValue::Missing
    }

    pub fn value_text(&self) -> String {
        match &self.value {
            CardValue::Plain(v) => v.clone(),
            CardValue::Secret { store } => format!("{MASK} (secret, {store})"),
            CardValue::Dynamic => "generated per send".into(),
            CardValue::Missing => format!("No value for {{{{{}}}}}", self.name),
        }
    }

    pub fn shadow_text(s: &Shadow) -> (String, String) {
        (
            format!("also set in {} (overridden)", s.scope),
            s.value.clone().unwrap_or_else(|| MASK.to_string()),
        )
    }

    /// The labels of the card's buttons, in order.
    pub fn actions(&self) -> Vec<&'static str> {
        match self.value {
            CardValue::Missing => vec!["Set value"],
            CardValue::Dynamic => vec![],
            _ => vec!["Edit value", "Open in Variables"],
        }
    }

    /// Every string the card shows, joined; for tests.
    #[cfg(test)]
    pub fn text(&self) -> String {
        let mut out = vec![self.name.clone(), self.value_text()];
        if let Some((s, _)) = &self.source {
            out.push(s.clone());
        }
        for s in &self.shadowed {
            let (a, b) = Self::shadow_text(s);
            out.push(a);
            out.push(b);
        }
        out.extend(self.actions().into_iter().map(String::from));
        out.join("\n")
    }
}

/// The card element. `editor` is the in-place value editor while one is open; `first`
/// is the focus handle of the first button, so keyboard activation can land on it.
pub(super) fn render(
    model: &CardModel,
    editor: Option<&Entity<InputState>>,
    first: &FocusHandle,
    cx: &mut Context<UrlBar>,
) -> impl IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let danger = theme.danger;
    let mut value = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(SPACE_1)
        .text_sm();
    if matches!(model.value, CardValue::Secret { .. }) {
        value = value.child(Icon::empty().path(LOCK_ICON).text_color(muted));
    }
    value = value.child(
        div()
            .when_missing(model.is_missing(), danger)
            .child(model.value_text()),
    );
    let mut card = div()
        .id("token-card")
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_card(cx)))
        .w(CARD_WIDTH)
        .flex()
        .flex_col()
        .gap(SPACE_2)
        .p(SPACE_3)
        .rounded(RADIUS_2)
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .shadow_md()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(SPACE_2)
                .child(div().text_sm().child(format!("{{{{{}}}}}", model.name)))
                .children(model.source.as_ref().map(|(label, chip)| {
                    div()
                        .px(SPACE_1)
                        .rounded(RADIUS_2)
                        .border_1()
                        .border_color(style::chip_color(*chip, cx))
                        .text_xs()
                        .text_color(style::chip_color(*chip, cx))
                        .child(label.clone())
                })),
        )
        .child(value);
    for s in &model.shadowed {
        let (line, shown) = CardModel::shadow_text(s);
        card = card.child(
            div()
                .flex()
                .flex_row()
                .gap(SPACE_1)
                .text_xs()
                .text_color(muted)
                .child(line)
                .child(div().line_through().child(shown)),
        );
    }
    if let Some(editor) = editor {
        card = card.child(Input::new(editor).small());
    }
    let mut row = div().flex().flex_row().gap(SPACE_2);
    for (i, label) in model.actions().into_iter().enumerate() {
        let mut b = if i == 0 {
            style::secondary(("card-action", i), label, ButtonSize::Small).track_focus(first)
        } else {
            style::quiet(("card-action", i), label, ButtonSize::Small)
        };
        b = b.on_click(cx.listener(move |this, _, window, cx| {
            this.card_action(label, window, cx);
        }));
        row = row.child(b);
    }
    card.child(row)
}

trait MissingStyle {
    fn when_missing(self, missing: bool, color: gpui::Hsla) -> Self;
}

impl MissingStyle for gpui::Div {
    fn when_missing(self, missing: bool, color: gpui::Hsla) -> Self {
        if missing {
            self.text_color(color)
                .underline()
                .text_decoration_color(color)
                .text_decoration_wavy()
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wisp_core::resolve::VarEntry;

    fn entry(source: VarSource, raw: &str, sent: Option<&str>, secret: bool) -> VarEntry {
        VarEntry {
            source,
            raw: raw.into(),
            sent: sent.map(Into::into),
            secret,
        }
    }

    #[test]
    fn card_shows_source_and_overridden_layers() {
        let row = VarRow {
            name: "host".into(),
            used_at: vec![],
            winner: Some(entry(VarSource::Folder(0), "a.test", Some("a.test"), false)),
            shadowed: vec![
                entry(VarSource::Environment, "b.test", None, false),
                entry(VarSource::Collection, "c.test", None, false),
            ],
        };
        let m = CardModel::build("host", Some(&row), &["users".into()], Some("dev"), "file");
        assert_eq!(m.value, CardValue::Plain("a.test".into()));
        assert_eq!(m.source, Some(("users".into(), ChipToken::Folder)));
        let t = m.text();
        assert!(t.contains("also set in dev (overridden)"), "{t}");
        assert!(t.contains("also set in collection (overridden)"), "{t}");
        assert_eq!(m.actions(), ["Edit value", "Open in Variables"]);
        assert!(!m.is_request_scope());
    }

    #[test]
    fn secret_card_masks_value_and_shadowed_secrets() {
        let row = VarRow {
            name: "tok".into(),
            used_at: vec![],
            winner: Some(entry(
                VarSource::Secret,
                "k3y-SECRET",
                Some("k3y-SECRET"),
                true,
            )),
            shadowed: vec![entry(VarSource::Secret, "old-SECRET", None, true)],
        };
        let m = CardModel::build("tok", Some(&row), &[], Some("prod"), "Keychain");
        let t = m.text();
        assert!(!t.contains("SECRET"), "{t}");
        assert!(t.contains("•••• (secret, Keychain)"), "{t}");
        assert!(!format!("{m:?}").contains("SECRET"));
    }

    #[test]
    fn missing_card_offers_set_value() {
        let m = CardModel::build("gone", None, &[], None, "file");
        assert!(m.is_missing());
        assert!(m.text().contains("No value for {{gone}}"));
        assert_eq!(m.actions(), ["Set value"]);
        let d = CardModel::build("$uuid", None, &[], None, "file");
        assert_eq!(d.value, CardValue::Dynamic);
        assert!(d.actions().is_empty());
    }
}
