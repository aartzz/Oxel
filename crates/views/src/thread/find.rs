//! Find in a thread's conversation tab: title, description, comments, reviews, and review comments.

use std::{collections::HashSet, rc::Rc};

use gpui_kit::*;

use super::{Row, ThreadPage};
use crate::{
    bits::code_title_text,
    content::{FindMark, Fold, scan_block},
    find::{self, Find, Findable, LeftOut},
};

/// One match in the conversation, identified by stable keys so it survives reloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FindHit {
    Title(usize),
    Block { key: u64, block: usize, index: usize },
}

/// Counts and keys of folded or gap-hidden parts not searched in the last [`ThreadPage::look`].
#[derive(Default)]
pub(super) struct FindLeft {
    pub gap_comments: usize,
    pub gap_first: Option<u64>,
    pub folded_posts: Vec<(u64, bool)>,
    pub folded_threads: Vec<u64>,
    pub folded_thread_comments: usize,
    pub closed_folds: Vec<Fold>,
}

impl ThreadPage {
    pub(super) fn title_find_mark(&self) -> (Option<&str>, Option<usize>) {
        let Some(needle) = self.find.active_needle() else { return (None, None) };
        let current = match self.find_hits.get(self.find.current) {
            Some(FindHit::Title(occ)) => Some(*occ),
            _ => None,
        };
        (Some(needle), current)
    }

    pub(super) fn block_find_mark(&self, key: u64, block: usize) -> Option<FindMark<'_>> {
        let needle = self.find.active_needle()?;
        let current = match self.find_hits.get(self.find.current) {
            Some(FindHit::Block { key: k, block: b, index }) if *k == key && *b == block => Some(*index),
            _ => None,
        };
        Some(FindMark { needle, current })
    }

    fn open_left_out(&mut self, cx: &mut Context<Self>) {
        let left = std::mem::take(&mut self.find_left);
        for (key, hidden) in left.folded_posts {
            if hidden {
                self.shown.insert(key);
            } else {
                self.folded.remove(&key);
            }
        }
        for root in left.folded_threads {
            self.unfolded.insert(root);
        }
        for fold in left.closed_folds {
            if !self.folds.remove(&fold) {
                self.folds.insert(fold);
            }
        }
        if let Some(first) = left.gap_first {
            self.load_more(first, cx);
        } else {
            self.arrange(cx);
        }
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

impl Findable for ThreadPage {
    fn find(&mut self) -> &mut Find {
        &mut self.find
    }

    fn look(&mut self, needle: &str, _cx: &mut Context<Self>) -> usize {
        let prev = self.find_hits.get(self.find.current).copied();
        if needle.is_empty() {
            self.find_hits.clear();
            self.find_left = FindLeft::default();
            return 0;
        }
        let mut hits = Vec::new();
        let mut left = FindLeft::default();
        let title = code_title_text(self.model.title());
        let title_count = find::matches(&title, needle).len();
        for occ in 0..title_count {
            hits.push(FindHit::Title(occ));
        }
        // A pinned comment also appears in its timeline place; only count each `(post.key, block)` once.
        let mut seen_blocks: HashSet<(u64, usize)> = HashSet::new();
        let mut seen_folded: HashSet<u64> = HashSet::new();
        for row in &self.rows {
            match *row {
                Row::Block(at, block_ix) => {
                    let post = self.post(at);
                    let key = post.key;
                    if !seen_blocks.insert((key, block_ix)) {
                        continue;
                    }
                    if let Some(block) = post.blocks.get(block_ix) {
                        let scan = scan_block(key, block_ix, block, &self.folds, needle);
                        for occ in 0..scan.matches {
                            hits.push(FindHit::Block { key, block: block_ix, index: occ });
                        }
                        left.closed_folds.extend(scan.closed_folds);
                    }
                }
                Row::Head(at) => {
                    let post = self.post(at);
                    if self.is_closed(post) && seen_folded.insert(post.key) {
                        left.folded_posts.push((post.key, post.hidden.is_some()));
                    }
                }
                Row::ThreadHead(t) => {
                    if !self.shows_posts(t) {
                        let thread = &self.model.threads[t];
                        left.folded_threads.push(thread.root);
                        left.folded_thread_comments += thread.posts.len();
                    }
                }
                Row::Gap(start, _, (comments, _)) => {
                    left.gap_comments += comments;
                    if left.gap_first.is_none() {
                        left.gap_first = self.model.keys.get(start).copied();
                    }
                }
                _ => {}
            }
        }
        self.find.current = find::keep_current(prev.as_ref(), &hits);
        self.find_hits = hits;
        self.find_left = left;
        self.find_hits.len()
    }

    fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(&hit) = self.find_hits.get(index) else { return };
        match hit {
            FindHit::Title(_) => {
                self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
            }
            FindHit::Block { key, block, .. } => {
                let row = self.rows.iter().position(|r| match *r {
                    Row::Block(at, b) => b == block && self.post(at).key == key,
                    _ => false,
                });
                if let Some(item_ix) = row {
                    self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
                }
            }
        }
        cx.notify();
    }

    fn left_out(&self, cx: &Context<Self>) -> Option<LeftOut> {
        let gap = self.find_left.gap_comments;
        let folded_comments = self.find_left.folded_posts.len() + self.find_left.folded_thread_comments;
        let folded_sections = self.find_left.closed_folds.len();
        if gap == 0 && folded_comments == 0 && folded_sections == 0 {
            return None;
        }
        let (text, action) = match (gap, folded_comments, folded_sections) {
            (g, 0, 0) => (
                format!(
                    "{} {} searched",
                    plural(g, "hidden comment", "hidden comments"),
                    if g == 1 { "isn't" } else { "aren't" }
                ),
                "Load more",
            ),
            (0, c, 0) => (
                format!(
                    "{} {} searched",
                    plural(c, "folded comment", "folded comments"),
                    if c == 1 { "isn't" } else { "aren't" }
                ),
                "Unfold",
            ),
            (0, 0, s) => (
                format!(
                    "{} {} searched",
                    plural(s, "folded section", "folded sections"),
                    if s == 1 { "isn't" } else { "aren't" }
                ),
                "Unfold",
            ),
            (0, c, s) => {
                let total = c + s;
                (format!("{total} folded items aren't searched"), "Unfold")
            }
            (g, c, s) => {
                let folded = c + s;
                (format!("{g} hidden and {folded} folded items aren't searched"), "Show")
            }
        };
        let view = cx.weak_entity();
        Some(LeftOut {
            text: text.into(),
            action: action.into(),
            open: Rc::new(move |_, cx| {
                let _ = view.update(cx, |this, cx| this.open_left_out(cx));
            }),
        })
    }

    fn give_back_focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.clone().focus(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::sync::Arc;

    use github::models::User;
    use serde_json::{Value, json};
    use sync::wants;

    use super::*;
    use crate::thread::At;

    const ACCOUNT: u64 = 1;
    const REPO: &str = "acme/rocket";
    const NUMBER: u64 = 7;

    fn comment(id: u64, body: &str) -> Value {
        json!({
            "event": "commented",
            "id": id,
            "node_id": format!("IC_{id}"),
            "actor": {"id": 2, "login": "ada", "avatar_url": ""},
            "user": {"id": 2, "login": "ada", "avatar_url": ""},
            "body": body,
            "body_html": format!("<p>{body}</p>"),
            "created_at": "2026-12-20T00:00:00Z",
            "updated_at": "2026-12-20T00:00:00Z",
            "html_url": format!("https://github.com/{REPO}/issues/{NUMBER}#issuecomment-{id}"),
            "author_association": "MEMBER",
        })
    }

    #[gpui_kit::test]
    fn thread_find_counts_steps_unfolds_on_click_and_restores_focus(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
        let me: User = serde_json::from_value(json!({"id": ACCOUNT, "login": "mona-dev", "avatar_url": ""})).unwrap();
        store.save_account(&me).unwrap();
        let issue = json!({
            "id": 100,
            "number": NUMBER,
            "title": "Fix startup",
            "body": "Description without the word.",
            "body_html": "<p>Description without the word.</p>",
            "state": "open",
            "user": {"id": 2, "login": "ada", "avatar_url": ""},
            "created_at": "2026-12-20T00:00:00Z",
            "updated_at": "2026-12-20T00:00:00Z",
            "comments": 3,
        });
        store.save_page(ACCOUNT, &wants::issue(REPO, NUMBER).key(), &issue.to_string(), None, None).unwrap();
        let events = Value::Array(vec![
            comment(10, "First needle here."),
            comment(11, "Second NEEDLE here."),
            comment(12, "Third needle in a folded comment."),
        ]);
        store.save_page(ACCOUNT, &wants::timeline(REPO, NUMBER).key(), &events.to_string(), None, None).unwrap();

        crate::code::testing::start(store, dir.path(), cx);
        let window = cx.add_window(|window, cx| ThreadPage::new(ACCOUNT, REPO.into(), NUMBER, None, window, cx));
        cx.run_until_parked();

        let left = window
            .update(cx, |page, window, cx| {
                // Fold the third comment before searching.
                let third_key = page.post(At::Entry(3)).key;
                page.fold(third_key, false, cx);
                let keys_before = page.keys.clone();

                find::open(page, window, cx);
                assert!(page.find.open);
                page.find.input.update(cx, |input, cx| input.set_value("needle", window, cx));
                find::update(page, cx);

                // Only the two unfolded comments count; nothing new was requested while typing.
                assert_eq!(page.find.count, 2);
                assert_eq!(page.find.current, 0);
                assert_eq!(page.keys, keys_before);
                let first_key = page.post(At::Entry(1)).key;
                let second_key = page.post(At::Entry(2)).key;
                assert!(matches!(page.find_hits[0], FindHit::Block { key, .. } if key == first_key));
                assert!(matches!(page.find_hits[1], FindHit::Block { key, .. } if key == second_key));

                // Next goes to the second comment and scrolls the list to it.
                find::step(page, true, cx);
                assert_eq!(page.find.current, 1);
                let top_row = page.rows[page.list.logical_scroll_top().item_ix];
                assert_eq!(top_row, Row::Block(At::Entry(2), 0));

                // The folded comment is reported in `left_out` and only counts after clicking its button.
                let left = page.left_out(cx).expect("folded comment reported");
                assert!(left.text.contains("1 folded comment"));
                left
            })
            .unwrap();

        cx.update_window(window.into(), |_, window, cx| (left.open)(window, cx)).unwrap();

        window
            .update(cx, |page, window, cx| {
                assert_eq!(page.find.count, 3);
                // The current match (second comment) stayed current after unfolding.
                assert_eq!(page.find.current, 1);
                assert!(page.left_out(cx).is_none());

                // Esc / close gives the keyboard back to the page.
                assert!(find::close(page, window, cx));
                assert!(!page.find.open);
                assert!(page.focus.is_focused(window));
            })
            .unwrap();
    }
}
