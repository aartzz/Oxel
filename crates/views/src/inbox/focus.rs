//! Focus: the inbox one thread after the other, each on its own page, with a bar above it.
//! The threads are those that the list showed when it began, in that order.

use gpui_kit::{prelude::*, *};
use store::Thread;
use sync::Action;
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Octicon, color, octicon, time};

use super::{Id, InboxView, reason, target};
use crate::{How, Hub, Place, Route, hub};

gpui_kit::actions!(focus, [Done, Snooze, Next]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let page = Some("Oxel && !Input");
    vec![
        key("shift-e", Done, page, "Mark as done", "Focus"),
        key("shift-h", Snooze, page, "Snooze", "Focus"),
        key("shift-n", Next, page, "Next thread", "Focus"),
    ]
}

/// The threads to go through, and where the user is.
#[derive(Debug, Clone)]
pub struct Focusing {
    ids: Vec<Id>,
    at: usize,
    /// What the page of the current thread is about, see `about`.
    page: (u64, String),
}

/// The address of a thing without its tabs, comments and searches: `/acme/rocket/pull/12`.
fn about(route: &Route) -> String {
    let url = route.url();
    let plain = url.split(['?', '#']).next().unwrap_or_default();
    let path = plain.split_once("://").map_or(plain, |(_, rest)| rest.split_once('/').map_or("", |(_, path)| path));
    let mut parts: Vec<&str> = path.split('/').collect();
    // `/pull/12`, but `/actions/runs/7` and `/releases/tag/v1`.
    let long = matches!(parts.get(2), Some(&("actions" | "releases" | "security")));
    parts.truncate(if long { 5 } else { 4 });
    parts.join("/").to_lowercase()
}

/// The first of `ids` from `from` on that is still in the inbox and has a page in Oxel.
fn next(ids: &[Id], from: usize, inbox: &[Thread], now: i64) -> Option<(usize, Thread, Route)> {
    ids.iter().enumerate().skip(from).find_map(|(i, id)| {
        let t = inbox.iter().find(|t| t.account == id.0 && t.id == id.1)?;
        let waits = t.muted || t.snoozed_until.is_some_and(|until| until as i64 > now);
        let route = target(t).ok().filter(|_| !waits && t.kind != "RepositoryInvitation")?;
        Some((i, t.clone(), route))
    })
}

impl InboxView {
    pub(super) fn focus_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let some = self.shown().any(|(_, t)| target(t).is_ok());
        Button::new("focus")
            .label("Focus")
            .icon(Octicon::ScreenFull)
            .disabled(!some)
            .tooltip("Go through this list one by one (f)")
            .on_click(cx.listener(|this, _, _, cx| this.start_focus(cx)))
    }

    /// Begins at the selected thread, or at the top.
    pub(super) fn start_focus(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<Id> = self.shown().map(|(_, t)| (t.account, t.id.clone())).collect();
        let at = ids.iter().position(|id| self.selected.as_ref() == Some(id)).unwrap_or(0);
        hub(cx).clone().update(cx, |hub, cx| hub.focus_on(ids, at, How::Here, cx));
    }
}

impl Hub {
    fn focus_on(&mut self, ids: Vec<Id>, from: usize, how: How, cx: &mut Context<Self>) {
        let inbox = self.store.inbox(None).unwrap_or_default();
        let Some((at, t, route)) = next(&ids, from, &inbox, time::now()) else {
            self.focusing = None;
            return self.open_as(how, 0, Route::Inbox, cx);
        };
        if t.unread && self.settings.inbox.mark_read_on_open {
            let _ = self.engine.act(t.account, Action::MarkRead { thread: t.id });
        }
        self.focusing = Some(Focusing { ids, at, page: (t.account, about(&route)) });
        self.open_as(how, t.account, route, cx);
        cx.notify();
    }

    /// The thread that Focus is at, if this is its page.
    fn focused(&self, place: &Place) -> Option<(&Focusing, &Id)> {
        let run = self.focusing.as_ref()?;
        let here = run.page.0 == place.account && run.page.1 == about(&place.route);
        here.then(|| Some((run, run.ids.get(run.at)?))).flatten()
    }

    /// A page can lead on to another, such as from a title to its discussion.
    pub fn focus_moved(&mut self, old: &Place, new: &Place) {
        if self.focused(old).is_some()
            && let Some(run) = &mut self.focusing
        {
            run.page = (new.account, about(&new.route));
        }
    }

    /// Does what the bar's buttons and keys say. False if this page isn't Focus's.
    pub fn focus_step(&mut self, place: &Place, step: Step, cx: &mut Context<Self>) -> bool {
        let Some((run, (account, id))) = self.focused(place) else { return false };
        let (run, account, id) = (run.clone(), *account, id.clone());
        let _ = match step {
            Step::Leave => {
                self.focusing = None;
                cx.notify();
                return true;
            }
            Step::Next => Ok(()),
            Step::Done => self.engine.act(account, Action::MarkDone { thread: id }).map(drop).map_err(drop),
            Step::Snooze => {
                let at = time::next_morning(time::now(), time::local_offset(), false);
                self.store.snooze(account, &id, Some(at as u64)).map_err(drop)
            }
        };
        self.focus_on(run.ids, run.at + 1, How::Replace, cx);
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Done,
    Snooze,
    Next,
    Leave,
}

/// The bar above the page of a thread that Focus is at.
pub fn focus_bar(place: &Place, cx: &App) -> Option<AnyElement> {
    let p = cx.palette();
    let (run, id) = hub(cx).read(cx).focused(place)?;
    let store = &hub(cx).read(cx).store;
    let threads = store.inbox(Some(id.0)).unwrap_or_default();
    let why = threads.iter().find(|t| t.id == id.1).map(|t| reason(&t.reason).to_string());
    let button = |name: &'static str, label: &'static str, icon: Octicon, tip: &'static str, step: Step| {
        let place = place.clone();
        Button::new(name).small().label(label).icon(icon).tooltip(tip).on_click(move |_, _, cx| {
            hub(cx).clone().update(cx, |hub, cx| hub.focus_step(&place, step, cx));
        })
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(8.))
            .border_t_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_accent_muted))
            .child(octicon(Octicon::Inbox, p.fg_accent))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{} of {}", run.at + 1, run.ids.len())))
            .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).children(why))
            .child(button("focus-done", "Done", Octicon::Check, "Done (Shift-E)", Step::Done))
            .child(button("focus-snooze", "Snooze", Octicon::Clock, "Until tomorrow (Shift-H)", Step::Snooze))
            .child(button("focus-next", "Next", Octicon::ArrowRight, "Leave it as it is (Shift-N)", Step::Next))
            .child(button("focus-leave", "Leave", Octicon::X, "Leave Focus", Step::Leave).ghost())
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_page_stays_the_same_in_its_tabs() {
        let route = |url: &str| about(&Route::from_url(url).unwrap());
        let pull = "https://github.com/acme/rocket/pull/12";
        assert_eq!(route(pull), route(&format!("{pull}/files")));
        assert_ne!(route(pull), route("https://github.com/acme/rocket/pull/13"));
        let run = |id: u32| route(&format!("https://github.com/acme/rocket/actions/runs/{id}"));
        assert_ne!(run(1), run(2));
    }

    #[test]
    fn what_was_dealt_with_is_left_out() {
        let thread = |id: &str| Thread {
            account: 1,
            id: id.into(),
            repo: "acme/rocket".into(),
            kind: "Issue".into(),
            number: Some(7),
            ..Default::default()
        };
        let inbox = [
            Thread { muted: true, ..thread("b") },
            Thread { snoozed_until: Some(100), ..thread("c") },
            thread("d"),
            Thread { kind: "RepositoryInvitation".into(), ..thread("e") },
        ];
        let ids: Vec<Id> = ["a", "b", "c", "d", "e"].map(|id| (1, id.into())).into();
        let at = |from, now| next(&ids, from, &inbox, now).map(|(i, ..)| i);
        assert_eq!(at(0, 50), Some(3));
        assert_eq!(at(0, 100), Some(2), "its snooze ended");
        assert_eq!(at(4, 50), None);
    }
}
