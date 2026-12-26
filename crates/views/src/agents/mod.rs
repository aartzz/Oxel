//! Copilot's agent: the list of its tasks with a field to start one, and a task with its log.

mod automation;
mod automations;
mod form;
mod list;
mod log;
mod space;
mod space_form;
mod spaces;
mod task;
mod triggers;

use std::time::Duration;

use github::agents::TaskPull;
use gpui_kit::{prelude::*, *};
use store::Store;
use ui::{ActiveLook, Octicon, Palette, color, octicon, time};

use crate::{
    Route,
    bits::{hstack, leads_to},
};

pub use automation::AutomationPage;
pub use automations::{AutomationsPage, NewAutomationPage};
pub use list::AgentsPage;
pub use space::SpacePage;
pub use spaces::{NewSpacePage, SpacesPage};
pub use task::TaskPage;

gpui_kit::actions!(agents, [Next, Previous, OpenTask, Start, Leave, Refresh]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("Agents && !Input");
    let page = Some("Agents");
    vec![
        key("j", Next, nav, "Next task", "Agents"),
        key("down", Next, nav, "Next task", "Agents"),
        key("k", Previous, nav, "Previous task", "Agents"),
        key("up", Previous, nav, "Previous task", "Agents"),
        key("enter", OpenTask, nav, "Open task", "Agents"),
        key("cmd-enter", Start, page, "Start", "Agents"),
        key("cmd-r", Refresh, page, "Refresh", "Agents"),
        key("escape", Leave, Some("Agents > Input"), "Go back", "Agents"),
        key("escape", Leave, page, "Go back", "Agents"),
    ]
}

/// The models GitHub documents for tasks.
const MODELS: [&str; 7] = [
    "claude-sonnet-4.6",
    "claude-opus-4.6",
    "claude-sonnet-4.5",
    "claude-opus-4.5",
    "gpt-5.4",
    "gpt-5.3-codex",
    "gpt-5.2-codex",
];

/// The states GitHub documents, as someone would say them.
const STATES: [(&str, &str); 8] = [
    ("queued", "Queued"),
    ("in_progress", "In progress"),
    ("waiting_for_user", "Waiting for you"),
    ("idle", "Idle"),
    ("completed", "Completed"),
    ("failed", "Failed"),
    ("timed_out", "Timed out"),
    ("cancelled", "Cancelled"),
];

/// Icon, color and words for a state. One that Oxel doesn't know shows as GitHub has it.
fn look(state: &str, p: &Palette) -> (Octicon, u32, String) {
    let (icon, tint) = match state {
        "queued" => (Octicon::Clock, p.fg_muted),
        "in_progress" => (Octicon::DotFill, p.fg_attention),
        "waiting_for_user" => (Octicon::Comment, p.fg_attention),
        "completed" => (Octicon::CheckCircleFill, p.fg_success),
        "failed" | "timed_out" => (Octicon::XCircleFill, p.fg_danger),
        "cancelled" => (Octicon::Stop, p.fg_muted),
        _ => (Octicon::Circle, p.fg_muted),
    };
    let known = STATES.iter().find(|(id, _)| *id == state).map(|(_, words)| (*words).to_string());
    (icon, tint, known.unwrap_or_else(|| words(state)))
}

/// `held_for_policy` → `Held for policy`.
fn words(name: &str) -> String {
    let text = name.replace('_', " ");
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_else(|| "Unknown".into())
}

/// `claude-sonnet-4.6` → `Claude Sonnet 4.6`.
fn model_name(id: &str) -> String {
    let part = |word: &str| match word {
        "gpt" => "GPT".to_string(),
        _ => words(word),
    };
    id.split('-').map(part).collect::<Vec<_>>().join(" ")
}

/// How long Oxel believes that there is no Copilot before it asks again.
const FORGET: i64 = 24 * 3600;

/// Remembers per account, or per repository, that GitHub said no.
fn none_key(account: u64, repo: Option<&str>) -> String {
    format!("no-copilot:{account}:{}", repo.unwrap_or_default())
}

fn known_without(store: &Store, account: u64, repo: Option<&str>) -> bool {
    let said: Option<i64> = store.setting(&none_key(account, repo)).ok().flatten();
    said.is_some_and(|at| (0..FORGET).contains(&(time::now() - at)))
}

/// Does something in a while. Pages call this while they are drawn, so it ends by itself once
/// a page is out of sight.
fn later<V: 'static>(
    wait: Duration,
    cx: &mut Context<V>,
    act: impl FnOnce(&mut V, &mut Context<V>) + 'static,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(wait).await;
        let _ = this.update(cx, act);
    })
}

/// The pull request of a task, which it leads to.
fn pull_chip(account: u64, pull: &TaskPull, cx: &App) -> Stateful<Div> {
    let p = cx.palette();
    let (icon, tint) = match (pull.state.as_str(), pull.is_draft) {
        ("MERGED", _) => (Octicon::GitMergeAgent, p.fg_done),
        ("CLOSED", _) => (Octicon::GitClosedAgent, p.fg_closed),
        (_, true) => (Octicon::GitDraftAgent, p.fg_muted),
        _ => (Octicon::GitPullRequestAgent, p.fg_open),
    };
    let chip = hstack(4.)
        .id(SharedString::from(format!("pull-{}", pull.id)))
        .aria_label(format!("Open pull request #{}", pull.number))
        .flex_none()
        .px(px(8.))
        .py(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_default))
        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
        .child(octicon(icon, tint).size(px(14.)))
        .child(div().text_size(px(12.)).child(format!("#{}", pull.number)));
    leads_to(chip, account, Route::pull(pull.repository.name_with_owner.clone(), pull.number))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn names_what_github_only_codes() {
        assert_eq!(words("held_for_policy"), "Held for policy");
        assert_eq!(words(""), "Unknown");
        assert_eq!(model_name("claude-sonnet-4.6"), "Claude Sonnet 4.6");
        assert_eq!(model_name("gpt-5.2-codex"), "GPT 5.2 Codex");
    }

    #[test]
    fn a_no_is_remembered_for_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        assert!(!known_without(&store, 1, None));
        store.set_setting(&none_key(1, None), &(time::now() - 60)).unwrap();
        assert!(known_without(&store, 1, None));
        assert!(!known_without(&store, 1, Some("o/r")) && !known_without(&store, 2, None));
        store.set_setting(&none_key(1, None), &(time::now() - FORGET - 60)).unwrap();
        assert!(!known_without(&store, 1, None));
    }
}
