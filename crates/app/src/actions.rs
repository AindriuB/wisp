//! Keyboard actions and their default bindings.

use gpui::{App, KeyBinding, OperatingSystem, actions};

actions!(
    wisp,
    [
        SendRequest,
        CancelRequest,
        SaveRequest,
        NewRequest,
        CloseTab,
        NextTab,
        PrevTab,
        OpenPalette,
        SwitchEnvironment,
        OpenCollection,
        NewCollection,
        NewEnvironment,
        SwitchCollection,
        CloseCollection,
        ReloadFromDisk,
        KeepMine,
        ToggleTheme,
        ToggleLayout,
        OpenImport,
        ShowHistory,
        ShowCookieJar,
        ClearHistory,
        ToggleHistoryBodies,
        ToggleSystemTrust,
        ChooseCaFile,
        ClearCaFile,
        ToggleConfirmSend,
        ShowVariables,
        ShareKeychainSecrets,
        Quit,
        NewFolder,
        FormatBody,
        ShowExplain,
        CopyResolvedUrl,
        CopyAsCurl,
        CopyAsCurlSecrets,
        DeleteRequest,
        SaveAndClose,
        ToggleSidebar,
        ThemeSystem,
        ThemeLight,
        ThemeDark,
        SecretsKeychain,
        SecretsFile,
        SelectEnv1,
        SelectEnv2,
        SelectEnv3,
        SelectEnv4,
        SelectEnv5,
        SelectEnv6,
        SelectEnv7,
        SelectEnv8,
        SelectEnv9
    ]
);

#[cfg(target_os = "macos")]
actions!(wisp, [HideApp, HideOthers, ShowAll]);

/// Every default binding as (keystroke, action name), with the primary modifier
/// (`cmd` on macOS, `ctrl` elsewhere) spelled out per platform.
#[cfg(target_os = "macos")]
const KEYS: [(&str, &str); 14] = [
    ("cmd-enter", "send"),
    ("cmd-s", "save"),
    ("cmd-k", "palette"),
    ("cmd-e", "env"),
    ("cmd-t", "new"),
    ("cmd-w", "close"),
    ("cmd-o", "open"),
    ("ctrl-tab", "next"),
    ("ctrl-shift-tab", "prev"),
    ("escape", "cancel"),
    ("cmd-q", "quit"),
    ("cmd-h", "hide"),
    ("alt-cmd-h", "hide-others"),
    ("cmd-shift-v", "variables"),
];
#[cfg(not(target_os = "macos"))]
const KEYS: [(&str, &str); 12] = [
    ("ctrl-enter", "send"),
    ("ctrl-s", "save"),
    ("ctrl-k", "palette"),
    ("ctrl-e", "env"),
    ("ctrl-t", "new"),
    ("ctrl-w", "close"),
    ("ctrl-o", "open"),
    ("ctrl-tab", "next"),
    ("ctrl-shift-tab", "prev"),
    ("escape", "cancel"),
    ("ctrl-q", "quit"),
    ("ctrl-shift-v", "variables"),
];

/// The keystrokes of the first nine environments, in order.
#[cfg(target_os = "macos")]
pub const ENV_KEYS: [&str; 9] = [
    "cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9",
];
#[cfg(not(target_os = "macos"))]
pub const ENV_KEYS: [&str; 9] = [
    "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9",
];

/// The action that picks the environment at position `ix` (0-based), for `ix < 9`.
pub fn select_env_action(ix: usize) -> Option<Box<dyn gpui::Action>> {
    Some(match ix {
        0 => Box::new(SelectEnv1),
        1 => Box::new(SelectEnv2),
        2 => Box::new(SelectEnv3),
        3 => Box::new(SelectEnv4),
        4 => Box::new(SelectEnv5),
        5 => Box::new(SelectEnv6),
        6 => Box::new(SelectEnv7),
        7 => Box::new(SelectEnv8),
        8 => Box::new(SelectEnv9),
        _ => return None,
    })
}

/// The keystroke of entry `index` in `KEYS`; the order below mirrors it.
const fn key(index: usize) -> &'static str {
    KEYS[index].0
}

/// The Variables view's keystroke: last in `KEYS` on every platform.
const VARIABLES_KEY: &str = KEYS[KEYS.len() - 1].0;

/// Format a keystroke string for display: `⌘K` on macOS, `Ctrl+K` elsewhere.
/// Falls back to the raw string if it does not parse.
pub fn format_hint(keystroke: &'static str, os: OperatingSystem) -> String {
    let Ok(ks) = gpui::Keystroke::parse(keystroke) else {
        return keystroke.to_string();
    };
    let mac = os == OperatingSystem::Mac;
    let m = &ks.modifiers;
    let mut out = String::new();
    let mut push = |on: bool, mac_sym: &str, name: &str| {
        if on {
            if mac {
                out.push_str(mac_sym);
            } else {
                out.push_str(name);
                out.push('+');
            }
        }
    };
    push(m.control, "⌃", "Ctrl");
    push(m.alt, "⌥", "Alt");
    push(m.shift, "⇧", "Shift");
    push(m.platform, "⌘", "Win");
    let key = match ks.key.as_str() {
        "enter" => "Enter".to_string(),
        "escape" => "Esc".to_string(),
        "tab" => "Tab".to_string(),
        k => k.to_uppercase(),
    };
    out.push_str(&key);
    out
}

/// The hint for the command palette, read from the same `KEYS` entry that
/// `bind_keys` registers, formatted for the host OS.
pub fn palette_hint() -> String {
    let os = if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        OperatingSystem::Windows
    } else {
        OperatingSystem::Linux
    };
    format_hint(key(2), os)
}

/// Bind the default keys.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(key(0), SendRequest, None),
        KeyBinding::new(key(1), SaveRequest, None),
        KeyBinding::new(key(2), OpenPalette, None),
        KeyBinding::new(key(3), SwitchEnvironment, None),
        KeyBinding::new(key(4), NewRequest, None),
        KeyBinding::new(key(5), CloseTab, None),
        KeyBinding::new(key(6), OpenCollection, None),
        KeyBinding::new(key(7), NextTab, None),
        KeyBinding::new(key(8), PrevTab, None),
        KeyBinding::new(key(9), CancelRequest, None),
        KeyBinding::new(key(10), Quit, None),
        KeyBinding::new(VARIABLES_KEY, ShowVariables, None),
    ]);
    cx.bind_keys([
        KeyBinding::new(ENV_KEYS[0], SelectEnv1, None),
        KeyBinding::new(ENV_KEYS[1], SelectEnv2, None),
        KeyBinding::new(ENV_KEYS[2], SelectEnv3, None),
        KeyBinding::new(ENV_KEYS[3], SelectEnv4, None),
        KeyBinding::new(ENV_KEYS[4], SelectEnv5, None),
        KeyBinding::new(ENV_KEYS[5], SelectEnv6, None),
        KeyBinding::new(ENV_KEYS[6], SelectEnv7, None),
        KeyBinding::new(ENV_KEYS[7], SelectEnv8, None),
        KeyBinding::new(ENV_KEYS[8], SelectEnv9, None),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new(key(11), HideApp, None),
        KeyBinding::new(key(12), HideOthers, None),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_binding_string_parses() {
        for (key, name) in KEYS {
            assert!(gpui::Keystroke::parse(key).is_ok(), "{name}: {key}");
        }
    }

    #[test]
    fn hints_per_platform() {
        assert_eq!(format_hint("ctrl-k", OperatingSystem::Linux), "Ctrl+K");
        assert_eq!(format_hint("ctrl-k", OperatingSystem::Windows), "Ctrl+K");
        assert_eq!(format_hint("cmd-k", OperatingSystem::Mac), "⌘K");
        assert_eq!(
            format_hint("ctrl-shift-tab", OperatingSystem::Linux),
            "Ctrl+Shift+Tab"
        );
    }

    #[test]
    fn quit_hint_reads_cmd_q_on_mac_and_ctrl_q_elsewhere() {
        let quit = KEYS.iter().find(|(_, n)| *n == "quit").unwrap().0;
        let mac = if cfg!(target_os = "macos") {
            quit
        } else {
            "cmd-q"
        };
        assert_eq!(format_hint(mac, OperatingSystem::Mac), "⌘Q");
        assert_eq!(format_hint("ctrl-q", OperatingSystem::Linux), "Ctrl+Q");
        if !cfg!(target_os = "macos") {
            assert_eq!(quit, "ctrl-q");
        }
    }

    #[test]
    fn palette_hint_reads_keys() {
        let expected = if cfg!(target_os = "macos") {
            "⌘K"
        } else {
            "Ctrl+K"
        };
        assert_eq!(palette_hint(), expected);
    }

    #[test]
    fn bind_keys_indices_match_names() {
        let names = [
            "send",
            "save",
            "palette",
            "env",
            "new",
            "close",
            "open",
            "next",
            "prev",
            "cancel",
            "quit",
            #[cfg(target_os = "macos")]
            "hide",
            #[cfg(target_os = "macos")]
            "hide-others",
        ];
        for (i, n) in names.iter().enumerate() {
            assert_eq!(KEYS[i].1, *n);
            assert_eq!(key(i), KEYS[i].0);
        }
        assert_eq!(KEYS[KEYS.len() - 1].1, "variables");
        assert_eq!(VARIABLES_KEY, KEYS[names.len()].0);
    }

    #[test]
    fn variables_binding_is_shift_v_with_the_primary_modifier() {
        let expected = if cfg!(target_os = "macos") {
            "cmd-shift-v"
        } else {
            "ctrl-shift-v"
        };
        assert_eq!(VARIABLES_KEY, expected);
        let shown = if cfg!(target_os = "macos") {
            format_hint(VARIABLES_KEY, OperatingSystem::Mac)
        } else {
            format_hint(VARIABLES_KEY, OperatingSystem::Linux)
        };
        assert_eq!(
            shown,
            if cfg!(target_os = "macos") {
                "⇧⌘V"
            } else {
                "Ctrl+Shift+V"
            }
        );
    }

    #[test]
    fn env_bindings_parse_and_use_the_primary_modifier_with_digits_1_to_9() {
        let primary = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        for (i, k) in ENV_KEYS.iter().enumerate() {
            let ks = gpui::Keystroke::parse(k).expect("keystroke parses");
            assert_eq!(ks.key, (i + 1).to_string());
            assert_eq!(*k, format!("{primary}-{}", i + 1));
        }
    }

    #[test]
    fn env_bindings_do_not_collide_with_other_keys() {
        for k in ENV_KEYS {
            assert!(KEYS.iter().all(|(other, _)| *other != k), "{k}");
        }
    }

    #[test]
    fn nine_environment_actions_exist_and_a_tenth_does_not() {
        for ix in 0..9 {
            assert!(select_env_action(ix).is_some(), "{ix}");
        }
        assert!(select_env_action(9).is_none());
    }

    #[test]
    fn env_hint_reads_the_binding() {
        let os = if cfg!(target_os = "macos") {
            OperatingSystem::Mac
        } else {
            OperatingSystem::Linux
        };
        let want = if cfg!(target_os = "macos") {
            "⌘1"
        } else {
            "Ctrl+1"
        };
        assert_eq!(format_hint(ENV_KEYS[0], os), want);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn hide_bindings_parse_on_mac() {
        for i in [11, 12] {
            gpui::Keystroke::parse(key(i)).expect("keystroke parses");
        }
    }
}
