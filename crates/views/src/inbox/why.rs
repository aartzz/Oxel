//! "Why am I getting this?", and muting a thread. GitHub has nothing that mutes for good: it
//! writes again once the user comments or is mentioned. So a muted thread is a mark in Oxel's
//! own cache, nothing is sent, and it stays until the user takes it back.

use gpui_kit::{prelude::*, *};
use store::Thread;
use ui::{ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, PopupMenuItem, WindowExt, color};

use super::{Before, Entry, InboxView};
use crate::{How, Route, hub};

/// GitHub's reason for a thread, as a sentence.
fn because(reason: &str) -> &'static str {
    match reason {
        "assign" => "You were assigned to it.",
        "author" => "You opened it.",
        "comment" => "You commented on it.",
        "ci_activity" => "A workflow run that you started has finished.",
        "invitation" => "You were invited to the repository, and you accepted.",
        "manual" => "You subscribed to it yourself.",
        "mention" => "Somebody mentioned you in it.",
        "team_mention" => "Somebody mentioned a team that you are in.",
        "review_requested" => "Your review, or that of a team that you are in, was requested.",
        "security_alert" => "GitHub found a weakness in a repository whose security alerts you get.",
        "security_advisory_credit" => "You were credited for a security advisory.",
        "state_change" => "You closed, merged or reopened it.",
        "subscribed" => "You watch the repository, so you hear about everything in it.",
        "approval_requested" => "A deployment waits for your approval.",
        "member_feature_requested" => "Somebody in your organization asked for a feature.",
        _ => "GitHub gives a reason that Oxel doesn't know.",
    }
}

/// What Oxel itself does with the thread, if anything.
fn here(e: &Entry) -> Option<String> {
    let t = &e.thread;
    Some(match &e.effect.skipped_by {
        _ if t.muted => "You muted it in Oxel. It stays out of the inbox until you unmute it.".into(),
        Some(rule) => format!("Your rule \"{rule}\" keeps it out of the inbox."),
        None if e.effect.muted => "One of your rules mutes it: it never counts as unread and never alerts.".into(),
        None => return None,
    })
}

impl InboxView {
    pub(super) fn mute(&mut self, threads: &[Thread], muted: bool, cx: &mut Context<Self>) {
        if threads.is_empty() {
            return;
        }
        self.step_off(threads);
        let store = hub(cx).read(cx).store.clone();
        for t in threads {
            let _ = store.set_muted(t.account, &t.id, muted);
        }
        self.checked.clear();
        let done = if muted { "Muted" } else { "Unmuted" };
        let text = match threads {
            [_] if muted => "Muted until you unmute it".into(),
            [_] => done.to_string(),
            _ => format!("{done} {} threads", threads.len()),
        };
        let before = threads.iter().map(|t| ((t.account, t.id.clone()), Before::Muted(t.muted))).collect();
        self.offer_undo(text, before, cx);
    }

    /// Mutes, or brings back when all of them are muted already.
    pub(super) fn toggle_mute(&mut self, threads: &[Thread], cx: &mut Context<Self>) {
        self.mute(threads, threads.iter().any(|t| !t.muted), cx);
    }

    /// The "…" at the end of a row.
    pub(super) fn more_menu(&self, t: &Thread, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, view) = (t.clone(), cx.weak_entity());
        // The menu opens on click, so the row must not open too.
        div().id("more").on_click(|_, _, cx| cx.stop_propagation()).child(
            Button::new("more-menu").ghost().small().icon(Octicon::KebabHorizontal).tooltip("More").dropdown_menu(
                move |menu, _, _| {
                    let (why, asked) = (view.clone(), t.clone());
                    let from = format!("repo:{} reason:{}", t.repo, t.reason);
                    let (mute, quiet) = (view.clone(), t.clone());
                    menu.item(PopupMenuItem::new("Why am I getting this?").on_click(move |_, window, cx| {
                        let _ = why.update(cx, |this, cx| this.explain(&asked, window, cx));
                    }))
                    .item(PopupMenuItem::new("Make a rule from this\u{2026}").on_click(move |_, _, cx| {
                        let route = Route::InboxRule { index: None, from: from.clone() };
                        hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Here, 0, route, cx));
                    }))
                    .item(PopupMenuItem::new(if t.muted { "Unmute" } else { "Mute" }).on_click(
                        move |_, _, cx| {
                            let _ = mute.update(cx, |this, cx| this.toggle_mute(std::slice::from_ref(&quiet), cx));
                        },
                    ))
                },
            ),
        )
    }

    fn explain(&mut self, t: &Thread, window: &mut Window, cx: &mut Context<Self>) {
        let same = |e: &&Entry| e.thread.account == t.account && e.thread.id == t.id;
        let here = self.entries.iter().find(same).and_then(here);
        let (t, view) = (t.clone(), cx.weak_entity());
        window.open_dialog(cx, move |dialog, _, cx| {
            let p = cx.palette();
            let act = |name: &'static str, label: &'static str, act: fn(&mut InboxView, &[Thread], &mut Context<_>)| {
                let (t, view) = (t.clone(), view.clone());
                Button::new(name).label(label).on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let _ = view.update(cx, |this, cx| {
                        this.focus.clone().focus(window, cx);
                        act(this, std::slice::from_ref(&t), cx);
                    });
                })
            };
            let choice = |button: Button, words: &'static str| {
                let words = div().flex_1().min_w_0().text_color(color(p.fg_muted)).child(words);
                div().flex().items_center().gap(px(16.)).child(words).child(button)
            };
            let mute = if t.muted {
                choice(act("unmute", "Unmute", InboxView::toggle_mute), "Back into the inbox, with all its news.")
            } else {
                choice(
                    act("mute", "Mute", InboxView::toggle_mute),
                    "Only in Oxel, whatever happens in it, until you unmute it. GitHub isn't told.",
                )
            };
            dialog.title("Why am I getting this?").w(px(520.)).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(t.title.clone()))
                            .child(because(&t.reason))
                            .children(here.clone()),
                    )
                    .child(choice(
                        act("unsubscribe", "Unsubscribe", InboxView::unsubscribe),
                        "On GitHub, until you comment or are mentioned. It also leaves the inbox.",
                    ))
                    .child(mute),
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::Filter, *};
    use crate::rules::Effect;

    #[test]
    fn a_muted_thread_is_only_with_the_muted_ones() {
        let thread = Thread { muted: true, unread: true, reason: "mention".into(), ..Default::default() };
        let effect = Effect { muted: true, skipped_by: Some("bots".into()), ..Default::default() };
        let mut e = Entry { thread, effect, snoozed: true };
        let shown = |e: &Entry| -> Vec<Filter> {
            Filter::MAIN.into_iter().chain(Filter::REASONS).filter(|f| f.keeps(e)).collect()
        };
        assert_eq!(shown(&e), [Filter::Muted]);
        assert!(here(&e).unwrap().starts_with("You muted it"));
        e.thread.saved = true;
        assert_eq!(shown(&e), [Filter::Saved, Filter::Muted]);
        e.thread.muted = false;
        assert_eq!(shown(&e), [Filter::Saved, Filter::Snoozed]);
    }
}
