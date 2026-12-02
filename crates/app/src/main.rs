//! Wisp: portable HTTP client.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;

mod format;
mod guard;

mod actions;
mod cookies;
mod draft;
mod highlight;
mod menu;
mod pager;
mod palette;
mod pretty;
mod save_close;
mod settings;
mod tab;
mod theme;
mod ui;
mod url_sync;
mod vault;
mod workspace;

use gpui::{AppContext as _, Entity, PromptLevel, Window, WindowOptions, px, size};
use gpui_component::Root;

use crate::ui::root::WorkspaceView;
use crate::workspace::Workspace;

/// Startup checkpoint on stderr, only when the measurement hook is active, so a
/// hang can be located from the captured stderr.
pub fn trace(stage: &str) {
    if std::env::var_os("WISP_AUTOSEND_URL").is_some() {
        eprintln!("WISP_TRACE {stage}");
    }
}

/// A design-board scene the CI screenshot driver asks for with `WISP_SCENE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scene {
    Main,
    Variables,
    UrlStates,
    Menus,
    Buttons,
}

const SCENE_NAMES: &str = "main, variables, url-states, menus, buttons";

impl Scene {
    fn parse(name: &str) -> Option<Scene> {
        Some(match name {
            "main" => Scene::Main,
            "variables" => Scene::Variables,
            "url-states" => Scene::UrlStates,
            "menus" => Scene::Menus,
            "buttons" => Scene::Buttons,
            _ => return None,
        })
    }

    /// The fixture request the scene opens, relative to the fixture collection.
    fn request(self) -> &'static str {
        match self {
            Scene::UrlStates => "users/get-user.toml",
            _ => "users/list-users.toml",
        }
    }

    /// Existing actions dispatched once the window is up, after the first environment is chosen.
    fn actions(self) -> Vec<Box<dyn gpui::Action>> {
        match self {
            Scene::Main | Scene::UrlStates => Vec::new(),
            Scene::Variables => vec![Box::new(actions::ShowVariables)],
            Scene::Menus => vec![Box::new(actions::OpenPalette)],
            Scene::Buttons => vec![Box::new(actions::ToggleLayout)],
        }
    }
}

/// Read the screen hook. `Ok(None)` when `WISP_SCENE` is unset (the hook is inert). A scene
/// needs an absolute `WISP_DATA_DIR`, so it never reads or writes the user's own settings.
fn parse_scene(
    scene: Option<&str>,
    data_dir: Option<&std::path::Path>,
) -> Result<Option<Scene>, String> {
    let Some(name) = scene else {
        return Ok(None);
    };
    let Some(parsed) = Scene::parse(name) else {
        return Err(format!(
            "unknown WISP_SCENE {name:?}; expected one of: {SCENE_NAMES}"
        ));
    };
    if !data_dir.is_some_and(std::path::Path::is_absolute) {
        return Err("WISP_SCENE needs WISP_DATA_DIR set to an absolute temporary directory".into());
    }
    Ok(Some(parsed))
}

/// Smallest window the layout is designed for (logical px).
const MIN_WINDOW_WIDTH: f32 = 720.;
const MIN_WINDOW_HEIGHT: f32 = 480.;

/// Linux app id; matches the shipped `.desktop` file so Wayland finds the icon.
#[cfg(target_os = "linux")]
const APP_ID: &str = "io.github.aindriub.wisp";

#[cfg(any(target_os = "linux", test))]
const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../assets/icon/png/wisp-256.png");

#[cfg(any(target_os = "linux", test))]
fn decode_window_icon() -> Result<image::RgbaImage, image::ImageError> {
    image::load_from_memory_with_format(WINDOW_ICON_PNG, image::ImageFormat::Png)
        .map(|img| img.to_rgba8())
}

#[cfg(target_os = "linux")]
fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    match decode_window_icon() {
        Ok(img) => Some(std::sync::Arc::new(img)),
        Err(e) => {
            eprintln!("wisp: window icon not set: {e}");
            None
        }
    }
}

fn window_options() -> WindowOptions {
    #[cfg(target_os = "linux")]
    let platform = WindowOptions {
        app_id: Some(APP_ID.to_string()),
        icon: window_icon(),
        ..WindowOptions::default()
    };
    #[cfg(not(target_os = "linux"))]
    let platform = WindowOptions::default();
    WindowOptions {
        window_min_size: Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT))),
        ..platform
    }
}

/// The one close path: the window's close button, the last-window backstop and
/// the `WISP_CLOSE_WINDOW_AFTER_MS` hook all quit the app rather than tearing a
/// window down while the process lives on (that teardown crashes on macOS).
fn quit_app(cx: &mut gpui::App) {
    cx.quit();
}

/// What a quit request does.
#[derive(Debug, PartialEq, Eq)]
enum QuitStep {
    Quit,
    Prompt,
    Nothing,
}

/// True when quitting would drop something: a dirty tab or pending Variables edits.
fn has_unsaved(dirty_tab: bool, pending_variables: usize) -> bool {
    dirty_tab || pending_variables > 0
}

/// Decide a quit request from (any tab dirty, a prompt already up).
fn quit_step(any_dirty: bool, prompt_active: bool) -> QuitStep {
    match (any_dirty, prompt_active) {
        (false, _) => QuitStep::Quit,
        (true, false) => QuitStep::Prompt,
        (true, true) => QuitStep::Nothing,
    }
}

/// The single quit request: the `Quit` action and the window's close button.
/// Asks before discarding unsaved drafts.
fn request_quit(ws: &Entity<Workspace>, window: &mut Window, cx: &mut gpui::App) {
    let active = window.has_active_prompt() || ws.read(cx).prompt_up;
    let unsaved = has_unsaved(ws.read(cx).any_dirty(cx), ws.read(cx).pending_variables());
    match quit_step(unsaved, active) {
        QuitStep::Nothing => {}
        QuitStep::Quit => quit_app(cx),
        QuitStep::Prompt => {
            ws.update(cx, |w, _| w.prompt_up = true);
            let plan = save_close::quit_plan(ws.read(cx), cx);
            let prompt = plan.prompt;
            let answer = window.prompt(
                PromptLevel::Warning,
                "Save unsaved changes?",
                Some(&plan.detail),
                prompt.buttons(),
                cx,
            );
            let ws = ws.clone();
            cx.spawn(async move |cx| {
                let button = answer.await.ok();
                cx.update(|cx| {
                    let quit = ws.update(cx, |w, cx| {
                        save_close::finish(prompt, button, &plan.tabs, w, cx)
                    });
                    if quit {
                        quit_app(cx);
                    }
                });
            })
            .detach();
        }
    }
}

/// The native menu bar, built from the shared model. GPUI 0.3.10 has no About item (no
/// `OsAction` or selector for it). The window re-installs the menus when their state changes.
#[cfg(target_os = "macos")]
fn install_menus(cx: &mut gpui::App) {
    cx.set_menus(menu::build(&menu::MenuState::default()));
}

fn main() {
    trace("app run start");
    let scene = {
        let name = std::env::var_os("WISP_SCENE").map(|v| v.to_string_lossy().into_owned());
        let dir =
            std::env::var_os(wisp_storage::data_dir::OVERRIDE_ENV).map(std::path::PathBuf::from);
        match parse_scene(name.as_deref(), dir.as_deref()) {
            Ok(s) => s,
            Err(msg) => {
                eprintln!("wisp: {msg}");
                std::process::exit(2);
            }
        }
    };
    let app = gpui_platform::application().with_assets(assets::Icons);
    app.run(move |cx| {
        gpui_component::init(cx);
        actions::bind_keys(cx);
        #[cfg(target_os = "macos")]
        {
            cx.on_action(|_: &actions::HideApp, cx| cx.hide());
            cx.on_action(|_: &actions::HideOthers, cx| cx.hide_other_apps());
            cx.on_action(|_: &actions::ShowAll, cx| cx.unhide_other_apps());
            install_menus(cx);
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                quit_app(cx);
            }
        })
        .detach();
        let settings_path = settings::settings_path();
        let loaded = match &settings_path {
            Some(path) => {
                let (loaded, warning) = settings::load(path);
                if let Some(w) = warning {
                    eprintln!("wisp: settings: {w}");
                }
                loaded
            }
            None => settings::Settings::default(),
        };
        theme::apply(loaded.theme, None, cx);
        let open = std::env::args_os().nth(1).map(std::path::PathBuf::from);
        trace("before open_window");
        let stores: vault::SharedStores =
            std::sync::Arc::new(vault::AppStores::open(vault::portable_marker()));
        let workspace = cx.new(|cx| Workspace::new(loaded, settings_path, open, stores, cx));
        if let Some(scene) = scene {
            workspace.update(cx, |w, cx| {
                w.open_request(std::path::Path::new(scene.request()), cx);
            });
        }
        let ws_for_window = workspace.clone();
        let opened = cx.open_window(window_options(), |window, cx| {
            let workspace = ws_for_window;
            let view = cx.new(|cx| WorkspaceView::new(workspace.clone(), window, cx));
            window.on_window_should_close(cx, move |window, cx| {
                request_quit(&workspace, window, cx);
                false
            });
            trace("window opened");
            cx.new(|cx| Root::new(view, window, cx))
        });
        if let Ok(handle) = &opened {
            let handle = *handle;
            cx.on_action(move |_: &actions::Quit, cx| {
                // Actions reach global listeners inside the active window's update, so
                // the window is not reachable yet: run after that update finishes.
                let ws = workspace.clone();
                cx.defer(move |cx| {
                    if handle
                        .update(cx, |_, window, cx| request_quit(&ws, window, cx))
                        .is_err()
                    {
                        quit_app(cx);
                    }
                });
            });
        }
        if let Err(err) = opened {
            eprintln!("wisp: failed to open window: {err:#}");
            cx.quit();
            // Quitting alone may leave the process alive; fail loudly instead.
            std::process::exit(1);
        }
        cx.activate(true);
        if let (Some(scene), Ok(handle)) = (scene, &opened) {
            let handle = *handle;
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1000))
                    .await;
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let first_env: Box<dyn gpui::Action> = Box::new(actions::SelectEnv1);
                        for action in std::iter::once(first_env).chain(scene.actions()) {
                            window.dispatch_action(action, cx);
                        }
                    });
                });
            })
            .detach();
        }
        if let Some(ms) = std::env::var("WISP_CLOSE_WINDOW_AFTER_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(ms))
                    .await;
                cx.update(quit_app);
            })
            .detach();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_hook_unset_is_inert() {
        assert_eq!(parse_scene(None, None), Ok(None));
        let dir = std::env::temp_dir();
        assert_eq!(parse_scene(None, Some(&dir)), Ok(None));
    }

    #[test]
    fn screen_hook_each_scene_name_parses() {
        let dir = std::env::temp_dir();
        for (name, want) in [
            ("main", Scene::Main),
            ("variables", Scene::Variables),
            ("url-states", Scene::UrlStates),
            ("menus", Scene::Menus),
            ("buttons", Scene::Buttons),
        ] {
            assert_eq!(parse_scene(Some(name), Some(&dir)), Ok(Some(want)));
        }
    }

    #[test]
    fn screen_hook_unknown_name_is_refused_with_a_message() {
        let dir = std::env::temp_dir();
        let err = parse_scene(Some("nope"), Some(&dir)).unwrap_err();
        assert!(err.contains("nope") && err.contains("url-states"), "{err}");
    }

    #[test]
    fn screen_hook_refuses_without_a_temporary_data_dir() {
        assert!(parse_scene(Some("main"), None).is_err());
        assert!(parse_scene(Some("main"), Some(std::path::Path::new("rel"))).is_err());
    }

    #[test]
    fn quit_step_no_dirty_quits() {
        assert_eq!(quit_step(false, false), QuitStep::Quit);
        assert_eq!(quit_step(false, true), QuitStep::Quit);
    }

    #[test]
    fn quit_step_prompts_for_pending_variables() {
        assert_eq!(quit_step(has_unsaved(false, 2), false), QuitStep::Prompt);
        assert_eq!(quit_step(has_unsaved(false, 2), true), QuitStep::Nothing);
        assert_eq!(quit_step(has_unsaved(false, 0), false), QuitStep::Quit);
    }

    #[test]
    fn quit_step_dirty_prompts() {
        assert_eq!(quit_step(true, false), QuitStep::Prompt);
    }

    #[test]
    fn quit_step_dirty_with_prompt_up_does_nothing() {
        assert_eq!(quit_step(true, true), QuitStep::Nothing);
    }

    #[test]
    fn window_has_a_720_by_480_minimum() {
        let min = window_options().window_min_size.expect("min size set");
        assert_eq!(min, size(px(720.), px(480.)));
    }

    #[test]
    fn window_icon_decodes_to_a_256_square() {
        let img = decode_window_icon().expect("embedded icon decodes");
        assert_eq!(img.dimensions(), (256, 256));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_window_options_carry_app_id_and_icon() {
        let o = window_options();
        assert_eq!(o.app_id.as_deref(), Some("io.github.aindriub.wisp"));
        assert!(o.icon.is_some());
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn non_linux_window_options_have_no_icon() {
        let o = window_options();
        assert!(o.app_id.is_none());
        assert!(o.icon.is_none());
    }
}
