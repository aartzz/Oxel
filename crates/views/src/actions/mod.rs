//! GitHub Actions: the list of runs, a run with its jobs, and their logs.

mod filter;
mod log;
mod log_view;
mod run;
mod runs;

use std::time::Duration;

use gpui_kit::{prelude::*, *};
use store::{OutboxEntry, OutboxState, Store};
use sync::{Action, actions::RunChange};
use ui::{ActiveLook, Button, Octicon, Palette, Sizable, color, octicon, time};

use crate::{
    bits::{hstack, vstack},
    hub,
};

pub use run::RunPage;
pub use runs::ActionsPage;

gpui_kit::actions!(actions, [Next, Previous, OpenRun, Find, Leave, Refresh]);

pub fn bind_keys(cx: &mut App) {
    let nav = Some("Actions && !Input");
    let page = Some("Actions");
    cx.bind_keys([
        KeyBinding::new("j", Next, nav),
        KeyBinding::new("down", Next, nav),
        KeyBinding::new("k", Previous, nav),
        KeyBinding::new("up", Previous, nav),
        KeyBinding::new("enter", OpenRun, nav),
        KeyBinding::new("cmd-f", Find, page),
        KeyBinding::new("cmd-r", Refresh, page),
        KeyBinding::new("escape", Leave, Some("Actions > Input")),
        KeyBinding::new("escape", Leave, page),
    ]);
}

/// Icon, color and word for a run, a job or a step.
fn look(status: &str, conclusion: Option<&str>, p: &Palette) -> (Octicon, u32, &'static str) {
    match (status, conclusion) {
        ("completed", Some("success")) => (Octicon::CheckCircleFill, p.fg_success, "Success"),
        ("completed", Some("cancelled")) => (Octicon::Stop, p.fg_muted, "Cancelled"),
        ("completed", Some("skipped")) => (Octicon::Skip, p.fg_muted, "Skipped"),
        ("completed", Some("neutral" | "stale")) => (Octicon::SquareFill, p.fg_muted, "Neutral"),
        ("completed", Some("action_required")) => (Octicon::Alert, p.fg_attention, "Needs approval"),
        ("completed", Some("timed_out")) => (Octicon::XCircleFill, p.fg_danger, "Timed out"),
        ("completed", _) => (Octicon::XCircleFill, p.fg_danger, "Failure"),
        ("in_progress", _) => (Octicon::DotFill, p.fg_attention, "In progress"),
        ("waiting", _) => (Octicon::Clock, p.fg_attention, "Waiting"),
        ("pending", _) => (Octicon::Circle, p.fg_muted, "Pending"),
        _ => (Octicon::Clock, p.fg_muted, "Queued"),
    }
}

/// How long something took, or has taken so far.
fn seconds(from: Option<&str>, to: Option<&str>, done: bool) -> Option<i64> {
    let from = time::parse(from?)?;
    let to = if done { time::parse(to?)? } else { time::now() };
    Some((to - from).max(0))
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

/// Changes to Actions in this repository that GitHub refused, or that got lost on the way.
fn refused(
    store: &Store,
    account: u64,
    repo: &str,
    ours: impl Fn(&RunChange) -> bool,
) -> Vec<(OutboxEntry, RunChange)> {
    let entries = store.outbox(Some(account)).unwrap_or_default();
    let failed = entries.into_iter().filter(|e| e.state == OutboxState::Failed);
    failed
        .filter_map(|entry| match serde_json::from_str(&entry.action) {
            Ok(Action::Run { repo: at, change }) if at == repo && ours(&change) => Some((entry, change)),
            _ => None,
        })
        .collect()
}

fn what_failed(change: &RunChange) -> &'static str {
    match change {
        RunChange::Rerun { .. } | RunChange::RerunJob { .. } => "Not run again",
        RunChange::Cancel { .. } => "Not cancelled",
        RunChange::Approve { .. } | RunChange::Review { .. } => "Review not sent",
        RunChange::DeleteArtifact { .. } => "Artifact not deleted",
        RunChange::Start { .. } => "Workflow not started",
        RunChange::Enable { on: true, .. } => "Workflow not enabled",
        RunChange::Enable { on: false, .. } => "Workflow not disabled",
    }
}

fn refusals(list: &[(OutboxEntry, RunChange)], cx: &App) -> Option<Div> {
    let p = cx.palette();
    let banner = |(entry, change): &(OutboxEntry, RunChange)| {
        let why = crate::refused::why(entry.error.as_deref().unwrap_or_default());
        let (again, away) = (entry.clone(), entry.clone());
        hstack(12.)
            .px(px(12.))
            .py(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_danger_muted))
            .bg(color(p.bg_danger_muted))
            .child(octicon(Octicon::Alert, p.fg_danger))
            .child(div().flex_1().min_w_0().child(format!("{}: {why}.", what_failed(change))))
            .child(Button::new(("retry", entry.id as u64)).small().label("Try again").on_click(move |_, _, cx| {
                let _ = hub(cx).read(cx).engine.retry(&again);
            }))
            .child(Button::new(("discard", entry.id as u64)).small().label("Dismiss").on_click(move |_, _, cx| {
                let _ = hub(cx).read(cx).engine.discard(&away);
            }))
    };
    (!list.is_empty()).then(|| vstack(8.).children(list.iter().map(banner)))
}
