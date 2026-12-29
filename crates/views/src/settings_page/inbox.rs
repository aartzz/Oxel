//! How the inbox shows notifications, and the rules that sort them.

use super::rows::{group, page, segmented, setting_row, toggle_row};
use crate::{Route, bits::hstack, hub, rules_page};
use gpui_kit::{prelude::*, *};
use settings::{GroupBy, InboxOpens};
use ui::Button;

const GROUPS: &[(&str, &str, GroupBy)] = &[
    ("Date", "date", GroupBy::Date),
    ("Repository", "repository", GroupBy::Repository),
    ("Reason", "reason", GroupBy::Reason),
    ("None", "none", GroupBy::None),
];

const OPENS: &[(&str, &str, InboxOpens)] =
    &[("In a new tab", "tab", InboxOpens::Tab), ("In the same tab", "here", InboxOpens::Here)];

pub struct Inbox;

pub(super) fn render_setting(file_key: &str, cx: &App) -> Option<Div> {
    let s = hub(cx).read(cx).settings.inbox.clone();
    Some(match file_key {
        "inbox.group_by" => setting_row(
            &["inbox", "group_by"],
            "Group by",
            "How notifications are grouped.",
            false,
            segmented(&["inbox", "group_by"], s.group_by, GROUPS, cx),
            cx,
        ),
        "inbox.mark_read_on_open" => toggle_row(
            "Mark as read when opened",
            "Clear the unread dot on open.",
            &["inbox", "mark_read_on_open"],
            s.mark_read_on_open,
            false,
            cx,
        ),
        "inbox.opens" => setting_row(
            &["inbox", "opens"],
            "Open notifications",
            "Open a clicked notification in a new tab or in the same tab.",
            false,
            segmented(&["inbox", "opens"], s.opens, OPENS, cx),
            cx,
        ),
        _ => return None,
    })
}

fn rules_group(cx: &App) -> Div {
    let count = hub(cx).read(cx).settings.rules.len();
    let open = Button::new("open-rules")
        .accessibility_label("Open inbox rules")
        .label("Open")
        .on_click(|_, _, cx| rules_page::open(Route::InboxRules, cx));
    group("Inbox rules", cx).child(
        hstack(12.)
            .justify_between()
            .child(format!("{count} {}", if count == 1 { "rule" } else { "rules" }))
            .child(open),
    )
}

impl Render for Inbox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inbox = group("Inbox", cx)
            .children(render_setting("inbox.group_by", cx))
            .children(render_setting("inbox.mark_read_on_open", cx))
            .children(render_setting("inbox.opens", cx));
        page("inbox-settings", [inbox, rules_group(cx)], cx)
    }
}
