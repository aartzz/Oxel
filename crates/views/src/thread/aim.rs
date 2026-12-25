//! The comment that a link points to.

use gpui_kit::*;
use sync::Remark;

use super::{At, Entry, Row, ThreadPage};
use crate::{aim::Aim, route::Mark};

impl ThreadPage {
    pub(super) fn aim(&mut self) -> &mut Aim {
        &mut self.aim
    }

    pub(super) fn aim_at(&mut self, mark: Mark, cx: &mut Context<Self>) {
        self.marked = None;
        let list = self.list.clone();
        self.aim.start(mark, &list, Self::aim, cx);
        self.arrange(cx);
    }

    /// Opens what the link points to, if it has arrived. Returns the row to look for.
    pub(super) fn open_aimed(&mut self) -> Option<Row> {
        let on = match self.aim.mark? {
            Mark::Comment(id) => Remark::Comment(id),
            Mark::ReviewComment(id) => Remark::ReviewComment(id),
            Mark::Review(id) => Remark::Review(id),
            Mark::Discussion(_) => return None,
        };
        let model = self.model.clone();
        let is_it = |e: &Entry| match (e, on) {
            (Entry::Post(post), _) => post.on == Some(on),
            // A review without a text has only this line.
            (Entry::Note(note), Remark::Review(id)) => note.review == Some(id),
            _ => false,
        };
        if let Some(i) = model.entries.iter().position(is_it) {
            // A review with a text has a line and a post.
            let both = (i..model.entries.len()).take(2).filter(|i| is_it(&model.entries[*i]));
            both.for_each(|i| self.open_entry(i));
            return Some(match &model.entries[i] {
                Entry::Post(post) => self.open_post(post.key, Row::Head(At::Entry(i))),
                _ => Row::Note(i),
            });
        }
        let (t, n) = model
            .threads
            .iter()
            .enumerate()
            .find_map(|(t, thread)| Some((t, thread.posts.iter().position(|p| p.on == Some(on))?)))?;
        if let Some(entry) = model.entries.iter().position(|e| matches!(e, Entry::Thread(at) if *at == t)) {
            self.open_entry(entry);
        }
        self.unfolded.insert(model.threads[t].root);
        Some(self.open_post(model.threads[t].posts[n].key, Row::Head(At::Reply(t, n))))
    }

    fn open_post(&mut self, key: u64, row: Row) -> Row {
        self.folded.remove(&key);
        // GitHub may only say later that it is hidden.
        self.shown.insert(key);
        row
    }

    /// Goes to the row that `open_aimed` named. Not to a comment on code whose review is missing.
    pub(super) fn go_to_aimed(&mut self, row: Row) {
        let Some(item_ix) = self.rows.iter().position(|r| *r == row) else { return };
        self.marked = match row {
            Row::Head(at) => Some(self.post(at).key),
            _ => None,
        };
        if self.aim.found(&self.list) {
            self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
        }
    }
}
