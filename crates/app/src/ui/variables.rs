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
    AnyWindowHandle, App, AppContext as _, Context, DismissEvent, Entity, EventEmitter,
    FocusHandle, Hsla, InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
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
    Edit, Existing, FolderSlot, Form, MASK, Op, Place, RULE_LINE, RowView, RunResult, SECRET_LABEL,
    Snapshot, Store, Target, everything, find_pending, masked_name, merge_pending, merge_removal,
    needs_plain_confirm, place_choices, place_file, place_label, plain_confirm, run_edits,
    save_block, split_rows, store_line,
};
use crate::actions::{CancelRequest, ShareKeychainSecrets};
use crate::tab::{RequestTab, TabEvent};
use crate::ui::style::{self, ButtonSize};
use crate::vault::{self, EnvAction, EnvState};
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
            unresolved: Vec::new(),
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
        unresolved: match (&c.active_env, &c.env_status) {
            (Some(e), Some(st)) if st.env == e.name => match &st.state {
                EnvState::Loaded { unresolved, .. } => unresolved.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        },
    }
}

/// True when the collection's active environment is fully loaded, so a write can start from it.
fn env_loaded(w: &Workspace) -> bool {
    w.active_collection().is_some_and(|c| {
        matches!(
            (&c.active_env, &c.env_status),
            (Some(e), Some(st)) if st.env == e.name && matches!(st.state, EnvState::Loaded { .. })
        )
    })
}

/// The open edit panel.
#[derive(Debug, Clone)]
struct EditorState {
    /// `None` while adding a new name or renaming: the name input holds it.
    name: Option<String>,
    more: bool,
    /// The choices, changed only through `Form`'s rule.
    form: Form,
}

impl std::ops::Deref for EditorState {
    type Target = Form;
    fn deref(&self) -> &Form {
        &self.form
    }
}

impl EditorState {
    /// The name whose value the panel shows, for masking.
    fn shown_name(&self) -> Option<&str> {
        self.name.as_deref().or(self.rename_from.as_deref())
    }

    /// True when the value input is masked: a secret, or a credential name.
    fn masked(&self) -> bool {
        self.secret || self.shown_name().is_some_and(masked_name)
    }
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
    /// Where the pending edits were made, captured on the first Apply; Save writes only there.
    target: Option<Target>,
    target_tab: Option<Entity<RequestTab>>,
    message: Option<String>,
    saving: bool,
    /// Asking Save / Discard / Cancel before closing with unsaved edits.
    closing: bool,
    /// The window to close the view in once a Save started from the close prompt succeeds.
    close_after_save: Option<AnyWindowHandle>,
    name_input: Entity<InputState>,
    value_input: Entity<InputState>,
    secret_input: Entity<InputState>,
    _subs: Vec<Subscription>,
    _tab_sub: Option<Subscription>,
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
        let subs = vec![
            cx.subscribe_in(&workspace, window, |this, ws, event, window, cx| {
                if matches!(
                    event,
                    WorkspaceEvent::ActiveTabChanged
                        | WorkspaceEvent::TabsChanged
                        | WorkspaceEvent::CollectionChanged
                ) {
                    let active = ws.read(cx).active_tab();
                    this.retarget(active, window, cx);
                }
                if matches!(
                    event,
                    WorkspaceEvent::SecretsChanged
                        | WorkspaceEvent::EnvironmentChanged
                        | WorkspaceEvent::CollectionChanged
                ) {
                    cx.notify();
                }
            }),
        ];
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
            target: None,
            target_tab: None,
            message: None,
            saving: false,
            closing: false,
            close_after_save: None,
            name_input,
            value_input,
            secret_input,
            _subs: subs,
            _tab_sub: None,
        };
        this.watch_tab(cx);
        this.select(select, window, cx);
        this
    }

    fn watch_tab(&mut self, cx: &mut Context<Self>) {
        self._tab_sub = self
            .tab
            .as_ref()
            .map(|t| cx.subscribe(t, |_, _, _: &TabEvent, cx| cx.notify()));
    }

    /// Follow the active tab: the view always shows the request in front. Pending edits stay
    /// with the tab and environment they were made for.
    pub fn retarget(
        &mut self,
        tab: Option<Entity<RequestTab>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.watch_tab(cx);
        self.editor = None;
        self.expanded.clear();
        self.clear_inputs(window, cx);
        cx.notify();
    }

    pub fn tab(&self) -> Option<&Entity<RequestTab>> {
        self.tab.as_ref()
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
        if self.here(&s) {
            for r in used.iter_mut().chain(unused.iter_mut()) {
                self.mark(r);
            }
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
        if self.here(&s) {
            for r in &mut rows {
                self.mark(r);
            }
        }
        rows
    }

    fn tab_id(&self) -> Option<u64> {
        self.tab.as_ref().map(|t| t.entity_id().as_u64())
    }

    /// The target an edit made now would be bound to.
    fn current_target(&self, s: &Snapshot) -> Target {
        s.target(self.tab_id())
    }

    /// True when the pending edits (if any) were made for what the view shows now.
    fn here(&self, s: &Snapshot) -> bool {
        self.target
            .as_ref()
            .is_none_or(|t| t.matches(&self.current_target(s)))
    }

    /// Why Save cannot run now, if it cannot.
    fn save_blocked(&self, s: &Snapshot, cx: &App) -> Option<String> {
        let target = self.target.as_ref()?;
        let w = self.workspace.read(cx);
        let open = self
            .target_tab
            .as_ref()
            .is_none_or(|t| w.all_tabs().any(|x| x == t));
        save_block(
            &self.pending,
            target,
            &self.current_target(s),
            open,
            env_loaded(w),
        )
    }

    fn mark(&self, r: &mut RowView) {
        if let Some(e) = find_pending(&self.pending, &r.name) {
            r.unsaved = true;
            r.missing = false;
            r.secret = e.secret;
            r.value = if e.delete {
                "(removed)".into()
            } else if e.secret || masked_name(&r.name) || masked_name(&e.name) {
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

    /// Make `edits` pending for what the view shows now, as Apply would.
    #[cfg(test)]
    pub fn hold(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        let now = self.current_target(&self.snapshot(cx));
        self.pending = edits;
        self.target = Some(now);
        self.target_tab = self.tab.clone();
        self.sync_pending(cx);
    }

    #[cfg(test)]
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Close the view: the close button, Escape and ⌘⇧V. With unsaved edits it asks first
    /// (Save / Discard / Cancel); asked again while asking, it cancels.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            // No prompt over a running Save: close when it finishes, or ask again to stay.
            if self.close_after_save.take().is_some() {
                self.message = Some("Saving…".into());
            } else {
                self.close_after_save = Some(window.window_handle());
                self.message = Some("Closes when the save finishes".into());
            }
            cx.notify();
            return;
        }
        if self.pending.is_empty() {
            self.dismiss(window, cx);
        } else if self.closing {
            self.answer_close(CloseAnswer::Cancel, window, cx);
        } else {
            self.closing = true;
            cx.notify();
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = false;
        self.close_after_save = None;
        if let Some(h) = self.prev_focus.take() {
            window.focus(&h, cx);
        }
        cx.emit(DismissEvent);
    }

    #[cfg(test)]
    pub fn asking_to_close(&self) -> bool {
        self.closing
    }

    /// The answer to "Save your changes before closing?".
    pub fn answer_close(
        &mut self,
        answer: CloseAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.closing = false;
        match answer {
            CloseAnswer::Cancel => self.close_after_save = None,
            CloseAnswer::Discard => {
                if self.saving {
                    self.message = Some("Wait for the save to finish".into());
                    cx.notify();
                    return;
                }
                self.discard(cx);
                self.dismiss(window, cx);
                return;
            }
            CloseAnswer::Save => {
                // Save as the button does; a blocked Save leaves its note and the view open.
                self.save(cx);
                if self.saving {
                    self.close_after_save = Some(window.window_handle());
                }
            }
        }
        cx.notify();
    }

    /// After a Save started from the close prompt: close once everything is written.
    fn close_if_saved(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.close_after_save.take() else {
            return;
        };
        if !self.pending.is_empty() {
            return;
        }
        let this = cx.entity();
        cx.defer(move |cx| {
            handle
                .update(cx, |_, window, cx| {
                    this.update(cx, |v, cx| v.dismiss(window, cx))
                })
                .ok();
        });
    }
}

/// The close prompt's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAnswer {
    Save,
    Discard,
    Cancel,
}

impl VariablesView {
    pub(crate) fn env_action(&mut self, action: EnvAction, cx: &mut Context<Self>) {
        // A store move under a running Save would change the store the Save assumed.
        if self.saving {
            self.message = Some("Wait for the save to finish".into());
            cx.notify();
            return;
        }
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
            .map_or_else(Existing::default, |n| s.existing(n));
        let listing = s.listing();
        let winner = name
            .as_deref()
            .and_then(|n| listing.rows.iter().find(|r| r.name == n))
            .and_then(|r| r.winner.clone());
        let pend = name
            .as_deref()
            .filter(|_| self.here(&s))
            .and_then(|n| find_pending(&self.pending, n))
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
                // The winner's own layer decides: a plain value whose expansion used a secret is
                // still plain.
                let secret = w.source == VarSource::Secret;
                (secret, place, (!secret).then(|| w.raw.clone()))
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
        let was_secret = winner
            .as_ref()
            .is_some_and(|w| w.source == VarSource::Secret)
            || ex.env_secret;
        // A pending rename carries on: the panel reopens renaming from the original name.
        let rename_from = pend.as_ref().and_then(|e| e.rename_from.clone());
        let form = Form::open(
            secret,
            place,
            was_secret,
            ex,
            winner.as_ref().map(|w| &w.source),
            rename_from.clone(),
        );
        let ed = EditorState {
            more: matches!(form.place, Place::Folder(_) | Place::Collection),
            name: if rename_from.is_some() { None } else { name },
            form,
        };
        if let (Some(e), Some(_)) = (&pend, &rename_from) {
            let n = e.name.clone();
            self.name_input
                .update(cx, |i, cx| i.set_value(n, window, cx));
        }
        let value = match &pend {
            Some(e) => Some(e.value.expose().to_string()),
            None => plain,
        };
        if let Some(v) = value {
            let input = if ed.masked() {
                &self.secret_input
            } else {
                &self.value_input
            };
            input.update(cx, |i, cx| i.set_value(v, window, cx));
        }
        self.editor = Some(ed);
        self.message = None;
        cx.notify();
    }

    /// Check or uncheck Secret. The typed value moves between the plain and masked inputs.
    pub fn set_secret(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        let was_masked = ed.masked();
        ed.form.set_secret(on);
        if ed.secret {
            ed.more = false;
        }
        self.carry_value(was_masked, window, cx);
        cx.notify();
    }

    /// Move the typed value between the plain and masked inputs when the panel's masking changed.
    fn carry_value(&mut self, was_masked: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = self.editor.as_ref().map(EditorState::masked) else {
            return;
        };
        if was_masked == now {
            return;
        }
        let (from, to) = if now {
            (&self.value_input, &self.secret_input)
        } else {
            (&self.secret_input, &self.value_input)
        };
        let v = from.read(cx).value().to_string();
        from.update(cx, |i, cx| i.set_value("", window, cx));
        to.update(cx, |i, cx| i.set_value(v, window, cx));
    }

    pub fn set_place(&mut self, place: Place, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.as_mut() {
            ed.form.set_place(place);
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
        self.commit_editor(delete, false, window, cx);
    }

    /// "Remove from <env>": remove the name from the environment, whatever layer the panel
    /// edits. A request variable of the same name stays.
    pub fn remove_from_env(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(true, true, window, cx);
    }

    fn commit_editor(
        &mut self,
        delete: bool,
        from_env: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = self.editor.clone() else {
            return;
        };
        if self.saving {
            self.message = Some("Wait for the save to finish".into());
            cx.notify();
            return;
        }
        let snap = self.snapshot(cx);
        let now = self.current_target(&snap);
        if let Some(why) = self.target.as_ref().and_then(|t| t.apply_block(&now)) {
            self.message = Some(why);
            cx.notify();
            return;
        }
        let value = if ed.masked() {
            SecretValue::new(self.secret_input.read(cx).value().to_string())
        } else {
            SecretValue::new(self.value_input.read(cx).value().to_string())
        };
        let has_env = snap.env.is_some();
        let request: Vec<String> = snap.request.vars.iter().map(|v| v.name.clone()).collect();
        let name = self.editor_name(&ed, cx);
        let built = if from_env {
            let name = ed
                .name
                .clone()
                .or_else(|| ed.rename_from.clone())
                .unwrap_or_else(|| name.clone());
            ed.form.env_removal(name, has_env, &request).map(Some)
        } else {
            ed.form.edit(name.clone(), value, delete, has_env, &request)
        };
        let edit = match built {
            Ok(Some(e)) => e,
            Ok(None) => {
                // Nothing changes: the stored value stays, and so does no pending edit for it.
                self.pending.retain(|e| e.key() != name.trim());
                if self.pending.is_empty() {
                    self.target = None;
                    self.target_tab = None;
                }
                self.editor = None;
                self.sync_pending(cx);
                self.message = Some("Unchanged: the stored secret is kept".into());
                self.clear_inputs(window, cx);
                cx.notify();
                return;
            }
            Err(e) => {
                self.message = Some(e.into());
                cx.notify();
                return;
            }
        };
        if self.target.is_none() {
            self.target = Some(now);
            self.target_tab = self.tab.clone();
        }
        if delete {
            if let Err(why) = merge_removal(&mut self.pending, edit) {
                self.message = Some(why);
                cx.notify();
                return;
            }
        } else {
            merge_pending(&mut self.pending, edit);
        }
        self.editor = None;
        self.message = None;
        self.sync_pending(cx);
        self.clear_inputs(window, cx);
        cx.notify();
    }

    /// Remove (`rename: false`) or rename the request variable `name`. Rename opens the panel
    /// with the name editable.
    pub fn request_action(
        &mut self,
        name: String,
        rename: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_editor(Some(name.clone()), window, cx);
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        if rename {
            // A pending rename is already open renaming; keep the new name it holds.
            if ed.rename_from.is_none() {
                let was_masked = ed.masked();
                ed.name = None;
                ed.form.rename(Some(name.clone()));
                self.carry_value(was_masked, window, cx);
                self.name_input
                    .update(cx, |i, cx| i.set_value(name, window, cx));
            }
            cx.notify();
        } else {
            // Removing a renamed variable removes it under its original name.
            ed.name = Some(name);
            ed.form.rename(None);
            ed.form.set_secret(false);
            ed.form.set_place(Place::Request);
            self.apply_editor(true, window, cx);
        }
    }

    /// Tell the workspace how many edits are pending, so quitting can ask. Called after every
    /// change to `pending`.
    fn sync_pending(&self, cx: &mut Context<Self>) {
        let n = self.pending.len();
        self.workspace.update(cx, |w, _| w.set_pending_variables(n));
    }

    pub fn discard(&mut self, cx: &mut Context<Self>) {
        // Discarding under a running Save would drop edits it is still writing.
        if self.saving {
            self.message = Some("Wait for the save to finish".into());
            cx.notify();
            return;
        }
        self.pending.clear();
        self.target = None;
        self.target_tab = None;
        self.message = None;
        self.sync_pending(cx);
        cx.notify();
    }

    /// Write every pending edit through the existing storage and vault calls, off the UI thread.
    /// Stops at the first failure and keeps it and every later edit pending. Runs only while the
    /// request the edits were made for is in front, unchanged, so the snapshot is the target's.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_empty() || self.saving {
            return;
        }
        let s = snapshot(self.workspace.read(cx), self.target_tab.as_ref(), cx);
        if let Some(why) = self.save_blocked(&self.snapshot(cx), cx) {
            self.message = Some(why);
            cx.notify();
            return;
        }
        let loaded = env_loaded(self.workspace.read(cx));
        let (data, stores) = self.workspace.read(cx).vault_handle();
        let edits = self.pending.clone();
        let env = s.env.clone();
        let root = s.root.clone();
        let tab = self.target_tab.clone();
        let request = tab
            .as_ref()
            .map(|t| t.read(cx).draft.vars.clone())
            .unwrap_or_default();
        let unresolved = s.unresolved.clone();
        let mut b = StoreBackend {
            root: s.root.clone(),
            env: s.env.clone(),
            env_loaded: loaded,
            store: s.store,
            data,
            stores,
            folders: s
                .folders
                .iter()
                .map(|f| (f.dir.clone(), f.defaults.clone()))
                .collect(),
            collection: s.collection.clone(),
            request_ops: Vec::new(),
        };
        let workspace = self.workspace.clone();
        self.saving = true;
        self.message = Some("Saving…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let sent = edits.clone();
            let (result, request_ops) = cx
                .background_executor()
                .spawn(async move {
                    let r = run_edits(&edits, env.as_ref(), &request, &unresolved, &mut b);
                    (r, b.request_ops)
                })
                .await;
            // What was written lands in the tab and the workspace even if the view has closed.
            // A tab closed during the run takes nothing: its request edits stay pending.
            let tab_open = match &tab {
                Some(t) => workspace.read_with(cx, |w, _| w.all_tabs().any(|x| x == t)),
                None => true,
            };
            if !request_ops.is_empty()
                && tab_open
                && let Some(tab) = &tab
            {
                tab.update(cx, |t, cx| apply_request_ops(t, &request_ops, cx));
            }
            let saved = &sent[..result.saved];
            let touched_env = saved.iter().any(model::touches_env);
            let touched_tree = saved
                .iter()
                .any(|e| matches!(e.place, Place::Folder(_) | Place::Collection) && !e.secret);
            if !root.as_os_str().is_empty() {
                workspace.update(cx, |w, cx| {
                    if touched_tree {
                        w.reload_tree_of(&root, cx);
                    }
                    if touched_env {
                        w.reload_environment(&root, cx);
                    }
                });
            }
            let to_tab = !request_ops.is_empty() && tab_open;
            this.update(cx, |v, cx| {
                v.finish_save(sent, result, to_tab, tab_open, cx)
            })
            .ok();
        })
        .detach();
    }

    fn finish_save(
        &mut self,
        sent: Vec<Edit>,
        result: RunResult,
        to_tab: bool,
        tab_open: bool,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        let saved = &sent[..result.saved];
        // Drop exactly the edits that were written; anything else stays pending. With the tab
        // gone, the edits that only reached its draft were not applied and stay pending.
        let title = self
            .target
            .as_ref()
            .map(|t| t.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "The request".into());
        let unapplied = |i: usize| !tab_open && result.request_edits.contains(&i);
        let kept: Vec<&Edit> = saved
            .iter()
            .enumerate()
            .filter(|(i, _)| unapplied(*i))
            .map(|(_, e)| e)
            .collect();
        self.pending
            .retain(|e| kept.contains(&e) || !saved.contains(e));
        if self.pending.is_empty() {
            self.target = None;
            self.target_tab = None;
        }
        let closed = !tab_open && !kept.is_empty();
        self.message = Some(match &result.error {
            None if closed => {
                format!("{title} was closed: request-variable changes were not applied")
            }
            None if !to_tab => "Saved".into(),
            None => "Saved; request variables are in the tab: save the request to keep them".into(),
            Some((name, e)) => format!("{name} was not saved: {e}"),
        });
        self.sync_pending(cx);
        self.close_if_saved(cx);
        cx.notify();
    }
}

/// Apply request-variable changes to the tab's draft, in order.
fn apply_request_ops(t: &mut RequestTab, ops: &[Op], cx: &mut Context<RequestTab>) {
    t.edit(
        |d| {
            for op in ops {
                match op {
                    Op::SetRequestVar { name, value } => model::set_var(&mut d.vars, name, value),
                    Op::RemoveRequestVar { name } => model::remove_var(&mut d.vars, name),
                    Op::RenameRequestVar { from, to } => model::rename_var(&mut d.vars, from, to),
                    _ => {}
                }
            }
        },
        cx,
    )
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
        p = p.child(match &ed.name {
            None if ed.rename_from.is_some() => div()
                .w(px(240.))
                .child(Input::new(&self.name_input))
                .into_any_element(),
            _ => div().into_any_element(),
        });
        p = p.child(if ed.masked() {
            Input::new(&self.secret_input)
        } else {
            Input::new(&self.value_input)
        });
        let view = cx.entity();
        p = p.child(
            Checkbox::new("var-secret")
                .label(SECRET_LABEL)
                .checked(ed.secret)
                .disabled(ed.secret_lock.is_some())
                .on_click(move |checked, window, cx| {
                    let on = *checked;
                    view.update(cx, |this, cx| this.set_secret(on, window, cx));
                }),
        );
        if let Some(why) = ed.secret_lock {
            p = p.child(div().text_sm().text_color(muted).child(why));
        }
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
                                ed.form.confirm_plain();
                            }
                            cx.notify();
                        })),
                    ),
            );
        }
        let mut buttons = h_flex().gap_2().child(
            style::primary("var-apply", "Apply", ButtonSize::Small)
                .disabled(self.saving)
                .on_click(cx.listener(|this, _, window, cx| this.apply_editor(false, window, cx))),
        );
        if ed.existing.request_var
            && ed.rename_from.is_none()
            && let Some(n) = ed.name.clone()
        {
            {
                let m = n.clone();
                buttons = buttons
                    .child(
                        style::secondary("var-rename", "Rename", ButtonSize::Small)
                            .disabled(self.saving)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_action(n.clone(), true, window, cx)
                            })),
                    )
                    .child(
                        style::destructive(
                            "var-remove-request",
                            "Remove from this request",
                            ButtonSize::Small,
                        )
                        .disabled(self.saving)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.request_action(m.clone(), false, window, cx)
                            },
                        )),
                    );
            }
        }
        if ed.existing.env_var || ed.existing.env_secret {
            buttons = buttons.child(
                style::destructive(
                    "var-remove",
                    format!("Remove from {env}"),
                    ButtonSize::Small,
                )
                .on_click(cx.listener(|this, _, window, cx| this.remove_from_env(window, cx))),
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
        let saving = self.saving;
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
                        .disabled(!keychain_ok || saving)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.env_action(EnvAction::MoveToKeychain, cx)
                        })),
                );
        }
        if pm.move_to_file {
            menu = menu.child(
                style::secondary("var-to-file", "file", ButtonSize::Small)
                    .disabled(!keychain_ok || saving)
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
                .disabled(!keychain_ok || saving)
                .on_click(cx.listener(|this, _, _, cx| this.env_action(EnvAction::ImportFile, cx))),
            );
        }
        if s.store == Store::Unbound {
            menu = menu.child(
                style::secondary("var-bind", "Enable keychain secrets…", ButtonSize::Small)
                    .disabled(saving)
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
        if self.closing && !self.pending.is_empty() {
            let n = self.pending.len();
            body = body.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(format!(
                        "Save {n} unsaved change{} before closing?",
                        if n == 1 { "" } else { "s" }
                    ))
                    .child(
                        style::primary("var-close-save", "Save", ButtonSize::Small).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.answer_close(CloseAnswer::Save, window, cx)
                            }),
                        ),
                    )
                    .child(
                        style::destructive("var-close-discard", "Discard", ButtonSize::Small)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.answer_close(CloseAnswer::Discard, window, cx)
                            })),
                    )
                    .child(
                        style::quiet("var-close-cancel", "Cancel", ButtonSize::Small).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.answer_close(CloseAnswer::Cancel, window, cx)
                            }),
                        ),
                    ),
            );
        }
        if let Some(m) = &self.message {
            body = body.child(div().text_sm().child(m.clone()));
        }
        if !self.pending.is_empty() {
            let n = self.pending.len();
            let blocked = self.save_blocked(&s, cx);
            if let Some(why) = &blocked
                && !self.saving
            {
                body = body.child(div().text_sm().text_color(muted).child(why.clone()));
            }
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
                            .disabled(self.saving || blocked.is_some())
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
