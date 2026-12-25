//! How the inbox shows notifications, and the rules that sort them.

use super::rows::{group, page, row, segmented, toggle_row};
use crate::{Route, bits::hstack, hub, rules_page};
use gpui_kit::{prelude::*, *};
use settings::GroupBy;
use ui::Button;

const GROUPS: &[(&str, &str, GroupBy)] = &[
    ("Date", "date", GroupBy::Date),
    ("Repository", "repository", GroupBy::Repository),
    ("Reason", "reason", GroupBy::Reason),
    ("None", "none", GroupBy::None),
];

pub struct Inbox;

fn rules_group(cx: &App) -> Div {
    let count = hub(cx).read(cx).settings.rules.len();
    let open = Button::new("open-rules").label("Open").on_click(|_, _, cx| rules_page::open(Route::InboxRules, cx));
    group("Inbox rules", cx).child(
        hstack(12.)
            .justify_between()
            .child(format!("{count} {}", if count == 1 { "rule" } else { "rules" }))
            .child(open),
    )
}

impl Render for Inbox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = hub(cx).read(cx).settings.inbox.clone();
        let inbox = group("Inbox", cx)
            .child(row(
                "Group by",
                "How notifications are grouped.",
                false,
                segmented(&["inbox", "group_by"], s.group_by, GROUPS, cx),
                cx,
            ))
            .child(toggle_row(
                "Mark as read when opened",
                "Clear the unread dot on open.",
                &["inbox", "mark_read_on_open"],
                s.mark_read_on_open,
                false,
                cx,
            ));
        page("inbox-settings", [inbox, rules_group(cx)], cx)
    }
}
