//! The Checks tab, and the list of checks in the merge box.

use github::models::CheckRun;
use gpui_kit::{prelude::*, *};
use sync::{Action, actions::RunChange};
use ui::{ActiveLook, Button, Octicon, Palette, color, octicon, time};

use super::{
    ThreadPage,
    model::{Check, Outcome},
};
use crate::{
    bits::{hstack, page_row},
    hub, open_link,
};

/// Check run id if this check has completed and comes from an app other than GitHub Actions.
pub(super) fn rerequest_id(run: &CheckRun) -> Option<u64> {
    if run.id == 0 || run.status != "completed" {
        return None;
    }
    let app = run.app.as_ref()?;
    if app.slug.as_deref() == Some("github-actions") || app.name == "GitHub Actions" {
        return None;
    }
    Some(run.id)
}

pub(super) fn outcome_icon(outcome: Outcome, p: &Palette) -> (Octicon, u32) {
    match outcome {
        Outcome::Passed => (Octicon::CheckCircleFill, p.fg_success),
        Outcome::Failed => (Octicon::XCircleFill, p.fg_danger),
        Outcome::Running => (Octicon::DotFill, p.fg_attention),
        Outcome::Queued => (Octicon::Clock, p.fg_attention),
        Outcome::Skipped => (Octicon::Skip, p.fg_muted),
        Outcome::Neutral => (Octicon::SquareFill, p.fg_muted),
    }
}

fn took(check: &Check) -> Option<String> {
    let from = time::parse(check.started_at.as_deref()?)?;
    let to = check.completed_at.as_deref().and_then(time::parse).unwrap_or_else(time::now);
    Some(time::took(to - from))
}

/// Such as "1 failing, 3 successful".
pub(super) fn summary(checks: &[Check]) -> String {
    let count = |outcome| checks.iter().filter(|c| c.outcome == outcome).count();
    [
        (count(Outcome::Failed), "failing"),
        (count(Outcome::Running) + count(Outcome::Queued), "in progress"),
        (count(Outcome::Skipped), "skipped"),
        (count(Outcome::Neutral), "neutral"),
        (count(Outcome::Passed), "successful"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect::<Vec<_>>()
    .join(", ")
}

impl ThreadPage {
    pub(super) fn check_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = cx.palette();
        let account = self.subject.account;
        let can_write = self.can_write();
        let sha = self.model.sha().to_string();
        let row = |(i, check): (usize, &Check)| {
            let (icon, tint) = outcome_icon(check.outcome, p);
            let url = check.url.clone();
            let rerun = can_write.then_some(()).and(check.rerequest_id).map(|id| {
                let sha = sha.clone();
                Button::new(("rerun-check", id)).small().label("Re-run").on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let change = RunChange::RerequestCheck { check_run: id, sha: sha.clone() };
                    let action = Action::Run { repo: this.subject.repo.clone(), change };
                    let _ = hub(cx).read(cx).engine.act(this.subject.account, action);
                }))
            });
            hstack(10.)
                .id(("check", i))
                .w_full()
                .px(px(16.))
                .py(px(8.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .when_some(url, |d, url| {
                    d.role(Role::Link)
                        .aria_label(check.name.clone())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
                })
                .child(octicon(icon, tint))
                .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(check.name.clone()))
                .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).child(check.detail.clone()))
                .children(
                    took(check)
                        .map(|took| div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(took)),
                )
                .children(rerun)
                .into_any_element()
        };
        self.model.checks.iter().enumerate().map(row).collect()
    }

    pub(super) fn checks(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let body = div()
            .id("checks")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(self.room() + px(24.))
            .pb(px(24.));
        if self.model.checks.is_empty() {
            let text = "No checks have run on this commit.";
            return body.child(div().text_center().text_color(color(p.fg_muted)).child(text)).into_any_element();
        }
        let head = div()
            .px(px(16.))
            .py(px(10.))
            .rounded_t(px(6.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .font_weight(FontWeight::SEMIBOLD)
            .child(summary(&self.model.checks));
        let list = div().rounded(px(6.)).border_1().border_color(color(p.border_default)).child(head);
        body.child(page_row(window, list.children(self.check_rows(cx)))).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::models::{App, CheckRun};

    use super::rerequest_id;

    fn run(id: u64, status: &str, app: Option<App>) -> CheckRun {
        CheckRun { id, status: status.into(), app, ..Default::default() }
    }

    #[test]
    fn only_completed_checks_from_other_apps_can_be_rerequested() {
        let vercel = App { id: 8329, slug: Some("vercel".into()), name: "Vercel".into() };
        let actions = App { id: 15368, slug: Some("github-actions".into()), name: "GitHub Actions".into() };
        let actions_by_name = App { id: 99, slug: None, name: "GitHub Actions".into() };

        assert_eq!(rerequest_id(&run(5006, "completed", Some(vercel.clone()))), Some(5006));
        assert_eq!(rerequest_id(&run(5006, "queued", Some(vercel.clone()))), None);
        assert_eq!(rerequest_id(&run(5006, "in_progress", Some(vercel.clone()))), None);
        assert_eq!(rerequest_id(&run(0, "completed", Some(vercel))), None);
        assert_eq!(rerequest_id(&run(5001, "completed", Some(actions))), None);
        assert_eq!(rerequest_id(&run(5001, "completed", Some(actions_by_name))), None);
        assert_eq!(rerequest_id(&run(5006, "completed", None)), None);
    }
}
