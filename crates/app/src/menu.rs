//! The menu bar as data, and the one place it becomes GPUI menus.
//!
//! `model` is the menus (menu, item label, action, enabled rule). `build` renders it into
//! `gpui::Menu` values for both the macOS `set_menus` call and the Windows/Linux in-window
//! `AppMenuBar` (through `GlobalState::set_app_menus`). Shortcut hints are not stored here: GPUI
//! reads them from the key bindings registered in `actions::bind_keys`.

use gpui::{Menu, MenuItem, OsAction};
use wisp_storage::vault::StoreKind;

use crate::actions::{self, Quit};
use crate::palette::CommandId;
use crate::settings::ThemeMode;
use crate::ui::palette::action_for;

/// What an item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// A palette command: the palette finds the same action.
    Cmd(CommandId),
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Quit,
    #[cfg(target_os = "macos")]
    Hide,
    #[cfg(target_os = "macos")]
    HideOthers,
    #[cfg(target_os = "macos")]
    ShowAll,
}

/// When an item is available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enabled {
    Always,
    /// A request tab is open.
    Tab,
    /// A collection is open.
    Collection,
    /// The open collection's root may share its keychain secrets.
    CanShare,
}

/// A check mark the item shows while its setting holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Sidebar,
    Theme(ThemeMode),
    Secrets(StoreKind),
    SystemTrust,
    HistoryBodies,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Separator,
    Item {
        label: &'static str,
        act: Act,
        enabled: Enabled,
        check: Option<Check>,
    },
    Submenu {
        label: &'static str,
        entries: Vec<Entry>,
    },
    /// The environments, the first nine with their shortcuts.
    Environments,
    /// The recent collections, as the empty state lists them.
    Recent,
    /// The macOS Services menu.
    #[cfg(target_os = "macos")]
    Services,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuDef {
    pub name: &'static str,
    pub entries: Vec<Entry>,
}

/// What the menus depend on. Menus are rebuilt when it changes.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuState {
    pub has_tab: bool,
    pub has_collection: bool,
    pub can_share: bool,
    pub environments: Vec<String>,
    pub active_env: Option<String>,
    pub theme: ThemeMode,
    pub sidebar: bool,
    /// Where the active environment keeps its secrets, when known.
    pub secrets: Option<StoreKind>,
    pub system_trust: bool,
    pub history_bodies: bool,
    /// Recent collections, most recent first.
    pub recent: Vec<std::path::PathBuf>,
}

impl Default for MenuState {
    fn default() -> Self {
        Self {
            has_tab: false,
            has_collection: false,
            can_share: false,
            environments: Vec::new(),
            active_env: None,
            theme: ThemeMode::System,
            sidebar: true,
            secrets: None,
            system_trust: true,
            history_bodies: true,
            recent: Vec::new(),
        }
    }
}

fn item(label: &'static str, id: CommandId, enabled: Enabled) -> Entry {
    Entry::Item {
        label,
        act: Act::Cmd(id),
        enabled,
        check: None,
    }
}

fn checked(label: &'static str, id: CommandId, enabled: Enabled, check: Check) -> Entry {
    Entry::Item {
        label,
        act: Act::Cmd(id),
        enabled,
        check: Some(check),
    }
}

fn plain(label: &'static str, act: Act, enabled: Enabled) -> Entry {
    Entry::Item {
        label,
        act,
        enabled,
        check: None,
    }
}

fn sub(label: &'static str, entries: Vec<Entry>) -> Entry {
    Entry::Submenu { label, entries }
}

/// The menus, in order. Not in the table: Recent, Duplicate, Find in response, Compare with
/// previous and Zoom (no capability yet).
pub fn model() -> Vec<MenuDef> {
    use CommandId as C;
    use Enabled::{Always, CanShare, Collection, Tab};
    let file = vec![
        item("New request", C::NewRequest, Always),
        item("New folder…", C::NewFolder, Collection),
        item("New collection…", C::NewCollection, Always),
        item("Open collection…", C::OpenCollection, Always),
        sub("Recent", vec![Entry::Recent]),
        item("Switch collection…", C::SwitchCollection, Always),
        Entry::Separator,
        item("Import…", C::Import, Always),
        item("Reload from disk", C::ReloadFromDisk, Tab),
        Entry::Separator,
        item("Close tab", C::CloseTab, Tab),
        item("Close collection", C::CloseCollection, Collection),
    ];
    let edit = vec![
        plain("Undo", Act::Undo, Always),
        plain("Redo", Act::Redo, Always),
        Entry::Separator,
        plain("Cut", Act::Cut, Always),
        plain("Copy", Act::Copy, Always),
        plain("Paste", Act::Paste, Always),
        Entry::Separator,
        item("Format body", C::FormatBody, Tab),
    ];
    let request = vec![
        item("Send", C::Send, Tab),
        item("Save", C::Save, Tab),
        item("Save and close tab", C::SaveAndClose, Tab),
        Entry::Separator,
        item("Explain", C::Explain, Tab),
        item("Copy resolved URL", C::CopyResolvedUrl, Tab),
        item("Copy as curl", C::CopyAsCurl, Tab),
        item("Copy as curl with secrets…", C::CopyAsCurlSecrets, Tab),
        Entry::Separator,
        item("Delete…", C::DeleteRequest, Tab),
    ];
    let environment = vec![
        Entry::Environments,
        item("Switch environment…", C::SwitchEnvironment, Collection),
        Entry::Separator,
        item("Variables…", C::Variables, Always),
        item("New environment…", C::NewEnvironment, Collection),
        Entry::Separator,
        sub(
            "Secrets storage",
            vec![
                checked(
                    "Keychain",
                    C::SecretsKeychain,
                    Collection,
                    Check::Secrets(StoreKind::Keychain),
                ),
                checked(
                    "File",
                    C::SecretsFile,
                    Collection,
                    Check::Secrets(StoreKind::File),
                ),
                Entry::Separator,
                item("Share keychain secrets…", C::ShareSecrets, CanShare),
            ],
        ),
    ];
    let view = vec![
        checked("Sidebar", C::ToggleSidebar, Always, Check::Sidebar),
        item("Layout", C::ToggleLayout, Always),
        Entry::Separator,
        item("History", C::ShowHistory, Always),
        item("Cookies", C::ShowCookieJar, Always),
        Entry::Separator,
        sub(
            "Theme",
            vec![
                checked(
                    "System",
                    C::ThemeSystem,
                    Always,
                    Check::Theme(ThemeMode::System),
                ),
                checked(
                    "Light",
                    C::ThemeLight,
                    Always,
                    Check::Theme(ThemeMode::Light),
                ),
                checked("Dark", C::ThemeDark, Always, Check::Theme(ThemeMode::Dark)),
                Entry::Separator,
                item("Next theme", C::ToggleTheme, Always),
            ],
        ),
    ];
    let mut wisp = vec![
        sub(
            "Settings…",
            vec![
                checked(
                    "Trust the system certificate store",
                    C::ToggleSystemTrust,
                    Always,
                    Check::SystemTrust,
                ),
                item("Choose CA certificate file…", C::ChooseCaFile, Always),
                item("Clear CA certificate file", C::ClearCaFile, Always),
                Entry::Separator,
                item(
                    "Confirm before send (this environment)",
                    C::ToggleConfirmSend,
                    Collection,
                ),
                checked(
                    "Store response bodies in history",
                    C::ToggleHistoryBodies,
                    Always,
                    Check::HistoryBodies,
                ),
                item("Clear history…", C::ClearHistory, Collection),
            ],
        ),
        Entry::Separator,
    ];
    #[cfg(target_os = "macos")]
    wisp.extend([
        Entry::Services,
        Entry::Separator,
        plain("Hide Wisp", Act::Hide, Always),
        plain("Hide Others", Act::HideOthers, Always),
        plain("Show All", Act::ShowAll, Always),
        Entry::Separator,
    ]);
    wisp.push(plain("Quit Wisp", Act::Quit, Always));
    vec![
        MenuDef {
            name: "Wisp",
            entries: wisp,
        },
        MenuDef {
            name: "File",
            entries: file,
        },
        MenuDef {
            name: "Edit",
            entries: edit,
        },
        MenuDef {
            name: "Request",
            entries: request,
        },
        MenuDef {
            name: "Environment",
            entries: environment,
        },
        MenuDef {
            name: "View",
            entries: view,
        },
    ]
}

/// Every command a menu item runs, in menu order.
#[cfg(test)]
pub fn commands(menus: &[MenuDef]) -> Vec<CommandId> {
    fn walk(entries: &[Entry], out: &mut Vec<CommandId>) {
        for e in entries {
            match e {
                Entry::Item {
                    act: Act::Cmd(id), ..
                } => out.push(*id),
                Entry::Submenu { entries, .. } => walk(entries, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for m in menus {
        walk(&m.entries, &mut out);
    }
    out
}

pub(crate) fn is_enabled(rule: Enabled, state: &MenuState) -> bool {
    match rule {
        Enabled::Always => true,
        Enabled::Tab => state.has_tab,
        Enabled::Collection => state.has_collection,
        Enabled::CanShare => state.can_share,
    }
}

pub(crate) fn is_checked(check: Check, state: &MenuState) -> bool {
    match check {
        Check::Sidebar => state.sidebar,
        Check::Theme(m) => state.theme == m,
        Check::Secrets(k) => state.secrets == Some(k),
        Check::SystemTrust => state.system_trust,
        Check::HistoryBodies => state.history_bodies,
    }
}

fn action_item(label: &str, act: Act) -> MenuItem {
    use gpui_component::input as i;
    match act {
        Act::Cmd(id) => MenuItem::Action {
            name: label.to_string().into(),
            action: action_for(id),
            os_action: None,
            checked: false,
            disabled: false,
        },
        Act::Undo => MenuItem::os_action(label.to_string(), i::Undo, OsAction::Undo),
        Act::Redo => MenuItem::os_action(label.to_string(), i::Redo, OsAction::Redo),
        Act::Cut => MenuItem::os_action(label.to_string(), i::Cut, OsAction::Cut),
        Act::Copy => MenuItem::os_action(label.to_string(), i::Copy, OsAction::Copy),
        Act::Paste => MenuItem::os_action(label.to_string(), i::Paste, OsAction::Paste),
        Act::Quit => MenuItem::action(label.to_string(), Quit),
        #[cfg(target_os = "macos")]
        Act::Hide => MenuItem::action(label.to_string(), actions::HideApp),
        #[cfg(target_os = "macos")]
        Act::HideOthers => MenuItem::action(label.to_string(), actions::HideOthers),
        #[cfg(target_os = "macos")]
        Act::ShowAll => MenuItem::action(label.to_string(), actions::ShowAll),
    }
}

fn build_entries(entries: &[Entry], state: &MenuState) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for e in entries {
        match e {
            Entry::Separator => out.push(MenuItem::separator()),
            Entry::Item {
                label,
                act,
                enabled,
                check,
            } => out.push(
                action_item(label, *act)
                    .disabled(!is_enabled(*enabled, state))
                    .checked(check.is_some_and(|c| is_checked(c, state))),
            ),
            Entry::Submenu { label, entries } => out.push(MenuItem::submenu(
                Menu::new(*label).items(build_entries(entries, state)),
            )),
            Entry::Environments => out.extend(environment_items(state)),
            Entry::Recent => out.extend(recent_items(state)),
            #[cfg(target_os = "macos")]
            Entry::Services => out.push(MenuItem::os_submenu(
                "Services",
                gpui::SystemMenuType::Services,
            )),
        }
    }
    out
}

/// One item per environment (the first nine pick with ⌘1…⌘9), or a disabled hint when there
/// is none.
fn environment_items(state: &MenuState) -> Vec<MenuItem> {
    if state.environments.is_empty() {
        return vec![
            MenuItem::action("No environments", actions::SwitchEnvironment).disabled(true),
        ];
    }
    state
        .environments
        .iter()
        .take(9)
        .enumerate()
        .filter_map(|(ix, name)| {
            let action = actions::select_env_action(ix)?;
            Some(MenuItem::Action {
                name: name.clone().into(),
                action,
                os_action: None,
                checked: state.active_env.as_deref() == Some(name.as_str()),
                disabled: false,
            })
        })
        .collect()
}

/// One item per recent collection, or a disabled hint when there is none.
fn recent_items(state: &MenuState) -> Vec<MenuItem> {
    if state.recent.is_empty() {
        return vec![
            MenuItem::action("No recent collections", actions::OpenCollection).disabled(true),
        ];
    }
    state
        .recent
        .iter()
        .enumerate()
        .filter_map(|(ix, p)| {
            let action = crate::ui::shell::open_recent_action(ix)?;
            Some(MenuItem::Action {
                name: crate::ui::shell::recent_label(p).into(),
                action,
                os_action: None,
                checked: false,
                disabled: false,
            })
        })
        .collect()
}

/// The GPUI menus for `state`. Build twice for the two consumers: `Menu` is not `Clone`.
pub fn build(state: &MenuState) -> Vec<Menu> {
    model()
        .iter()
        .map(|m| Menu::new(m.name).items(build_entries(&m.entries, state)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(entries: &[Entry], out: &mut Vec<&'static str>) {
        for e in entries {
            match e {
                Entry::Item { label, .. } => out.push(label),
                Entry::Submenu { label, entries } => {
                    out.push(label);
                    labels(entries, out);
                }
                _ => {}
            }
        }
    }

    fn all_labels(name: &str) -> Vec<&'static str> {
        let m = model();
        let menu = m.iter().find(|m| m.name == name).expect("menu exists");
        let mut out = Vec::new();
        labels(&menu.entries, &mut out);
        out
    }

    #[test]
    fn every_command_has_a_menu_item() {
        let found = commands(&model());
        for id in CommandId::ALL {
            assert!(found.contains(&id), "{id:?} has no menu item");
        }
    }

    /// AC4: walk the menus `set_menus` and `AppMenuBar` render (not the model's own list). An
    /// action item is exempt only if it is an Edit clipboard item, an environment row or an
    /// OS-standard item; every other one must be a palette command's action.
    #[test]
    fn every_rendered_action_item_is_a_palette_command_or_exempt() {
        use gpui::Action;
        use gpui_component::input as i;
        fn walk(items: &[MenuItem], out: &mut Vec<&'static str>) {
            for it in items {
                match it {
                    MenuItem::Action { action, .. } => out.push(action.name()),
                    MenuItem::Submenu(m) => walk(&m.items, out),
                    _ => {}
                }
            }
        }
        let state = MenuState {
            environments: (1..=3).map(|n| format!("e{n}")).collect(),
            has_collection: true,
            has_tab: true,
            can_share: true,
            recent: vec!["/a".into(), "/b".into()],
            ..MenuState::default()
        };
        let mut names = Vec::new();
        for m in build(&state) {
            walk(&m.items, &mut names);
        }
        assert!(names.len() > CommandId::ALL.len() / 2, "walked too little");
        let mut exempt: Vec<&'static str> = vec![
            i::Undo.name(),
            i::Redo.name(),
            i::Cut.name(),
            i::Copy.name(),
            i::Paste.name(),
            Quit.name(),
            actions::SwitchEnvironment.name(),
        ];
        #[cfg(target_os = "macos")]
        exempt.extend([
            actions::HideApp.name(),
            actions::HideOthers.name(),
            actions::ShowAll.name(),
        ]);
        exempt.extend(
            (0..crate::settings::RECENT_LIMIT)
                .filter_map(crate::ui::shell::open_recent_action)
                .map(|a| a.name()),
        );
        exempt.extend(
            (0..9)
                .filter_map(actions::select_env_action)
                .map(|a| a.name()),
        );
        let palette: Vec<&'static str> = CommandId::ALL
            .iter()
            .map(|id| action_for(*id).name())
            .collect();
        for n in &names {
            assert!(
                palette.contains(n) || exempt.contains(n),
                "{n} is a menu item with no CommandId"
            );
        }
        // Every command is rendered.
        for (id, n) in CommandId::ALL.iter().zip(&palette) {
            assert!(names.contains(n), "{id:?} is not in the rendered menus");
        }
    }

    #[test]
    fn every_menu_command_is_in_the_palette() {
        for id in commands(&model()) {
            assert!(
                CommandId::ALL.contains(&id),
                "{id:?} is not a palette command"
            );
        }
    }

    #[test]
    fn no_command_sits_in_two_menu_items() {
        let found = commands(&model());
        for (i, id) in found.iter().enumerate() {
            assert!(!found[i + 1..].contains(id), "{id:?} appears twice");
        }
    }

    #[test]
    fn the_menus_are_in_the_documented_order() {
        let names: Vec<_> = model().iter().map(|m| m.name).collect();
        assert_eq!(
            names,
            ["Wisp", "File", "Edit", "Request", "Environment", "View"]
        );
    }

    #[test]
    fn the_spec_items_are_present() {
        let want = [
            ("File", "New request"),
            ("File", "New folder…"),
            ("File", "New collection…"),
            ("File", "Open collection…"),
            ("File", "Import…"),
            ("File", "Reload from disk"),
            ("File", "Close collection"),
            ("Edit", "Undo"),
            ("Edit", "Redo"),
            ("Edit", "Cut"),
            ("Edit", "Copy"),
            ("Edit", "Paste"),
            ("Edit", "Format body"),
            ("Request", "Send"),
            ("Request", "Save"),
            ("Request", "Save and close tab"),
            ("Request", "Explain"),
            ("Request", "Copy resolved URL"),
            ("Request", "Copy as curl"),
            ("Request", "Copy as curl with secrets…"),
            ("Request", "Delete…"),
            ("Environment", "Variables…"),
            ("Environment", "New environment…"),
            ("Environment", "Secrets storage"),
            ("Environment", "Keychain"),
            ("Environment", "File"),
            ("View", "Sidebar"),
            ("View", "Layout"),
            ("View", "History"),
            ("View", "Cookies"),
            ("View", "Theme"),
            ("View", "System"),
            ("View", "Light"),
            ("View", "Dark"),
            ("Wisp", "Settings…"),
            ("Wisp", "Clear history…"),
        ];
        for (menu, label) in want {
            assert!(all_labels(menu).contains(&label), "{menu} lacks {label}");
        }
    }

    #[test]
    fn items_outside_this_release_are_absent() {
        for (menu, label) in [
            ("Request", "Duplicate"),
            ("Edit", "Find in response"),
            ("Request", "Compare with previous"),
            ("View", "Zoom"),
        ] {
            assert!(!all_labels(menu).contains(&label), "{menu} has {label}");
        }
    }

    #[test]
    fn the_models_render_to_the_same_items_for_both_consumers() {
        let state = MenuState::default();
        let (a, b) = (build(&state), build(&state));
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.name, y.name);
            assert_eq!(x.items.len(), y.items.len());
        }
        assert_eq!(a.len(), model().len());
    }

    #[test]
    fn request_items_are_disabled_without_a_tab() {
        let off = build(&MenuState::default());
        let on = build(&MenuState {
            has_tab: true,
            ..MenuState::default()
        });
        let send = |menus: &[Menu]| {
            let req = menus.iter().find(|m| m.name == "Request").unwrap();
            req.items.iter().find_map(|i| match i {
                MenuItem::Action { name, disabled, .. } if name == "Send" => Some(*disabled),
                _ => None,
            })
        };
        assert_eq!(send(&off), Some(true));
        assert_eq!(send(&on), Some(false));
    }

    #[test]
    fn at_most_nine_environments_list_with_the_active_one_checked() {
        let envs: Vec<String> = (1..=11).map(|i| format!("env{i}")).collect();
        let items = environment_items(&MenuState {
            environments: envs,
            active_env: Some("env2".into()),
            has_collection: true,
            ..MenuState::default()
        });
        assert_eq!(items.len(), 9);
        let checked: Vec<_> = items.iter().map(MenuItem::is_checked).collect();
        assert_eq!(checked.iter().filter(|c| **c).count(), 1);
        assert!(checked[1]);
    }

    #[test]
    fn no_environments_shows_one_disabled_row() {
        let items = environment_items(&MenuState::default());
        assert_eq!(items.len(), 1);
        assert!(items[0].is_disabled());
    }

    #[test]
    fn the_theme_item_for_the_current_mode_is_checked() {
        let menus = build(&MenuState {
            theme: ThemeMode::Dark,
            ..MenuState::default()
        });
        let view = menus.iter().find(|m| m.name == "View").unwrap();
        let theme = view
            .items
            .iter()
            .find_map(|i| match i {
                MenuItem::Submenu(m) if m.name == "Theme" => Some(m),
                _ => None,
            })
            .unwrap();
        let on: Vec<_> = theme
            .items
            .iter()
            .filter(|i| i.is_checked())
            .filter_map(|i| match i {
                MenuItem::Action { name, .. } => Some(name.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(on, ["Dark"]);
    }
}
