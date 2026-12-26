//! GitHub Actions: the list of runs, a run with its jobs, and their logs.

mod artifact;
mod caches;
mod compare_runs;
mod earlier;
mod failures;
mod filter;
mod graph;
mod log;
mod log_view;
mod run;
mod runs;
mod starters;
mod tries;
mod watched;

use std::time::Duration;

use gpui_kit::{prelude::*, *};
use store::{OutboxEntry, OutboxState, Store};
use sync::{Action, actions::RunChange};
use ui::{Octicon, Palette, time};

use crate::refused;

pub use artifact::ArtifactPage;
pub use caches::CachesPage;
pub use compare_runs::CompareRunsPage;
pub use run::RunPage;
pub use runs::ActionsPage;
pub use starters::StartersPage;
pub use watched::{WatchedRun, watch as watch_run, watched as watched_runs};

gpui_kit::actions!(actions, [Next, Previous, OpenRun, Find, Leave, Refresh]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("Actions && !Input");
    let page = Some("Actions");
    vec![
        key("j", Next, nav, "Next run or job", "Actions"),
        key("down", Next, nav, "Next run or job", "Actions"),
        key("k", Previous, nav, "Previous run or job", "Actions"),
        key("up", Previous, nav, "Previous run or job", "Actions"),
        key("enter", OpenRun, nav, "Open", "Actions"),
        key("cmd-f", Find, page, "Find in the log", "Actions"),
        key("cmd-r", Refresh, page, "Refresh", "Actions"),
        key("escape", Leave, Some("Actions > Input"), "Leave the field", "Actions"),
        key("escape", Leave, page, "Leave the field", "Actions"),
    ]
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
        RunChange::Rerun { .. } | RunChange::RerunJob { .. } | RunChange::RerequestCheck { .. } => "Not run again",
        RunChange::Cancel { .. } => "Not cancelled",
        RunChange::Approve { .. } | RunChange::Review { .. } => "Review not sent",
        RunChange::DeleteRun { .. } => "Run not deleted",
        RunChange::DeleteCache { .. } => "Cache not deleted",
        RunChange::DeleteArtifact { .. } => "Artifact not deleted",
        RunChange::Start { .. } => "Workflow not started",
        RunChange::Enable { on: true, .. } => "Workflow not enabled",
        RunChange::Enable { on: false, .. } => "Workflow not disabled",
    }
}

fn refusals(list: &[(OutboxEntry, RunChange)], cx: &App) -> Option<Div> {
    let labeled: Vec<_> = list.iter().map(|(entry, change)| (entry.clone(), what_failed(change).to_string())).collect();
    refused::banners(&labeled, cx)
}
