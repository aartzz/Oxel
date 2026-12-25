//! News while the page is on screen: listening to a pull request, looking by itself, and a word
//! about comments that arrived further down.

use std::time::Instant;

use gpui_kit::{prelude::*, *};
use sync::{LiveGuard, wants};
use ui::{ActiveLook, Octicon, color, octicon, time};

use super::{
    At, FRESH, Row, Tab, ThreadPage,
    model::{Entry, Model},
};
use crate::{
    SettingsChanged,
    bits::hstack,
    hub,
    pace::{self, FrontChanged, Pace},
};

pub(super) struct Live {
    /// While it exists, events of this pull request refresh what they are about.
    guard: Option<LiveGuard>,
    /// When everything was last asked for.
    all: Instant,
    opened: i64,
    /// Comments that came since then and weren't on screen yet, by their post's key.
    news: Vec<u64>,
    /// Where the list was when the page was last drawn.
    at: Option<(usize, Pixels)>,
}

impl Live {
    pub(super) fn new() -> Self {
        Self { guard: None, all: Instant::now(), opened: time::now(), news: vec![], at: None }
    }

    pub(super) fn is_news(&self, key: u64) -> bool {
        self.news.contains(&key)
    }
}

/// Posts of others in `now` that aren't in `old` and were written after `since`, and those of `news`
/// that are still there.
fn arrived(old: &Model, now: &Model, news: &[u64], since: i64, me: &str) -> Vec<u64> {
    let known: Vec<u64> = posts(old).map(|post| post.key).collect();
    let new = |post: &&super::model::Post| {
        !post.user.login.eq_ignore_ascii_case(me) && time::parse(&post.when).is_some_and(|when| when >= since)
    };
    let kept = |key: &u64| if known.contains(key) { news.contains(key) } else { true };
    posts(now).filter(new).map(|post| post.key).filter(kept).collect()
}

fn posts(model: &Model) -> impl Iterator<Item = &super::model::Post> {
    let entries = model.entries.iter().filter_map(|entry| match entry {
        Entry::Post(post) => Some(&**post),
        _ => None,
    });
    entries.chain(model.threads.iter().flat_map(|thread| &thread.posts))
}

impl ThreadPage {
    pub(super) fn follow_news(cx: &mut Context<Self>) {
        pace::keep_looking(|_, _| Pace::Open, Self::look, cx);
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, _: &FrontChanged, cx| this.listen(cx)).detach();
        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| this.listen(cx)).detach();
    }

    /// Listens while the pull request is on screen and can still change.
    pub(super) fn listen(&mut self, cx: &mut Context<Self>) {
        let open = self.model.pull.as_ref().is_some_and(|pull| pull.state == "open");
        let gh = &hub(cx).read(cx).settings.gh;
        let wanted = gh.enabled && gh.events;
        if !(wanted && open && self.subject.is_pull && pace::is_front(cx)) {
            self.live.guard = None;
        } else if self.live.guard.is_none() {
            let engine = &hub(cx).read(cx).engine;
            self.live.guard = Some(engine.watch_live(self.subject.account, &self.subject.repo, self.subject.number));
        }
    }

    /// No event tells about comments, so those are looked for as often as in an issue. With
    /// events that is all, and everything else is asked for in case one got lost.
    fn look(&mut self, cx: &mut Context<Self>) {
        let (account, repo, number) = (self.subject.account, self.subject.repo.clone(), self.subject.number);
        let pace = match self.subject.is_pull {
            true if hub(cx).read(cx).engine.is_live(account, &repo, number) => Pace::Told,
            true => Pace::Quiet,
            false => Pace::Open,
        };
        let pause = pace::pause(pace, true, pace::on_battery()).unwrap_or_default();
        // A bit less, because the timer isn't exact.
        if self.live.all.elapsed() + std::time::Duration::from_secs(2) >= pause {
            self.live.all = Instant::now();
            self.ask(FRESH, cx);
        } else {
            self.want(wants::review_comments(&repo, number), FRESH, cx);
            self.want(wants::timeline(&repo, number), FRESH, cx);
        }
    }

    pub(super) fn note_news(&mut self, old: &Model, cx: &App) {
        let me = self.me(cx).login;
        self.live.news = arrived(old, &self.model, &self.live.news, self.live.opened, &me);
    }

    /// Where the first new comment below the window is, and how many are there. Forgets those that
    /// can be seen.
    pub(super) fn news_below(&mut self, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        if self.live.news.is_empty() || self.tab != Tab::Conversation {
            return None;
        }
        let top = self.list.logical_scroll_top();
        let bottom = self.list.viewport_bounds().bottom();
        let (mut below, mut seen) = (vec![], vec![]);
        for (index, row) in self.rows.iter().enumerate() {
            let Row::Head(at) = row else { continue };
            let post = match at {
                At::Entry(i) => match &self.model.entries[*i] {
                    Entry::Post(post) => &**post,
                    _ => continue,
                },
                At::Reply(thread, n) => &self.model.threads[*thread].posts[*n],
                At::Pending(_) => continue,
            };
            if !self.live.news.contains(&post.key) || index < top.item_ix {
                continue;
            }
            // Rows that weren't measured yet count as nothing, which moves those after them up.
            let measured = (top.item_ix..index).all(|row| self.list.bounds_for_item(row).is_some());
            match self.list.bounds_for_item(index).filter(|_| measured) {
                Some(bounds) if bounds.bottom() <= bottom => seen.push(post.key),
                _ => below.push(index),
            }
        }
        self.live.news.retain(|key| !seen.contains(key));
        // The places are those of the last frame, so another one has to follow after each move.
        let at = Some((top.item_ix, top.offset_in_item));
        if std::mem::replace(&mut self.live.at, at) != at {
            let this = cx.weak_entity();
            cx.defer(move |cx| drop(this.update(cx, |_, cx| cx.notify())));
        }
        below.first().map(|first| (*first, below.len()))
    }

    pub(super) fn news_button(&self, first: usize, count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let words = if count == 1 { "1 new comment".to_string() } else { format!("{count} new comments") };
        let button = hstack(6.)
            .id("new-comments")
            .role(Role::Button)
            .aria_label(words.clone())
            .px(px(12.))
            .h(px(32.))
            .rounded_full()
            .bg(color(p.bg_accent_emphasis))
            .text_color(color(p.fg_on_emphasis))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .shadow_md()
            .child(octicon(Octicon::ArrowDown, p.fg_on_emphasis))
            .child(words)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.list.scroll_to(ListOffset { item_ix: first, offset_in_item: px(0.) });
                cx.notify();
            }));
        div().absolute().bottom(px(16.)).left_0().right_0().flex().justify_center().child(button)
    }
}
