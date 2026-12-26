//! What macOS shows a notification for.

use gpui_kit::{prelude::*, *};

use super::rows::{group, page, toggle_row};
use crate::hub;

pub struct Alerts;

pub(super) fn render_setting(file_key: &str, cx: &App) -> Option<Div> {
    let s = hub(cx).read(cx).settings.alerts.clone();
    Some(match file_key {
        "alerts.enabled" => toggle_row(
            "Enable alerts",
            ui::mac!("Show macOS notifications."),
            &["alerts", "enabled"],
            s.enabled,
            false,
            cx,
        ),
        "alerts.review_requests" => toggle_row(
            "Review requests",
            "When your review is requested.",
            &["alerts", "review_requests"],
            s.review_requests,
            !s.enabled,
            cx,
        ),
        "alerts.mentions" => toggle_row(
            "Mentions",
            "When you or your team are mentioned.",
            &["alerts", "mentions"],
            s.mentions,
            !s.enabled,
            cx,
        ),
        "alerts.failed_checks" => toggle_row(
            "Failed checks",
            "When checks fail on your pull requests.",
            &["alerts", "failed_checks"],
            s.failed_checks,
            !s.enabled,
            cx,
        ),
        _ => return None,
    })
}

impl Render for Alerts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keys = ["alerts.enabled", "alerts.review_requests", "alerts.mentions", "alerts.failed_checks"];
        let alerts = group("Alerts", cx).children(keys.into_iter().filter_map(|k| render_setting(k, cx)));
        page("alert-settings", [alerts], cx)
    }
}
