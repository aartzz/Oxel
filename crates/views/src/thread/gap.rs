//! The middle of a long conversation, which stays hidden until someone asks for it.
//!
//! What is hidden is kept by the keys of the entries, not by their places. So whatever arrives later
//! shows, and a reload or a draft changes nothing. An entry that has to show leaves the gap for good.

use std::collections::HashSet;

use gpui_kit::*;
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color, octicon};

use super::{
    Row, Target, ThreadPage,
    draw::GUTTER,
    model::{Entry, Model, Post},
};
use crate::bits::hstack;

/// How many entries show at each end, and how many more with each click.
pub(super) const STEP: usize = 60;

#[derive(Default, Clone)]
pub(super) struct Hidden {
    hidden: HashSet<u64>,
    /// Shown on purpose. These never go back into the gap.
    opened: HashSet<u64>,
    /// The whole timeline was here once. What comes after that is new, and shows.
    whole: bool,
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
        if !self.whole {
            // Pages are still arriving, and the end is moving away.
            let middle = keys.get(STEP..keys.len().saturating_sub(STEP)).unwrap_or_default();
            // Hiding a few isn't worth a click.
            let middle = if middle.len() < STEP { &[] } else { middle };
            self.hidden = middle.iter().filter(|key| !self.opened.contains(key)).copied().collect();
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

    /// The runs of hidden entries, as the first one's place and how many follow.
    fn run(&self, keys: &[u64], start: usize) -> usize {
        keys[start..].iter().take_while(|key| self.has(**key)).count()
    }
}

/// What a gap hides: comments, and everything else.
fn count(model: &Model, entries: &[Entry]) -> (usize, usize) {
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
    /// Updates what is hidden, after the model or something the user has open changed.
    pub(super) fn follow_gap(&mut self) {
        let model = self.model.clone();
        let keys: Vec<u64> = model.entries.iter().map(|entry| model.key(entry)).collect();
        // Someone who already reads the end must not lose it when more pages arrive.
        if !self.hidden.whole && !self.hidden.hidden.is_empty() {
            let top = self.list.logical_scroll_top().item_ix;
            if self.rows.iter().take(top + 1).any(|row| matches!(row, Row::Gap(..))) {
                let known: Vec<u64> = self.rows.iter().filter_map(|row| self.shown_key(row)).collect();
                known.into_iter().for_each(|key| self.hidden.open(key));
            }
        }
        for (entry, key) in model.entries.iter().zip(&keys) {
            if self.must_show(&model, entry) {
                self.hidden.open(*key);
            }
        }
        self.hidden.follow(&keys, model.whole);
        self.entry_keys = keys;
    }

    fn shown_key(&self, row: &Row) -> Option<u64> {
        let index = match row {
            Row::Head(super::At::Entry(i)) | Row::Note(i) | Row::Commit(i) => *i,
            Row::ThreadHead(t) => {
                return self.model.threads.get(*t).map(|thread| super::model::thread_key(thread.root));
            }
            _ => return None,
        };
        self.entry_keys.get(index).copied()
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
        self.entry_keys.get(entry).is_some_and(|key| self.hidden.has(*key))
    }

    /// The row for the gap that starts at an entry, or nothing if it started before.
    pub(super) fn gap_row(&self, entry: usize) -> Option<Row> {
        let starts = entry == 0 || !self.is_in_gap(entry - 1);
        starts.then(|| Row::Gap(entry, self.hidden.run(&self.entry_keys, entry)))
    }

    /// Shows an entry that something leads to.
    pub(super) fn open_entry(&mut self, entry: usize) {
        if let Some(entry) = self.model.entries.get(entry) {
            self.hidden.open(self.model.key(entry));
        }
    }

    /// Shows the next entries of a gap, in the order one reads them.
    pub(super) fn load_more(&mut self, start: usize, cx: &mut Context<Self>) {
        let run = self.hidden.run(&self.entry_keys, start);
        // A handful left over would only be one more click.
        let more = if run < STEP + STEP / 2 { run } else { STEP };
        for key in self.entry_keys[start..start + more].to_vec() {
            self.hidden.open(key);
        }
        self.arrange(cx);
    }

    pub(super) fn gap(&self, start: usize, len: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let (comments, others) = count(&self.model, &self.model.entries[start..start + len]);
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
                                Button::new(("load-more", start))
                                    .link()
                                    .label("Load more…")
                                    .accessibility_label(format!("Load more, {words}"))
                                    .on_click(cx.listener(move |this, _, _, cx| this.load_more(start, cx))),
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
