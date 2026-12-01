//! Button choices shared by the tab, collection and quit prompts.

use gpui::{Context, Entity};

use crate::tab::RequestTab;
use crate::workspace::{Workspace, WorkspaceEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosePrompt {
    Tab {
        can_save: bool,
    },
    Collection,
    Quit,
    /// Quit with only scratch drafts dirty: nothing can be saved.
    QuitDiscardOnly,
}

impl ClosePrompt {
    pub fn buttons(self) -> &'static [&'static str] {
        match self {
            Self::Tab { can_save: true } => &["Save and close", "Discard", "Cancel"],
            Self::Tab { can_save: false } | Self::QuitDiscardOnly => &["Discard", "Cancel"],
            Self::Collection => &["Save all and close", "Discard", "Cancel"],
            Self::Quit => &["Save all and quit", "Discard", "Cancel"],
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    Close,
    KeepOpen(String),
    Cancel,
}

fn saved_tab(title: &str, saved: anyhow::Result<()>, dirty: bool) -> Result<(), String> {
    saved.map_err(|e| format!("Could not save \"{title}\": {e}"))?;
    if dirty {
        return Err(format!("\"{title}\" still has unsaved changes"));
    }
    Ok(())
}

/// Why "Save all and quit" stays open while Variables edits are pending: the view's Save is
/// its own, so quitting would drop them.
const VARIABLES_PENDING: &str = "Save or discard the Variables changes first";

/// Evaluate saves lazily: Discard and Cancel never write, and one failure stops Save all. Save
/// all and quit also stays open while `pending_vars` Variables changes remain.
fn decide(
    prompt: ClosePrompt,
    button: Option<usize>,
    mut saves: impl Iterator<Item = Result<(), String>>,
    pending_vars: usize,
) -> Decision {
    let can_save = !matches!(
        prompt,
        ClosePrompt::Tab { can_save: false } | ClosePrompt::QuitDiscardOnly
    );
    match (can_save, button) {
        (true, Some(0)) => match saves.find_map(Result::err) {
            Some(notice) => Decision::KeepOpen(notice),
            None if prompt == ClosePrompt::Quit && pending_vars > 0 => {
                Decision::KeepOpen(VARIABLES_PENDING.into())
            }
            None => Decision::Close,
        },
        (true, Some(1)) | (false, Some(0)) => Decision::Close,
        _ => Decision::Cancel,
    }
}

/// What the quit prompt asks and which tabs "Save all and quit" may write.
pub struct QuitPlan {
    pub prompt: ClosePrompt,
    pub detail: String,
    /// Collection tabs only: a scratch tab has nowhere to be saved.
    pub tabs: Vec<Entity<RequestTab>>,
}

pub fn quit_plan(workspace: &Workspace, cx: &gpui::App) -> QuitPlan {
    let (tabs, scratch) = workspace.quit_tabs(cx);
    let collection_dirty = tabs.iter().any(|t| t.read(cx).is_dirty());
    let (prompt, detail) = plan_text(collection_dirty, &scratch, workspace.pending_variables());
    QuitPlan {
        prompt,
        detail,
        tabs,
    }
}

/// The prompt and its detail for what is unsaved.
fn plan_text(
    collection_dirty: bool,
    scratch: &[String],
    pending_vars: usize,
) -> (ClosePrompt, String) {
    let list = scratch
        .iter()
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let vars = match pending_vars {
        0 => String::new(),
        1 => " 1 unsaved Variables change will be discarded.".to_string(),
        n => format!(" {n} unsaved Variables changes will be discarded."),
    };
    let (prompt, detail) = match (collection_dirty, scratch.is_empty()) {
        (true, true) => (ClosePrompt::Quit, "Quitting closes all tabs.".into()),
        (true, false) => (
            ClosePrompt::Quit,
            format!(
                "Quitting closes all tabs. Unsaved scratch drafts cannot be saved and will be discarded: {list}."
            ),
        ),
        (false, true) => (
            ClosePrompt::QuitDiscardOnly,
            "Quitting closes all tabs.".to_string(),
        ),
        (false, false) => (
            ClosePrompt::QuitDiscardOnly,
            format!(
                "Open a collection to save. Quitting will discard unsaved scratch drafts: {list}."
            ),
        ),
    };
    (prompt, format!("{detail}{vars}"))
}

/// Resolve the answer against the tabs still open when the prompt returns.
pub fn finish(
    prompt: ClosePrompt,
    button: Option<usize>,
    tabs: &[Entity<RequestTab>],
    workspace: &mut Workspace,
    cx: &mut Context<Workspace>,
) -> bool {
    workspace.prompt_up = false;
    let pending_vars = workspace.pending_variables();
    let saves = tabs.iter().map(|tab| {
        if !matches!(prompt, ClosePrompt::Tab { .. }) && !tab.read(cx).is_dirty() {
            return Ok(());
        }
        let result = workspace.save(tab, cx);
        let tab = tab.read(cx);
        saved_tab(&tab.title(), result, tab.is_dirty())
    });
    match decide(prompt, button, saves, pending_vars) {
        Decision::Close => true,
        Decision::KeepOpen(notice) => {
            cx.emit(WorkspaceEvent::Notice(notice.into()));
            false
        }
        Decision::Cancel => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_close_requires_a_successful_clean_save() {
        let prompt = ClosePrompt::Tab { can_save: true };
        assert_eq!(prompt.buttons(), ["Save and close", "Discard", "Cancel"]);
        for (saved, dirty, expected) in [
            (Ok(()), false, Decision::Close),
            (
                Err(anyhow::anyhow!("write failed")),
                true,
                Decision::KeepOpen("Could not save \"one\": write failed".into()),
            ),
            (
                Err(anyhow::anyhow!("Changed on disk")),
                false,
                Decision::KeepOpen("Could not save \"one\": Changed on disk".into()),
            ),
            (
                Err(anyhow::anyhow!("Open a collection to save")),
                true,
                Decision::KeepOpen("Could not save \"one\": Open a collection to save".into()),
            ),
            (
                Ok(()),
                true,
                Decision::KeepOpen("\"one\" still has unsaved changes".into()),
            ),
        ] {
            assert_eq!(
                decide(
                    prompt,
                    Some(0),
                    std::iter::once_with(|| saved_tab("one", saved, dirty)),
                    0
                ),
                expected
            );
        }
    }

    #[test]
    fn discard_cancel_and_dismiss_do_not_attempt_a_save() {
        for (prompt, discard, cancel) in [
            (ClosePrompt::Tab { can_save: false }, 0, 1),
            (ClosePrompt::Tab { can_save: true }, 1, 2),
            (ClosePrompt::Collection, 1, 2),
            (ClosePrompt::Quit, 1, 2),
        ] {
            assert_eq!(prompt.buttons()[discard], "Discard");
            assert_eq!(prompt.buttons()[cancel], "Cancel");
            for (button, expected) in [
                (Some(discard), Decision::Close),
                (Some(cancel), Decision::Cancel),
                (None, Decision::Cancel),
            ] {
                assert_eq!(
                    decide(
                        prompt,
                        button,
                        std::iter::once_with(|| panic!("unexpected save")),
                        0
                    ),
                    expected
                );
            }
        }
    }

    #[test]
    fn quit_plan_names_pending_variables() {
        let (p, d) = plan_text(false, &[], 2);
        assert_eq!(p, ClosePrompt::QuitDiscardOnly);
        assert_eq!(p.buttons(), ["Discard", "Cancel"]);
        assert!(d.contains("2 unsaved Variables changes"), "{d}");
        let (p, d) = plan_text(true, &[], 1);
        assert_eq!(p, ClosePrompt::Quit);
        assert!(d.contains("1 unsaved Variables change"), "{d}");
        let (_, d) = plan_text(true, &[], 0);
        assert!(!d.contains("Variables"), "{d}");
    }

    #[test]
    fn save_all_with_pending_variables_stays_open() {
        let saves = || std::iter::once(Ok(()));
        assert_eq!(
            decide(ClosePrompt::Quit, Some(0), saves(), 1),
            Decision::KeepOpen("Save or discard the Variables changes first".into())
        );
        assert_eq!(
            decide(ClosePrompt::Quit, Some(0), saves(), 0),
            Decision::Close
        );
        // Discard still quits.
        assert_eq!(
            decide(ClosePrompt::Quit, Some(1), saves(), 1),
            Decision::Close
        );
    }

    #[test]
    fn save_all_stops_at_the_first_failed_tab() {
        for prompt in [ClosePrompt::Collection, ClosePrompt::Quit] {
            let mut attempted = Vec::new();
            let saves = ["one", "two", "three"].into_iter().map(|name| {
                attempted.push(name);
                let result = if name == "two" {
                    Err(anyhow::anyhow!("write failed"))
                } else {
                    Ok(())
                };
                saved_tab(name, result, false)
            });
            assert_eq!(
                decide(prompt, Some(0), saves, 0),
                Decision::KeepOpen("Could not save \"two\": write failed".into())
            );
            assert_eq!(attempted, ["one", "two"]);
        }
    }
}
