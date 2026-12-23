//! The Checks tab, and the list of checks in the merge box.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, Palette, color, octicon, time};

use super::{
    ThreadPage,
    model::{Check, Outcome},
};
use crate::{bits::hstack, open_link};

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

/// How long it took, such as "3 min 5 s".
fn took(check: &Check) -> Option<String> {
    let from = time::parse(check.started_at.as_deref()?)?;
    let to = check.completed_at.as_deref().and_then(time::parse).unwrap_or_else(time::now);
    let seconds = (to - from).max(0);
    Some(match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    })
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
    pub(super) fn check_rows(&self, cx: &App) -> Vec<AnyElement> {
        let p = cx.palette();
        let account = self.subject.account;
        let row = |(i, check): (usize, &Check)| {
            let (icon, tint) = outcome_icon(check.outcome, p);
            let url = check.url.clone();
            hstack(10.)
                .id(("check", i))
                .w_full()
                .px(px(16.))
                .py(px(8.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .when_some(url, |d, url| {
                    d.role(Role::Link)
                        .cursor_pointer()
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().platform, cx))
                })
                .child(octicon(icon, tint))
                .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(check.name.clone()))
                .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).child(check.detail.clone()))
                .children(
                    took(check)
                        .map(|took| div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(took)),
                )
                .into_any_element()
        };
        self.model.checks.iter().enumerate().map(row).collect()
    }

    pub(super) fn checks(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let body = div().id("checks").flex_1().min_h_0().w_full().overflow_y_scroll().p(px(24.));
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
        body.child(div().max_w(px(1100.)).mx_auto().child(list.children(self.check_rows(cx)))).into_any_element()
    }
}
