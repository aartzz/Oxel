//! Files that are shown as more than their text: tables, notebooks, archives and any other bytes.

mod bytes;
pub mod notebook;
pub mod picture;
mod table;

use std::sync::Arc;

use bytes::BytesView;
use gpui_kit::{prelude::*, *};
use notebook::NotebookView;
use picture::{From, PictureView};
use table::TableView;
use ui::{ActiveLook, Octicon, color, octicon};

use crate::bits::vstack;

/// What a file is shown as, next to its text.
#[derive(Clone)]
pub enum KindView {
    Table(Entity<TableView>),
    Notebook(Entity<NotebookView>),
    Picture(Entity<PictureView>),
    Bytes(Entity<BytesView>),
}

fn ends_with(path: &str, ends: &[&str]) -> bool {
    let path = path.to_ascii_lowercase();
    ends.iter().any(|end| path.ends_with(end))
}

fn is_table(path: &str) -> bool {
    ends_with(path, &[".csv", ".tsv"])
}

/// Whether the text of this file has a better form.
pub fn has_kind(path: &str) -> bool {
    is_table(path) || ends_with(path, &[".ipynb", ".svg"])
}

impl KindView {
    /// The better form of a file with text.
    pub fn of_text(account: u64, repo: &str, path: &str, text: &Arc<String>, cx: &mut App) -> Option<Self> {
        if is_table(path) {
            return Some(Self::Table(cx.new(|cx| TableView::new(path, text.clone(), cx))));
        }
        if ends_with(path, &[".svg"]) {
            return Some(Self::Picture(cx.new(|cx| PictureView::new(account, path, From::Svg(text.clone()), cx))));
        }
        let book = || cx.new(|cx| NotebookView::new(account, repo, text.clone(), cx));
        has_kind(path).then(book).map(Self::Notebook)
    }

    pub fn of_picture(account: u64, path: &str, contents: String, cx: &mut App) -> Self {
        Self::Picture(cx.new(|cx| PictureView::new(account, path, From::Contents(contents), cx)))
    }

    /// Any other file, from what GitHub's `contents` says about it.
    pub fn of_bytes(path: &str, contents: String, cx: &mut App) -> Self {
        Self::Bytes(cx.new(|cx| BytesView::new(path, contents, cx)))
    }

    pub fn element(&self) -> AnyElement {
        match self {
            Self::Table(view) => view.clone().into_any_element(),
            Self::Notebook(view) => view.clone().into_any_element(),
            Self::Picture(view) => view.clone().into_any_element(),
            Self::Bytes(view) => view.clone().into_any_element(),
        }
    }

    /// Whether it has a search of its own, which then has the keyboard.
    pub fn search(&self, window: &mut Window, cx: &mut App) -> bool {
        let Self::Table(table) = self else { return false };
        table.update(cx, |table, cx| table.focus_search(window, cx));
        true
    }
}

/// One line in the middle, instead of a file.
fn notice(text: impl Into<SharedString>, cx: &App) -> Div {
    let p = cx.palette();
    vstack(12.)
        .size_full()
        .items_center()
        .justify_center()
        .p(px(32.))
        .child(octicon(Octicon::File, p.fg_muted).size(px(28.)))
        .child(div().text_color(color(p.fg_muted)).child(text.into()))
}
