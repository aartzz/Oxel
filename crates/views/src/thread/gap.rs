//! The middle of a long conversation, which stays hidden until someone asks for it.
//!
//! What is hidden is kept by the keys of the entries, not by their places. So whatever arrives later
//! shows, and a reload or a draft changes nothing. An entry that has to show leaves the gap for good.

use std::collections::HashSet;

use gpui_kit::*;
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color, octicon};

use super::{
    At, Row, Target, ThreadPage,
    draw::GUTTER,
    model::{Entry, Model, Post},
};
use crate::bits::hstack;

/// How many entries show at each end, and how many more with each click.
pub(super) const STEP: usize = 60;
/// More entries than fit on any screen.
const SCREEN: usize = 40;

#[derive(Default, Clone)]
pub(super) struct Hidden {
    hidden: HashSet<u64>,
    /// Shown on purpose. These never go back into the gap.
    opened: HashSet<u64>,
    /// The whole timeline was here once. What comes after that is new, and shows.
    whole: bool,
    /// There was a gap once, even if all of it was opened since.
    began: bool,
}

impl Hidden {
    pub(super) fn has(&self, key: u64) -> bool {
        self.hidden.contains(&key)
    }

    pub(super) fn open(&mut self, key: u64) {
        self.hidden.remove(&key);
        self.opened.insert(key);
    }

    /// Works out the gap after the entries changed. `keys` are those of all entries, in their order.
    pub(super) fn follow(&mut self, keys: &[u64], whole: bool) {
        // A short conversation from the cache may have grown long meanwhile.
        self.whole &= whole || self.began;
        if !self.whole {
            // Pages are still arriving, and the end is moving away.
            let middle = keys.get(STEP..keys.len().saturating_sub(STEP)).unwrap_or_default();
            // Hiding a few isn't worth a click.
            let middle = if middle.len() < STEP { &[] } else { middle };
            self.hidden = middle.iter().filter(|key| !self.opened.contains(key)).copied().collect();
            self.began |= !self.hidden.is_empty();
            self.whole = whole && !keys.is_empty();
            return;
        }
        // Something old that arrived late, such as the comments on code, joins what is around it.
        let mut last_hidden = None;
        for (i, key) in keys.iter().enumerate() {
            if self.hidden.contains(key) {
                if let Some(last) = last_hidden.filter(|last| last + 1 < i) {
                    let between = &keys[last + 1..i];
                    if !between.iter().any(|key| self.opened.contains(key)) {
                        self.hidden.extend(between);
                    }
                }
                last_hidden = Some(i);
            }
        }
    }

    /// How many hidden entries follow each other from a place on.
    fn run(&self, keys: &[u64], start: usize) -> usize {
        keys.iter().skip(start).take_while(|key| self.has(**key)).count()
    }
}

/// What a gap hides: comments, and everything else.
pub(super) type Count = (usize, usize);

fn count(model: &Model, entries: &[Entry]) -> Count {
    entries.iter().fold((0, 0), |(comments, others), entry| match entry {
        Entry::Post(_) => (comments + 1, others),
        Entry::Thread(t) => (comments + model.threads[*t].posts.len(), others),
        _ => (comments, others + 1),
    })
}

fn words(comments: usize, others: usize) -> String {
    let some = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    match (comments, others) {
        (0, _) => format!("{} hidden", some(others, "event")),
        (_, 0) => format!("{} hidden", some(comments, "comment")),
        _ => format!("{} and {} hidden", some(comments, "comment"), some(others, "event")),
    }
}

impl ThreadPage {
    /// Called while the old model still fits the rows. Until all pages are here the end moves away,
    /// which must not take what the reader has in front of them, or came past.
    pub(super) fn keep_reading(&mut self) {
        if self.hidden.whole && self.hidden.began {
            return;
        }
        let top = self.list.logical_scroll_top().item_ix;
        // Not a block or a foot: those of the pinned comment are far from their entry.
        let first = self.rows.iter().take(top + 1).rev().find_map(|row| match row {
            Row::Head(At::Entry(i)) | Row::Note(i) | Row::Commit(i) | Row::Gap(i, ..) => Some(*i),
            Row::ThreadHead(t) => {
                self.model.entries.iter().position(|entry| matches!(entry, Entry::Thread(at) if at == t))
            }
            _ => None,
        });
        let Some(first) = first else { return };
        // What is hidden takes no room on the screen.
        let (above, below) = self.model.keys.split_at(first.min(self.model.keys.len()));
        let shows = |key: &&u64| !self.hidden.has(**key);
        let read = above.iter().filter(shows).chain(below.iter().filter(shows).take(SCREEN));
        let read: Vec<u64> = read.copied().collect();
        read.into_iter().for_each(|key| self.hidden.open(key));
    }

    /// Updates what is hidden, after the model or something the user has open changed.
    pub(super) fn follow_gap(&mut self) {
        let model = self.model.clone();
        for (entry, key) in model.entries.iter().zip(&model.keys) {
            if self.must_show(&model, entry) {
                self.hidden.open(*key);
            }
        }
        self.hidden.follow(&model.keys, model.whole);
    }

    /// Whether hiding an entry would lose something: what is written or sent there, the pinned
    /// comment, and what arrived while the page was open.
    fn must_show(&self, model: &Model, entry: &Entry) -> bool {
        let writing = self.writing.as_ref().map(|w| w.on);
        let post = |post: &Post| {
            post.waiting.is_some()
                || post.pinned.is_some()
                || post.on.is_some_and(|on| model.busy.contains(&on) || writing == Some(Target::Edit(on)))
                || self.live.is_news(post.key)
        };
        match entry {
            Entry::Post(p) => post(p),
            Entry::Thread(t) => {
                let thread = &model.threads[*t];
                writing == Some(Target::Reply(thread.root))
                    || thread.id.as_ref().is_some_and(|id| model.busy_threads.contains(id))
                    || thread.posts.iter().any(post)
                    || self.pending_replies(thread.root).next().is_some()
            }
            _ => false,
        }
    }

    pub(super) fn is_in_gap(&self, entry: usize) -> bool {
        self.model.keys.get(entry).is_some_and(|key| self.hidden.has(*key))
    }

    /// The row for the gap that starts at an entry, or nothing if it started before.
    pub(super) fn gap_row(&self, entry: usize) -> Option<Row> {
        let starts = entry == 0 || !self.is_in_gap(entry - 1);
        starts.then(|| {
            let len = self.hidden.run(&self.model.keys, entry);
            Row::Gap(entry, len, count(&self.model, &self.model.entries[entry..entry + len]))
        })
    }

    /// Shows an entry that something leads to.
    pub(super) fn open_entry(&mut self, entry: usize) {
        if let Some(key) = self.model.keys.get(entry) {
            self.hidden.open(*key);
        }
    }

    /// Shows the next entries of a gap, in the order one reads them. `first` is the key of its first
    /// entry, because places may have moved since the button was drawn.
    pub(super) fn load_more(&mut self, first: u64, cx: &mut Context<Self>) {
        let model = self.model.clone();
        let Some(start) = model.keys.iter().position(|key| *key == first) else { return };
        let run = self.hidden.run(&model.keys, start);
        // A handful left over would only be one more click.
        let more = if run < STEP + STEP / 2 { run } else { STEP };
        for &key in &model.keys[start..start + more] {
            self.hidden.open(key);
        }
        self.arrange(cx);
    }

    pub(super) fn gap(&self, start: usize, (comments, others): Count, cx: &mut Context<Self>) -> AnyElement {
        let Some(&first) = self.model.keys.get(start) else { return div().into_any_element() };
        let p = cx.palette();
        let words = words(comments, others);
        let edge = || div().h(px(1.)).w_full().bg(color(p.border_default));
        div()
            .pl(px(GUTTER))
            .pt(px(16.))
            .child(
                div()
                    .bg(color(p.bg_default))
                    .child(edge())
                    .child(
                        hstack(8.)
                            .py(px(14.))
                            .justify_center()
                            .text_color(color(p.fg_muted))
                            .child(octicon(Octicon::Unfold, p.fg_muted))
                            .child(words.clone())
                            .child(
                                Button::new(("load-more", first))
                                    .link()
                                    .label("Load more…")
                                    .accessibility_label(format!("Load more, {words}"))
                                    .on_click(cx.listener(move |this, _, _, cx| this.load_more(first, cx))),
                            ),
                    )
                    .child(edge()),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn shown(gap: &Hidden, keys: &[u64]) -> Vec<u64> {
        keys.iter().filter(|key| !gap.has(**key)).copied().collect()
    }

    #[test]
    fn short_conversations_hide_nothing() {
        let mut gap = Hidden::default();
        gap.follow(&(0..179).collect::<Vec<_>>(), true);
        assert!(gap.hidden.is_empty());
    }

    #[test]
    fn the_end_moves_on_until_all_pages_are_here_and_then_stays() {
        let mut gap = Hidden::default();
        let mut keys: Vec<u64> = (0..200).collect();
        gap.follow(&keys, false);
        assert!(gap.has(60) && gap.has(139) && !gap.has(140));
        keys.extend(200..1000);
        gap.follow(&keys, true);
        assert_eq!(gap.hidden.len(), 880);
        // New comments show, and nobody loses what was there.
        keys.extend(1000..1100);
        gap.follow(&keys, true);
        assert_eq!(gap.hidden.len(), 880);
        // One that is deleted takes nothing else with it.
        keys.retain(|key| *key != 60);
        gap.follow(&keys, true);
        assert_eq!(gap.run(&keys, 60), 879);
    }

    #[test]
    fn a_short_conversation_that_grew_gets_a_gap_but_one_that_was_opened_does_not() {
        let mut gap = Hidden::default();
        gap.follow(&(0..20).collect::<Vec<_>>(), true);
        gap.follow(&(0..100).collect::<Vec<_>>(), false);
        gap.follow(&(0..500).collect::<Vec<_>>(), true);
        assert_eq!(gap.hidden.len(), 380);
        (60..440).for_each(|key| gap.open(key));
        // The page after the last one is on its way.
        gap.follow(&(0..600).collect::<Vec<_>>(), false);
        gap.follow(&(0..700).collect::<Vec<_>>(), true);
        assert!(gap.hidden.is_empty());
    }

    #[test]
    fn what_arrives_late_joins_the_gap_but_not_what_was_opened() {
        let mut gap = Hidden::default();
        let mut keys: Vec<u64> = (0..1000).collect();
        gap.follow(&keys, true);
        gap.open(500);
        keys.insert(300, 5000);
        keys.insert(10, 5001);
        gap.follow(&keys, true);
        assert!(gap.has(5000) && !gap.has(5001) && !gap.has(500));
        assert_eq!(shown(&gap, &keys).len(), 122);
    }

    #[test]
    fn the_gap_counts_in_words() {
        assert_eq!(words(1, 0), "1 comment hidden");
        assert_eq!(words(880, 17), "880 comments and 17 events hidden");
        assert_eq!(words(0, 2), "2 events hidden");
    }
}
