//! How the inbox shows notifications, and the rules that sort them.

use gpui_kit::{prelude::*, *};
use settings::GroupBy;
use ui::{ActiveLook, Octicon, Switch, color};

use super::rows::{group, page, row, segmented, toggle_row};
use crate::{
    bits::{hstack, icon_button, vstack},
    hub, rules,
};

const GROUPS: &[(&str, &str, GroupBy)] = &[
    ("Date", "date", GroupBy::Date),
    ("Repository", "repository", GroupBy::Repository),
    ("None", "none", GroupBy::None),
];

pub struct Inbox;

fn rules_group(cx: &App) -> Div {
    let p = cx.palette();
    let hub = hub(cx).read(cx);
    let threads = hub.store.inbox(None).unwrap_or_default();
    let rows = hub.settings.rules.iter().enumerate().map(|(i, rule)| {
        let caught = threads.iter().filter(|t| rules::matches(rule, t)).count();
        let what = format!("{} \u{2192} {}", rules::condition(rule), rules::action(&rule.then));
        let name = if rule.name.is_empty() { what.clone() } else { rule.name.clone() };
        let change = move |enabled: Option<bool>, cx: &mut App| {
            crate::hub(cx).clone().update(cx, |hub, cx| hub.change_settings(|file| file.change_rule(i, enabled), cx));
        };
        hstack(12.)
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(div().truncate().text_color(color(p.fg_muted)).child(what)),
            )
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("catches {caught} now")))
            .child(Switch::new(("rule", i)).checked(rule.enabled).on_click(move |on, _, cx| change(Some(*on), cx)))
            .child(
                icon_button(("remove-rule", i), Octicon::Trash, "Remove rule", p)
                    .on_click(move |_, _, cx| change(None, cx)),
            )
    });
    let help = "To make one, search the inbox for what it should catch, then choose Save. Rules only change what you \
                see here, and removing one brings everything back.";
    group("Inbox rules", cx).child(div().text_color(color(p.fg_muted)).child(help)).child(vstack(0.).children(rows))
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
