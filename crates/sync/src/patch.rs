//! Showing the user's changes in GitHub's answers.

use serde_json::Value;
use store::Store;

use crate::Want;

/// The answers that a change shows up in: every saved one, or only one that just arrived.
pub(crate) struct Pages<'a> {
    pub account: u64,
    pub store: &'a Store,
    arriving: Option<Arriving<'a>>,
}

/// An answer that isn't saved yet.
struct Arriving<'a> {
    key: &'a str,
    body: &'a str,
    /// Read when the first change is about it. Most never are.
    doc: Option<Value>,
}

impl<'a> Pages<'a> {
    pub fn saved(account: u64, store: &'a Store) -> Self {
        Self { account, store, arriving: None }
    }

    pub fn arriving(account: u64, store: &'a Store, key: &'a str, body: &'a str) -> Self {
        Self { account, store, arriving: Some(Arriving { key, body, doc: None }) }
    }

    /// Changes the answer to `want`, if it is one of these.
    pub fn patch(&mut self, want: &Want, edit: impl FnOnce(&mut Value)) -> store::Result<()> {
        let key = want.key();
        if let Some(page) = &mut self.arriving {
            if page.key == key {
                if page.doc.is_none() {
                    page.doc = serde_json::from_str(page.body).ok();
                }
                if let Some(doc) = &mut page.doc {
                    edit(doc);
                }
            }
            return Ok(());
        }
        let Some(saved) = self.store.page(self.account, &key)? else { return Ok(()) };
        let Ok(mut doc) = serde_json::from_str::<Value>(&saved.body) else { return Ok(()) };
        edit(&mut doc);
        self.store.save_page(self.account, &key, &doc.to_string(), None, saved.next.as_deref())
    }

    /// The answer that arrived, if a change was about it.
    pub fn changed(self) -> Option<String> {
        self.arriving?.doc.map(|doc| doc.to_string())
    }
}
