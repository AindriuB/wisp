//! The window frame: top bar, status bar and the first-run empty state.
//!
//! The logic (what the status bar says, which recent entries show, when the empty state
//! appears) is plain functions so it is tested without a window. The views only lay it out
//! and run existing actions.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui::{
    AnyElement, Context, InteractiveElement as _, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, actions, div,
};
use gpui_component::menu::DropdownMenu as _;
use gpui_component::{ActiveTheme as _, IconName};

use crate::actions::{
    NewCollection, OpenCollection, OpenImport, OpenPalette, ShowHistory, ShowVariables,
    SwitchCollection, SwitchEnvironment,
};
use crate::menu::{self, Act, Entry, MenuState};
use crate::settings::RECENT_LIMIT;
use crate::ui::root::WorkspaceView;
use crate::ui::style::{self, ButtonSize};

actions!(
    wisp,
    [
        OpenRecent1,
        OpenRecent2,
        OpenRecent3,
        OpenRecent4,
        OpenRecent5,
        OpenRecent6,
        OpenRecent7,
        OpenRecent8,
        OpenRecent9,
        OpenRecent10
    ]
);

/// The action that opens recent collection `ix` (0-based), for `ix < RECENT_LIMIT`.
pub fn open_recent_action(ix: usize) -> Option<Box<dyn gpui::Action>> {
    Some(match ix {
        0 => Box::new(OpenRecent1),
        1 => Box::new(OpenRecent2),
        2 => Box::new(OpenRecent3),
        3 => Box::new(OpenRecent4),
        4 => Box::new(OpenRecent5),
        5 => Box::new(OpenRecent6),
        6 => Box::new(OpenRecent7),
        7 => Box::new(OpenRecent8),
        8 => Box::new(OpenRecent9),
        9 => Box::new(OpenRecent10),
        _ => return None,
    })
}

/// What a recent collection is called: its folder name, else the whole path.
pub fn recent_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// One recent collection as the empty state and the menu show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentEntry {
    pub path: PathBuf,
    pub label: String,
    /// False when the folder is gone: the row says "Not found" and offers Remove.
    pub found: bool,
}

/// The recent list, capped at [`RECENT_LIMIT`], each entry checked with `exists`.
pub fn recent_entries(recent: &[PathBuf], exists: impl Fn(&Path) -> bool) -> Vec<RecentEntry> {
    recent
        .iter()
        .take(RECENT_LIMIT)
        .map(|p| RecentEntry {
            label: recent_label(p),
            found: exists(p),
            path: p.clone(),
        })
        .collect()
}

/// The empty state shows with no collection open and no tab to show.
pub fn show_empty_state(has_collection: bool, has_tabs: bool) -> bool {
    !has_collection && !has_tabs
}

/// A tab shows the unsaved dot instead of its close button until hovered.
pub fn show_unsaved_dot(dirty: bool, hovered: bool) -> bool {
    dirty && !hovered
}

/// The command search field's text.
pub fn search_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Search commands ⌘K"
    } else {
        "Search commands Ctrl+K"
    }
}

pub fn env_text(env: Option<&str>) -> String {
    env.unwrap_or("No environment").to_string()
}

/// System trust on or off, and the extra CA file's name when there is one.
pub fn trust_text(system_trust: bool, ca: Option<&Path>) -> String {
    let base = if system_trust {
        "System trust on"
    } else {
        "System trust off"
    };
    match ca.and_then(Path::file_name) {
        Some(n) => format!("{base}, CA {}", n.to_string_lossy()),
        None => base.to_string(),
    }
}

/// History writing: on, off for this collection, or on with response bodies not stored.
pub fn history_text(off: bool, bodies: bool) -> &'static str {
    match (off, bodies) {
        (true, _) => "History off",
        (false, true) => "History on",
        (false, false) => "History on, bodies off",
    }
}

/// "Saved HH:MM" in local time, or "Not saved".
pub fn saved_text(saved: Option<SystemTime>) -> String {
    saved_text_in(saved, &chrono::Local)
}

/// `saved_text` in a given zone, so tests do not depend on the machine's.
fn saved_text_in<Tz: chrono::TimeZone>(saved: Option<SystemTime>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    match saved {
        Some(t) => format!(
            "Saved {}",
            chrono::DateTime::<chrono::Utc>::from(t)
                .with_timezone(tz)
                .format("%H:%M")
        ),
        None => "Not saved".into(),
    }
}

/// When the file behind a tab was last written.
pub fn saved_at(path: Option<&Path>) -> Option<SystemTime> {
    std::fs::metadata(path?).ok()?.modified().ok()
}

/// Everything the status bar says, left to right; the version is added by the view.
pub struct StatusInfo {
    pub env: Option<String>,
    pub system_trust: bool,
    pub ca: Option<PathBuf>,
    pub history_off: bool,
    pub history_bodies: bool,
    pub saved: Option<SystemTime>,
}

pub fn status_parts(i: &StatusInfo) -> [String; 4] {
    [
        env_text(i.env.as_deref()),
        trust_text(i.system_trust, i.ca.as_deref()),
        history_text(i.history_off, i.history_bodies).to_string(),
        saved_text(i.saved),
    ]
}

pub fn version_text() -> String {
    format!("Wisp {}", env!("CARGO_PKG_VERSION"))
}

/// Run `action` through the window so the root's handler does what the menu would.
fn run(
    action: impl Fn() -> Box<dyn gpui::Action> + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    move |_, window, cx| window.dispatch_action(action(), cx)
}

enum SettingsItem {
    Separator,
    Action {
        label: &'static str,
        action: Box<dyn gpui::Action>,
        checked: Option<bool>,
        disabled: bool,
    },
}

/// The Wisp > Settings items from the one menu model.
fn settings_items(state: &MenuState) -> Vec<SettingsItem> {
    let model = menu::model();
    let Some(Entry::Submenu { entries, .. }) =
        model.iter().find(|m| m.name == "Wisp").and_then(|m| {
            m.entries
                .iter()
                .find(|e| matches!(e, Entry::Submenu { .. }))
        })
    else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|e| match e {
            Entry::Separator => Some(SettingsItem::Separator),
            Entry::Item {
                label,
                act: Act::Cmd(id),
                enabled,
                check,
            } => Some(SettingsItem::Action {
                label,
                action: crate::ui::palette::action_for(*id),
                checked: check.map(|c| menu::is_checked(c, state)),
                disabled: !menu::is_enabled(*enabled, state),
            }),
            _ => None,
        })
        .collect()
}

fn text_button(id: &'static str, label: impl Into<SharedString>) -> gpui_component::button::Button {
    style::quiet(id, label, ButtonSize::Small)
}

/// The top bar. `menu_bar` is the in-window menu on Windows and Linux.
pub fn top_bar(
    menu_bar: Option<AnyElement>,
    collection: Option<String>,
    env: Option<String>,
    state: &MenuState,
    cx: &mut Context<WorkspaceView>,
) -> gpui::Div {
    let items = settings_items(state);
    let settings = style::icon_button("top-settings", IconName::Settings, "Settings", None)
        .dropdown_menu(move |mut m, _, _| {
            for it in &items {
                m = match it {
                    SettingsItem::Separator => m.separator(),
                    SettingsItem::Action {
                        label,
                        action,
                        checked: Some(c),
                        disabled,
                    } => {
                        m.menu_with_check_and_disabled(*label, *c, action.boxed_clone(), *disabled)
                    }
                    SettingsItem::Action {
                        label,
                        action,
                        disabled,
                        ..
                    } => m.menu_with_disabled(*label, action.boxed_clone(), *disabled),
                };
            }
            m
        });
    let search = div()
        .id("top-search")
        .flex_1()
        .min_w_0()
        .h(style::BUTTON_HEIGHT_SMALL)
        .flex()
        .items_center()
        .px(style::SPACE_2)
        .rounded(style::RADIUS_2)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .text_color(cx.theme().muted_foreground)
        .text_sm()
        .cursor_pointer()
        .on_click(cx.listener(|_, _, window, cx| window.dispatch_action(Box::new(OpenPalette), cx)))
        .child(search_hint());
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(style::SPACE_2)
        .px(style::SPACE_2)
        .py(style::SPACE_1)
        .border_b_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().sidebar)
        .children(menu_bar)
        .child(
            text_button(
                "top-collection",
                collection.unwrap_or("No collection".into()),
            )
            .tooltip("Switch collection")
            .on_click(run(|| Box::new(SwitchCollection))),
        )
        .child(
            text_button("top-env", env_text(env.as_deref()))
                .tooltip("Switch environment")
                .on_click(run(|| Box::new(SwitchEnvironment))),
        )
        .child(text_button("top-vars", "Variables").on_click(run(|| Box::new(ShowVariables))))
        .child(text_button("top-history", "History").on_click(run(|| Box::new(ShowHistory))))
        .child(text_button("top-import", "Import").on_click(run(|| Box::new(OpenImport))))
        .child(search)
        .child(settings)
}

/// The status bar: the parts, then the version at the right.
pub fn status_bar(info: &StatusInfo, cx: &mut Context<WorkspaceView>) -> gpui::Div {
    let muted = cx.theme().muted_foreground;
    let mut bar = div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(style::SPACE_4)
        .px(style::SPACE_3)
        .py(style::SPACE_1)
        .border_t_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().sidebar)
        .text_xs()
        .text_color(muted);
    for part in status_parts(info) {
        bar = bar.child(div().child(part));
    }
    bar.child(div().flex_1()).child(div().child(version_text()))
}

/// "Start with a collection": three buttons (one primary) and the recent list.
pub fn empty_state(recent: Vec<RecentEntry>, cx: &mut Context<WorkspaceView>) -> gpui::Div {
    let muted = cx.theme().muted_foreground;
    let buttons = div()
        .flex()
        .flex_row()
        .gap(style::SPACE_2)
        .child(
            style::primary("empty-new", "New collection", ButtonSize::Regular)
                .on_click(run(|| Box::new(NewCollection))),
        )
        .child(
            style::secondary("empty-open", "Open folder", ButtonSize::Regular)
                .on_click(run(|| Box::new(OpenCollection))),
        )
        .child(
            style::secondary(
                "empty-import",
                "Import (Postman or OpenAPI)",
                ButtonSize::Regular,
            )
            .on_click(run(|| Box::new(OpenImport))),
        );
    let has_recent = !recent.is_empty();
    let mut list = div()
        .flex()
        .flex_col()
        .gap(style::SPACE_1)
        .w(style::SPACE_6 * 15.);
    for (ix, e) in recent.into_iter().enumerate() {
        let path = e.path.clone();
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(style::SPACE_2)
            .child(div().child(e.label.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(muted)
                    .child(e.path.to_string_lossy().into_owned()),
            );
        if e.found {
            row = row.child(
                style::quiet(("recent-open", ix), "Open", ButtonSize::Small).on_click(run(
                    // recent_entries caps at RECENT_LIMIT and open_recent_action covers
                    // 0..RECENT_LIMIT, so ix is always in range.
                    move || open_recent_action(ix).expect("ix < RECENT_LIMIT"),
                )),
            );
        } else {
            row = row
                .child(div().text_xs().text_color(muted).child("Not found"))
                .child(
                    style::quiet(("recent-remove", ix), "Remove", ButtonSize::Small).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let path = path.clone();
                            this.workspace.update(cx, |w, cx| {
                                w.update_settings(
                                    |s| s.recent_collections.retain(|p| *p != path),
                                    cx,
                                )
                            });
                        }),
                    ),
                );
        }
        list = list.child(row);
    }
    let mut col = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(style::SPACE_4)
        .child(div().text_xl().child("Start with a collection"))
        .child(buttons);
    if has_recent {
        col = col
            .child(div().text_sm().text_color(muted).child("Recent"))
            .child(list);
    }
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .child(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn info() -> StatusInfo {
        StatusInfo {
            env: None,
            system_trust: true,
            ca: None,
            history_off: false,
            history_bodies: true,
            saved: None,
        }
    }

    #[test]
    fn history_states() {
        assert_eq!(history_text(false, true), "History on");
        assert_eq!(history_text(true, true), "History off");
        assert_eq!(history_text(true, false), "History off");
        assert_eq!(history_text(false, false), "History on, bodies off");
    }

    #[test]
    fn trust_states_and_ca_file_name_only() {
        assert_eq!(trust_text(true, None), "System trust on");
        assert_eq!(trust_text(false, None), "System trust off");
        assert_eq!(
            trust_text(true, Some(Path::new("/secret/dir/corp.pem"))),
            "System trust on, CA corp.pem"
        );
    }

    #[test]
    fn saved_time_text() {
        assert_eq!(saved_text(None), "Not saved");
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(86_400 * 3 + 14 * 3600 + 2 * 60 + 59);
        assert_eq!(saved_text_in(Some(t), &chrono::Utc), "Saved 14:02");
        let plus2 = chrono::FixedOffset::east_opt(2 * 3600).unwrap();
        assert_eq!(saved_text_in(Some(t), &plus2), "Saved 16:02");
        assert_eq!(
            saved_text_in(Some(SystemTime::UNIX_EPOCH), &chrono::Utc),
            "Saved 00:00"
        );
        assert!(saved_text(Some(t)).starts_with("Saved "));
    }

    #[test]
    fn status_parts_carry_env_or_none_and_no_path() {
        let mut i = info();
        let p = status_parts(&i);
        assert_eq!(p[0], "No environment");
        i.env = Some("dev".into());
        i.ca = Some("/home/me/ca.pem".into());
        let p = status_parts(&i);
        assert_eq!(p[0], "dev");
        assert!(p.iter().all(|s| !s.contains("/home")));
    }

    #[test]
    fn version_comes_from_cargo() {
        assert_eq!(
            version_text(),
            format!("Wisp {}", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn empty_state_only_without_a_collection() {
        assert!(show_empty_state(false, false));
        assert!(!show_empty_state(true, false));
        assert!(!show_empty_state(true, true));
        // A scratch request stays visible.
        assert!(!show_empty_state(false, true));
    }

    #[test]
    fn recent_list_is_capped_and_ordered() {
        let paths: Vec<PathBuf> = (0..12).map(|i| format!("/c{i}").into()).collect();
        let e = recent_entries(&paths, |_| true);
        assert_eq!(e.len(), RECENT_LIMIT);
        assert_eq!(e[0].label, "c0");
        assert!(e.iter().all(|r| r.found));
    }

    #[test]
    fn recent_update_order_dedupe_and_cap() {
        let mut r = Vec::new();
        for p in ["/a", "/b", "/c", "/a"] {
            crate::settings::push_recent(&mut r, Path::new(p));
        }
        assert_eq!(r, [PathBuf::from("/a"), "/c".into(), "/b".into()]);
        for i in 0..20 {
            crate::settings::push_recent(&mut r, Path::new(&format!("/n{i}")));
        }
        assert_eq!(r.len(), RECENT_LIMIT);
        assert_eq!(r[0], PathBuf::from("/n19"));
    }

    #[test]
    fn missing_path_is_marked_not_found() {
        let paths: Vec<PathBuf> = vec!["/here".into(), "/gone".into()];
        let e = recent_entries(&paths, |p| p == Path::new("/here"));
        assert!(e[0].found);
        assert!(!e[1].found);
        assert_eq!(e[1].path, PathBuf::from("/gone"));
    }

    #[test]
    fn tab_dot_only_when_dirty_and_not_hovered() {
        assert!(show_unsaved_dot(true, false));
        assert!(!show_unsaved_dot(true, true));
        assert!(!show_unsaved_dot(false, false));
        assert!(!show_unsaved_dot(false, true));
    }

    #[test]
    fn recent_actions_cover_the_cap() {
        assert!((0..RECENT_LIMIT).all(|i| open_recent_action(i).is_some()));
        assert!(open_recent_action(RECENT_LIMIT).is_none());
    }
}
