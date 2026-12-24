//! What can be done about alerts: closing them with a reason, opening them again.

use gpui_kit::{prelude::*, *};
use store::{OutboxEntry, OutboxState};
use sync::{
    Action,
    security::{AlertChange, AlertKind},
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, InputState, WindowExt, color};

use crate::{
    bits::{hstack, vstack},
    hub,
    repos::field_label,
};

pub(super) fn act(account: u64, repo: &str, kind: AlertKind, number: u64, change: AlertChange, cx: &App) {
    let _ = hub(cx).read(cx).engine.act(account, Action::Alert { repo: repo.into(), kind, number, change });
}

/// Changes to alerts of a repository that GitHub refused, of one alert or of a whole kind.
pub(super) fn refused(
    account: u64,
    repo: &str,
    kind: AlertKind,
    only: Option<u64>,
    cx: &App,
) -> Vec<(OutboxEntry, String)> {
    let entries = hub(cx).read(cx).store.outbox(Some(account)).unwrap_or_default();
    let failed = entries.into_iter().filter(|entry| entry.state == OutboxState::Failed);
    let ours = failed.filter_map(|entry| {
        let Action::Alert { repo: of, kind: a, number, change } = serde_json::from_str(&entry.action).ok()? else {
            return None;
        };
        let words = match change {
            AlertChange::Dismiss { .. } => "not closed",
            AlertChange::Reopen => "not opened again",
            AlertChange::Assign { .. } => "not assigned",
            AlertChange::MakeFix => "no fix made",
            AlertChange::CommitFix { .. } => "fix not committed",
        };
        let ours = of == repo && a == kind && only.is_none_or(|n| n == number);
        ours.then(|| (entry, format!("Alert {number}: {words}")))
    });
    ours.collect()
}

/// What closing is called: a secret is resolved, everything else dismissed.
pub(super) fn close_word(kind: AlertKind) -> &'static str {
    if kind == AlertKind::Secret { "Close as" } else { "Dismiss" }
}

/// Asks why, then closes the alerts. GitHub wants a reason for each.
pub(super) fn ask_why(
    (account, repo, kind): (u64, String, AlertKind),
    numbers: Vec<u64>,
    done: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let comment = cx.new(|cx| InputState::new(window, cx).placeholder("Optional"));
    let chosen = cx.new(|_| None::<usize>);
    let done = std::rc::Rc::new(done);
    let title = match numbers.as_slice() {
        [one] => format!("Close alert {one}"),
        many => format!("Close {} alerts", many.len()),
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = cx.palette();
        let at = *chosen.read(cx);
        let reasons = kind.reasons().iter().enumerate().map(|(i, &(_, words))| {
            let on = at == Some(i);
            let chosen = chosen.clone();
            let dot = div()
                .flex_none()
                .size(px(16.))
                .rounded_full()
                .border_1()
                .border_color(color(if on { p.border_accent_emphasis } else { p.border_default }))
                .when(on, |d| d.border_4());
            hstack(8.)
                .id(("reason", i))
                .role(Role::RadioButton)
                .aria_label(words)
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(move |_, window, cx| {
                    chosen.update(cx, |chosen, _| *chosen = Some(i));
                    window.refresh();
                })
                .child(dot)
                .child(words)
        });
        let go = {
            let (repo, numbers, comment, done) = (repo.clone(), numbers.clone(), comment.clone(), done.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let Some((reason, _)) = at.and_then(|i| kind.reasons().get(i)) else { return };
                let comment = comment.read(cx).value().trim().to_string();
                for number in &numbers {
                    let change = AlertChange::Dismiss { reason: (*reason).into(), comment: comment.clone() };
                    act(account, &repo, kind, *number, change, cx);
                }
                window.close_dialog(cx);
                done(cx);
            }
        };
        let buttons = hstack(8.)
            .justify_end()
            .child(Button::new("stay").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("close-alerts").primary().label("Close").disabled(at.is_none()).on_click(go));
        let inner = vstack(16.)
            .py(px(8.))
            .child(vstack(2.).children(reasons))
            .child(
                vstack(6.).child(field_label("Comment", false, cx)).child(Input::new(&comment).aria_label("Comment")),
            )
            .child(buttons);
        dialog.title(title.clone()).w(px(480.)).child(inner)
    });
}

/// The words of a reason, for what GitHub calls it.
pub(super) fn reason_words(kind: AlertKind, reason: &str) -> String {
    let known = kind.reasons().iter().find(|(id, _)| *id == reason).map(|(_, words)| (*words).to_string());
    known.unwrap_or_else(|| reason.replace('_', " "))
}
