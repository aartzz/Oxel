//! A Mac alert when a workflow run ends that the user asked about.

use std::time::Duration;

use github::actions::WorkflowRun;
use gpui_kit::*;
use sync::{Priority, actions};
use views::{Place, Route, hub, watch_run, watched_runs};

/// How often each of these runs is asked about.
const EVERY: Duration = Duration::from_secs(60);

/// How a run ended, in words. `None` while it goes on.
fn ending(run: &WorkflowRun) -> Option<&'static str> {
    if !run.is_done() {
        return None;
    }
    Some(match run.conclusion.as_deref() {
        Some("success") => "Succeeded",
        Some("cancelled") => "Was cancelled",
        Some("skipped") => "Was skipped",
        Some("timed_out") => "Took too long",
        Some("action_required") => "Needs your approval",
        _ => "Failed",
    })
}

/// Shows what ended, and asks about the rest.
fn look(cx: &mut App) {
    let hub = hub(cx).read(cx);
    let (store, engine) = (hub.store.clone(), hub.engine.clone());
    let alerts_enabled = hub.settings.alerts.enabled;
    let accounts: Vec<u64> = hub.accounts.iter().map(|a| a.id).collect();
    for watched in watched_runs(&store) {
        if !accounts.contains(&watched.account) {
            watch_run(&store, &watched, false);
            continue;
        }
        let want = actions::run(&watched.repo, watched.run, None);
        let run = store.page_as::<WorkflowRun>(watched.account, &want.key()).ok().flatten();
        let Some((run, how)) = run.and_then(|run| ending(&run).map(|how| (run, how))) else {
            engine.want(watched.account, want, Priority::Background, 0);
            continue;
        };
        if alerts_enabled {
            let route = Route::Run { repo: watched.repo.clone(), id: watched.run, attempt: None, job: None };
            let place = Place { account: watched.account, route };
            views::desktop_alert::send(
                SystemNotification {
                    tag: serde_json::to_string(&place).unwrap_or_default().into(),
                    title: run.display_title.clone().into(),
                    body: format!("{how}: {} #{} in {}", run.name, run.run_number, watched.repo).into(),
                    actions: vec![],
                },
                cx,
            );
        }
        watch_run(&store, &watched, false);
    }
}

/// Runs as long as the app. Without a watched run it only reads one setting.
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(EVERY).await;
            cx.update(look);
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn only_a_run_that_is_over_has_an_ending() {
        let run = |status: &str, conclusion: Option<&str>| WorkflowRun {
            status: status.into(),
            conclusion: conclusion.map(String::from),
            ..Default::default()
        };
        assert_eq!(ending(&run("in_progress", None)), None);
        assert_eq!(ending(&run("completed", Some("success"))), Some("Succeeded"));
        assert_eq!(ending(&run("completed", Some("startup_failure"))), Some("Failed"));
    }
}
