//! The design system: palette accessors, spacing and radius scales, buttons.
//!
//! The palette is the landing site's (`wisp-site/styles.css`). Views read
//! colours through the theme or the accessors here, never by hex.
//!
//! | Mock token  | Theme key (`theme.json`)                                         |
//! |-------------|------------------------------------------------------------------|
//! | `--bg`      | `background`, `list.background`, `tab.active.background`, editor |
//! | `--panel`   | `sidebar.background`, `tab_bar.background`, `status_bar.background`, `title_bar.background` |
//! | `--raised`  | `popover.background`, `secondary.background`                     |
//! | `--fg`      | `foreground`                                                     |
//! | `--muted`   | `muted.foreground`                                               |
//! | `--border`  | `border`, `sidebar.border`                                       |
//! | `--accent`  | `primary.background`, `ring`, `link.foreground`                  |
//! | `--green`   | `success.background`, app token `method.get`                     |
//! | `--gold`    | `warning.background`, app token `method.post`                    |
//! | `--code-string` | `highlight.syntax.string`, app token `filled_in`             |
//!
//! Tokens with no `ThemeConfig` key (method, scope chip, filled-in, unsaved)
//! live in each theme's `"wisp"` object and are read by the accessors below.

#![allow(dead_code)] // consumed by the 0.6.0 view tasks

use std::time::{Duration, Instant};

use gpui::{App, Hsla, Pixels, SharedString, Styled, px};
use gpui_component::{
    Disableable, IconName, Sizable,
    button::{Button, ButtonVariants},
};

use crate::theme::AppTokenSet;
pub use crate::theme::{ChipToken, MethodToken};

/// Spacing scale, in px.
pub const SPACE_1: Pixels = px(4.0);
pub const SPACE_2: Pixels = px(8.0);
pub const SPACE_3: Pixels = px(12.0);
pub const SPACE_4: Pixels = px(16.0);
pub const SPACE_5: Pixels = px(24.0);
pub const SPACE_6: Pixels = px(32.0);
/// All spacing steps, ascending.
pub const SPACING: [Pixels; 6] = [SPACE_1, SPACE_2, SPACE_3, SPACE_4, SPACE_5, SPACE_6];

/// Radius scale, in px.
pub const RADIUS_1: Pixels = px(4.0);
pub const RADIUS_2: Pixels = px(6.0);
pub const RADIUS_3: Pixels = px(8.0);
pub const RADIUS_4: Pixels = px(10.0);
/// Fully rounded ends.
pub const RADIUS_PILL: Pixels = px(999.0);
/// All radius steps, ascending, ending with the pill.
pub const RADIUS: [Pixels; 5] = [RADIUS_1, RADIUS_2, RADIUS_3, RADIUS_4, RADIUS_PILL];

/// Height of a `Regular` button.
pub const BUTTON_HEIGHT: Pixels = px(32.0);
/// Height of a `Small` button.
pub const BUTTON_HEIGHT_SMALL: Pixels = px(26.0);
/// Nominal focus-ring width. Not used by the button helpers: a button ring is
/// gpui-component's own `focus_style`, at the library width.
pub const FOCUS_RING_WIDTH: Pixels = px(2.0);

/// Button size: `Regular` is 32 px high, `Small` 26 px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Regular,
    Small,
}

impl ButtonSize {
    pub fn height(self) -> Pixels {
        match self {
            Self::Regular => BUTTON_HEIGHT,
            Self::Small => BUTTON_HEIGHT_SMALL,
        }
    }
}

/// Applies the size. Hover, active, disabled, selected and the keyboard
/// focus ring come from the library `Button`, which paints each from the
/// theme (`ring` is the accent).
fn sized(button: Button, size: ButtonSize) -> Button {
    match size {
        ButtonSize::Regular => button.h(size.height()),
        ButtonSize::Small => button.small().h(size.height()),
    }
}

/// Accent-filled button for the main action.
pub fn primary(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    size: ButtonSize,
) -> Button {
    sized(Button::new(id).primary().label(label), size)
}

/// Raised-surface button for a secondary action.
pub fn secondary(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    size: ButtonSize,
) -> Button {
    sized(Button::new(id).secondary().label(label), size)
}

/// Borderless button that shows a surface only on hover.
pub fn quiet(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    size: ButtonSize,
) -> Button {
    sized(Button::new(id).ghost().label(label), size)
}

/// Button for an action that destroys data; pair with [`ConfirmInPlace`].
pub fn destructive(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    size: ButtonSize,
) -> Button {
    sized(Button::new(id).danger().label(label), size)
}

/// Tooltip text of an icon button: `name` or `name (shortcut)`.
pub fn tooltip_text(name: &str, shortcut: Option<&str>) -> String {
    match shortcut {
        Some(s) => format!("{name} ({s})"),
        None => name.to_string(),
    }
}

/// A square quiet button with only an icon. It always has a tooltip and an
/// accessible name.
pub fn icon_button(
    id: impl Into<gpui::ElementId>,
    icon: IconName,
    name: &str,
    shortcut: Option<&str>,
) -> Button {
    Button::new(id)
        .ghost()
        .icon(icon)
        .tooltip(tooltip_text(name, shortcut))
        .accessibility_label(name.to_string())
        .size(BUTTON_HEIGHT)
}

/// Disables `button` when `disabled`; a convenience so callers need not
/// import the trait.
pub fn disabled(button: Button, disabled: bool) -> Button {
    button.disabled(disabled)
}

/// Colour of an HTTP method label in the current theme.
pub fn method_color(m: MethodToken, cx: &App) -> Hsla {
    AppTokenSet::current(cx).method(m)
}

/// Colour of a scope chip in the current theme.
pub fn chip_color(c: ChipToken, cx: &App) -> Hsla {
    AppTokenSet::current(cx).chip(c)
}

/// Colour of the resolved-URL text that variables filled in.
pub fn filled_in_color(cx: &App) -> Hsla {
    AppTokenSet::current(cx).filled_in
}

/// Colour of the unsaved-changes dot.
pub fn unsaved_dot_color(cx: &App) -> Hsla {
    AppTokenSet::current(cx).unsaved
}

/// Why a [`ConfirmInPlace`] was disarmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disarm {
    Escape,
    FocusLost,
}

/// What a press of a [`ConfirmInPlace`] button means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// First press: the button now asks for confirmation.
    Armed,
    /// Second press: run the action.
    Run,
}

/// How long a [`ConfirmInPlace`] stays armed.
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(5);

/// Pure state of a destructive button that confirms in place: the first
/// press arms it, the second runs. Escape, focus loss or a timeout disarms.
#[derive(Clone, Copy, Debug, Default)]
pub struct ConfirmInPlace {
    armed_at: Option<Instant>,
}

impl ConfirmInPlace {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the button is armed at `now` (a timed-out press is not).
    pub fn is_armed(&self, now: Instant) -> bool {
        self.armed_at
            .is_some_and(|at| now.saturating_duration_since(at) < CONFIRM_TIMEOUT)
    }

    /// The label to show at `now`: `confirm` while armed, else `label`.
    pub fn label<'a>(&self, label: &'a str, confirm: &'a str, now: Instant) -> &'a str {
        if self.is_armed(now) { confirm } else { label }
    }

    /// A press at `now`. Arms when disarmed or timed out; runs when armed.
    pub fn press(&mut self, now: Instant) -> Press {
        if self.is_armed(now) {
            self.armed_at = None;
            Press::Run
        } else {
            self.armed_at = Some(now);
            Press::Armed
        }
    }

    /// Escape or focus loss.
    pub fn disarm(&mut self, _cause: Disarm) {
        self.armed_at = None;
    }

    /// Call from a timer at `now`; disarms once the timeout has passed.
    pub fn tick(&mut self, now: Instant) {
        if !self.is_armed(now) {
            self.armed_at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strictly_increasing(v: &[Pixels]) -> bool {
        v.windows(2).all(|w| w[0] < w[1])
    }

    #[test]
    fn spacing_scale_is_strictly_increasing() {
        assert!(strictly_increasing(&SPACING));
        assert_eq!(SPACING.map(f32::from), [4.0, 8.0, 12.0, 16.0, 24.0, 32.0]);
    }

    #[test]
    fn radius_scale_is_strictly_increasing() {
        assert!(strictly_increasing(&RADIUS));
        assert_eq!(
            RADIUS[..4]
                .iter()
                .map(|r| f32::from(*r))
                .collect::<Vec<_>>(),
            [4.0, 6.0, 8.0, 10.0]
        );
    }

    #[test]
    fn button_sizes_are_32_and_26() {
        assert_eq!(f32::from(ButtonSize::Regular.height()), 32.0);
        assert_eq!(f32::from(ButtonSize::Small.height()), 26.0);
    }

    #[test]
    fn tooltip_reads_name_or_name_and_shortcut() {
        assert_eq!(tooltip_text("Save", None), "Save");
        assert_eq!(tooltip_text("Save", Some("Cmd+S")), "Save (Cmd+S)");
    }

    #[test]
    fn first_press_arms_and_changes_the_label() {
        let t = Instant::now();
        let mut c = ConfirmInPlace::new();
        assert_eq!(c.label("Delete", "Click to confirm", t), "Delete");
        assert_eq!(c.press(t), Press::Armed);
        assert_eq!(c.label("Delete", "Click to confirm", t), "Click to confirm");
    }

    #[test]
    fn second_press_runs_and_disarms() {
        let t = Instant::now();
        let mut c = ConfirmInPlace::new();
        c.press(t);
        assert_eq!(c.press(t + Duration::from_secs(1)), Press::Run);
        assert!(!c.is_armed(t + Duration::from_secs(1)));
    }

    #[test]
    fn escape_and_focus_loss_disarm_and_the_next_press_only_rearms() {
        for cause in [Disarm::Escape, Disarm::FocusLost] {
            let t = Instant::now();
            let mut c = ConfirmInPlace::new();
            c.press(t);
            c.disarm(cause);
            assert!(!c.is_armed(t));
            assert_eq!(c.press(t), Press::Armed, "{cause:?}");
        }
    }

    #[test]
    fn five_seconds_disarm_and_the_next_press_only_rearms() {
        let t = Instant::now();
        let mut c = ConfirmInPlace::new();
        c.press(t);
        assert!(c.is_armed(t + Duration::from_millis(4999)));
        let late = t + CONFIRM_TIMEOUT;
        assert!(!c.is_armed(late));
        assert_eq!(c.label("Delete", "Sure?", late), "Delete");
        assert_eq!(c.press(late), Press::Armed);
        c.tick(late + CONFIRM_TIMEOUT);
        assert!(!c.is_armed(late + CONFIRM_TIMEOUT));
    }
}
