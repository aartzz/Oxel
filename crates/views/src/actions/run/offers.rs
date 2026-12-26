//! What can be done with this run right now, for its buttons and for the palette.

use gpui_kit::*;
use sync::actions::RunChange;
use ui::{Button, Notification, Octicon, WindowExt};

use super::{RunPage, watched};
use crate::{PageAction, Route, hub, page::action};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Offer {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: Octicon,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum What {
    Change(RunChange),
    /// Asks first.
    Delete,
    /// Asks first, whether it approves or rejects.
    Review(bool),
    Tell(bool),
    /// With the run before.
    Compare(u64),
}

impl RunPage {
    pub(super) fn offers(&self, cx: &App) -> Vec<Offer> {
        let Some(run) = &self.run else { return vec![] };
        let mut all = self.waiting_offers();
        let mut add = |id, name, icon, what| all.push(Offer { id, name, icon, what });
        let (id, done, writable, newest) = (self.id, run.is_done(), self.can_write(), self.attempt.is_none());

        if writable && done && newest && self.asked_at.is_none() {
            let any_failed = self.jobs.iter().any(|j| !matches!(j.conclusion.as_deref(), Some("success" | "skipped")));
            for (key, name, failed_only, debug) in [
                ("rerun", "Re-run all jobs", false, false),
                ("rerun-failed", "Re-run failed jobs", true, false),
                ("rerun-debug", "Re-run all jobs with debug logging", false, true),
                ("rerun-failed-debug", "Re-run failed jobs with debug logging", true, true),
            ] {
                if any_failed || !failed_only {
                    let change = RunChange::Rerun { run: id, failed_only, debug };
                    add(key, name, Octicon::Sync, What::Change(change));
                }
            }
        }
        if writable && !done && newest {
            let cancel = |force| What::Change(RunChange::Cancel { run: id, force });
            match self.cancelling {
                false => add("cancel-run", "Cancel run", Octicon::Stop, cancel(false)),
                true => add("force-cancel", "Force cancel", Octicon::Stop, cancel(true)),
            }
        }
        if !done && newest {
            match self.is_watched(cx) {
                true => add("alert-me", "Don't tell me when it ends", Octicon::BellSlash, What::Tell(false)),
                false => add("alert-me", "Tell me when it ends", Octicon::Bell, What::Tell(true)),
            }
        }
        if writable && done {
            add("delete-run", "Delete run…", Octicon::Trash, What::Delete);
        }
        if let Some(before) = self.previous_run {
            add("compare-run", "Compare with the run before", Octicon::GitCompare, What::Compare(before));
        }
        all
    }

    /// What a run that waits for someone needs.
    pub(super) fn waiting_offers(&self) -> Vec<Offer> {
        let Some(run) = &self.run else { return vec![] };
        let offer = |id, name, icon, what| Offer { id, name, icon, what };
        if run.conclusion.as_deref() == Some("action_required") {
            let approve = What::Change(RunChange::Approve { run: self.id });
            let may = self.can_write() && self.asked_at.is_none();
            return may.then(|| offer("approve-run", "Approve and run", Octicon::Check, approve)).into_iter().collect();
        }
        if run.is_done() || !self.pending.iter().any(|d| d.current_user_can_approve) {
            return vec![];
        }
        vec![
            offer("deploy-approve", "Approve and deploy…", Octicon::Rocket, What::Review(true)),
            offer("deploy-reject", "Reject…", Octicon::X, What::Review(false)),
        ]
    }

    pub(super) fn take(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            What::Change(change) => self.change(change, cx),
            What::Delete => self.delete_run(window, cx),
            What::Review(approve) => self.review(approve, window, cx),
            What::Tell(on) => {
                watched::watch(&hub(cx).read(cx).store, &self.as_watched(), on);
                cx.notify();
            }
            What::Compare(before) => {
                let (account, route) =
                    (self.account, Route::CompareRuns { repo: self.repo.clone(), before, after: self.id });
                // The new page takes the place of this one, which is still being changed.
                cx.defer(move |cx| hub(cx).clone().update(cx, |h, cx| h.open(account, route, false, cx)));
            }
        }
    }

    pub(super) fn page_actions(&self, cx: &mut Context<Self>) -> Vec<PageAction> {
        let all = self.offers(cx).into_iter();
        all.map(|offer| {
            action(offer.id, offer.name, offer.icon, cx, move |this, window, cx| {
                if this.offers(cx).contains(&offer) {
                    return this.take(offer.what.clone(), window, cx);
                }
                let text = format!("“{}” isn't possible anymore, because this run has changed.", offer.name);
                window.push_notification(Notification::warning(text), cx);
            })
        })
        .collect()
    }
}

impl Offer {
    pub fn button(self, cx: &mut Context<RunPage>) -> Button {
        let what = self.what;
        Button::new(self.id)
            .label(self.name)
            .on_click(cx.listener(move |this, _, window, cx| this.take(what.clone(), window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::time::Duration;

    use super::*;
    use crate::{
        Page,
        code::testing::{self, Opened},
    };

    #[gpui_kit::test]
    fn cancels_once_and_force_only_after_that(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let github = testing::demo(dir.path(), cx);
        let window = Opened::new(cx, |window, cx| RunPage::new(1, "acme/rocket".into(), 9002, None, None, window, cx));
        let ids = |cx: &mut TestAppContext| -> Vec<&'static str> {
            window.update(cx, |page, _, cx| page.offers(cx).iter().map(|offer| offer.id).collect())
        };
        testing::until(cx, "the run", |cx| {
            let ids = ids(cx);
            ids.contains(&"cancel-run") && ids.contains(&"deploy-approve")
        });
        assert!(!ids(cx).contains(&"force-cancel") && !ids(cx).contains(&"delete-run"));
        let cancel =
            window.update(cx, |page, _, cx| page.actions(cx).into_iter().find(|a| a.id == "cancel-run").unwrap());
        for _ in 0..2 {
            window.run(cx, &cancel);
        }
        let sent = || github.requests().into_iter().filter(|r| r.method == "POST" && r.path != "/graphql").count();
        testing::until(cx, "the request", |_| sent() > 0);
        std::thread::sleep(Duration::from_millis(300));
        cx.run_until_parked();
        assert_eq!(sent(), 1);
    }

    #[gpui_kit::test]
    fn runs_again_once_until_it_shows(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let _github = testing::demo(dir.path(), cx);
        let window = Opened::new(cx, |window, cx| RunPage::new(1, "acme/rocket".into(), 9002, None, None, window, cx));
        testing::until(cx, "the run", |cx| window.update(cx, |page, _, _| page.run.is_some() && page.can_write()));
        window.update(cx, |page, _, cx| {
            let has = |page: &RunPage, cx: &App, id| page.offers(cx).iter().any(|offer| offer.id == id);
            let run = page.run.as_mut().unwrap();
            (run.status, run.conclusion) = ("completed".into(), Some("failure".into()));
            assert!(has(page, cx, "rerun") && has(page, cx, "delete-run"));
            page.asked_at = page.state();
            assert!(!has(page, cx, "rerun"));
            page.run.as_mut().unwrap().conclusion = Some("action_required".into());
            page.asked_at = None;
            assert!(has(page, cx, "approve-run"));
            page.asked_at = page.state();
            assert!(!has(page, cx, "approve-run"));
        });
    }
}
