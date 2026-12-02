//! Root layout: sidebar | (tab bar, disk banner, request pane / response pane).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::{
    AppContext as _, ClipboardItem, Context, DismissEvent, Entity, EntityId, FocusHandle,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement, PathPromptOptions,
    PromptLevel, Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription,
    Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::menu::AppMenuBar;
use gpui_component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_component::tab::{Tab, TabBar};
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme as _, GlobalState, IconName, Sizable as _};
use wisp_core::resolve::{VarListing, list_vars};

use crate::actions::{
    CancelRequest, ChooseCaFile, ClearCaFile, ClearHistory, CloseCollection, CloseTab, CopyAsCurl,
    CopyAsCurlSecrets, CopyResolvedUrl, DeleteRequest, FormatBody, KeepMine, NewCollection,
    NewEnvironment, NewFolder, NewRequest, NextTab, OpenCollection, OpenImport, OpenPalette,
    PrevTab, ReloadFromDisk, SaveAndClose, SaveRequest, SecretsFile, SecretsKeychain, SelectEnv1,
    SelectEnv2, SelectEnv3, SelectEnv4, SelectEnv5, SelectEnv6, SelectEnv7, SelectEnv8, SelectEnv9,
    SendRequest, ShareKeychainSecrets, ShowCookieJar, ShowExplain, ShowHistory, ShowVariables,
    SwitchCollection, SwitchEnvironment, ThemeDark, ThemeLight, ThemeSystem, ToggleConfirmSend,
    ToggleHistoryBodies, ToggleLayout, ToggleSidebar, ToggleSystemTrust, ToggleTheme,
};
use crate::guard::{self, Answer, Next};
use crate::menu::{self, MenuState};
use crate::palette::PaletteMode;
use crate::save_close::{self, ClosePrompt};
use crate::settings::{RECENT_LIMIT, SplitAxis, ThemeMode};
use crate::tab::ResponseSubTab;
use crate::tab::{DiskState, RequestTab};
use crate::theme;
use crate::ui::collections::CloseRequested;
use crate::ui::cookie_jar::CookieJarView;
use crate::ui::create::{self, NewEnvironmentView};
use crate::ui::history::HistoryView;
use crate::ui::import::ImportView;
use crate::ui::palette::PaletteView;
use crate::ui::request::RequestPane;
use crate::ui::response::ResponsePane;
use crate::ui::shell::{self, StatusInfo};
use crate::ui::sidebar::Sidebar;
use crate::ui::style;
use crate::ui::url_bar::UrlBarEvent;
use crate::ui::url_bar::{UrlBar, active_guard_state};
use crate::ui::variables::VariablesView;
use crate::ui::variables::model::Store;
use crate::vault::{BannerAction, EnvAction, PromptSpec};
use crate::workspace::{CloseStep, Workspace, WorkspaceEvent, close_step, confirmed_open};
use wisp_storage::vault::StoreKind;

/// Close `tab`, asking first when it holds unsaved changes. After the answer
/// the tab is looked up by entity: its index may have moved or it may be gone.
fn request_close_tab(
    ws: &Entity<Workspace>,
    tab: &Entity<RequestTab>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let (dirty, title) = {
        let t = tab.read(cx);
        (t.is_dirty(), t.title())
    };
    let active = window.has_active_prompt() || ws.read(cx).prompt_up;
    match close_step(dirty, active) {
        CloseStep::Nothing => {}
        CloseStep::Close => ws.update(cx, |w, cx| w.close_tab_entity(tab, cx)),
        CloseStep::Prompt => {
            ws.update(cx, |w, _| w.prompt_up = true);
            let can_save = ws
                .read(cx)
                .collections
                .iter()
                .any(|c| c.group.tabs.contains(tab));
            let prompt = ClosePrompt::Tab { can_save };
            let detail = if can_save {
                format!("\"{title}\" has unsaved changes.")
            } else {
                "Open a collection to save".into()
            };
            let answer = window.prompt(
                PromptLevel::Warning,
                "Close tab with unsaved changes?",
                Some(&detail),
                prompt.buttons(),
                cx,
            );
            let (ws, tab) = (ws.clone(), tab.clone());
            cx.spawn(async move |cx| {
                let button = answer.await.ok();
                ws.update(cx, |w, cx| {
                    if save_close::finish(prompt, button, std::slice::from_ref(&tab), w, cx) {
                        w.close_tab_entity(&tab, cx);
                    }
                });
            })
            .detach();
        }
    }
}

/// Views belonging to one open tab, created lazily on first render.
struct TabViews {
    url_bar: Entity<UrlBar>,
    request: Entity<RequestPane>,
    response: Entity<ResponsePane>,
    _sub: Subscription,
    _url_sub: Subscription,
}

/// The names the request uses that no layer sets, in listing order. Dynamic names (`$uuid`) are
/// never listed, so they never count.
pub(crate) fn missing_values(listing: &VarListing) -> Vec<String> {
    listing
        .rows
        .iter()
        .filter(|r| !r.used_at.is_empty() && r.winner.is_none())
        .map(|r| r.name.clone())
        .collect()
}

/// The prompt text for a send with missing values.
pub(crate) fn send_ask_text(missing: &[String]) -> String {
    format!("No value for: {}", missing.join(", "))
}

/// What the two buttons of the missing-values prompt do. Nothing is sent either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MissingAnswer {
    Cancel,
    OpenVariables,
}

pub(crate) fn missing_answer(pressed: Option<usize>) -> MissingAnswer {
    match pressed {
        Some(0) => MissingAnswer::OpenVariables,
        _ => MissingAnswer::Cancel,
    }
}

pub struct WorkspaceView {
    pub(crate) workspace: Entity<Workspace>,
    sidebar: Entity<Sidebar>,
    views: HashMap<EntityId, TabViews>,
    palette: Option<(Entity<PaletteView>, Subscription)>,
    import: Option<(Entity<ImportView>, Subscription)>,
    new_env: Option<(Entity<NewEnvironmentView>, Subscription)>,
    history: Option<(Entity<HistoryView>, Subscription)>,
    cookies: Option<(Entity<CookieJarView>, Subscription)>,
    /// The Variables view; while open it fills the main area in place of the request and response.
    variables: Option<(Entity<VariablesView>, Subscription)>,
    notice: Option<SharedString>,
    sidebar_shown: bool,
    /// The in-window menu bar on Windows and Linux; macOS uses the native one.
    menu_bar: Option<Entity<AppMenuBar>>,
    /// What the installed menus were built from.
    menu_state: Option<MenuState>,
    /// Collection roots and environments already offered the `suggest_confirm` hint this run.
    hint_shown: HashSet<(PathBuf, String)>,
    focus: FocusHandle,
    _workspace_sub: Subscription,
    _sidebar_sub: Subscription,
    _appearance: Subscription,
}

/// Narrowest request or response pane in the horizontal split, in px.
const MIN_PANE_WIDTH: f32 = 240.;
/// Shortest request or response pane in the vertical split, in px.
const MIN_PANE_HEIGHT: f32 = 140.;

/// Widest the sidebar may be: leaves 480 px for the main area, within 120..=480.
fn sidebar_max(window_width: f32) -> f32 {
    (window_width - 480.).clamp(120., 480.)
}

/// The OS appearance is followed only while the setting is `System`.
fn follows_system(mode: ThemeMode) -> bool {
    mode == ThemeMode::System
}

/// Focus must come back to the root only when it is unchanged since the
/// render that scheduled the check (so focus given to an element created
/// after that frame is never taken), no in-window prompt is up, and the
/// focused element is not part of the drawn tree (its view unmounted).
/// Future gpui-component Root dialogs/sheets/notifications need the same
/// guard as prompts.
fn should_reclaim(focus_unchanged: bool, prompt_active: bool, focus_in_tree: bool) -> bool {
    focus_unchanged && !prompt_active && !focus_in_tree
}

fn next_theme(mode: ThemeMode) -> ThemeMode {
    match mode {
        ThemeMode::System => ThemeMode::Light,
        ThemeMode::Light => ThemeMode::Dark,
        ThemeMode::Dark => ThemeMode::System,
    }
}

impl WorkspaceView {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sidebar = cx.new(|cx| Sidebar::new(workspace.clone(), window, cx));
        let _workspace_sub = cx.subscribe_in(&workspace, window, |this, _, event, window, cx| {
            match event {
                WorkspaceEvent::Notice(text) => this.notice = Some(text.clone()),
                WorkspaceEvent::Prompt(spec) => this.show_prompt(spec.clone(), window, cx),
                WorkspaceEvent::SuggestConfirm { root, env } => {
                    this.offer_guard(root.clone(), env.clone(), window, cx)
                }
                _ => {}
            }
            cx.notify();
        });
        let _sidebar_sub = cx.subscribe_in(
            &sidebar,
            window,
            |this, _, ev: &CloseRequested, window, cx| {
                if let Some(ix) = this.workspace.read(cx).coll_ix(&ev.0) {
                    this.close_collection_at(ix, window, cx);
                }
            },
        );
        let ws = workspace.clone();
        let _appearance = window.observe_window_appearance(move |window, cx| {
            let mode = ws.read(cx).settings.theme;
            if !follows_system(mode) {
                return;
            }
            theme::apply(mode, Some(window), cx);
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            workspace,
            sidebar,
            views: HashMap::new(),
            palette: None,
            import: None,
            new_env: None,
            history: None,
            cookies: None,
            variables: None,
            notice: None,
            sidebar_shown: true,
            menu_bar: (!cfg!(target_os = "macos")).then(|| AppMenuBar::new(cx)),
            menu_state: None,
            hint_shown: HashSet::new(),
            focus,
            _workspace_sub,
            _sidebar_sub,
            _appearance,
        }
    }

    fn open_palette(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        let palette = cx.new(|cx| PaletteView::new(self.workspace.clone(), mode, window, cx));
        let sub = cx.subscribe(&palette, |this, _, _: &DismissEvent, cx| {
            this.palette = None;
            cx.notify();
        });
        self.palette = Some((palette, sub));
        cx.notify();
    }

    fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| ImportView::new(self.workspace.clone(), window, cx));
        let sub = cx.subscribe(&dialog, |this, _, _: &DismissEvent, cx| {
            this.import = None;
            cx.notify();
        });
        self.import = Some((dialog, sub));
        cx.notify();
    }

    fn toggle_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history.take().is_none() {
            let panel = cx.new(|cx| HistoryView::new(self.workspace.clone(), window, cx));
            let sub = cx.subscribe(&panel, |this, _, _: &DismissEvent, cx| {
                this.history = None;
                cx.notify();
            });
            self.history = Some((panel, sub));
        }
        cx.notify();
    }

    /// Open the Variables view on the active request, preselecting `name`. When it is already
    /// open, only the selection changes.
    pub fn open_variables(
        &mut self,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.workspace.read(cx).active_tab();
        if let Some((view, _)) = &self.variables {
            view.update(cx, |v, cx| {
                if v.tab() != tab.as_ref() {
                    v.retarget(tab, window, cx);
                }
                v.select(name, window, cx)
            });
            return;
        }
        let view = cx.new(|cx| VariablesView::new(self.workspace.clone(), tab, name, window, cx));
        let sub = cx.subscribe(&view, |this, _, _: &DismissEvent, cx| {
            this.variables = None;
            cx.notify();
        });
        self.variables = Some((view, sub));
        cx.notify();
    }

    /// ⌘⇧V: open the view, or close it when it is open.
    fn toggle_variables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.variables {
            Some((view, _)) => {
                let view = view.clone();
                view.update(cx, |v, cx| v.close(window, cx));
            }
            None => self.open_variables(None, window, cx),
        }
    }

    #[cfg(test)]
    pub fn variables_view(&self) -> Option<Entity<VariablesView>> {
        self.variables.as_ref().map(|(v, _)| v.clone())
    }

    /// Ask the user, then run the action behind the button they pressed. Cancel runs nothing.
    fn show_prompt(&mut self, spec: PromptSpec, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_prompt() || self.workspace.read(cx).prompt_up {
            self.workspace.update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::Notice(
                    "Answer the open prompt first, then try again".into(),
                ))
            });
            return;
        }
        self.workspace.update(cx, |w, _| w.prompt_up = true);
        let buttons: Vec<&str> = spec.buttons.iter().map(String::as_str).collect();
        let answer = window.prompt(
            PromptLevel::Warning,
            &spec.title,
            Some(&spec.detail),
            &buttons,
            cx,
        );
        let ws = self.workspace.clone();
        cx.spawn(async move |_, cx| {
            let pressed = answer.await.ok();
            ws.update(cx, |w, cx| {
                w.prompt_up = false;
                if let Some(i) = pressed {
                    w.answer_prompt(&spec, i, cx);
                }
            });
        })
        .detach();
    }

    /// "Share keychain secrets with another folder": pick the folder, then confirm.
    fn on_share_secrets(&mut self, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).can_share_secrets() {
            self.workspace.update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::Notice(
                    "Not shared: keychain secrets are not enabled for this folder".into(),
                ))
            });
            return;
        }
        let ws = self.workspace.clone();
        cx.spawn(async move |_, cx| {
            let rx = cx.update(|cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: None,
                })
            });
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.first()
            {
                ws.update(cx, |w, cx| w.request_share(path.clone(), cx));
            }
        })
        .detach();
    }

    /// "Choose CA certificate file…": pick a file; the workspace loads it off the UI thread.
    fn on_choose_ca_file(&mut self, cx: &mut Context<Self>) {
        let ws = self.workspace.clone();
        cx.spawn(async move |_, cx| {
            let rx = cx.update(|cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: None,
                })
            });
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.first()
            {
                ws.update(cx, |w, cx| w.set_ca_file(path.clone(), cx));
            }
        })
        .detach();
    }

    /// The banners for the active collection's environment and kept-in-memory refresh tokens.
    fn env_banners(&self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let (banners, tokens) = {
            let w = self.workspace.read(cx);
            let banners = w
                .active_collection()
                .and_then(|c| c.env_status.as_ref())
                .map(|s| s.banners())
                .unwrap_or_default();
            (banners, w.token_banners.clone())
        };
        let strip = |text: String| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .bg(theme::banner_bg(cx.theme()))
                .text_color(cx.theme().foreground)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(div().flex_1().child(text))
        };
        let mut out = Vec::new();
        for (i, b) in banners.into_iter().enumerate() {
            let mut row = strip(b.text);
            if let Some(a) = b.action {
                let (label, action) = match a {
                    BannerAction::UseKeychain => {
                        ("Use keychain secrets…", EnvAction::Bind { retry: None })
                    }
                    BannerAction::SameCollectionMoved => (
                        "This is the same collection, moved",
                        EnvAction::PrepareRebind,
                    ),
                };
                row = row.child(
                    Button::new(("env-banner", i))
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let action = action.clone();
                            this.workspace
                                .update(cx, |w, cx| w.request_env_action(action, cx));
                        })),
                );
            }
            out.push(row);
        }
        out.extend(tokens.into_iter().map(strip));
        out
    }

    fn toggle_cookies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cookies.take().is_none() {
            let panel = cx.new(|cx| CookieJarView::new(self.workspace.clone(), window, cx));
            let sub = cx.subscribe(&panel, |this, _, _: &DismissEvent, cx| {
                this.cookies = None;
                cx.notify();
            });
            self.cookies = Some((panel, sub));
        }
        cx.notify();
    }

    fn on_clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((root, name)) = self.workspace.read(cx).active_collection().map(|c| {
            (
                c.tree.root.clone(),
                c.tree.root.file_name().map_or_else(
                    || c.tree.root.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                ),
            )
        }) else {
            self.workspace.update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::Notice("Open a collection first".into()))
            });
            return;
        };
        if window.has_active_prompt() || self.workspace.read(cx).prompt_up {
            return;
        }
        self.workspace.update(cx, |w, _| w.prompt_up = true);
        let answer = window.prompt(
            PromptLevel::Warning,
            "Clear history?",
            Some(&format!(
                "This removes all history for \"{name}\". It cannot be undone."
            )),
            &["Clear", "Cancel"],
            cx,
        );
        let ws = self.workspace.clone();
        cx.spawn(async move |_, cx| {
            let clear = matches!(answer.await, Ok(0));
            ws.update(cx, |w, cx| {
                w.prompt_up = false;
                // The collection captured before the prompt, if it is still open.
                if confirmed_open(clear, w.coll_ix(&root)).is_some() {
                    w.clear_history(root, cx);
                }
            });
        })
        .detach();
    }

    fn with_active(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Workspace, &Entity<RequestTab>, &mut Context<Workspace>),
    ) {
        self.workspace.update(cx, |w, cx| {
            if let Some(tab) = w.active_tab() {
                f(w, &tab, cx);
            }
        });
    }

    /// The one interactive send entry point: asks first when the target is guarded.
    fn on_send(&mut self, _: &SendRequest, window: &mut Window, cx: &mut Context<Self>) {
        let Some((tab, target, guarded)) = active_guard_state(self.workspace.read(cx)) else {
            return;
        };
        let missing = {
            let ws = self.workspace.read(cx);
            let draft = tab.read(cx).draft.clone();
            missing_values(&list_vars(&draft, &ws.send_scope(&tab, cx)))
        };
        if missing.is_empty() {
            self.send_guarded(tab, target, guarded, window, cx);
            return;
        }
        let first = missing.first().cloned();
        self.ask(
            ("Cannot send yet", &send_ask_text(&missing)),
            &["Open Variables", "Cancel"],
            true,
            window,
            cx,
            move |this, pressed, window, cx| match missing_answer(pressed) {
                MissingAnswer::Cancel => {}
                MissingAnswer::OpenVariables => this.open_variables(first, window, cx),
            },
        );
    }

    /// The existing guard confirmation, then the send.
    fn send_guarded(
        &mut self,
        tab: Entity<RequestTab>,
        target: guard::Target,
        guarded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if guarded {
            self.confirm_send(tab, target, window, cx);
        } else {
            self.send_now(&tab, cx);
        }
    }

    fn send_now(&mut self, tab: &Entity<RequestTab>, cx: &mut Context<Self>) {
        self.workspace.update(cx, |w, cx| {
            if let Err(e) = w.send(tab, cx)
                && crate::workspace::refused_body_message(&e).is_none()
            {
                let text = format!("Cannot send: {}", crate::workspace::describe_problems(&e));
                cx.emit(WorkspaceEvent::Notice(text.into()));
            }
        });
    }

    /// Show a prompt through `prompt_up`; `done` gets the pressed button (`None`: dismissed).
    /// False, with a notice, when another prompt is up.
    fn ask(
        &mut self,
        (title, detail): (&str, &str),
        buttons: &[&str],
        notify: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Option<usize>, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        if window.has_active_prompt() || self.workspace.read(cx).prompt_up {
            if notify {
                self.workspace.update(cx, |_, cx| {
                    cx.emit(WorkspaceEvent::Notice(
                        "Answer the open prompt first, then try again".into(),
                    ))
                });
            }
            return false;
        }
        self.workspace.update(cx, |w, _| w.prompt_up = true);
        let answer = window.prompt(PromptLevel::Warning, title, Some(detail), buttons, cx);
        cx.spawn_in(window, async move |this, cx| {
            let pressed = answer.await.ok();
            this.update_in(cx, |this, window, cx| {
                this.workspace.update(cx, |w, _| w.prompt_up = false);
                done(this, pressed, window, cx);
            })
            .ok();
        })
        .detach();
        true
    }

    fn confirm_send(
        &mut self,
        tab: Entity<RequestTab>,
        target: guard::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let env = target.env.clone().unwrap_or_default();
        let detail = {
            let d = &tab.read(cx).draft;
            format!(
                "{} {}",
                format!("{:?}", d.method).to_uppercase(),
                guard::host_of(&d.url)
            )
        };
        self.ask(
            (&format!("Send to {env}?"), &detail),
            &["Send", "Cancel"],
            true,
            window,
            cx,
            move |this, pressed, window, cx| {
                let answer = if pressed == Some(0) {
                    Answer::Confirm
                } else {
                    Answer::Cancel
                };
                let active = active_guard_state(this.workspace.read(cx));
                let guarded = active.as_ref().is_some_and(|a| a.2);
                let current = active.as_ref().map(|a| a.1.clone());
                match guard::after_prompt(&target, current.as_ref(), answer, guarded) {
                    Next::Send => {
                        if let Some((active, _, _)) = &active {
                            this.send_now(active, cx);
                        }
                    }
                    Next::Abort => {}
                    Next::Reprompt => {
                        if let Some((active, current, _)) = active {
                            this.confirm_send(active, current, window, cx);
                        }
                    }
                    Next::AbortChanged => this.workspace.update(cx, |_, cx| {
                        cx.emit(WorkspaceEvent::Notice(
                            "Environment changed; not sent".into(),
                        ))
                    }),
                }
            },
        );
    }

    /// Flip the guard of the active collection's active environment.
    fn toggle_guard(&mut self, cx: &mut Context<Self>) {
        self.set_guard(None, cx);
    }

    /// Set (`Some`) or flip (`None`) the guard of the active collection's active environment.
    fn set_guard(&mut self, force: Option<bool>, cx: &mut Context<Self>) {
        const SUFFIX: &str = "set per user; a renamed environment loses it";
        self.workspace.update(cx, |w, cx| {
            let ix = w.active_collection_ix();
            let env = ix
                .and_then(|i| w.collections.get(i))
                .and_then(|c| c.active_env.as_ref().map(|e| e.name.clone()));
            let (Some(ix), Some(env)) = (ix, env) else {
                cx.emit(WorkspaceEvent::Notice("Select an environment first".into()));
                return;
            };
            let Some(root) = w.collection_root(ix) else {
                return;
            };
            let apply = move |w: &mut Workspace, cx: &mut Context<Workspace>| {
                let Some(id) = w.coll_ix(&root).and_then(|i| w.known_collection_id(i)) else {
                    cx.emit(WorkspaceEvent::Notice(
                        "Could not create the collection id; guard not changed".into(),
                    ));
                    return;
                };
                let key = crate::settings::GuardKey {
                    collection_id: id,
                    environment: env.clone(),
                };
                let on = force.unwrap_or_else(|| !w.settings.confirm_send.contains(&key));
                w.update_settings(
                    |s| {
                        if on {
                            s.confirm_send.insert(key);
                        } else {
                            s.confirm_send.remove(&key);
                        }
                    },
                    cx,
                );
                let state = if on { "on" } else { "off" };
                cx.emit(WorkspaceEvent::Notice(
                    format!("Confirm before send is {state} for {env}; {SUFFIX}").into(),
                ));
            };
            if w.known_collection_id(ix).is_some() {
                apply(w, cx);
            } else {
                let root = w.collection_root(ix);
                if let Some(root) = root {
                    w.resolve_id_for_guard(root, cx, apply);
                }
            }
        });
    }

    /// The environment commits `suggest_confirm = true`: offer once per run to turn the guard on.
    fn offer_guard(
        &mut self,
        root: PathBuf,
        env: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = (root.clone(), env.clone());
        if self.hint_shown.contains(&key) {
            return;
        }
        let guarded = {
            let ws = self.workspace.read(cx);
            ws.coll_ix(&root).is_some_and(|ix| {
                guard::needs_confirm(
                    &ws.settings,
                    ws.known_collection_id(ix).as_deref(),
                    Some(&env),
                )
            })
        };
        if guarded {
            return;
        }
        let active = {
            let ws = self.workspace.read(cx);
            ws.coll_ix(&root) == ws.active_collection_ix()
        };
        if !active {
            return;
        }
        let shown = self.ask(
            (
                &format!("{env}: This environment suggests confirming sends. Enable?"),
                "The choice is yours and is stored per user.",
            ),
            &["Enable", "Not now"],
            false,
            window,
            cx,
            move |this, pressed, _, cx| {
                let still_active = {
                    let ws = this.workspace.read(cx);
                    ws.active_collection().is_some_and(|c| {
                        c.tree.root == root && c.active_env.as_ref().is_some_and(|e| e.name == env)
                    })
                };
                if pressed == Some(0) && still_active {
                    this.set_guard(Some(true), cx);
                }
            },
        );
        if shown {
            self.hint_shown.insert(key);
        }
    }

    fn on_save(&mut self, _: &SaveRequest, _: &mut Window, cx: &mut Context<Self>) {
        self.with_active(cx, |w, tab, cx| {
            if let Err(e) = w.save(tab, cx) {
                cx.emit(WorkspaceEvent::Notice(format!("Save failed: {e:#}").into()));
            }
        });
    }

    fn on_open_collection(&mut self, _: &OpenCollection, _: &mut Window, cx: &mut Context<Self>) {
        // Opening adds a collection beside the open ones; nothing is discarded.
        let ws = self.workspace.clone();
        cx.spawn(async move |_, cx| {
            let rx = cx.update(|cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: None,
                })
            });
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.first()
            {
                ws.update(cx, |w, cx| {
                    if let Err(e) = w.open_collection(path, cx) {
                        cx.emit(WorkspaceEvent::Notice(format!("Cannot open: {e:#}").into()));
                    }
                });
            }
        })
        .detach();
    }

    /// Open recent collection `ix`; a folder that is gone says so.
    fn open_recent(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(path) = self
            .workspace
            .read(cx)
            .settings
            .recent_collections
            .get(ix)
            .cloned()
        else {
            return;
        };
        if !path.is_dir() {
            self.notice("Not found", cx);
            return;
        }
        self.workspace.update(cx, |w, cx| {
            if let Err(e) = w.open_collection(&path, cx) {
                cx.emit(WorkspaceEvent::Notice(format!("Cannot open: {e:#}").into()));
            }
        });
    }

    fn on_new_collection(&mut self, _: &NewCollection, _: &mut Window, cx: &mut Context<Self>) {
        let ws = self.workspace.clone();
        cx.spawn(async move |_, cx| {
            let rx = cx.update(|cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Create".into()),
                })
            });
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.first()
            {
                let outcome =
                    create::collection_outcome(&wisp_storage::ops::create_collection(path));
                let (notice, open) = create::collection_notice(&outcome);
                ws.update(cx, |w, cx| {
                    if let Some(n) = notice {
                        cx.emit(WorkspaceEvent::Notice(n.into()));
                    }
                    if open && let Err(e) = w.open_collection(path, cx) {
                        cx.emit(WorkspaceEvent::Notice(format!("Cannot open: {e:#}").into()));
                    }
                });
            }
        })
        .detach();
    }

    fn on_new_environment(
        &mut self,
        _: &NewEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).active_collection_ix().is_none() {
            self.workspace.update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::Notice("Open a collection first".into()))
            });
            return;
        }
        if self.new_env.is_some() {
            return;
        }
        let dialog = cx.new(|cx| NewEnvironmentView::new(self.workspace.clone(), window, cx));
        let sub = cx.subscribe(&dialog, |this, _, _: &DismissEvent, cx| {
            this.new_env = None;
            cx.notify();
        });
        self.new_env = Some((dialog, sub));
        cx.notify();
    }

    fn on_close_collection(
        &mut self,
        _: &CloseCollection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.workspace.read(cx).active_collection_ix() else {
            self.workspace.update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::Notice("No collection is open".into()))
            });
            return;
        };
        self.close_collection_at(ix, window, cx);
    }

    /// Close collection `ix`, asking first when it has unsaved tabs. The palette action and
    /// the sidebar switcher both come through here.
    fn close_collection_at(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).collection_dirty(ix, cx) {
            self.workspace
                .update(cx, |w, cx| w.close_collection(ix, cx));
            return;
        }
        if window.has_active_prompt() || self.workspace.read(cx).prompt_up {
            return;
        }
        let Some(root) = self.workspace.read(cx).collection_root(ix) else {
            return;
        };
        self.workspace.update(cx, |w, _| w.prompt_up = true);
        let prompt = ClosePrompt::Collection;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Close collection with unsaved changes?",
            Some("Closing this collection closes its tabs."),
            prompt.buttons(),
            cx,
        );
        let ws = self.workspace.clone();
        cx.spawn(async move |_, cx| {
            let button = answer.await.ok();
            ws.update(cx, |w, cx| {
                let Some(ix) = w.coll_ix(&root) else {
                    w.prompt_up = false;
                    return;
                };
                let tabs = w.collections[ix].group.tabs.clone();
                if save_close::finish(prompt, button, &tabs, w, cx) {
                    w.close_collection(ix, cx);
                }
            });
        })
        .detach();
    }

    fn on_toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.workspace.update(cx, |w, cx| {
            let next = next_theme(w.settings.theme);
            w.update_settings(|s| s.theme = next, cx);
            next
        });
        theme::apply(mode, Some(window), cx);
        cx.notify();
    }

    fn set_theme(&mut self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace.update(cx, |w, cx| {
            w.update_settings(|s| s.theme = mode, cx);
        });
        theme::apply(mode, Some(window), cx);
        cx.notify();
    }

    fn notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        self.workspace
            .update(cx, |_, cx| cx.emit(WorkspaceEvent::Notice(text)));
    }

    /// Copy the active request as curl; `reveal` copies the secret values too.
    fn copy_curl(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.workspace.read(cx).active_tab() else {
            return;
        };
        let made = self.workspace.read(cx).curl_text(&tab, reveal, cx);
        match made {
            Ok(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let note = if reveal {
                    "Copied curl with secret values"
                } else {
                    "Copied curl (secrets masked)"
                };
                self.notice(note, cx);
            }
            Err(e) => {
                let text = format!("Cannot copy: {}", crate::workspace::describe_problems(&e));
                self.notice(text, cx);
            }
        }
    }

    fn on_copy_curl_secrets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.read(cx).active_tab().is_none() {
            return;
        }
        self.ask(
            (
                "Copy with secrets?",
                "This copies secret values to the clipboard",
            ),
            &["Copy", "Cancel"],
            true,
            window,
            cx,
            |this, pressed, _, cx| {
                if pressed == Some(0) {
                    this.copy_curl(true, cx);
                }
            },
        );
    }

    fn on_delete_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.workspace.read(cx).active_tab() else {
            return;
        };
        let (path, title) = {
            let t = tab.read(cx);
            (t.path.clone(), t.title().to_string())
        };
        let Some(path) = path else {
            self.notice("Only a saved request can be deleted", cx);
            return;
        };
        // The confirmation lives in the sidebar, so it must be showing.
        self.sidebar_shown = true;
        self.sidebar.update(cx, |s, cx| {
            s.confirm_delete_request(&path, &title, window, cx)
        });
        cx.notify();
    }

    /// Save, then close the tab only when the save worked.
    fn on_save_and_close(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.workspace.read(cx).active_tab() else {
            return;
        };
        let saved = self.workspace.update(cx, |w, cx| w.save(&tab, cx));
        match saved {
            Ok(()) => self
                .workspace
                .update(cx, |w, cx| w.close_tab_entity(&tab, cx)),
            Err(e) => self.notice(format!("Save failed: {e:#}"), cx),
        }
    }

    fn select_env_at(&mut self, ix: usize, cx: &mut Context<Self>) {
        let name = self
            .workspace
            .read(cx)
            .active_collection()
            .and_then(|c| c.environments.get(ix).cloned());
        let Some(name) = name else { return };
        let r = self
            .workspace
            .update(cx, |w, cx| w.set_environment(Some(&name), cx));
        if let Err(e) = r {
            self.notice(format!("Cannot switch environment: {e}"), cx);
        }
    }

    /// A store move from the menu or palette goes through the Variables view's Save-guarded
    /// `env_action`, opening the view first when it is closed.
    pub(crate) fn move_secrets(
        &mut self,
        to_keychain: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = if to_keychain {
            EnvAction::MoveToKeychain
        } else {
            EnvAction::MoveToFile { allow_drop: false }
        };
        if self.variables.is_none() {
            self.open_variables(None, window, cx);
        }
        if let Some((view, _)) = &self.variables {
            view.update(cx, |v, cx| v.env_action(action, cx));
        }
    }

    /// What the menus show now.
    fn menu_state(&self, cx: &Context<Self>) -> MenuState {
        let w = self.workspace.read(cx);
        let c = w.active_collection();
        MenuState {
            has_tab: w.active_tab().is_some(),
            has_collection: c.is_some(),
            can_share: w.can_share_secrets(),
            environments: c.map(|c| c.environments.clone()).unwrap_or_default(),
            active_env: c.and_then(|c| c.active_env.as_ref().map(|e| e.name.clone())),
            theme: w.settings.theme,
            sidebar: self.sidebar_shown,
            secrets: c.and_then(|c| match Store::of(c.env_status.as_ref()) {
                Store::File => Some(StoreKind::File),
                Store::Keychain | Store::Mixed => Some(StoreKind::Keychain),
                Store::Unbound | Store::Other => None,
            }),
            system_trust: w.settings.system_trust,
            history_bodies: w.settings.history_bodies,
            recent: w
                .settings
                .recent_collections
                .iter()
                .take(RECENT_LIMIT)
                .cloned()
                .collect(),
        }
    }

    /// Install the menus for the current state, once per change: the native menu bar
    /// and the model the in-window bar reads.
    fn sync_menus(&mut self, cx: &mut Context<Self>) {
        let state = self.menu_state(cx);
        if self.menu_state.as_ref() == Some(&state) {
            return;
        }
        cx.set_menus(menu::build(&state));
        GlobalState::global_mut(cx)
            .set_app_menus(menu::build(&state).into_iter().map(|m| m.owned()).collect());
        if let Some(bar) = &self.menu_bar {
            bar.update(cx, |b, cx| b.reload(cx));
        }
        self.menu_state = Some(state);
    }

    fn active_views(&self, cx: &Context<Self>) -> Option<&TabViews> {
        let tab = self.workspace.read(cx).active_tab()?;
        self.views.get(&tab.entity_id())
    }

    fn on_toggle_layout(&mut self, _: &ToggleLayout, _: &mut Window, cx: &mut Context<Self>) {
        self.workspace.update(cx, |w, cx| {
            w.update_settings(
                |s| {
                    s.split = match s.split {
                        SplitAxis::Vertical => SplitAxis::Horizontal,
                        SplitAxis::Horizontal => SplitAxis::Vertical,
                    }
                },
                cx,
            );
        });
        cx.notify();
    }

    /// Create the per-tab views the first time a tab is rendered and drop closed ones.
    fn tab_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tabs: Vec<_> = self.workspace.read(cx).all_tabs().cloned().collect();
        self.views
            .retain(|id, _| tabs.iter().any(|t| t.entity_id() == *id));
        for tab in tabs {
            if self.views.contains_key(&tab.entity_id()) {
                continue;
            }
            let w = self.workspace.clone();
            let url_bar = cx.new(|cx| UrlBar::new(w.clone(), tab.clone(), window, cx));
            let _url_sub =
                cx.subscribe_in(&url_bar, window, |this, _, ev: &UrlBarEvent, window, cx| {
                    let UrlBarEvent::OpenVariables { name } = ev;
                    this.open_variables(name.clone(), window, cx);
                });
            let views = TabViews {
                url_bar,
                _url_sub,
                request: cx.new(|cx| RequestPane::new(w.clone(), tab.clone(), window, cx)),
                response: cx.new(|cx| ResponsePane::new(w.clone(), tab.clone(), window, cx)),
                _sub: cx.subscribe(&tab, |_, _, _, cx| cx.notify()),
            };
            self.views.insert(tab.entity_id(), views);
        }
    }

    fn banner(&self, tab: &Entity<RequestTab>, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (text, keep, primary): (&str, &str, (&str, bool)) = match tab.read(cx).disk {
            DiskState::InSync => return None,
            DiskState::ChangedOnDisk => ("Changed on disk", "Keep mine", ("Reload", true)),
            DiskState::DeletedOnDisk => ("Deleted on disk", "Keep", ("Close", false)),
        };
        let reload = primary.1;
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .bg(theme::banner_bg(cx.theme()))
                .text_color(cx.theme().foreground)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(div().flex_1().child(text))
                .child(
                    Button::new("banner-primary")
                        .label(primary.0)
                        .on_click(cx.listener(move |_, _, window, cx| {
                            if reload {
                                window.dispatch_action(Box::new(ReloadFromDisk), cx);
                            } else {
                                window.dispatch_action(Box::new(CloseTab), cx);
                            }
                        })),
                )
                .child(Button::new("banner-keep").label(keep).on_click(cx.listener(
                    |_, _, window, cx| {
                        window.dispatch_action(Box::new(KeepMine), cx);
                    },
                ))),
        )
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tab_views(window, cx);
        self.sync_menus(cx);
        // The callback runs after this frame is drawn, so `contains_focused`
        // reflects the new tree; focus that moved meanwhile is left alone.
        let focus = self.focus.clone();
        let focused_at_render = window.focused(cx);
        window.on_next_frame(move |window, cx| {
            if should_reclaim(
                window.focused(cx) == focused_at_render,
                window.has_active_prompt(),
                focus.contains_focused(window, cx),
            ) {
                window.focus(&focus, cx);
            }
        });
        let (tabs, active, split) = {
            let w = self.workspace.read(cx);
            (w.tabs().to_vec(), w.active_tab_ix(), w.settings.split)
        };

        let (has_collection, recent) = {
            let w = self.workspace.read(cx);
            (
                w.active_collection().is_some(),
                w.settings.recent_collections.clone(),
            )
        };
        let empty_state = shell::show_empty_state(has_collection, !tabs.is_empty());
        let titles: Vec<Tab> = tabs
            .iter()
            .enumerate()
            .map(|(ix, t)| {
                let t = t.read(cx);
                let dirty = t.is_dirty();
                let ws = self.workspace.clone();
                let tab_entity = tabs[ix].clone();
                // Stop mouse-down so pressing × does not activate the tab first.
                let mut close_button = Button::new(("tab-close", ix))
                    .tab_stop(false)
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        request_close_tab(&ws, &tab_entity, window, cx);
                    });
                // A dirty tab's suffix group carries its own tooltip; a second one on the
                // button would win over it (gpui shows the last registered).
                if !shell::show_unsaved_dot(dirty, false) {
                    close_button = close_button.tooltip("Close tab");
                }
                let close = div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(close_button);
                let group = SharedString::from(format!("tab-{ix}"));
                let suffix = if shell::show_unsaved_dot(dirty, false) {
                    // The dot stands in for the close button until the pointer is on it.
                    let dot = div()
                        .w(style::SPACE_5)
                        .flex()
                        .justify_center()
                        .group_hover(group.clone(), |s| s.hidden())
                        .child(
                            div()
                                .size(style::SPACE_2)
                                .rounded(style::RADIUS_PILL)
                                .bg(style::unsaved_dot_color(cx)),
                        );
                    // The tooltip sits on the group, which stays under the pointer while the
                    // dot hides on hover. The close button has no tooltip of its own on a
                    // dirty tab, so this one is the only one and shows on the whole group.
                    div()
                        .id(("tab-suffix", ix))
                        .group(group.clone())
                        .tooltip(|window, cx| Tooltip::new("Unsaved changes").build(window, cx))
                        .flex()
                        .items_center()
                        .child(dot)
                        .child(div().hidden().group_hover(group, |s| s.flex()).child(close))
                } else {
                    div().id(("tab-suffix", ix)).child(close)
                };
                Tab::new().label(t.title()).suffix(suffix)
            })
            .collect();
        let ws = self.workspace.clone();
        let tab_bar = TabBar::new("tabs")
            .selected_index(active.unwrap_or(0))
            .on_click(move |ix, _, cx| {
                let ix = *ix;
                ws.update(cx, |w, cx| w.activate_tab(ix, cx));
            })
            .children(titles);

        let active_tab = active.and_then(|ix| tabs.get(ix).cloned());
        let content = match active_tab
            .as_ref()
            .and_then(|t| self.views.get(&t.entity_id()))
        {
            _ if self.variables.is_some() => div()
                .flex_1()
                .min_h_0()
                .children(self.variables.as_ref().map(|(v, _)| v.clone())),
            Some(v) => {
                let request = div()
                    .size_full()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(v.url_bar.clone())
                    .child(div().flex_1().min_h_0().child(v.request.clone()));
                let response = div()
                    .size_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(v.response.clone());
                let (group, min_pane) = match split {
                    SplitAxis::Vertical => (v_resizable("split-v"), MIN_PANE_HEIGHT),
                    SplitAxis::Horizontal => (h_resizable("split-h"), MIN_PANE_WIDTH),
                };
                let pane = || resizable_panel().size_range(px(min_pane)..px(f32::MAX));
                div().flex_1().min_h_0().child(
                    group
                        .child(pane().child(request))
                        .child(pane().child(response)),
                )
            }
            None if empty_state => {
                shell::empty_state(shell::recent_entries(&recent, |p| p.is_dir()), cx)
            }
            None => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child("No request open"),
        };

        let banner = active_tab.as_ref().and_then(|t| self.banner(t, cx));
        let env_banners = self.env_banners(cx);
        let main = div()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(tab_bar)
            .children(env_banners)
            .children(banner)
            .child(content);

        let mut layout = h_resizable("root");
        if self.sidebar_shown && !empty_state {
            layout = layout.child(
                resizable_panel()
                    .size(px(240.))
                    .size_range(px(120.)..px(sidebar_max(f32::from(window.viewport_size().width))))
                    .child(self.sidebar.clone()),
            );
        }
        let layout = layout.child(resizable_panel().child(main));
        let info = {
            let w = self.workspace.read(cx);
            let c = w.active_collection();
            StatusInfo {
                env: c.and_then(|c| c.active_env.as_ref().map(|e| e.name.clone())),
                system_trust: w.settings.system_trust,
                ca: w.settings.ca_bundle.clone(),
                history_off: c.is_none_or(|c| c.history_is_off()),
                history_bodies: w.settings.history_bodies,
                saved: shell::saved_at(
                    w.active_tab()
                        .and_then(|t| t.read(cx).path.clone())
                        .as_deref(),
                ),
            }
        };
        let collection_name = self
            .workspace
            .read(cx)
            .active_collection()
            .map(|c| shell::recent_label(&c.tree.root));
        let menu_state = self.menu_state(cx);
        let menu_bar = self
            .menu_bar
            .clone()
            .map(|bar| div().flex_none().child(bar).into_any_element());
        let top_bar = shell::top_bar(menu_bar, collection_name, info.env.clone(), &menu_state, cx);
        let status_bar = shell::status_bar(&info, cx);

        let overlay = self.palette.as_ref().map(|(p, _)| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(cx.theme().overlay)
                .flex()
                .justify_center()
                .pt(px(80.))
                .child(p.clone())
        });

        let import_overlay = self.import.as_ref().map(|(d, _)| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(cx.theme().overlay)
                .flex()
                .justify_center()
                .pt(px(60.))
                .child(d.clone())
        });

        let new_env_overlay = self.new_env.as_ref().map(|(d, _)| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(cx.theme().overlay)
                .flex()
                .justify_center()
                .pt(px(60.))
                .child(d.clone())
        });

        let history_overlay = self.history.as_ref().map(|(d, _)| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(cx.theme().overlay)
                .flex()
                .justify_center()
                .pt(px(60.))
                .child(d.clone())
        });

        let cookies_overlay = self.cookies.as_ref().map(|(d, _)| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(cx.theme().overlay)
                .flex()
                .justify_center()
                .pt(px(60.))
                .child(d.clone())
        });

        div()
            .id("wisp-root")
            .track_focus(&self.focus)
            .key_context("Wisp")
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::on_send))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_open_collection))
            .on_action(cx.listener(Self::on_new_collection))
            .on_action(cx.listener(Self::on_new_environment))
            .on_action(cx.listener(Self::on_close_collection))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_toggle_layout))
            .on_action(cx.listener(|this, _: &CancelRequest, _, cx| {
                this.with_active(cx, |w, tab, cx| w.cancel(tab, cx));
            }))
            .on_action(cx.listener(|this, _: &NewRequest, _, cx| {
                this.workspace
                    .update(cx, |w, cx| drop(w.new_scratch_tab(String::new(), cx)));
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                let active = this.workspace.read(cx).active_tab();
                if let Some(tab) = active {
                    request_close_tab(&this.workspace, &tab, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| {
                this.workspace.update(cx, |w, cx| {
                    if let Some(ix) = w.active_tab_ix() {
                        w.activate_tab((ix + 1) % w.tabs().len(), cx);
                    }
                });
            }))
            .on_action(cx.listener(|this, _: &PrevTab, _, cx| {
                this.workspace.update(cx, |w, cx| {
                    if let Some(ix) = w.active_tab_ix() {
                        w.activate_tab((ix + w.tabs().len() - 1) % w.tabs().len(), cx);
                    }
                });
            }))
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| {
                this.open_palette(PaletteMode::All, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenImport, window, cx| {
                if this.import.is_none() {
                    this.open_import(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowHistory, window, cx| {
                this.toggle_history(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowCookieJar, window, cx| {
                this.toggle_cookies(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowVariables, window, cx| {
                this.toggle_variables(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShareKeychainSecrets, _, cx| {
                this.on_share_secrets(cx);
            }))
            .on_action(cx.listener(|this, _: &ClearHistory, window, cx| {
                this.on_clear_history(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleConfirmSend, _, cx| {
                this.toggle_guard(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleHistoryBodies, _, cx| {
                this.workspace.update(cx, |w, cx| {
                    let on = !w.settings.history_bodies;
                    w.update_settings(|s| s.history_bodies = on, cx);
                    let text = if on {
                        "Response bodies will be stored in history"
                    } else {
                        "Response bodies will not be stored in history"
                    };
                    cx.emit(WorkspaceEvent::Notice(text.into()));
                });
            }))
            .on_action(cx.listener(|this, _: &ToggleSystemTrust, _, cx| {
                this.workspace.update(cx, |w, cx| w.toggle_system_trust(cx));
            }))
            .on_action(cx.listener(|this, _: &ChooseCaFile, _, cx| {
                this.on_choose_ca_file(cx);
            }))
            .on_action(cx.listener(|this, _: &ClearCaFile, _, cx| {
                this.workspace.update(cx, |w, cx| w.clear_ca_file(cx));
            }))
            .on_action(cx.listener(|this, _: &SwitchCollection, window, cx| {
                this.open_palette(PaletteMode::Collections, window, cx);
            }))
            .on_action(cx.listener(|this, _: &shell::OpenRecent1, _, cx| this.open_recent(0, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent2, _, cx| this.open_recent(1, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent3, _, cx| this.open_recent(2, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent4, _, cx| this.open_recent(3, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent5, _, cx| this.open_recent(4, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent6, _, cx| this.open_recent(5, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent7, _, cx| this.open_recent(6, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent8, _, cx| this.open_recent(7, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent9, _, cx| this.open_recent(8, cx)))
            .on_action(cx.listener(|this, _: &shell::OpenRecent10, _, cx| this.open_recent(9, cx)))
            .on_action(cx.listener(|this, _: &SwitchEnvironment, window, cx| {
                this.open_palette(PaletteMode::Environments, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ReloadFromDisk, _, cx| {
                this.with_active(cx, |w, tab, cx| w.reload_from_disk(tab, cx));
            }))
            .on_action(cx.listener(|this, _: &KeepMine, _, cx| {
                this.with_active(cx, |w, tab, cx| w.keep_mine(tab, cx));
            }))
            .on_action(cx.listener(|this, _: &NewFolder, window, cx| {
                this.sidebar_shown = true;
                this.sidebar
                    .update(cx, |s, cx| s.begin_create(true, window, cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FormatBody, window, cx| {
                let editor = this
                    .active_views(cx)
                    .map(|v| v.request.read(cx).body_editor().clone());
                if let Some(editor) = editor {
                    editor.update(cx, |b, cx| b.format(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ShowExplain, _, cx| {
                let pane = this.active_views(cx).map(|v| v.response.clone());
                if let Some(pane) = pane {
                    pane.update(cx, |p, cx| p.select_sub_tab(ResponseSubTab::Explain, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &CopyResolvedUrl, window, cx| {
                let bar = this.active_views(cx).map(|v| v.url_bar.clone());
                if let Some(bar) = bar {
                    bar.update(cx, |b, cx| b.copy_resolved(false, window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &CopyAsCurl, _, cx| this.copy_curl(false, cx)))
            .on_action(cx.listener(|this, _: &CopyAsCurlSecrets, window, cx| {
                this.on_copy_curl_secrets(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteRequest, window, cx| {
                this.on_delete_request(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveAndClose, _, cx| {
                this.on_save_and_close(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.sidebar_shown = !this.sidebar_shown;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ThemeSystem, window, cx| {
                this.set_theme(ThemeMode::System, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ThemeLight, window, cx| {
                this.set_theme(ThemeMode::Light, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ThemeDark, window, cx| {
                this.set_theme(ThemeMode::Dark, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SecretsKeychain, window, cx| {
                this.move_secrets(true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SecretsFile, window, cx| {
                    this.move_secrets(false, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &SelectEnv1, _, cx| this.select_env_at(0, cx)))
            .on_action(cx.listener(|this, _: &SelectEnv2, _, cx| this.select_env_at(1, cx)))
            .on_action(cx.listener(|this, _: &SelectEnv3, _, cx| this.select_env_at(2, cx)))
            .on_action(cx.listener(|this, _: &SelectEnv4, _, cx| this.select_env_at(3, cx)))
            .on_action(cx.listener(|this, _: &SelectEnv5, _, cx| this.select_env_at(4, cx)))
            .on_action(cx.listener(|this, _: &SelectEnv6, _, cx| this.select_env_at(5, cx)))
            .on_action(cx.listener(|this, _: &SelectEnv7, _, cx| this.select_env_at(6, cx)))
            .on_action(cx.listener(|this, _: &SelectEnv8, _, cx| this.select_env_at(7, cx)))
            .on_action(cx.listener(|this, _: &SelectEnv9, _, cx| this.select_env_at(8, cx)))
            .child(top_bar)
            .child(div().flex_1().min_h_0().child(layout))
            .child(status_bar)
            .children(self.notice.clone().map(|n| {
                div()
                    .id("notice")
                    .px_2()
                    .py_1()
                    .bg(cx.theme().secondary)
                    .child(n)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }))
            }))
            .children(overlay)
            .children(import_overlay)
            .children(new_env_overlay)
            .children(history_overlay)
            .children(cookies_overlay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_max_is_240_at_the_minimum_window() {
        assert_eq!(sidebar_max(720.), 240.);
    }

    #[test]
    fn sidebar_max_caps_at_480_on_wide_windows() {
        assert_eq!(sidebar_max(1600.), 480.);
    }

    #[test]
    fn sidebar_max_never_drops_below_120() {
        assert_eq!(sidebar_max(300.), 120.);
    }

    #[test]
    fn reclaims_when_focus_is_on_nothing() {
        assert!(should_reclaim(true, false, false));
    }

    #[test]
    fn keeps_focus_inside_the_tree() {
        assert!(!should_reclaim(true, false, true));
    }

    #[test]
    fn leaves_focus_that_moved_since_render() {
        assert!(!should_reclaim(false, false, false));
    }

    #[test]
    fn leaves_focus_while_prompt_active() {
        assert!(!should_reclaim(true, true, false));
    }

    #[test]
    fn appearance_followed_only_for_system() {
        assert!(follows_system(ThemeMode::System));
        assert!(!follows_system(ThemeMode::Light));
        assert!(!follows_system(ThemeMode::Dark));
    }

    #[test]
    fn theme_cycles_system_light_dark() {
        assert_eq!(next_theme(ThemeMode::System), ThemeMode::Light);
        assert_eq!(next_theme(ThemeMode::Light), ThemeMode::Dark);
        assert_eq!(next_theme(ThemeMode::Dark), ThemeMode::System);
    }

    use wisp_core::resolve::{Location, VarEntry, VarRow, VarSource};

    fn row(name: &str, used: bool, set: bool) -> VarRow {
        VarRow {
            name: name.into(),
            used_at: if used {
                vec![Location::Url]
            } else {
                Vec::new()
            },
            winner: set.then(|| VarEntry {
                source: VarSource::Request,
                raw: "v".into(),
                sent: Some("v".into()),
                secret: false,
            }),
            shadowed: Vec::new(),
        }
    }

    #[test]
    fn send_ask_none_missing_when_every_used_name_has_a_value() {
        let l = VarListing {
            rows: vec![row("a", true, true), row("unused", false, false)],
        };
        assert!(missing_values(&l).is_empty());
    }

    #[test]
    fn send_ask_lists_the_used_names_with_no_value() {
        let l = VarListing {
            rows: vec![
                row("a", true, false),
                row("b", true, true),
                row("c", true, false),
            ],
        };
        let m = missing_values(&l);
        assert_eq!(m, ["a", "c"]);
        assert_eq!(send_ask_text(&m), "No value for: a, c");
        assert_eq!(send_ask_text(&m[..1]), "No value for: a");
    }

    #[test]
    fn send_ask_ignores_dynamic_names() {
        use wisp_core::request::CollectionDefaults;
        use wisp_core::request::Request;
        use wisp_core::resolve::Scope;
        let req = Request {
            url: "http://x.test/{{$uuid}}/{{$timestamp}}".into(),
            ..Request::default()
        };
        let defaults = CollectionDefaults::default();
        let scope = Scope {
            collection: &defaults,
            folders: Vec::new(),
            environment: None,
        };
        assert!(missing_values(&list_vars(&req, &scope)).is_empty());
    }

    #[test]
    fn send_ask_buttons_map_to_open_variables_and_cancel_only() {
        assert_eq!(missing_answer(Some(0)), MissingAnswer::OpenVariables);
        assert_eq!(missing_answer(Some(1)), MissingAnswer::Cancel);
        assert_eq!(missing_answer(Some(2)), MissingAnswer::Cancel);
        assert_eq!(missing_answer(None), MissingAnswer::Cancel);
    }
}
