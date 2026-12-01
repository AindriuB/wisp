//! Vars sub-tab: the request's own variables, read-only, with "Open in Variables". Editing
//! happens in the Variables view.

use gpui::{
    Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div,
};
use gpui_component::{ActiveTheme as _, h_flex, v_flex};
use wisp_core::redact::is_credential_name;
use wisp_core::request::{KeyValue, Var};

use crate::actions::ShowVariables;
use crate::tab::{RequestTab, TabEvent};
use crate::ui::style::{self, ButtonSize};

/// What stands in for a credential-named variable's value.
const MASK: &str = "••••••••";

/// `Var`s as table rows; `enabled` is always true on the way in.
#[cfg_attr(not(test), allow(dead_code))] // kept for its tests; the editor table moved to Variables
pub fn vars_to_rows(vars: &[Var]) -> Vec<KeyValue> {
    vars.iter()
        .map(|v| KeyValue {
            name: v.name.clone(),
            value: v.value.clone(),
            enabled: true,
        })
        .collect()
}

/// Table rows as `Var`s; `enabled` is ignored.
#[cfg_attr(not(test), allow(dead_code))]
pub fn rows_to_vars(rows: &[KeyValue]) -> Vec<Var> {
    rows.iter()
        .map(|r| Var {
            name: r.name.clone(),
            value: r.value.clone(),
        })
        .collect()
}

/// Indexes of rows whose name (blank included) repeats an earlier row's.
pub fn duplicate_var_rows(vars: &[Var]) -> Vec<usize> {
    let mut seen = std::collections::HashSet::new();
    vars.iter()
        .enumerate()
        .filter(|(_, v)| !seen.insert(v.name.as_str()))
        .map(|(i, _)| i)
        .collect()
}

fn duplicate_notes(vars: &[Var]) -> Vec<Option<SharedString>> {
    let mut notes = vec![None; vars.len()];
    for i in duplicate_var_rows(vars) {
        notes[i] = Some(SharedString::from("Duplicate name: cannot be saved"));
    }
    notes
}

/// The text a row shows for `v`: credential-named values are masked.
pub fn shown_value(v: &Var) -> String {
    if is_credential_name(&v.name) {
        MASK.into()
    } else {
        v.value.clone()
    }
}

pub struct VarsEditor {
    tab: Entity<RequestTab>,
    _subs: Vec<Subscription>,
}

impl VarsEditor {
    pub fn new(tab: Entity<RequestTab>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.subscribe(&tab, |_, _, event: &TabEvent, cx| {
            if let TabEvent::DraftEdited | TabEvent::DraftReplaced = event {
                cx.notify();
            }
        })];
        Self { tab, _subs: subs }
    }
}

impl Render for VarsEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let vars = self.tab.read(cx).draft.vars.clone();
        let notes = duplicate_notes(&vars);
        let mut list = v_flex().gap_1();
        if vars.is_empty() {
            list = list.child(
                div()
                    .text_color(muted)
                    .child("This request sets no variables"),
            );
        }
        for (v, note) in vars.iter().zip(notes) {
            let mut row = h_flex()
                .gap_2()
                .child(
                    div()
                        .w_48()
                        .truncate()
                        .child(SharedString::from(v.name.clone())),
                )
                .child(div().flex_1().truncate().child(shown_value(v)));
            if let Some(n) = note {
                row = row.child(div().text_color(danger).child(n));
            }
            list = list.child(row);
        }
        v_flex()
            .size_full()
            .p_2()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_color(muted)
                            .child("Set for this request only"),
                    )
                    .child(
                        style::secondary("vars-open", "Open in Variables", ButtonSize::Small)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ShowVariables), cx)
                            }),
                    ),
            )
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vars_round_trip_keeps_order_and_duplicates() {
        let vars = vec![
            Var {
                name: "b".into(),
                value: "1".into(),
            },
            Var {
                name: "a".into(),
                value: "2".into(),
            },
            Var {
                name: "b".into(),
                value: "3".into(),
            },
        ];
        let rows = vars_to_rows(&vars);
        assert!(rows.iter().all(|r| r.enabled));
        assert_eq!(rows_to_vars(&rows), vars);
    }

    #[test]
    fn vars_duplicate_rows_flag_the_later_one() {
        let v = |n: &str| Var {
            name: n.into(),
            value: String::new(),
        };
        assert_eq!(
            duplicate_var_rows(&[v("k"), v("a"), v("k"), v("k")]),
            [2, 3]
        );
        assert_eq!(duplicate_var_rows(&[v(""), v("")]), [1]);
        assert_eq!(duplicate_notes(&[v("k"), v("k")])[0], None);
        assert!(duplicate_notes(&[v("k"), v("k")])[1].is_some());
    }

    #[test]
    fn vars_rows_ignore_enabled_on_the_way_out() {
        let rows = vec![KeyValue {
            name: "a".into(),
            value: "x".into(),
            enabled: false,
        }];
        assert_eq!(
            rows_to_vars(&rows),
            vec![Var {
                name: "a".into(),
                value: "x".into()
            }]
        );
    }
}
