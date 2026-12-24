//! What macOS shows a notification for.

use gpui_kit::{prelude::*, *};

use super::rows::{group, page, toggle_row};
use crate::hub;

pub struct Alerts;

impl Render for Alerts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = hub(cx).read(cx).settings.alerts.clone();
        let one = |title, desc, key, on| toggle_row(title, desc, key, on, !s.enabled, cx);
        let alerts = group("Alerts", cx)
            .child(toggle_row(
                "Enable alerts",
                "Show macOS notifications.",
                &["alerts", "enabled"],
                s.enabled,
                false,
                cx,
            ))
            .child(one(
                "Review requests",
                "When your review is requested.",
                &["alerts", "review_requests"],
                s.review_requests,
            ))
            .child(one("Mentions", "When you or your team are mentioned.", &["alerts", "mentions"], s.mentions))
            .child(one(
                "Failed checks",
                "When checks fail on your pull requests.",
                &["alerts", "failed_checks"],
                s.failed_checks,
            ));
        page("alert-settings", [alerts], cx)
    }
}
