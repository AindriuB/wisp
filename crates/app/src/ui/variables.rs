//! The Variables view: every variable and secret the request uses, where each value comes from,
//! and the edits that change them. It fills the main area in place of the request and response.
//!
//! A secret's value is never row text: rows hold the mask. A typed secret lives in a masked input
//! and then in a pending [`Edit`] whose value is a [`SecretValue`] until Save writes it.

pub mod backend;
pub mod model;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext as _, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, px,
};
use gpui_component::IconName;
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use wisp_core::request::{CollectionDefaults, Request};
use wisp_core::resolve::VarSource;
use wisp_storage::vault::SecretValue;

use self::backend::{NEED_BIND, StoreBackend};
use self::model::{
    Edit, Existing, FolderSlot, MASK, Place, RULE_LINE, RowView, RunResult, SECRET_LABEL, Snapshot,
    Store, everything, existing, needs_plain_confirm, place_choices, place_file, place_label,
    plain_confirm, run_edits, split_rows, store_line,
};
use crate::actions::{CancelRequest, ShareKeychainSecrets};
use crate::tab::{RequestTab, TabEvent};
use crate::ui::style::{self, ButtonSize};
use crate::vault::{self, EnvAction};
use crate::workspace::{Workspace, WorkspaceEvent, scope_path_for};

/// The view's title: "Variables — <request name>".
pub fn title(request: &str) -> String {
    if request.is_empty() {
        "Variables".into()
    } else {
        format!("Variables — {request}")
    }
}

/// Build the view's snapshot of `tab` in the workspace. A tab outside the active collection
/// (a scratch tab) gets no collection, folders or environment.
pub fn snapshot(w: &Workspace, tab: Option<&Entity<RequestTab>>, cx: &App) -> Snapshot {
    let request = tab.map_or_else(Request::default, |t| t.read(cx).draft.clone());
    let title = tab.map_or_else(String::new, |t| t.read(cx).title().to_string());
    let coll = w
        .active_collection()
        .filter(|c| tab.is_none_or(|t| c.group.tabs.contains(t)));
    let Some(c) = coll else {
        return Snapshot {
            root: PathBuf::new(),
            title,
            request,
            folders: Vec::new(),
            collection: CollectionDefaults::default(),
            env: None,
            store: Store::Other,
        };
    };
    let root = c.tree.root.clone();
    let rel = tab
        .and_then(|t| {
            let t = t.read(cx);
            scope_path_for(
                &c.tree,
                t.path.as_deref(),
                t.from_history.as_ref(),
                &t.draft.url,
            )
            .0
        })
        .map(|p| p.strip_prefix(&root).unwrap_or(&p).to_path_buf())
        .unwrap_or_default();
    let mut folders: Vec<FolderSlot> = rel
        .parent()
        .into_iter()
        .flat_map(Path::ancestors)
        .filter(|p| !p.as_os_str().is_empty())
        .filter_map(|p| {
            c.tree.folders.get(p).map(|d| FolderSlot {
                name: p
                    .file_name()
                    .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into()),
                dir: root.join(p),
                defaults: d.clone(),
            })
        })
        .collect();
    folders.reverse();
    Snapshot {
        root,
        title,
        request,
        folders,
        collection: c.tree.defaults.clone(),
        env: c.active_env.clone(),
        store: Store::of(c.env_status.as_ref()),
    }
}

/// The open edit panel.
#[derive(Debug, Clone)]
struct EditorState {
    /// `None` while adding a new name: the name input holds it.
    name: Option<String>,
    secret: bool,
    was_secret: bool,
    place: Place,
    more: bool,
    plain_confirmed: bool,
    existing: Existing,
}

pub struct VariablesView {
    workspace: Entity<Workspace>,
    tab: Option<Entity<RequestTab>>,
    focus: FocusHandle,
    prev_focus: Option<FocusHandle>,
    expanded: HashSet<String>,
    show_unused: bool,
    show_everything: bool,
    store_menu: bool,
    editor: Option<EditorState>,
    pending: Vec<Edit>,
    message: Option<String>,
    saving: bool,
    name_input: Entity<InputState>,
    value_input: Entity<InputState>,
    secret_input: Entity<InputState>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for VariablesView {}

impl VariablesView {
    pub fn new(
        workspace: Entity<Workspace>,
        tab: Option<Entity<RequestTab>>,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let prev_focus = window.focused(cx);
        window.focus(&focus, cx);
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Variable name"));
        let value_input = cx.new(|cx| InputState::new(window, cx).placeholder("Value"));
        let secret_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter a new value")
                .masked(true)
        });
        let mut subs = vec![cx.subscribe(&workspace, |_, _, event, cx| {
            if matches!(
                event,
                WorkspaceEvent::SecretsChanged
                    | WorkspaceEvent::EnvironmentChanged
                    | WorkspaceEvent::CollectionChanged
            ) {
                cx.notify();
            }
        })];
        if let Some(t) = &tab {
            subs.push(cx.subscribe(t, |_, _, _: &TabEvent, cx| cx.notify()));
        }
        workspace.update(cx, |w, cx| w.probe_keychain(cx));
        let mut this = Self {
            workspace,
            tab,
            focus,
            prev_focus,
            expanded: HashSet::new(),
            show_unused: false,
            show_everything: false,
            store_menu: false,
            editor: None,
            pending: Vec::new(),
            message: None,
            saving: false,
            name_input,
            value_input,
            secret_input,
            _subs: subs,
        };
        this.select(select, window, cx);
        this
    }

    /// Preselect `name`: expand its row and open its edit panel.
    pub fn select(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(n) = name {
            self.expanded.insert(n.clone());
            let unused = self.rows(cx).1;
            if unused.iter().any(|r| r.name == n) {
                self.show_unused = true;
            }
            self.open_editor(Some(n), window, cx);
        }
        cx.notify();
    }

    pub fn snapshot(&self, cx: &App) -> Snapshot {
        snapshot(self.workspace.read(cx), self.tab.as_ref(), cx)
    }

    /// The rows as shown, pending edits marked: (used and missing, set but unused).
    pub fn rows(&self, cx: &App) -> (Vec<RowView>, Vec<RowView>) {
        let s = self.snapshot(cx);
        let (mut used, mut unused) = split_rows(&s.listing(), &s.labels());
        for r in used.iter_mut().chain(unused.iter_mut()) {
            self.mark(r);
        }
        (used, unused)
    }

    /// "Show everything in <env>" rows, pending edits marked.
    pub fn everything_rows(&self, cx: &App) -> Vec<RowView> {
        let s = self.snapshot(cx);
        let mut rows = s
            .env
            .as_ref()
            .map_or_else(Vec::new, |e| everything(e, &s.labels()));
        for r in &mut rows {
            self.mark(r);
        }
        rows
    }

    fn mark(&self, r: &mut RowView) {
        if let Some(e) = self.pending.iter().find(|e| e.name == r.name) {
            r.unsaved = true;
            r.missing = false;
            r.secret = e.secret;
            r.value = if e.delete {
                "(removed)".into()
            } else if e.secret {
                MASK.into()
            } else {
                e.value.expose().to_string()
            };
        }
    }

    #[cfg(test)]
    pub fn pending(&self) -> &[Edit] {
        &self.pending
    }

    #[cfg(test)]
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(h) = self.prev_focus.take() {
            window.focus(&h, cx);
        }
        cx.emit(DismissEvent);
    }

    fn env_action(&mut self, action: EnvAction, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |w, cx| w.request_env_action(action, cx));
    }

    fn clear_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for i in [&self.name_input, &self.value_input, &self.secret_input] {
            i.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    /// Open the edit panel for `name`, or for a new name when `None`.
    pub fn open_editor(
        &mut self,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_inputs(window, cx);
        let s = self.snapshot(cx);
        let ex = name
            .as_deref()
            .map_or_else(Existing::default, |n| existing(s.env.as_ref(), n));
        let listing = s.listing();
        let winner = name
            .as_deref()
            .and_then(|n| listing.rows.iter().find(|r| r.name == n))
            .and_then(|r| r.winner.clone());
        let pend = name
            .as_deref()
            .and_then(|n| self.pending.iter().find(|e| e.name == n))
            .cloned();
        let has_env = s.env.is_some();
        let (secret, place, plain) = match (&pend, &winner) {
            (Some(e), _) => (
                e.secret,
                e.place,
                (!e.secret).then(|| e.value.expose().to_string()),
            ),
            (None, Some(w)) => {
                let place = match w.source {
                    VarSource::Request => Place::Request,
                    VarSource::Folder(i) => Place::Folder(i),
                    VarSource::Collection => Place::Collection,
                    VarSource::Environment | VarSource::Secret => Place::Environment,
                };
                (w.secret, place, (!w.secret).then(|| w.raw.clone()))
            }
            (None, None) if ex.env_secret => (true, Place::Environment, None),
            (None, None) => (
                false,
                if has_env {
                    Place::Environment
                } else {
                    Place::Request
                },
                None,
            ),
        };
        if let Some(v) = plain {
            self.value_input
                .update(cx, |i, cx| i.set_value(v, window, cx));
        }
        if let Some(e) = pend.as_ref().filter(|e| e.secret) {
            let v = e.value.expose().to_string();
            self.secret_input
                .update(cx, |i, cx| i.set_value(v, window, cx));
        }
        let was_secret = winner.as_ref().is_some_and(|w| w.secret) || ex.env_secret;
        self.editor = Some(EditorState {
            more: matches!(place, Place::Folder(_) | Place::Collection),
            name,
            secret,
            was_secret,
            place,
            plain_confirmed: false,
            existing: ex,
        });
        self.message = None;
        cx.notify();
    }

    /// Check or uncheck Secret. The typed value moves between the plain and masked inputs.
    pub fn set_secret(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        if ed.secret == on {
            return;
        }
        ed.secret = on;
        ed.plain_confirmed = false;
        if on {
            ed.place = Place::Environment;
            ed.more = false;
        }
        let (from, to) = if on {
            (&self.value_input, &self.secret_input)
        } else {
            (&self.secret_input, &self.value_input)
        };
        let v = from.read(cx).value().to_string();
        from.update(cx, |i, cx| i.set_value("", window, cx));
        to.update(cx, |i, cx| i.set_value(v, window, cx));
        cx.notify();
    }

    pub fn set_place(&mut self, place: Place, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.as_mut()
            && !ed.secret
        {
            ed.place = place;
        }
        cx.notify();
    }

    fn editor_name(&self, ed: &EditorState, cx: &App) -> String {
        ed.name
            .clone()
            .unwrap_or_else(|| self.name_input.read(cx).value().to_string())
    }

    /// Turn the edit panel into a pending edit (or a pending removal).
    pub fn apply_editor(&mut self, delete: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.clone() else {
            return;
        };
        let has_env = self.snapshot(cx).env.is_some();
        if !delete && needs_plain_confirm(ed.was_secret, ed.secret, ed.plain_confirmed) {
            self.message = Some("Confirm writing the value in plain text first".into());
            cx.notify();
            return;
        }
        let value = if ed.secret {
            SecretValue::new(self.secret_input.read(cx).value().to_string())
        } else {
            SecretValue::new(self.value_input.read(cx).value().to_string())
        };
        let edit = Edit {
            name: self.editor_name(&ed, cx),
            value,
            secret: if delete {
                ed.existing.env_secret
            } else {
                ed.secret
            },
            place: if delete { Place::Environment } else { ed.place },
            delete,
        }
        .normalised();
        if let Err(e) = edit.validate(has_env) {
            self.message = Some(e.into());
            cx.notify();
            return;
        }
        self.pending.retain(|e| e.name != edit.name);
        self.pending.push(edit);
        self.editor = None;
        self.message = None;
        self.clear_inputs(window, cx);
        cx.notify();
    }

    pub fn discard(&mut self, cx: &mut Context<Self>) {
        self.pending.clear();
        self.message = None;
        cx.notify();
    }

    /// Write every pending edit through the existing storage and vault calls, off the UI thread.
    /// Stops at the first failure and keeps it and every later edit pending.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_empty() || self.saving {
            return;
        }
        let s = self.snapshot(cx);
        let (data, stores) = self.workspace.read(cx).vault_handle();
        let edits = self.pending.clone();
        let env = s.env.clone();
        let root = s.root.clone();
        let mut b = StoreBackend {
            root: s.root.clone(),
            env: s.env.clone(),
            store: s.store,
            data,
            stores,
            folders: s
                .folders
                .iter()
                .map(|f| (f.dir.clone(), f.defaults.clone()))
                .collect(),
            collection: s.collection.clone(),
            request_vars: Vec::new(),
        };
        self.saving = true;
        self.message = Some("Saving…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (result, request_vars) = cx
                .background_executor()
                .spawn(async move {
                    let r = run_edits(&edits, env.as_ref(), &mut b);
                    (r, b.request_vars)
                })
                .await;
            this.update(cx, |v, cx| v.finish_save(root, result, request_vars, cx))
                .ok();
        })
        .detach();
    }

    fn finish_save(
        &mut self,
        root: PathBuf,
        result: RunResult,
        request_vars: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        if !request_vars.is_empty()
            && let Some(tab) = &self.tab
        {
            tab.update(cx, |t, cx| {
                t.edit(
                    |d| {
                        for (n, v) in &request_vars {
                            model::set_var(&mut d.vars, n, v);
                        }
                    },
                    cx,
                )
            });
        }
        let touched_env = self.pending[..result.saved]
            .iter()
            .any(|e| e.secret || e.delete || e.place == Place::Environment);
        let touched_tree = self.pending[..result.saved]
            .iter()
            .any(|e| matches!(e.place, Place::Folder(_) | Place::Collection) && !e.secret);
        self.pending.drain(..result.saved);
        self.message = Some(match &result.error {
            None if request_vars.is_empty() => "Saved".into(),
            None => "Saved; request variables are in the tab: save the request to keep them".into(),
            Some((name, e)) => format!("{name} was not saved: {e}"),
        });
        if !root.as_os_str().is_empty() {
            self.workspace.update(cx, |w, cx| {
                if touched_tree {
                    w.reload_tree_of(&root, cx);
                }
                if touched_env {
                    w.reload_environment(&root, cx);
                }
            });
        }
        cx.notify();
    }
}

// ---- render ----

fn chip(text: String, color: Hsla) -> gpui::Div {
    div()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(color)
        .text_color(color)
        .text_xs()
        .child(text)
}

impl VariablesView {
    fn render_row(
        &self,
        id: &'static str,
        ix: usize,
        r: &RowView,
        expandable: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let open = self.expanded.contains(&r.name);
        let name = r.name.clone();
        let mut line = h_flex()
            .id((id, ix))
            .gap_2()
            .px_2()
            .py_1()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border);
        if expandable {
            let n = name.clone();
            line = line.child(
                style::quiet(
                    (SharedString::from(format!("{id}-x")), ix),
                    if open { "▾" } else { "▸" },
                    ButtonSize::Small,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.expanded.remove(&n) {
                        this.expanded.insert(n.clone());
                    }
                    cx.notify();
                })),
            );
        }
        let mut name_el = div().w(px(180.)).truncate().child(r.name.clone());
        if r.missing {
            name_el = name_el.text_color(danger);
        }
        line = line.child(name_el);
        line = line.child(div().flex_1().truncate().child(if r.missing {
            "missing".to_string()
        } else {
            r.value.clone()
        }));
        if !r.missing {
            line = line.child(chip(r.chip.clone(), style::chip_color(r.token, cx)));
        }
        if r.secret {
            line = line.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("🔒 {}", r.store.unwrap_or("secret"))),
            );
        }
        if r.unsaved {
            line = line.child(
                div()
                    .text_xs()
                    .text_color(style::unsaved_dot_color(cx))
                    .child("unsaved"),
            );
        }
        let n = name.clone();
        let label = if r.missing { "Set" } else { "Edit" };
        line =
            line.child(
                style::secondary(
                    (SharedString::from(format!("{id}-edit")), ix),
                    label,
                    ButtonSize::Small,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_editor(Some(n.clone()), window, cx)
                })),
            );
        if r.missing {
            line = line.bg(danger.opacity(0.08));
        }
        let mut block = v_flex().child(line);
        if expandable && open {
            let mut detail = v_flex().pl(px(36.)).py_1().gap_1().text_sm();
            for l in &r.layers {
                detail = detail.child(
                    h_flex()
                        .gap_2()
                        .child(chip(l.chip.clone(), style::chip_color(l.token, cx)))
                        .child(div().line_through().text_color(muted).child(l.text.clone())),
                );
            }
            if r.layers.is_empty() {
                detail = detail.child(div().text_color(muted).child("Set in no other place"));
            }
            detail = detail.child(div().text_color(muted).child(if r.used_at.is_empty() {
                "Not used by this request".to_string()
            } else {
                format!("Used in: {}", r.used_at.join(", "))
            }));
            block = block.child(detail);
        }
        block.into_any_element()
    }

    fn render_editor(&self, ed: &EditorState, s: &Snapshot, cx: &mut Context<Self>) -> gpui::Div {
        let muted = cx.theme().muted_foreground;
        let env = s
            .env
            .as_ref()
            .map_or("the environment", |e| e.name.as_str());
        let folder_names: Vec<String> = s.folders.iter().map(|f| f.name.clone()).collect();
        let mut p = v_flex()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary);
        p = p.child(match &ed.name {
            Some(n) => div().text_lg().child(n.clone()).into_any_element(),
            None => div()
                .w(px(240.))
                .child(Input::new(&self.name_input))
                .into_any_element(),
        });
        p = p.child(if ed.secret {
            Input::new(&self.secret_input)
        } else {
            Input::new(&self.value_input)
        });
        let view = cx.entity();
        p = p.child(
            Checkbox::new("var-secret")
                .label(SECRET_LABEL)
                .checked(ed.secret)
                .on_click(move |checked, window, cx| {
                    let on = *checked;
                    view.update(cx, |this, cx| this.set_secret(on, window, cx));
                }),
        );
        let choices = place_choices(ed.secret, s.folders.len());
        let place_btn = |place: Place, ix: usize, cx: &mut Context<Self>| {
            let label = place_label(place, env, &folder_names);
            let b = if ed.place == place {
                style::primary(("var-place", ix), label, ButtonSize::Small)
            } else {
                style::secondary(("var-place", ix), label, ButtonSize::Small)
            };
            b.on_click(cx.listener(move |this, _, _, cx| this.set_place(place, cx)))
        };
        let mut row = h_flex().gap_2().items_center().child("Change it for:");
        for (i, pl) in choices.primary.iter().enumerate() {
            row = row.child(place_btn(*pl, i, cx));
        }
        p = p.child(row);
        if let Some(note) = choices.note {
            p = p.child(div().text_sm().text_color(muted).child(note));
        }
        if !choices.more.is_empty() {
            if ed.more {
                let mut more = h_flex().gap_2().items_center().child("More places:");
                for (i, pl) in choices.more.iter().enumerate() {
                    more = more.child(place_btn(*pl, 100 + i, cx));
                }
                p = p.child(more);
            } else {
                p = p.child(
                    style::quiet(
                        "var-more",
                        "More places: folder, collection",
                        ButtonSize::Small,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ed) = this.editor.as_mut() {
                            ed.more = true;
                        }
                        cx.notify();
                    })),
                );
            }
        }
        if needs_plain_confirm(ed.was_secret, ed.secret, ed.plain_confirmed) {
            p = p.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_color(cx.theme().danger)
                            .child(plain_confirm(&place_file(ed.place, env, &folder_names))),
                    )
                    .child(
                        style::destructive(
                            "var-plain-ok",
                            "Write in plain text",
                            ButtonSize::Small,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(ed) = this.editor.as_mut() {
                                ed.plain_confirmed = true;
                            }
                            cx.notify();
                        })),
                    ),
            );
        }
        let mut buttons = h_flex().gap_2().child(
            style::primary("var-apply", "Apply", ButtonSize::Small)
                .on_click(cx.listener(|this, _, window, cx| this.apply_editor(false, window, cx))),
        );
        if ed.existing.env_var || ed.existing.env_secret {
            buttons = buttons.child(
                style::destructive(
                    "var-remove",
                    format!("Remove from {env}"),
                    ButtonSize::Small,
                )
                .on_click(cx.listener(|this, _, window, cx| this.apply_editor(true, window, cx))),
            );
        }
        buttons = buttons.child(
            style::quiet("var-cancel", "Cancel", ButtonSize::Small).on_click(cx.listener(
                |this, _, window, cx| {
                    this.editor = None;
                    this.clear_inputs(window, cx);
                    cx.notify();
                },
            )),
        );
        p.child(buttons)
    }

    fn render_store(&self, s: &Snapshot, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let env = s.env.as_ref()?;
        let (pm, probe, status) = {
            let w = self.workspace.read(cx);
            let c = w.active_collection();
            let status = c.and_then(|c| c.env_status.clone());
            (
                vault::panel_model(c.and_then(|c| c.active_env.as_ref()), status.as_ref()),
                w.keychain_probe.clone(),
                status,
            )
        };
        let keychain_ok = matches!(probe, Some(Ok(())));
        let text = store_line(&env.name, &s.store.text(status.as_ref()));
        let mut col = v_flex()
            .gap_1()
            .child(h_flex().gap_2().items_center().child(
                style::quiet("var-store", format!("{text} ▾"), ButtonSize::Small).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.store_menu = !this.store_menu;
                        cx.notify();
                    }),
                ),
            ));
        if let Some(Err(reason)) = &probe {
            col = col.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(format!("Keychain unavailable: {reason}")),
            );
        }
        if !self.store_menu {
            return Some(col);
        }
        let mut menu = h_flex().gap_2().flex_wrap().child("Move all to…");
        if pm.move_to_keychain {
            menu =
                menu.child(
                    style::secondary("var-to-keychain", "Keychain", ButtonSize::Small)
                        .disabled(!keychain_ok)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.env_action(EnvAction::MoveToKeychain, cx)
                        })),
                );
        }
        if pm.move_to_file {
            menu = menu.child(
                style::secondary("var-to-file", "file", ButtonSize::Small)
                    .disabled(!keychain_ok)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.env_action(EnvAction::MoveToFile { allow_drop: false }, cx)
                    })),
            );
        }
        if pm.import {
            menu = menu.child(
                style::secondary(
                    "var-import",
                    format!("Import {}.secrets.toml", env.name),
                    ButtonSize::Small,
                )
                .disabled(!keychain_ok)
                .on_click(cx.listener(|this, _, _, cx| this.env_action(EnvAction::ImportFile, cx))),
            );
        }
        if s.store == Store::Unbound {
            menu = menu.child(
                style::secondary("var-bind", "Enable keychain secrets…", ButtonSize::Small)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.env_action(EnvAction::Bind { retry: None }, cx)
                    })),
            );
        }
        if pm.share {
            menu = menu.child(
                style::secondary(
                    "var-share",
                    "Share keychain secrets with another folder…",
                    ButtonSize::Small,
                )
                .on_click(cx.listener(|_, _, window, cx| {
                    window.dispatch_action(Box::new(ShareKeychainSecrets), cx)
                })),
            );
        }
        Some(col.child(menu))
    }
}

impl Render for VariablesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let s = self.snapshot(cx);
        let (used, unused) = self.rows(cx);
        let header = h_flex()
            .gap_2()
            .items_center()
            .child(div().flex_1().text_lg().child(title(&s.title)))
            .child(
                style::secondary("var-add", "Add variable", ButtonSize::Small).on_click(
                    cx.listener(|this, _, window, cx| this.open_editor(None, window, cx)),
                ),
            )
            .child(
                style::icon_button("var-close", IconName::Close, "Close", Some("Esc"))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );
        let mut body = v_flex()
            .gap_2()
            .child(header)
            .child(div().text_sm().text_color(muted).child(RULE_LINE));
        if let Some(store) = self.render_store(&s, cx) {
            body = body.child(store);
        }
        if let Some(ed) = self.editor.clone() {
            body = body.child(self.render_editor(&ed, &s, cx));
        }
        if let Some(m) = &self.message {
            body = body.child(div().text_sm().child(m.clone()));
        }
        if !self.pending.is_empty() {
            let n = self.pending.len();
            body = body.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(format!(
                        "{n} unsaved change{}",
                        if n == 1 { "" } else { "s" }
                    ))
                    .child(
                        style::primary("var-save", "Save", ButtonSize::Small)
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                    .child(
                        style::quiet("var-discard", "Discard", ButtonSize::Small)
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, _, cx| this.discard(cx))),
                    ),
            );
        }
        let mut list = v_flex();
        if used.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .text_color(muted)
                    .child("This request uses no variables"),
            );
        }
        for (i, r) in used.iter().enumerate() {
            list = list.child(self.render_row("var-row", i, r, true, cx));
        }
        if !unused.is_empty() {
            list = list.child(
                style::quiet(
                    "var-unused",
                    format!(
                        "{} Not used by this request ({})",
                        if self.show_unused { "▾" } else { "▸" },
                        unused.len()
                    ),
                    ButtonSize::Small,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_unused = !this.show_unused;
                    cx.notify();
                })),
            );
            if self.show_unused {
                for (i, r) in unused.iter().enumerate() {
                    list = list.child(self.render_row("var-unused-row", i, r, true, cx));
                }
            }
        }
        if let Some(env) = &s.env {
            let view = cx.entity();
            list = list.child(
                div().pt_2().child(
                    Checkbox::new("var-everything")
                        .label(format!("Show everything in {}", env.name))
                        .checked(self.show_everything)
                        .on_click(move |checked, _, cx| {
                            let on = *checked;
                            view.update(cx, |this, cx| {
                                this.show_everything = on;
                                cx.notify();
                            });
                        }),
                ),
            );
            if self.show_everything {
                let all = self.everything_rows(cx);
                if all.is_empty() {
                    list = list.child(div().px_2().text_color(muted).child("No variables"));
                }
                for (i, r) in all.iter().enumerate() {
                    list = list.child(self.render_row("var-all-row", i, r, false, cx));
                }
            }
        }
        if s.store == Store::Unbound && self.pending.iter().any(|e| e.secret) {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(NEED_BIND),
            );
        }
        body = body.child(
            div()
                .id("var-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(list),
        );
        div()
            .id("variables-view")
            .track_focus(&self.focus)
            .size_full()
            .p_3()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .on_action(cx.listener(|this, _: &CancelRequest, window, cx| this.close(window, cx)))
            .child(body)
    }
}

#[cfg(test)]
mod tests;
