//! Files that are shown as more than their text: tables, notebooks, pictures, PDF, databases, sound, archives and
//! any other bytes.

mod bytes;
mod database;
mod media;
pub mod notebook;
mod pdf;
pub mod picture;
mod table;

use std::{path::Path, sync::Arc};

use bytes::BytesView;
use database::DatabaseView;
use gpui_kit::{prelude::*, *};
use media::MediaView;
use notebook::NotebookView;
use pdf::PdfView;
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
    Pdf(Entity<PdfView>),
    Database(Entity<DatabaseView>),
    Media(Entity<MediaView>),
}

fn ends_with(path: &str, ends: &[&str]) -> bool {
    let path = path.to_ascii_lowercase();
    ends.iter().any(|end| path.ends_with(end))
}

fn is_table(path: &str) -> bool {
    ends_with(path, &[".csv", ".tsv"])
}

const DATABASES: &[&str] = &[".sqlite", ".sqlite3", ".db", ".db3"];
const FONTS: &[&str] = &[".ttf", ".otf", ".ttc"];
const SYSTEM_PICTURES: &[&str] = &[".avif", ".heic", ".heif"];
const VIDEOS: &[&str] = &[".mp4", ".mov", ".m4v"];
const SOUNDS: &[&str] = &[".mp3", ".m4a", ".wav", ".aiff", ".flac"];
const MODELS: &[&str] = &[".stl", ".obj"];
const DOCUMENTS: &[&str] =
    &[".docx", ".doc", ".xlsx", ".xls", ".pptx", ".ppt", ".odt", ".ods", ".odp", ".rtf", ".pages", ".numbers", ".key"];

/// Files without text that need all of their bytes on disk to be shown.
pub fn needs_whole(path: &str) -> bool {
    [&[".pdf"], DATABASES, FONTS, SYSTEM_PICTURES, VIDEOS, SOUNDS, DOCUMENTS].iter().any(|ends| ends_with(path, ends))
}

/// Whether bytes of this kind have a picture, although others of it are text.
pub fn is_model(path: &str) -> bool {
    ends_with(path, MODELS)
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
        // Shorter ones are drawn next to other previews.
        if is_model(path) && text.len() > render::stl::LONGEST {
            let from = From::Model(text.as_bytes().into());
            return Some(Self::Picture(cx.new(|cx| PictureView::new(account, path, from, cx))));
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

    /// A file that is on disk now.
    pub fn of_file(account: u64, path: &str, file: Arc<Path>, cx: &mut App) -> Self {
        let mut picture = |from| Self::Picture(cx.new(|cx| PictureView::new(account, path, from, cx)));
        if ends_with(path, SYSTEM_PICTURES) || super::file::is_image(path) {
            return picture(From::File(file));
        }
        if ends_with(path, FONTS) {
            return picture(From::Font(file));
        }
        if ends_with(path, MODELS) {
            return picture(From::ModelFile(file));
        }
        if ends_with(path, &[".pdf"]) {
            return Self::Pdf(cx.new(|cx| PdfView::new(file, cx)));
        }
        if ends_with(path, VIDEOS) || ends_with(path, SOUNDS) {
            return Self::Media(cx.new(|cx| MediaView::new(path, &file, ends_with(path, SOUNDS), cx)));
        }
        let mut start = [0; 16];
        let read = std::fs::File::open(&file).and_then(|mut file| std::io::Read::read_exact(&mut file, &mut start));
        if read.is_ok() && database::is_database(&start) {
            return Self::Database(cx.new(|cx| DatabaseView::new(file, cx)));
        }
        Self::Bytes(cx.new(|cx| BytesView::of_file(path, file, cx)))
    }

    pub fn element(&self) -> AnyElement {
        match self {
            Self::Table(view) => view.clone().into_any_element(),
            Self::Notebook(view) => view.clone().into_any_element(),
            Self::Picture(view) => view.clone().into_any_element(),
            Self::Bytes(view) => view.clone().into_any_element(),
            Self::Pdf(view) => view.clone().into_any_element(),
            Self::Database(view) => view.clone().into_any_element(),
            Self::Media(view) => view.clone().into_any_element(),
        }
    }

    /// Whether it has a search of its own, which then has the keyboard.
    pub fn search(&self, window: &mut Window, cx: &mut App) -> bool {
        let table = match self {
            Self::Table(table) => Some(table.clone()),
            Self::Database(data) => data.read(cx).table().cloned(),
            Self::Pdf(pdf) => {
                pdf.update(cx, |pdf, cx| pdf.focus_search(window, cx));
                return true;
            }
            _ => None,
        };
        let Some(table) = table else { return false };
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
