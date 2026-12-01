//! Method select, URL input, Send/Cancel, the variable-highlight strip and resolve problems.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Component, Path};
use std::rc::Rc;

use gpui::{
    Action as _, AnyElement, AppContext as _, AsKeystroke as _, Bounds, ClickEvent, ClipboardItem,
    Context, Entity, EventEmitter, FocusHandle, Focusable as _, Global, Hsla,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Task, Window, anchored, deferred, div,
    px,
};
use gpui_component::IconName;
use gpui_component::input::{
    ActivateToken, Escape, InlineToken, InlineTokenClickEvent, InlineTokenHoverEvent, Input,
    InputContent, InputEvent, InputState, InputToken,
};
use gpui_component::kbd::Kbd;
use gpui_component::select::{Select, SelectEvent, SelectState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme as _, Icon, IndexPath};
use wisp_core::Method;
use wisp_core::request::{Request, Var};
use wisp_core::resolve::{AuthReport, Location, Problem, Scope, explain_auth};
#[cfg(test)]
use wisp_core::resolve::{Placeholder, resolve_with};
use wisp_storage::vault::{LoadStatus, StoreKind};

use crate::actions::{SaveRequest, SendRequest, ToggleConfirmSend};
use crate::guard::{self, Target};
use crate::highlight::{self, SpanKind, VarState};
use crate::tab::{Phase, RequestTab, TabEvent};
use crate::ui::explain::{origin_text, tab_folders};
use crate::ui::style::{self, ButtonSize, ChipToken, RADIUS_2, SPACE_1, SPACE_2};
use crate::url_sync::{apply_url_text, display_url, sync_path_vars};
use crate::vault::EnvState;
use crate::workspace::{HistoryScope, Workspace, WorkspaceEvent};

mod card;
mod preview;

use card::{CardModel, CardValue, LOCK_ICON};
use preview::{MASK, Piece, Preview, REVEAL_NOTE, REVEAL_TIMEOUT, Reveal, RevealStep};

/// The key that opens the card of the token under the caret.
pub(crate) const ACTIVATE_TOKEN_KEY: &str = "alt-enter";
/// The key context the binding is scoped to: an `Input` inside the URL bar. GPUI spells
/// "UrlBar Input" (an `Input` under `UrlBar`) with its descendant operator.
pub(crate) const ACTIVATE_TOKEN_CONTEXT: &str = "UrlBar > Input";
/// The method picker's width.
const METHOD_WIDTH: Pixels = px(110.);

gpui::actions!(
    url_bar,
    [
        /// Close the token card or re-mask the line; falls through to the next binding
        /// (Cancel) when neither is open.
        DismissUrlBar
    ]
);

/// Marks that this app already has the token binding.
struct TokenKeys;
impl Global for TokenKeys {}

/// Bind `alt-enter` to `ActivateToken` in the URL bar's input, and Escape to close the
/// card, once per app.
pub(crate) fn bind_token_keys(cx: &mut gpui::App) {
    if !cx.has_global::<TokenKeys>() {
        cx.bind_keys([
            KeyBinding::new(
                ACTIVATE_TOKEN_KEY,
                ActivateToken,
                Some(ACTIVATE_TOKEN_CONTEXT),
            ),
            KeyBinding::new("escape", DismissUrlBar, Some("UrlBar")),
        ]);
        cx.set_global(TokenKeys);
    }
}

/// Events the URL bar emits for the root view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlBarEvent {
    /// Open the Variables view, at `name` when given.
    OpenVariables { name: Option<String> },
}

/// How a token chip in the URL field looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenLook {
    Filled(ChipToken),
    Dynamic,
    Missing,
}

/// The `{{name}}` ranges of `text` that become token chips: terminated, non-empty names.
fn token_ranges(
    text: &str,
    draft: &Request,
    scope: &Scope,
) -> Vec<(std::ops::Range<usize>, String)> {
    highlight::url_spans(text, draft, scope)
        .into_iter()
        .filter_map(|s| match s.kind {
            SpanKind::Var { name, state }
                if state != VarState::Error && !name.trim().is_empty() =>
            {
                Some((s.range, name.trim().to_string()))
            }
            _ => None,
        })
        .collect()
}

fn inline_token(text: &str, name: &str) -> InlineToken {
    InlineToken::new(name.to_string(), text.to_string())
}

/// `text` with every `{{name}}` attached as a token, for `set_value`.
fn content_with_tokens(text: &str, draft: &Request, scope: &Scope) -> InputContent {
    let mut content = InputContent::new(text.to_string());
    for (range, name) in token_ranges(text, draft, scope) {
        let token = inline_token(&text[range.clone()], &name);
        if let Ok(next) = content.clone().with_token(range, token) {
            content = next;
        }
    }
    content
}

/// Set the request's own variable `name` to `value`, adding it if absent.
pub(crate) fn set_request_var(vars: &mut Vec<Var>, name: &str, value: String) {
    match vars.iter_mut().find(|v| v.name == name) {
        Some(v) => v.value = value,
        None => vars.push(Var {
            name: name.to_string(),
            value,
        }),
    }
}

/// Where the environment's secrets live, as the card names it.
fn store_label(state: Option<&EnvState>) -> &'static str {
    match state {
        Some(EnvState::Loaded {
            status:
                LoadStatus::Store {
                    kind: StoreKind::Keychain,
                    ..
                },
            ..
        }) => "Keychain",
        Some(EnvState::Loaded {
            status: LoadStatus::Failed { .. },
            ..
        })
        | Some(EnvState::Error(_)) => "unavailable",
        _ => "file",
    }
}

/// The auth chip: `Auth: Bearer · folder users`.
fn auth_chip(auth: &AuthReport, folders: &[String]) -> String {
    match &auth.origin {
        Some(o) => format!("Auth: {} · {}", auth.kind.label(), origin_text(o, folders)),
        None => format!("Auth: {}", auth.kind.label()),
    }
}

/// The problem chip: the first problem and how many more.
fn problem_chip(problems: &[String]) -> Option<String> {
    let first = problems.first()?;
    Some(match problems.len() {
        1 => first.clone(),
        n => format!("{first} (+{} more)", n - 1),
    })
}

/// The open token card.
#[derive(Debug, Clone, PartialEq)]
struct OpenCard {
    name: String,
    bounds: Bounds<Pixels>,
    /// A click or the keyboard opened it; hover leaving does not close it.
    pinned: bool,
}

const METHODS: [(Method, &str); 7] = [
    (Method::Get, "GET"),
    (Method::Post, "POST"),
    (Method::Put, "PUT"),
    (Method::Patch, "PATCH"),
    (Method::Delete, "DELETE"),
    (Method::Head, "HEAD"),
    (Method::Options, "OPTIONS"),
];

fn method_index(method: Method) -> usize {
    METHODS.iter().position(|(m, _)| *m == method).unwrap_or(0)
}

/// Every directory component of a request's relative path, outermost first.
pub fn folder_names(path: Option<&Path>) -> Vec<String> {
    let Some(parent) = path.and_then(Path::parent) else {
        return Vec::new();
    };
    parent
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// The send target of `tab` and whether the user guards it.
pub(crate) fn guard_state(ws: &Workspace, tab: &Entity<RequestTab>) -> (Target, bool) {
    let found = ws
        .collections
        .iter()
        .enumerate()
        .find(|(_, c)| c.group.tabs.contains(tab));
    let env = found.and_then(|(_, c)| c.active_env.as_ref().map(|e| e.name.clone()));
    let id = found.and_then(|(ix, _)| ws.known_collection_id(ix));
    let target = Target {
        tab: tab.entity_id().as_u64(),
        root: found.map(|(_, c)| c.tree.root.clone()),
        env,
    };
    let guarded = guard::needs_confirm(&ws.settings, id.as_deref(), target.env.as_deref());
    (target, guarded)
}

/// The active tab with its send target and whether the user guards it; `None` without an active tab.
pub(crate) fn active_guard_state(ws: &Workspace) -> Option<(Entity<RequestTab>, Target, bool)> {
    let tab = ws.active_tab()?;
    let (target, guarded) = guard_state(ws, &tab);
    Some((tab, target, guarded))
}

pub(crate) fn strip_text(
    environment: Option<(&str, Option<&EnvState>)>,
    auth: &AuthReport,
    history: &HistoryScope,
    folders: &[String],
) -> String {
    let env = match environment {
        None => "none".to_string(),
        Some((name, state)) => {
            let status = match state {
                None | Some(EnvState::Loading) => "secrets loading",
                Some(EnvState::Error(_))
                | Some(EnvState::Loaded {
                    status: LoadStatus::Failed { .. },
                    ..
                }) => "secrets failed",
                Some(EnvState::Loaded {
                    status: LoadStatus::Store { .. },
                    ..
                }) => "keychain",
                Some(EnvState::Loaded { .. }) => "secrets loaded",
            };
            format!("{name} ({status})")
        }
    };
    let source = auth
        .origin
        .as_ref()
        .map_or_else(|| "none".to_string(), |o| origin_text(o, folders));
    let history = match history {
        HistoryScope::Records(path) => format!("records under {}", path.display()),
        HistoryScope::NotRecorded => "scratch: not recorded".into(),
        HistoryScope::Scratch => "scratch: recorded without a request link".into(),
        HistoryScope::OriginalMissing => {
            "original request missing: recorded without a request link".into()
        }
        HistoryScope::UrlEdited => "URL edited: recorded without a request link".into(),
        HistoryScope::Off(reason) => format!("off: {reason}"),
        HistoryScope::Pending => "history: pending".into(),
    };
    format!(
        "Environment: {env}  ·  Auth: {}, from {source}  ·  History: {history}",
        auth.kind.label()
    )
}

pub(crate) fn location_text(location: &Location) -> String {
    match location {
        Location::Url => "URL".to_string(),
        Location::PathParam(n) => format!("path parameter {n}"),
        Location::Param(n) => format!("param {n}"),
        Location::Header(n) => format!("header {n}"),
        Location::Auth => "auth".to_string(),
        Location::Body => "body".to_string(),
        Location::Var(n) => format!("variable {n}"),
    }
}

/// The live problem lines for a draft. Resolves with `Placeholder`, so `{{$uuid}}`
/// and friends are fixed values and the output is the same on every call.
#[cfg(test)]
pub(crate) fn preview_problems(draft: &Request, scope: &Scope) -> Vec<String> {
    match resolve_with(draft, scope, &mut Placeholder) {
        Ok(_) => Vec::new(),
        Err(e) => e.problems.iter().map(problem_text).collect(),
    }
}

/// One plain-words line for a resolve problem.
pub fn problem_text(problem: &Problem) -> String {
    match problem {
        Problem::UnresolvedVar { name, location } => {
            format!(
                "{{{{{name}}}}} is not defined ({})",
                location_text(location)
            )
        }
        Problem::MissingPathParam { name } => format!("{{{name}}} has no value (path)"),
        Problem::Syntax { location, message } => {
            format!("{message} ({})", location_text(location))
        }
        Problem::VarCycle { name } => format!("{{{{{name}}}}} refers to itself"),
    }
}

/// `should_set_text`, and forget the own-edit record when an outside edit overwrites the text.
fn take_resync(focused: bool, own_last: &mut Option<String>, current: &str, want: &str) -> bool {
    let set = should_set_text(focused, own_last.as_deref(), current, want);
    if set {
        *own_last = None;
    }
    set
}

/// Whether the URL input's text must be replaced by `want`. A focused input keeps the text
/// its own last edit produced (it may differ from `display_url`, e.g. a trailing `&`).
fn should_set_text(focused: bool, own_last: Option<&str>, current: &str, want: &str) -> bool {
    if current == want {
        return false;
    }
    !(focused && own_last == Some(want))
}

pub struct UrlBar {
    workspace: Entity<Workspace>,
    tab: Entity<RequestTab>,
    method: Entity<SelectState<Vec<SharedString>>>,
    input: Entity<InputState>,
    /// The bar's root; focus leaving it re-masks a reveal.
    focus: FocusHandle,
    /// The first button of an open card, where keyboard activation lands.
    card_focus: FocusHandle,
    preview: Preview,
    reveal: Reveal,
    reveal_timer: Option<Task<()>>,
    /// Hover text of each filled-in name on the resolved line (masked for secrets).
    tips: HashMap<String, SharedString>,
    cards: HashMap<String, CardModel>,
    looks: Rc<RefCell<HashMap<String, TokenLook>>>,
    card: Option<OpenCard>,
    editor: Option<(Entity<InputState>, Subscription)>,
    problems: Vec<String>,
    auth_chip: String,
    context_strip: String,
    /// What the draft's URL text was right after this input's own last edit.
    own_last: Option<String>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<UrlBarEvent> for UrlBar {}

impl UrlBar {
    pub fn new(
        workspace: Entity<Workspace>,
        tab: Entity<RequestTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        bind_token_keys(cx);
        let (text, method) = {
            let d = &tab.read(cx).draft;
            (display_url(&d.url, &d.params), d.method)
        };
        let items: Vec<SharedString> = METHODS.iter().map(|(_, s)| (*s).into()).collect();
        let select = cx.new(|cx| {
            SelectState::new(
                items,
                Some(IndexPath::default().row(method_index(method))),
                window,
                cx,
            )
        });
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://example.com/path")
                .default_value(text)
        });
        let focus = cx.focus_handle();
        let subs = vec![
            cx.subscribe_in(&select, window, Self::on_method),
            cx.subscribe_in(&input, window, Self::on_input),
            cx.subscribe_in(&tab, window, Self::on_tab),
            cx.subscribe(&workspace, Self::on_workspace),
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            cx.on_focus_out(&focus, window, |this, _, _, cx| this.on_blur(cx)),
        ];
        let mut this = Self {
            workspace,
            tab,
            method: select,
            input,
            focus,
            card_focus: cx.focus_handle(),
            preview: Preview::default(),
            reveal: Reveal::default(),
            reveal_timer: None,
            tips: HashMap::new(),
            cards: HashMap::new(),
            looks: Rc::new(RefCell::new(HashMap::new())),
            card: None,
            editor: None,
            problems: Vec::new(),
            auth_chip: String::new(),
            context_strip: String::new(),
            own_last: None,
            _subs: subs,
        };
        this.refresh(cx);
        this.tokenize(window, cx);
        this
    }

    #[cfg(test)]
    pub(crate) fn context_strip_text(&self) -> &str {
        &self.context_strip
    }

    fn on_method(
        &mut self,
        _: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(value)) = event else {
            return;
        };
        let Some((method, _)) = METHODS.iter().find(|(_, s)| *s == value.as_ref()) else {
            return;
        };
        let method = *method;
        if self.tab.read(cx).draft.method != method {
            self.tab
                .update(cx, |t, cx| t.edit(|d| d.method = method, cx));
        }
    }

    fn on_input(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let text = input.read(cx).value();
        let current = {
            let d = &self.tab.read(cx).draft;
            display_url(&d.url, &d.params)
        };
        // Our own programmatic write echoes back as a Change; ignore it.
        if text.as_ref() != current {
            self.tab.update(cx, |t, cx| {
                t.edit(
                    |d| {
                        let (url, params) = apply_url_text(text.as_ref(), &d.params);
                        d.path = sync_path_vars(&url, &d.path);
                        d.url = url;
                        d.params = params;
                    },
                    cx,
                );
            });
            let d = &self.tab.read(cx).draft;
            self.own_last = Some(display_url(&d.url, &d.params));
        }
        self.tokenize(window, cx);
    }

    /// Turn every completed `{{name}}` in the field into a token chip, keeping the selection.
    /// Idempotent: a range that is already a token is left alone, so the `Change` each
    /// replacement echoes does nothing.
    fn tokenize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ranges: Vec<_> = {
            let text = self.input.read(cx).value();
            let draft = self.tab.read(cx).draft.clone();
            let ws = self.workspace.read(cx);
            let scope = ws.send_scope(&self.tab, cx);
            token_ranges(text.as_ref(), &draft, &scope)
                .into_iter()
                .map(|(r, n)| {
                    let slice = text[r.clone()].to_string();
                    (r, n, slice)
                })
                .collect()
        };
        self.input.update(cx, |s, cx| {
            let missing: Vec<_> = ranges
                .into_iter()
                .filter(|(r, _, _)| !s.tokens().iter().any(|t| t.range() == *r))
                .collect();
            if missing.is_empty() {
                return;
            }
            let selected = s.selected_range();
            for (range, name, slice) in missing {
                let _ = s.replace_range_with_token(range, inline_token(&slice, &name), window, cx);
            }
            s.set_selected_range(selected, cx);
        });
    }

    fn on_tab(
        &mut self,
        _: &Entity<RequestTab>,
        event: &TabEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TabEvent::DraftEdited => {
                let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
                self.refresh(cx);
                self.resync(focused, window, cx);
            }
            TabEvent::DraftReplaced => {
                self.own_last = None;
                self.refresh(cx);
                self.resync(false, window, cx);
            }
            TabEvent::Saved => self.refresh(cx),
            _ => {}
        }
        cx.notify();
    }

    fn on_workspace(
        &mut self,
        _: Entity<Workspace>,
        event: &WorkspaceEvent,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            event,
            WorkspaceEvent::EnvironmentChanged
                | WorkspaceEvent::CollectionChanged
                | WorkspaceEvent::SecretsChanged
                | WorkspaceEvent::HistoryChanged
        ) {
            self.refresh(cx);
            cx.notify();
        }
    }

    /// Pull the draft into the inputs. A focused URL input keeps the text its own edit produced.
    fn resync(&mut self, focused: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (want, method) = {
            let d = &self.tab.read(cx).draft;
            (display_url(&d.url, &d.params), d.method)
        };
        let current = self.input.read(cx).value();
        if take_resync(focused, &mut self.own_last, current.as_ref(), &want) {
            let content = {
                let draft = self.tab.read(cx).draft.clone();
                let ws = self.workspace.read(cx);
                let scope = ws.send_scope(&self.tab, cx);
                content_with_tokens(&want, &draft, &scope)
            };
            self.input
                .update(cx, |s, cx| s.set_value(content, window, cx));
        }
        let ix = method_index(method);
        let shown = self.method.read(cx).selected_index(cx);
        if shown != Some(IndexPath::default().row(ix)) {
            self.method.update(cx, |s, cx| {
                s.set_selected_index(Some(IndexPath::default().row(ix)), window, cx)
            });
        }
    }

    /// Recompute the resolved-URL line, the token cards and the resolve problems, from one
    /// `resolve_with` call in the scope Send uses.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let draft = self.tab.read(cx).draft.clone();
        let ws = self.workspace.read(cx);
        let scope = ws.send_scope(&self.tab, cx);
        let auth = explain_auth(&draft, &scope);
        let folders = tab_folders(ws, &self.tab, cx);
        let collection = ws
            .collections
            .iter()
            .find(|c| c.group.tabs.contains(&self.tab));
        let environment = collection.and_then(|c| {
            c.active_env.as_ref().map(|env| {
                let state = c
                    .env_status
                    .as_ref()
                    .filter(|status| status.env == env.name)
                    .map(|status| &status.state);
                (env.name.as_str(), state)
            })
        });
        self.context_strip = strip_text(
            environment,
            &auth,
            &ws.history_scope(&self.tab, cx),
            &folders,
        );
        self.auth_chip = auth_chip(&auth, &folders);
        let env_name = environment.map(|(n, _)| n);
        let store = store_label(environment.and_then(|(_, s)| s));

        let resolved = preview::resolve(&draft, &scope);
        self.problems = resolved.problems.iter().map(problem_text).collect();
        if resolved.preview != self.preview && self.reveal.hide() {
            self.reveal_timer = None;
        }
        self.preview = resolved.preview;

        let text = display_url(&draft.url, &draft.params);
        let mut cards = HashMap::new();
        let mut looks = HashMap::new();
        let mut tips = HashMap::new();
        for (_, name) in token_ranges(&text, &draft, &scope) {
            let row = resolved.listing.rows.iter().find(|r| r.name == name);
            let model = CardModel::build(&name, row, &folders, env_name, store);
            let look = match (&model.value, &model.source) {
                (CardValue::Missing, _) => TokenLook::Missing,
                (CardValue::Dynamic, _) => TokenLook::Dynamic,
                (_, Some((_, chip))) => TokenLook::Filled(*chip),
                (_, None) => TokenLook::Missing,
            };
            tips.insert(
                name.clone(),
                SharedString::from(highlight::hover_text(&name, &draft, &scope, &folders)),
            );
            looks.insert(name.clone(), look);
            cards.insert(name, model);
        }
        *self.looks.borrow_mut() = looks;
        self.cards = cards;
        self.tips = tips;
        if self
            .card
            .as_ref()
            .is_some_and(|open| !self.cards.contains_key(&open.name))
        {
            self.card = None;
            self.editor = None;
        }
    }

    fn on_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tab.clone();
        if tab.read(cx).response.phase == Phase::Sending {
            self.workspace.update(cx, |w, cx| w.cancel(&tab, cx));
        } else {
            // The guarded entry point in the root view; refused sends show as problems here.
            window.dispatch_action(SendRequest.boxed_clone(), cx);
        }
    }

    /// Copy the resolved URL. Without `reveal`, each secret part is copied as `{{name}}`.
    /// With `reveal`, the first call shows the secrets on the line with a note and the
    /// second copies the real URL and re-masks; Escape, blur or 30 s re-mask without copying.
    pub fn copy_resolved(&mut self, reveal: bool, _window: &mut Window, cx: &mut Context<Self>) {
        if !reveal {
            if self.reveal.hide() {
                self.reveal_timer = None;
            }
            cx.write_to_clipboard(ClipboardItem::new_string(self.preview.masked_copy()));
            cx.notify();
            return;
        }
        match self.reveal.press() {
            RevealStep::Shown(generation) => {
                self.reveal_timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(REVEAL_TIMEOUT).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.reveal.expire(generation) {
                            cx.notify();
                        }
                    });
                }));
            }
            RevealStep::Copy => {
                self.reveal_timer = None;
                cx.write_to_clipboard(ClipboardItem::new_string(self.preview.unmasked()));
            }
        }
        cx.notify();
    }

    /// Focus left the bar (card included): close the card and re-mask the line.
    fn on_blur(&mut self, cx: &mut Context<Self>) {
        let closed = self.card.take().is_some();
        if closed {
            self.editor = None;
        }
        let hidden = self.reveal.hide();
        if hidden {
            self.reveal_timer = None;
        }
        if closed || hidden {
            cx.notify();
        }
    }

    /// A mouse press landed outside the open card: close it. A press on a token chip
    /// then opens that chip's card through its click.
    pub(super) fn close_card(&mut self, cx: &mut Context<Self>) {
        if self.card.take().is_some() {
            self.editor = None;
            cx.notify();
        }
    }

    /// Close the card, or re-mask a reveal. True if there was something to dismiss.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.card.take().is_some() {
            self.editor = None;
            self.input.update(cx, |s, cx| s.focus(window, cx));
            cx.notify();
            return true;
        }
        if self.reveal.hide() {
            self.reveal_timer = None;
            cx.notify();
            return true;
        }
        false
    }

    fn on_token_hover(&mut self, event: &InlineTokenHoverEvent, cx: &mut Context<Self>) {
        let name = event.token().id().to_string();
        if event.is_hovered() {
            if self.card.as_ref().is_none_or(|c| !c.pinned) {
                self.card = Some(OpenCard {
                    name,
                    bounds: event.bounds(),
                    pinned: false,
                });
                self.editor = None;
                cx.notify();
            }
        } else if self
            .card
            .as_ref()
            .is_some_and(|c| !c.pinned && c.name == name)
        {
            self.card = None;
            cx.notify();
        }
    }

    fn on_token_click(
        &mut self,
        event: &InlineTokenClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keyboard = matches!(event.click(), ClickEvent::Keyboard(_));
        self.open_card(
            event.token().id().to_string(),
            event.bounds(),
            keyboard,
            window,
            cx,
        );
    }

    /// Pin the card of `name` at `bounds`. Keyboard activation moves focus to its first
    /// button; a card with no buttons (a dynamic token) leaves focus in the URL field, so
    /// Escape still reaches the bar.
    fn open_card(
        &mut self,
        name: String,
        bounds: Bounds<Pixels>,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.card.as_ref().is_none_or(|c| c.name != name) {
            self.editor = None;
        }
        self.card = Some(OpenCard {
            name,
            bounds,
            pinned: true,
        });
        let has_button = self
            .card
            .as_ref()
            .and_then(|c| self.cards.get(&c.name))
            .is_some_and(|m| !m.actions().is_empty());
        if keyboard && has_button {
            window.focus(&self.card_focus, cx);
        }
        cx.notify();
    }

    /// A card button was pressed.
    fn card_action(&mut self, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.card.clone() else {
            return;
        };
        let request_scope = self
            .cards
            .get(&open.name)
            .is_some_and(CardModel::is_request_scope);
        match label {
            "Set value" => self.start_edit(&open.name, window, cx),
            "Edit value" if request_scope => self.start_edit(&open.name, window, cx),
            _ => {
                self.card = None;
                self.editor = None;
                cx.emit(UrlBarEvent::OpenVariables {
                    name: Some(open.name),
                });
                cx.notify();
            }
        }
    }

    /// Open the in-place editor on the request's own value of `name`.
    fn start_edit(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self
            .tab
            .read(cx)
            .draft
            .vars
            .iter()
            .find(|v| v.name == name)
            .map(|v| v.value.clone())
            .unwrap_or_default();
        let editor = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Value")
                .default_value(raw)
        });
        let sub = cx.subscribe_in(&editor, window, |this, editor, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let value = editor.read(cx).value().to_string();
                this.commit_edit(value, window, cx);
            }
        });
        editor.update(cx, |s, cx| s.focus(window, cx));
        self.editor = Some((editor, sub));
        cx.notify();
    }

    /// Write the request's own variable for the open card into the draft (unsaved).
    fn commit_edit(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.card.take() else {
            return;
        };
        self.editor = None;
        self.tab.update(cx, |t, cx| {
            t.edit(|d| set_request_var(&mut d.vars, &open.name, value), cx)
        });
        self.input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn piece_element(&self, i: usize, piece: &Piece, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let filled = style::filled_in_color(cx);
        let el = div().id(("url-piece", i)).flex_none().whitespace_nowrap();
        match piece {
            Piece::Text(t) => el
                .text_color(theme.muted_foreground)
                .child(t.clone())
                .into_any_element(),
            Piece::Filled { name, text } => {
                let el = el.text_color(filled).child(text.clone());
                match self.tips.get(name).cloned() {
                    Some(tip) => el
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                        .into_any_element(),
                    None => el.into_any_element(),
                }
            }
            Piece::Dynamic(t) => el
                .text_color(theme.info)
                .child(t.clone())
                .into_any_element(),
            Piece::Secret(s) if self.reveal.is_shown() => el
                .text_color(theme.warning)
                .child(s.reveal().to_string())
                .into_any_element(),
            Piece::Secret(_) => el
                .flex()
                .flex_row()
                .items_center()
                .gap(SPACE_1)
                .text_color(filled)
                .child(Icon::empty().path(LOCK_ICON))
                .child(MASK)
                .into_any_element(),
            Piece::Missing(n) => el
                .text_color(theme.danger)
                .underline()
                .text_decoration_color(theme.danger)
                .text_decoration_wavy()
                .child(format!("{{{{{n}}}}}"))
                .into_any_element(),
        }
    }

    fn resolved_line(&self, guarded: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, warning, danger, border) = (
            theme.muted_foreground,
            theme.warning,
            theme.danger,
            theme.border,
        );
        let mut url = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .text_sm();
        for (i, piece) in self.preview.pieces.iter().enumerate() {
            url = url.child(self.piece_element(i, piece, cx));
        }
        let chip = |id: &'static str, text: String, color: Hsla| {
            div()
                .id(id)
                .flex_none()
                .px(SPACE_1)
                .rounded(RADIUS_2)
                .border_1()
                .border_color(border)
                .text_xs()
                .text_color(color)
                .whitespace_nowrap()
                .child(text)
        };
        let problems = SharedString::from(self.problems.join("\n"));
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(SPACE_2)
            .px(SPACE_2)
            .min_w_0()
            .overflow_hidden()
            .child(url)
            .children(self.reveal.is_shown().then(|| {
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(warning)
                    .child(REVEAL_NOTE)
            }))
            .child(
                style::icon_button("url-copy", IconName::Copy, "Copy URL", None).on_click(
                    cx.listener(|this, _, window, cx| this.copy_resolved(false, window, cx)),
                ),
            )
            .children(self.preview.has_secret().then(|| {
                style::quiet("url-copy-secrets", "Copy with secrets", ButtonSize::Small).on_click(
                    cx.listener(|this, _, window, cx| this.copy_resolved(true, window, cx)),
                )
            }))
            .child(chip("auth-chip", self.auth_chip.clone(), muted))
            .children(problem_chip(&self.problems).map(|text| {
                chip("problem-chip", text, danger)
                    .tooltip(move |window, cx| Tooltip::new(problems.clone()).build(window, cx))
            }))
            .children(guarded.then(|| {
                chip("guard-badge", "Confirm before send".into(), warning)
                    .cursor_pointer()
                    .tooltip(|window, cx| {
                        Tooltip::new("Click to turn off confirm before send").build(window, cx)
                    })
                    .on_click(|_, window, cx| {
                        window.dispatch_action(ToggleConfirmSend.boxed_clone(), cx)
                    })
            }))
            .into_any_element()
    }

    fn url_input(&self, cx: &mut Context<Self>) -> Input {
        let looks = self.looks.clone();
        let weak = cx.entity().downgrade();
        let weak_click = weak.clone();
        Input::new(&self.input)
            .token(move |ctx, _, cx| {
                let look = looks.borrow().get(ctx.token().id().as_ref()).copied();
                let token = InputToken::new(ctx);
                match look {
                    Some(TokenLook::Filled(chip)) => token.text_color(style::chip_color(chip, cx)),
                    Some(TokenLook::Dynamic) => token.text_color(cx.theme().info),
                    Some(TokenLook::Missing) | None => {
                        let danger = cx.theme().danger;
                        token
                            .text_color(danger)
                            .underline()
                            .text_decoration_color(danger)
                            .text_decoration_wavy()
                    }
                }
            })
            .on_token_hover(move |event, _, cx| {
                let _ = weak.update(cx, |this, cx| this.on_token_hover(event, cx));
            })
            .on_token_click(move |event, window, cx| {
                let _ = weak_click.update(cx, |this, cx| this.on_token_click(event, window, cx));
            })
    }
}

/// The shortcut hint of `action`, formatted for the platform, if it is bound.
fn shortcut_hint(action: &dyn gpui::Action, window: &Window) -> Option<String> {
    let binding = window.highest_precedence_binding_for_action(action)?;
    let key = binding.keystrokes().first()?;
    Some(Kbd::format(key.as_keystroke()))
}

impl Render for UrlBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sending = self.tab.read(cx).response.phase == Phase::Sending;
        let guarded = guard_state(self.workspace.read(cx), &self.tab).1;
        let blocked = !self.problems.is_empty();
        let send_hint = shortcut_hint(&SendRequest, window);
        let save_hint = shortcut_hint(&SaveRequest, window);
        let label = |name: &str, hint: &Option<String>| match hint {
            Some(h) => format!("{name}  {h}"),
            None => name.to_string(),
        };
        let send = if sending {
            style::secondary("url-send", "Cancel", ButtonSize::Regular)
        } else {
            style::primary("url-send", label("Send", &send_hint), ButtonSize::Regular)
        }
        .tooltip(style::tooltip_text(
            if sending { "Cancel" } else { "Send" },
            send_hint.as_deref(),
        ));
        let send = style::disabled(send, blocked && !sending)
            .on_click(cx.listener(|this, _, window, cx| this.on_send(window, cx)));
        let save = style::secondary("url-save", label("Save", &save_hint), ButtonSize::Regular)
            .tooltip(style::tooltip_text("Save", save_hint.as_deref()))
            .on_click(|_, window, cx| window.dispatch_action(SaveRequest.boxed_clone(), cx));

        let card = self.card.clone().and_then(|open| {
            let model = self.cards.get(&open.name)?.clone();
            let editor = self.editor.as_ref().map(|(e, _)| e.clone());
            let focus = self.card_focus.clone();
            let el = card::render(&model, editor.as_ref(), &focus, cx);
            Some(
                deferred(
                    anchored()
                        .position(open.bounds.bottom_left())
                        .snap_to_window()
                        .child(div().pt(SPACE_1).child(el)),
                )
                .with_priority(1),
            )
        });
        let muted = cx.theme().muted_foreground;
        let resolved = self.resolved_line(guarded, cx);
        let url_input = self.url_input(cx);

        div()
            .key_context("UrlBar")
            .track_focus(&self.focus)
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.dismiss(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &DismissUrlBar, window, cx| {
                if !this.dismiss(window, cx) {
                    cx.propagate();
                }
            }))
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .py(SPACE_1)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(SPACE_2)
                    .px(SPACE_2)
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_none()
                            .w(METHOD_WIDTH)
                            .child(Select::new(&self.method).id("url-method")),
                    )
                    .child(div().flex_1().min_w_0().child(url_input))
                    .child(div().flex_none().child(save))
                    .child(div().flex_none().child(send)),
            )
            .child(resolved)
            .child(
                div()
                    .px(SPACE_2)
                    .text_xs()
                    .text_color(muted)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(self.context_strip.clone()),
            )
            .children(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[gpui::test]
    fn confirming_after_switching_tabs_aborts_instead_of_sending_the_hidden_tab(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::guard::{Answer, Next, after_prompt};
        use crate::settings::Settings;
        use gpui::AppContext as _;
        use std::sync::Arc;
        use wisp_storage::vault::MemoryStore;

        let workspace = cx.new(|cx| {
            Workspace::new(
                Settings::default(),
                None,
                None,
                Arc::new(MemoryStore::new()),
                cx,
            )
        });
        let (a, b) = workspace.update(cx, |w, cx| {
            let a = w.new_scratch_tab("https://a.test/".into(), cx);
            let b = w.new_scratch_tab("https://b.test/".into(), cx);
            w.activate_tab(0, cx);
            (a, b)
        });
        let (tab, confirmed, _) = workspace
            .read_with(cx, |w, _| active_guard_state(w))
            .unwrap();
        assert_eq!(tab, a);
        workspace.update(cx, |w, cx| w.activate_tab(1, cx));
        let (tab, current, guarded) = workspace
            .read_with(cx, |w, _| active_guard_state(w))
            .unwrap();
        assert_eq!(tab, b);
        assert_eq!(
            after_prompt(&confirmed, Some(&current), Answer::Confirm, guarded),
            Next::Abort
        );
    }

    #[test]
    fn metadata_preview_is_deterministic_and_uses_placeholder() {
        let draft = Request {
            url: "https://x.test/{{$uuid}}/{{missing}}".into(),
            ..Request::default()
        };
        let defaults = wisp_core::request::CollectionDefaults::default();
        let scope = Scope {
            collection: &defaults,
            folders: vec![],
            environment: None,
        };
        let a = preview_problems(&draft, &scope);
        let b = preview_problems(&draft, &scope);
        assert_eq!(a, b);
        assert!(!a.is_empty());
        assert!(a.iter().all(|l| !l.contains("uuid")));
        let d2 = Request {
            url: "https://x.test/{{$uuid}}".into(),
            ..Request::default()
        };
        assert!(preview_problems(&d2, &scope).is_empty());
    }

    #[test]
    fn strip_covers_history_scopes() {
        use wisp_core::resolve::{AuthApplication, AuthKind, Origin};
        let auth = AuthReport {
            kind: AuthKind::Bearer,
            origin: Some(Origin::Folder(0)),
            application: AuthApplication::None,
            fields: vec![],
        };
        let cases = [
            (
                HistoryScope::Records("users/get.toml".into()),
                "records under users/get.toml",
            ),
            (HistoryScope::NotRecorded, "scratch: not recorded"),
            (
                HistoryScope::Scratch,
                "scratch: recorded without a request link",
            ),
            (HistoryScope::OriginalMissing, "original request missing"),
            (HistoryScope::UrlEdited, "URL edited"),
            (HistoryScope::Off("disabled".into()), "off: disabled"),
            (HistoryScope::Pending, "history: pending"),
        ];
        for (scope, expected) in cases {
            let text = strip_text(None, &auth, &scope, &["users".into()]);
            assert!(text.contains(expected), "{text}");
            assert!(text.contains("Bearer, from folder users"));
        }
        assert!(
            strip_text(
                Some(("dev", Some(&EnvState::Error("ignored".into())))),
                &auth,
                &HistoryScope::Pending,
                &[]
            )
            .contains("dev (secrets failed)")
        );
    }

    #[test]
    fn untick_then_retick_while_focused_resyncs_both_times() {
        // Typed `a?x=1&y=2`: the own edit is recorded.
        let mut own = Some("a?x=1&y=2".to_string());
        // Untick y: outside edit overwrites.
        assert!(take_resync(true, &mut own, "a?x=1&y=2", "a?x=1"));
        // Re-tick y: want equals the old record, but must still overwrite.
        assert!(take_resync(true, &mut own, "a?x=1", "a?x=1&y=2"));
    }

    #[test]
    fn should_set_text_cases() {
        // Focused own edit with a trailing `&` is kept.
        assert!(!should_set_text(true, Some("a?x=1"), "a?x=1&", "a?x=1"));
        // Focused, a Params toggle changed the draft: overwrite.
        assert!(should_set_text(
            true,
            Some("a?x=1&y=2"),
            "a?x=1&y=2",
            "a?x=1"
        ));
        // Unfocused and equal: nothing.
        assert!(!should_set_text(false, None, "a", "a"));
        // Unfocused and different: overwrite, even if it matches own_last.
        assert!(should_set_text(false, Some("a"), "a&", "a"));
    }

    #[test]
    fn folders_are_every_directory_component() {
        assert!(folder_names(None).is_empty());
        assert!(folder_names(Some(&PathBuf::from("r.toml"))).is_empty());
        assert_eq!(
            folder_names(Some(&PathBuf::from("users/admin/get.toml"))),
            ["users", "admin"]
        );
    }

    #[test]
    fn problems_read_in_plain_words() {
        let p = Problem::UnresolvedVar {
            name: "orgId".into(),
            location: Location::Url,
        };
        assert_eq!(problem_text(&p), "{{orgId}} is not defined (URL)");
        let p = Problem::MissingPathParam { name: "id".into() };
        assert_eq!(problem_text(&p), "{id} has no value (path)");
        let p = Problem::UnresolvedVar {
            name: "k".into(),
            location: Location::Header("X-Key".into()),
        };
        assert_eq!(problem_text(&p), "{{k}} is not defined (header X-Key)");
    }

    #[test]
    fn method_index_matches_list() {
        assert_eq!(method_index(Method::Get), 0);
        assert_eq!(method_index(Method::Options), 6);
    }

    // ---- 205: resolved-URL preview, copy, token cards ----

    use super::preview::SecretText;
    use std::cell::RefCell as TestCell;
    use std::collections::HashMap as TestMap;
    use std::rc::Rc as TestRc;
    use wisp_core::request::{CollectionDefaults, Environment, FolderDefaults, KeyValue};
    use wisp_storage::collection::CollectionTree;

    const SECRET: &str = "s3cr3t-T0KEN/v";

    fn v(n: &str, val: &str) -> Var {
        Var {
            name: n.into(),
            value: val.into(),
        }
    }

    /// A tree with collection and `users` folder vars, and an environment.
    fn tree_and_env(secret: bool) -> (CollectionTree, Environment) {
        let mut defaults = CollectionDefaults::default();
        defaults.vars.push(v("scheme", "https"));
        defaults.vars.push(v("v", "collection-loses"));
        let mut folder = FolderDefaults::default();
        folder.vars.push(v("v", "2"));
        let mut folders = TestMap::new();
        folders.insert(PathBuf::from("users"), folder);
        let tree = CollectionTree {
            root: PathBuf::from("/c"),
            defaults,
            folders,
            nodes: vec![],
        };
        let env = Environment {
            name: "dev".into(),
            vars: vec![v("host", "api.example.test")],
            secrets: if secret {
                vec![v("tok", SECRET)]
            } else {
                vec![]
            },
        };
        (tree, env)
    }

    fn prepared_url(draft: &Request, tree: &CollectionTree, env: &Environment) -> String {
        let empty = CollectionDefaults::default();
        let input = wisp_service::plan::SendInput {
            draft,
            tab_path: Some(Path::new("users/get.toml")),
            origin: None,
            tree: Some(tree),
            empty_defaults: &empty,
            env: Some(env),
        };
        wisp_service::plan::prepare(&input, &mut Placeholder)
            .unwrap()
            .prepared
            .url
    }

    #[test]
    fn preview_equals_send_across_every_scope() {
        let (tree, env) = tree_and_env(false);
        let mut draft = Request {
            url: "{{scheme}}://{{host}}/v{{v}}/users/{{me}}".into(),
            ..Request::default()
        };
        draft.vars.push(v("me", "a b"));
        draft.params.push(KeyValue {
            name: "q".into(),
            value: "{{host}} x".into(),
            enabled: true,
        });
        let scope = tree.scope_for(Path::new("users/get.toml"), Some(&env));
        let r = preview::resolve(&draft, &scope);
        assert!(r.problems.is_empty());
        let sent = prepared_url(&draft, &tree, &env);
        assert_eq!(r.preview.unmasked(), sent);
        assert_eq!(r.preview.displayed(), sent);
        assert!(
            r.preview
                .pieces
                .iter()
                .any(|p| matches!(p, Piece::Filled { name, .. } if name == "host"))
        );
    }

    #[test]
    fn preview_equals_send_with_a_secret_and_never_shows_it() {
        let (tree, env) = tree_and_env(true);
        let mut draft = Request {
            url: "https://{{host}}/x/{id}".into(),
            ..Request::default()
        };
        draft.path.push(v("id", "{{tok}}"));
        draft.params.push(KeyValue {
            name: "key".into(),
            value: "{{tok}}".into(),
            enabled: true,
        });
        let scope = tree.scope_for(Path::new("users/get.toml"), Some(&env));
        let r = preview::resolve(&draft, &scope);
        let sent = prepared_url(&draft, &tree, &env);
        assert_eq!(r.preview.unmasked(), sent);
        let shown = r.preview.displayed();
        let copied = r.preview.masked_copy();
        for text in [&shown, &copied, &format!("{:?}", r.preview)] {
            assert!(!text.contains("s3cr3t"), "{text}");
            assert!(!text.contains("T0KEN"), "{text}");
        }
        assert!(copied.contains("{{tok}}"), "{copied}");
        assert!(shown.contains(MASK));
    }

    #[test]
    fn set_request_var_adds_or_updates() {
        let mut vars = vec![v("a", "1")];
        set_request_var(&mut vars, "a", "2".into());
        set_request_var(&mut vars, "b", "3".into());
        assert_eq!(vars, vec![v("a", "2"), v("b", "3")]);
    }

    #[test]
    fn chips_name_the_auth_source_and_problems() {
        use wisp_core::resolve::{AuthApplication, AuthKind, Origin};
        let auth = AuthReport {
            kind: AuthKind::Bearer,
            origin: Some(Origin::Folder(0)),
            application: AuthApplication::None,
            fields: vec![],
        };
        assert_eq!(
            auth_chip(&auth, &["users".into()]),
            "Auth: Bearer · folder users"
        );
        assert_eq!(problem_chip(&[]), None);
        assert_eq!(
            problem_chip(&["a".into(), "b".into(), "c".into()]).as_deref(),
            Some("a (+2 more)")
        );
    }

    #[test]
    fn owned_files_log_nothing() {
        for (file, src) in [
            ("url_bar.rs", include_str!("url_bar.rs")),
            ("preview.rs", include_str!("url_bar/preview.rs")),
            ("card.rs", include_str!("url_bar/card.rs")),
            ("highlight.rs", include_str!("../highlight.rs")),
        ] {
            for mac in [
                "tracing::",
                "trace!(",
                "debug!(",
                "info!(",
                "warn!(",
                "error!(",
            ] {
                // Split so this test's own text does not match itself.
                let needle = mac.to_string();
                let hits = src.matches(&needle).count();
                let own = if file == "url_bar.rs" { 1 } else { 0 };
                assert!(hits <= own, "{file} logs via {mac}");
            }
        }
    }

    #[gpui::test]
    fn activate_token_binding(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            bind_token_keys(cx);
            bind_token_keys(cx);
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let found: Vec<_> = keymap.bindings_for_action(&ActivateToken).collect();
            assert_eq!(found.len(), 1, "bound once per app");
            let ks = found[0].keystrokes()[0].as_keystroke();
            assert_eq!(ks.key, "enter");
            assert!(ks.modifiers.alt);
            let ctx = gpui::KeyContext::parse("UrlBar").unwrap();
            let input = gpui::KeyContext::parse("Input").unwrap();
            assert!(found[0].predicate().unwrap().eval(&[ctx, input]));
            assert!(
                !found[0]
                    .predicate()
                    .unwrap()
                    .eval(&[gpui::KeyContext::parse("Input").unwrap()])
            );
        });
    }

    fn bar_for(
        url: &str,
        cx: &mut gpui::TestAppContext,
    ) -> (
        gpui::WindowHandle<UrlBar>,
        Entity<UrlBar>,
        Entity<RequestTab>,
    ) {
        use crate::settings::Settings;
        use std::sync::Arc;
        use wisp_storage::vault::MemoryStore;
        cx.update(gpui_component::init);
        let workspace = cx.new(|cx| {
            Workspace::new(
                Settings::default(),
                None,
                None,
                Arc::new(MemoryStore::new()),
                cx,
            )
        });
        let tab = workspace.update(cx, |w, cx| w.new_scratch_tab(url.into(), cx));
        let ws = workspace.clone();
        let t = tab.clone();
        let window = cx.add_window(|window, cx| UrlBar::new(ws, t, window, cx));
        let bar = window.root(cx).unwrap();
        cx.run_until_parked();
        (window, bar, tab)
    }

    /// Put a known secret on the line, as an environment secret would.
    fn with_secret(bar: &Entity<UrlBar>, cx: &mut gpui::TestAppContext) {
        bar.update(cx, |b, _| {
            b.preview = Preview {
                pieces: vec![
                    Piece::Text("https://h.test/?key=".into()),
                    Piece::Secret(SecretText::new("tok", SECRET)),
                ],
                sendable: true,
            };
        });
    }

    fn clipboard(cx: &mut gpui::TestAppContext) -> Option<String> {
        cx.read_from_clipboard().and_then(|c| c.text())
    }

    #[gpui::test]
    fn copy_writes_secrets_as_names(cx: &mut gpui::TestAppContext) {
        let (window, bar, _) = bar_for("https://h.test/", cx);
        with_secret(&bar, cx);
        window
            .update(cx, |b, window, cx| b.copy_resolved(false, window, cx))
            .unwrap();
        assert_eq!(
            clipboard(cx).as_deref(),
            Some("https://h.test/?key={{tok}}")
        );
    }

    #[gpui::test]
    fn copy_with_secrets_reveals_first_and_copies_on_the_second_press(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, bar, _) = bar_for("https://h.test/", cx);
        with_secret(&bar, cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
        window
            .update(cx, |b, window, cx| b.copy_resolved(true, window, cx))
            .unwrap();
        assert_eq!(
            clipboard(cx).as_deref(),
            Some("before"),
            "first press only reveals"
        );
        assert!(bar.read_with(cx, |b, _| b.reveal.is_shown()));
        window
            .update(cx, |b, window, cx| b.copy_resolved(true, window, cx))
            .unwrap();
        assert_eq!(
            clipboard(cx).as_deref(),
            Some(format!("https://h.test/?key={SECRET}").as_str())
        );
        assert!(!bar.read_with(cx, |b, _| b.reveal.is_shown()), "re-masked");
    }

    #[gpui::test]
    fn reveal_remasks_after_thirty_seconds_and_on_escape(cx: &mut gpui::TestAppContext) {
        let (window, bar, _) = bar_for("https://h.test/", cx);
        with_secret(&bar, cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
        window
            .update(cx, |b, window, cx| b.copy_resolved(true, window, cx))
            .unwrap();
        cx.executor()
            .advance_clock(REVEAL_TIMEOUT - std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(bar.read_with(cx, |b, _| b.reveal.is_shown()));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        assert!(!bar.read_with(cx, |b, _| b.reveal.is_shown()));
        window
            .update(cx, |b, window, cx| b.copy_resolved(true, window, cx))
            .unwrap();
        let dismissed = window
            .update(cx, |b, window, cx| b.dismiss(window, cx))
            .unwrap();
        assert!(dismissed);
        assert!(!bar.read_with(cx, |b, _| b.reveal.is_shown()));
        assert_eq!(clipboard(cx).as_deref(), Some("before"), "nothing copied");
    }

    #[gpui::test]
    fn url_tokens_become_chips_and_cards(cx: &mut gpui::TestAppContext) {
        let (_, bar, _) = bar_for("https://h.test/{{gone}}/{{$uuid}}", cx);
        let names: Vec<String> = bar.read_with(cx, |b, cx| {
            b.input
                .read(cx)
                .tokens()
                .iter()
                .map(|t| t.token().id().to_string())
                .collect()
        });
        assert_eq!(names, ["gone", "$uuid"]);
        bar.read_with(cx, |b, _| {
            assert!(b.cards["gone"].is_missing());
            assert_eq!(b.looks.borrow()["gone"], TokenLook::Missing);
            assert_eq!(b.looks.borrow()["$uuid"], TokenLook::Dynamic);
            assert!(!b.preview.sendable);
        });
    }

    #[gpui::test]
    fn set_value_writes_the_request_variable_into_the_draft(cx: &mut gpui::TestAppContext) {
        let (window, bar, tab) = bar_for("https://h.test/{{gone}}", cx);
        window
            .update(cx, |b, window, cx| {
                b.open_card("gone".into(), Bounds::default(), true, window, cx);
                b.card_action("Set value", window, cx);
                assert!(b.editor.is_some());
                b.commit_edit("v1".into(), window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(
            tab.read_with(cx, |t, _| t.draft.vars.clone()),
            vec![v("gone", "v1")]
        );
        bar.read_with(cx, |b, _| {
            assert!(b.card.is_none());
            assert!(b.preview.sendable);
            assert_eq!(b.preview.unmasked(), "https://h.test/v1");
            assert!(b.problems.is_empty());
        });
    }

    #[gpui::test]
    fn edit_value_outside_the_request_opens_variables(cx: &mut gpui::TestAppContext) {
        let (window, bar, tab) = bar_for("https://h.test/{{r}}/{{c}}", cx);
        tab.update(cx, |t, cx| t.edit(|d| d.vars.push(v("r", "rv")), cx));
        cx.run_until_parked();
        let events = TestRc::new(TestCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|cx| {
            cx.subscribe(&bar, move |_, e: &UrlBarEvent, _| {
                sink.borrow_mut().push(e.clone())
            })
            .detach()
        });
        window
            .update(cx, |b, window, cx| {
                // A collection-scope card: Edit value goes to the Variables view.
                b.cards.insert(
                    "c".into(),
                    CardModel {
                        name: "c".into(),
                        value: CardValue::Plain("cv".into()),
                        source: Some(("collection".into(), ChipToken::Collection)),
                        shadowed: vec![],
                    },
                );
                b.open_card("c".into(), Bounds::default(), false, window, cx);
                b.card_action("Edit value", window, cx);
                assert!(b.card.is_none());
                // A request-scope card: Edit value edits in place; Open in Variables emits.
                b.open_card("r".into(), Bounds::default(), false, window, cx);
                b.card_action("Edit value", window, cx);
                assert!(b.editor.is_some());
                b.card_action("Open in Variables", window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(
            *events.borrow(),
            vec![
                UrlBarEvent::OpenVariables {
                    name: Some("c".into())
                },
                UrlBarEvent::OpenVariables {
                    name: Some("r".into())
                },
            ]
        );
    }

    #[gpui::test]
    fn keyboard_opens_the_card_and_escape_returns_to_the_url(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let (bar, vcx) = {
            use crate::settings::Settings;
            use std::sync::Arc;
            use wisp_storage::vault::MemoryStore;
            let workspace = cx.new(|cx| {
                Workspace::new(
                    Settings::default(),
                    None,
                    None,
                    Arc::new(MemoryStore::new()),
                    cx,
                )
            });
            let tab = workspace.update(cx, |w, cx| {
                w.new_scratch_tab("https://h.test/{{gone}}".into(), cx)
            });
            cx.add_window_view(|window, cx| UrlBar::new(workspace, tab, window, cx))
        };
        vcx.run_until_parked();
        let range = bar.update_in(vcx, |b, window, cx| {
            let range = b.input.read(cx).tokens()[0].range();
            b.input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.set_selected_range(range.clone(), cx);
            });
            range
        });
        assert_eq!(range, 15..23);
        vcx.run_until_parked();
        vcx.simulate_keystrokes("alt-enter");
        vcx.run_until_parked();
        bar.update_in(vcx, |b, window, _| {
            let card = b.card.clone().expect("alt-enter opens the card");
            assert_eq!(card.name, "gone");
            assert!(card.pinned);
            assert!(b.card_focus.is_focused(window), "focus moves into the card");
        });
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        bar.update_in(vcx, |b, window, cx| {
            assert!(b.card.is_none(), "escape closes the card");
            assert!(b.input.read(cx).focus_handle(cx).is_focused(window));
        });
    }

    fn view_for<'a>(
        url: &str,
        cx: &'a mut gpui::TestAppContext,
    ) -> (Entity<UrlBar>, &'a mut gpui::VisualTestContext) {
        use crate::settings::Settings;
        use std::sync::Arc;
        use wisp_storage::vault::MemoryStore;
        cx.update(gpui_component::init);
        let workspace = cx.new(|cx| {
            Workspace::new(
                Settings::default(),
                None,
                None,
                Arc::new(MemoryStore::new()),
                cx,
            )
        });
        let tab = workspace.update(cx, |w, cx| w.new_scratch_tab(url.into(), cx));
        let (bar, vcx) = cx.add_window_view(|window, cx| UrlBar::new(workspace, tab, window, cx));
        vcx.run_until_parked();
        (bar, vcx)
    }

    #[gpui::test]
    fn keyboard_card_on_a_dynamic_token_keeps_focus_and_closes_on_escape(
        cx: &mut gpui::TestAppContext,
    ) {
        let (bar, vcx) = view_for("https://h.test/{{$uuid}}", cx);
        bar.update_in(vcx, |b, window, cx| {
            let range = b.input.read(cx).tokens()[0].range();
            b.input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.set_selected_range(range, cx);
            });
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes("alt-enter");
        vcx.run_until_parked();
        bar.update_in(vcx, |b, window, cx| {
            assert_eq!(b.card.as_ref().map(|c| c.name.as_str()), Some("$uuid"));
            assert!(
                b.input.read(cx).focus_handle(cx).is_focused(window),
                "a card with no buttons leaves focus in the URL field"
            );
        });
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        bar.update_in(vcx, |b, window, cx| {
            assert!(b.card.is_none(), "escape closes the card");
            assert!(b.input.read(cx).focus_handle(cx).is_focused(window));
        });
    }

    #[gpui::test]
    fn a_pinned_card_closes_when_focus_leaves_the_bar(cx: &mut gpui::TestAppContext) {
        let (bar, vcx) = view_for("https://h.test/{{gone}}", cx);
        // Focus events only fire in an active window.
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        bar.update_in(vcx, |b, window, cx| {
            b.input.update(cx, |s, cx| s.focus(window, cx));
            b.open_card("gone".into(), Bounds::default(), false, window, cx);
        });
        vcx.run_until_parked();
        assert!(bar.read_with(vcx, |b, _| b.card.is_some()));
        bar.update_in(vcx, |b, window, cx| {
            assert!(
                b.focus.contains_focused(window, cx),
                "the URL field is inside the bar"
            );
        });
        vcx.update(|window, cx| {
            window.blur(cx);
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        assert!(
            bar.read_with(vcx, |b, _| b.card.is_none()),
            "focus leaving the bar closes the pinned card"
        );
    }
}
