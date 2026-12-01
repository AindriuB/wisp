//! Request pane: sub-tab strip over the eight editors.

pub mod assertions;
pub mod auth;
pub mod body;
mod graphql;
pub mod headers;
pub mod notes;
pub mod params;
pub mod path;
pub mod settings;
pub mod vars;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    Window, div,
};
use gpui_component::input::TextareaState;
use gpui_component::tab::{Tab, TabBar};
use wisp_core::request::{KeyValue, Request};

use crate::draft::{DirtySections, dirty_sections};
use crate::tab::{RequestSubTab, RequestTab};
use crate::workspace::Workspace;

use assertions::AssertionsEditor;
use auth::AuthEditor;
use body::BodyEditor;
use headers::HeadersEditor;
use params::ParamsEditor;
use path::PathEditor;
use settings::SettingsEditor;
use vars::VarsEditor;

/// One entry of the strip; `None` is the Notes tab, which has no
/// `RequestSubTab` of its own.
type Entry = (Option<RequestSubTab>, &'static str);

const SUB_TABS: [Entry; 9] = [
    (Some(RequestSubTab::Params), "Params"),
    (Some(RequestSubTab::Path), "Path"),
    (Some(RequestSubTab::Headers), "Headers"),
    (Some(RequestSubTab::Body), "Body"),
    (Some(RequestSubTab::Auth), "Auth"),
    (Some(RequestSubTab::Vars), "Variables"),
    (Some(RequestSubTab::Assertions), "Checks"),
    (Some(RequestSubTab::Settings), "Settings"),
    (None, "Notes"),
];

fn is_dirty(sub: RequestSubTab, d: &DirtySections) -> bool {
    match sub {
        RequestSubTab::Params => d.params,
        RequestSubTab::Path => d.path,
        RequestSubTab::Vars => d.vars,
        RequestSubTab::Headers => d.headers,
        RequestSubTab::Auth => d.auth,
        RequestSubTab::Body => d.body,
        RequestSubTab::Settings => d.settings,
        RequestSubTab::Assertions => d.assertions,
    }
}

/// How many entries a tab holds, for the tabs that show a count.
fn count(sub: Option<RequestSubTab>, r: &Request) -> Option<usize> {
    let enabled = |kv: &[KeyValue]| kv.iter().filter(|k| k.enabled).count();
    match sub? {
        RequestSubTab::Params => Some(enabled(&r.params)),
        RequestSubTab::Headers => Some(enabled(&r.headers)),
        RequestSubTab::Path => Some(r.path.len()),
        RequestSubTab::Vars => Some(r.vars.len()),
        RequestSubTab::Assertions => Some(r.assertions.len()),
        _ => None,
    }
}

/// The text of one tab: name, count when it has entries, dirty marker.
fn tab_label(name: &str, count: Option<usize>, dirty: bool) -> String {
    let count = match count {
        Some(n) if n > 0 => format!(" {n}"),
        _ => String::new(),
    };
    let dot = if dirty { " ●" } else { "" };
    format!("{name}{count}{dot}")
}

/// Sub-tab strip over the eight editors.
pub struct RequestPane {
    tab: Entity<RequestTab>,
    params: Entity<ParamsEditor>,
    path: Entity<PathEditor>,
    vars: Entity<VarsEditor>,
    headers: Entity<HeadersEditor>,
    auth: Entity<AuthEditor>,
    body: Entity<BodyEditor>,
    settings: Entity<SettingsEditor>,
    assertions: Entity<AssertionsEditor>,
    /// Set when Notes is showing; holds the `request_tab` it was chosen over.
    notes_over: Option<RequestSubTab>,
    /// Read-only view of the description for the Notes tab.
    notes: Entity<TextareaState>,
    _sub: Subscription,
}

impl RequestPane {
    pub fn new(
        workspace: Entity<Workspace>,
        tab: Entity<RequestTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (w, t) = (&workspace, &tab);
        Self {
            params: cx.new(|cx| ParamsEditor::new(w.clone(), t.clone(), window, cx)),
            path: cx.new(|cx| PathEditor::new(w.clone(), t.clone(), window, cx)),
            vars: cx.new(|cx| VarsEditor::new(t.clone(), window, cx)),
            headers: cx.new(|cx| HeadersEditor::new(w.clone(), t.clone(), window, cx)),
            auth: cx.new(|cx| AuthEditor::new(w.clone(), t.clone(), window, cx)),
            body: cx.new(|cx| BodyEditor::new(w.clone(), t.clone(), window, cx)),
            settings: cx.new(|cx| SettingsEditor::new(w.clone(), t.clone(), window, cx)),
            assertions: cx.new(|cx| AssertionsEditor::new(w.clone(), t.clone(), window, cx)),
            notes_over: None,
            notes: cx.new(|cx| TextareaState::new(window, cx)),
            _sub: cx.subscribe(&tab, |_, _, _, cx| cx.notify()),
            tab,
        }
    }

    /// The body editor, for commands that act on it (Format body).
    #[allow(dead_code)] // consumed by task 209
    pub fn body_editor(&self) -> &Entity<BodyEditor> {
        &self.body
    }
}

impl Render for RequestPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (active, dirty, draft) = {
            let t = self.tab.read(cx);
            (
                t.request_tab,
                dirty_sections(t.saved.as_ref(), &t.draft),
                t.draft.clone(),
            )
        };
        let notes = self.notes_over == Some(active);
        let selected = if notes {
            SUB_TABS.len() - 1
        } else {
            SUB_TABS
                .iter()
                .position(|(s, _)| *s == Some(active))
                .unwrap_or(0)
        };
        let labels: Vec<Tab> = SUB_TABS
            .iter()
            .map(|(s, name)| {
                let dirty = s.is_some_and(|s| is_dirty(s, &dirty));
                Tab::new().label(tab_label(name, count(*s, &draft), dirty))
            })
            .collect();
        let tab = self.tab.clone();
        let pane = cx.entity().downgrade();
        let strip = TabBar::new("request-sub-tabs")
            .selected_index(selected)
            .on_click(move |ix, _, cx| {
                let Some((sub, _)) = SUB_TABS.get(*ix) else {
                    return;
                };
                let current = tab.read(cx).request_tab;
                let _ = pane.update(cx, |p, cx| {
                    p.notes_over = if sub.is_none() { Some(current) } else { None };
                    cx.notify();
                });
                if let Some(sub) = *sub {
                    tab.update(cx, |t, cx| {
                        t.request_tab = sub;
                        cx.notify();
                    });
                }
            })
            .children(labels);
        let editor = if notes {
            notes::sync(&self.notes, &draft.description, window, cx);
            div().child(notes::render(&self.notes))
        } else {
            match active {
                RequestSubTab::Params => div().child(self.params.clone()),
                RequestSubTab::Path => div().child(self.path.clone()),
                RequestSubTab::Vars => div().child(self.vars.clone()),
                RequestSubTab::Headers => div().child(self.headers.clone()),
                RequestSubTab::Auth => div().child(self.auth.clone()),
                RequestSubTab::Body => div().child(self.body.clone()),
                RequestSubTab::Settings => div().child(self.settings.clone()),
                RequestSubTab::Assertions => div().child(self.assertions.clone()),
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(strip)
            .child(editor.flex_1().min_h_0())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wisp_core::request::Var;

    fn kv(enabled: bool) -> KeyValue {
        KeyValue {
            name: "k".into(),
            value: "v".into(),
            enabled,
        }
    }

    #[test]
    fn tabs_read_in_the_design_order() {
        let names: Vec<_> = SUB_TABS.iter().map(|(_, n)| *n).collect();
        assert_eq!(
            names,
            [
                "Params",
                "Path",
                "Headers",
                "Body",
                "Auth",
                "Variables",
                "Checks",
                "Settings",
                "Notes"
            ]
        );
        assert_eq!(SUB_TABS[8].0, None);
    }

    #[test]
    fn counts_come_from_the_draft() {
        let r = Request {
            params: vec![kv(true), kv(false), kv(true)],
            headers: vec![kv(true)],
            path: vec![Var::default()],
            vars: vec![Var::default(), Var::default()],
            ..Request::default()
        };
        let c = |s| count(Some(s), &r);
        assert_eq!(c(RequestSubTab::Params), Some(2));
        assert_eq!(c(RequestSubTab::Headers), Some(1));
        assert_eq!(c(RequestSubTab::Path), Some(1));
        assert_eq!(c(RequestSubTab::Vars), Some(2));
        assert_eq!(c(RequestSubTab::Assertions), Some(0));
        assert_eq!(c(RequestSubTab::Body), None);
        assert_eq!(count(None, &r), None);
    }

    #[test]
    fn label_has_count_and_keeps_the_dirty_marker() {
        assert_eq!(tab_label("Params", Some(2), false), "Params 2");
        assert_eq!(tab_label("Params", Some(0), false), "Params");
        assert_eq!(tab_label("Body", None, true), "Body ●");
        assert_eq!(tab_label("Headers", Some(3), true), "Headers 3 ●");
    }
}
