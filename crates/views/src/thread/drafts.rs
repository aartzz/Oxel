//! Replies, edits and comments on lines that aren't sent yet. They survive closing the app, as
//! the comment field does.

use std::time::Duration;

use gpui_kit::*;
use serde::{Deserialize, Serialize};
use store::Store;
use sync::Remark;

use super::{Target, ThreadPage, draft_key};
use crate::hub;

const PAUSE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Draft {
    text: String,
    /// What an edit started from. If that changed on GitHub meanwhile, the draft is out of date.
    from: String,
}

/// The text to start with: what was written before, or `source`.
fn text_for(store: &Store, key: &str, source: &str) -> String {
    let saved: Option<Draft> = store.setting(key).ok().flatten();
    match saved {
        // Never in place of something newer, but never lost either.
        Some(draft) if draft.from != source && !draft.text.is_empty() => format!("{}\n\n{source}", draft.text),
        Some(draft) if !draft.text.is_empty() => draft.text,
        _ => source.into(),
    }
}

fn keep(store: &Store, key: &str, text: &str, source: &str) {
    let draft = match text.trim().is_empty() || text == source {
        true => Draft::default(),
        false => Draft { text: text.into(), from: source.into() },
    };
    let _ = store.set_setting(key, &draft);
}

impl ThreadPage {
    fn writing_key(&self, on: Target) -> String {
        let place = match on {
            Target::Reply(to) => format!("reply:{to}"),
            Target::Edit(Remark::Description) => "edit".into(),
            Target::Edit(Remark::Comment(id)) => format!("edit:{id}"),
            Target::Edit(Remark::ReviewComment(id)) => format!("edit-review:{id}"),
            Target::Edit(Remark::Review(id)) => format!("edit-sent:{id}"),
            Target::Pending(key) => format!("pending:{key}"),
            Target::Lines(lines) if lines.whole => format!("file:{}", self.path_of(lines).unwrap_or_default()),
            // Lines have other places after a push. Rows don't do as a name: they move when more lines show.
            Target::Lines(lines) => match self.line_comment(lines, String::new()) {
                Some(at) => {
                    let start = at.start_line.unwrap_or(at.line);
                    format!("lines:{}:{}:{}:{start}-{}", self.shown_commit(), at.path, at.side, at.line)
                }
                None => format!("lines:{}:{lines:?}", self.shown_commit()),
            },
        };
        format!("{}:{place}", draft_key(&self.subject))
    }

    pub(super) fn drafted(&self, on: Target, source: &str, cx: &App) -> String {
        text_for(&hub(cx).read(cx).store, &self.writing_key(on), source)
    }

    /// Saves what is being written now.
    pub(super) fn keep_writing(&mut self, cx: &App) {
        self.save_writing = None;
        if let Some(writing) = &self.writing {
            let text = writing.editor.read(cx).value(cx);
            keep(&hub(cx).read(cx).store, &self.writing_key(writing.on), &text, &writing.source);
        }
    }

    pub(super) fn keep_writing_soon(&mut self, cx: &mut Context<Self>) {
        self.save_writing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| this.keep_writing(cx));
        }));
    }

    pub(super) fn forget_writing(&mut self, on: Target, cx: &App) {
        self.save_writing = None;
        let _ = hub(cx).read(cx).store.set_setting(&self.writing_key(on), &Draft::default());
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_draft_comes_back_until_it_is_empty_or_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("oxel.db");
        let store = Store::open(&path).unwrap();
        assert_eq!(text_for(&store, "a", "old"), "old");
        keep(&store, "a", "new", "old");
        drop(store);
        // After a restart.
        let store = Store::open(&path).unwrap();
        assert_eq!(text_for(&store, "a", "old"), "new");
        assert_eq!(text_for(&store, "b", ""), "");
        // Someone else changed the comment.
        assert_eq!(text_for(&store, "a", "newer"), "new\n\nnewer");
        keep(&store, "a", "old", "old");
        assert_eq!(text_for(&store, "a", "newer"), "newer");
        keep(&store, "a", "x", "old");
        keep(&store, "a", " ", "old");
        assert_eq!(text_for(&store, "a", "old"), "old");
    }
}
