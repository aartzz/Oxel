//! Files shown as what they are instead of as lines: pictures, documents, tables and notebooks.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

use gpui_kit::{prelude::*, *};
use render::{
    compare::{self, Mark},
    files::{csv, notebook::Notebook},
    html::{self, Block},
};
use store::Store;
use sync::{Want, code, files as previews};
use ui::{ActiveLook, Button, ButtonVariants, Palette, color};

use super::{FileRow, Files, load::RULES_AGE, span::Span};
use crate::{
    bits::hstack,
    code::kinds::{
        notebook::{Colors, MAX_POINTS, Shown, code_text, colors_of, shown},
        picture::{self, From, Shown as Picture},
    },
    content::{Draw, OnFold, PART},
    hub,
    thread::{NEW_SIDE, ThreadPage},
};

/// The files of a commit never change.
const AGE: u64 = 30 * 24 * 3600;
/// Narrower columns of a table can't be read.
const COLUMN: f32 = 110.;
/// Pictures are shown no higher than this.
const HIGHEST: f32 = 560.;
const LONGEST_CELL: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Picture,
    Svg,
    Document,
    Table,
    Notebook,
}

/// What a file can be shown as, by its name.
pub(super) fn kind_of(path: &str) -> Option<Kind> {
    let end = path.rsplit('/').next()?.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match end.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" => Kind::Picture,
        "svg" => Kind::Svg,
        "md" | "markdown" => Kind::Document,
        "csv" | "tsv" => Kind::Table,
        "ipynb" => Kind::Notebook,
        _ => return None,
    })
}

/// How two versions of a picture stand together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Beside,
    Slider,
    Over,
}

/// GPUI keeps a picture until it is told that nobody shows it any more.
struct Held(Arc<Image>);

struct Side {
    picture: Picture,
    bytes: u64,
    _held: Option<Entity<Held>>,
}

struct Pictures {
    old: Option<Side>,
    new: Option<Side>,
    way: Way,
    /// The place of the slider, or how much of the new picture shows over the old one. From 0 to 1.
    at: f32,
    dragging: bool,
    /// Where the slider was drawn.
    track: Arc<Mutex<Bounds<Pixels>>>,
}

struct TableRows {
    rows: Vec<compare::Row>,
    /// Columns, those with changes first.
    order: Vec<usize>,
}

enum Body {
    Pictures(Pictures),
    Document(Vec<(Mark, Block)>),
    Table(TableRows),
    Notebook {
        cells: Vec<(Mark, Shown)>,
        colors: Vec<Colors>,
    },
    /// Why there is nothing to show.
    Failed(&'static str),
}

/// The commits whose files are compared.
type Ends = (String, String);

pub(super) struct Rich {
    ends: Ends,
    /// What was asked from GitHub and isn't there yet.
    waiting: Vec<Want>,
    body: Option<Body>,
}

impl Rich {
    /// Rows of the list. Loading takes one too.
    fn len(&self) -> usize {
        match &self.body {
            Some(Body::Document(blocks)) => blocks.len().max(1),
            Some(Body::Table(table)) => table.rows.len().max(1),
            Some(Body::Notebook { cells, .. }) => cells.len().max(1),
            _ => 1,
        }
    }
}

/// One version of a file, as it was saved.
type Text = Option<Arc<String>>;

/// What the background made of both versions. Pictures need the main thread for the rest.
enum Made {
    Pictures(Option<(Picture, u64)>, Option<(Picture, u64)>),
    Body(Body),
}

fn make(kind: Kind, path: &str, old: Text, new: Text, palette: &'static Palette) -> Made {
    let text = |side: &Text| side.as_ref().map_or("", |t| t.as_str()).to_string();
    let body = match kind {
        Kind::Picture => {
            let side = |text: Text| {
                text.map(|text| {
                    let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                    let bytes = json["size"].as_u64().unwrap_or_default();
                    (picture::read(path, From::Contents(text.to_string())), bytes)
                })
            };
            return Made::Pictures(side(old), side(new));
        }
        Kind::Svg => {
            let side = |text: Text| {
                text.map(|text| {
                    let bytes = text.len() as u64;
                    (picture::read(path, From::Svg(text)), bytes)
                })
            };
            return Made::Pictures(side(old), side(new));
        }
        Kind::Document => {
            let blocks = compare::blocks(&html::parse(&text(&old)), &html::parse(&text(&new)));
            match blocks.is_empty() {
                true => Body::Failed("This document is empty."),
                false => Body::Document(blocks),
            }
        }
        Kind::Table => {
            let table = |text: String| csv::Table::parse(&text, csv::separator(path, &text));
            table_body(compare::tables(&table(text(&old)), &table(text(&new))))
        }
        Kind::Notebook => {
            let book = |side: &Text| side.as_ref().map_or(Ok(Notebook::default()), |t| Notebook::parse(t));
            let (Ok(old), Ok(new)) = (book(&old), book(&new)) else {
                return Made::Body(Body::Failed("This notebook can't be read. Its source shows what changed."));
            };
            let language = if new.language.is_empty() { &old.language } else { &new.language };
            let language = language.to_lowercase();
            let mut left = MAX_POINTS;
            let cells: Vec<_> =
                compare::cells(&old, &new).into_iter().map(|(mark, part)| (mark, shown(part, &mut left))).collect();
            let colors = cells.iter().map(|(_, cell)| match cell {
                Shown::Code { block, .. } => colors_of(&language, code_text(block), palette),
                _ => vec![],
            });
            let colors = colors.collect();
            if cells.is_empty() { Body::Failed("This notebook is empty.") } else { Body::Notebook { cells, colors } }
        }
    };
    Made::Body(body)
}

fn table_body(rows: Vec<compare::Row>) -> Body {
    if rows.is_empty() {
        return Body::Failed("No cell changed. The source shows what did.");
    }
    let columns = rows.iter().map(|r| r.cells.len()).max().unwrap_or_default();
    // In a whole new row every cell is marked, which says nothing about its columns.
    let single = |row: &&compare::Row| row.cells.iter().any(|(mark, _)| *mark == Mark::Same);
    let mut changed = vec![false; columns];
    for row in rows.iter().filter(single) {
        row.cells.iter().enumerate().filter(|(_, (mark, _))| *mark != Mark::Same).for_each(|(c, _)| changed[c] = true);
    }
    let mut order: Vec<usize> = (0..columns).collect();
    order.sort_by_key(|&c| !changed[c]);
    Body::Table(TableRows { rows, order })
}

/// The first columns of `order` that have room, from left to right.
fn columns_in(order: &[usize], width: f32) -> Vec<usize> {
    let room = ((width / COLUMN) as usize).max(1);
    let mut columns: Vec<usize> = order.iter().take(room).copied().collect();
    columns.sort_unstable();
    columns
}

fn bytes(count: u64) -> String {
    match count {
        0..1_000 => format!("{count} bytes"),
        1_000..1_000_000 => format!("{:.1} KB", count as f64 / 1e3),
        _ => format!("{:.1} MB", count as f64 / 1e6),
    }
}

/// The text of a file from a saved answer, or from a clone.
fn read_side(store: &Store, account: u64, want: &Want, clone: Option<&(std::path::PathBuf, String, String)>) -> Text {
    let saved = store.page(account, &want.key()).ok().flatten().map(|page| page.body);
    let text = saved.or_else(|| {
        let (dir, commit, path) = clone?;
        String::from_utf8(git::Repo::open(dir).ok()?.blob(commit, path).ok()?).ok()
    });
    text.map(Arc::new)
}

impl Files {
    /// Whether a file shows as what it is. Pictures start that way.
    pub(super) fn is_rich(&self, f: usize) -> bool {
        let info = &self.files[f].info;
        let Some(kind) = kind_of(&info.filename) else { return false };
        // A picture has no lines to show instead.
        kind == Kind::Picture || self.as_rich.get(&info.filename).copied().unwrap_or(kind == Kind::Svg)
    }

    /// Whether the user can choose between the source and the better form.
    pub(super) fn has_both(&self, f: usize) -> bool {
        let file = &self.files[f];
        !file.sent.rows.is_empty() && kind_of(&file.info.filename).is_some_and(|kind| kind != Kind::Picture)
    }

    pub(super) fn rich_rows(&self, f: usize) -> usize {
        self.rich.get(&self.files[f].info.filename).map_or(1, Rich::len)
    }

    /// Drops what was made for other commits, or for another theme.
    pub(super) fn forget_rich(&mut self, end: &str, theme: bool) {
        let from = self.from.clone();
        self.rich.retain(|_, rich| {
            let same = Some(&rich.ends.0) == from.as_ref() && rich.ends.1 == end;
            same && !(theme && matches!(rich.body, Some(Body::Notebook { .. })))
        });
    }

    fn pictures(&mut self, f: usize) -> Option<&mut Pictures> {
        match self.rich.get_mut(&self.files.get(f)?.info.filename)?.body.as_mut()? {
            Body::Pictures(pictures) => Some(pictures),
            _ => None,
        }
    }
}

impl ThreadPage {
    pub(super) fn switch_rich(&mut self, f: usize, cx: &mut Context<Self>) {
        // Lines being written about would go away.
        if self.is_on_lines() {
            return;
        }
        let Some(state) = &mut self.files else { return };
        let rich = !state.is_rich(f);
        state.as_rich.insert(state.files[f].info.filename.clone(), rich);
        self.arrange_files(cx);
    }

    /// Gets both versions of a file that came into sight.
    pub(super) fn want_rich(&mut self, f: usize, cx: &mut Context<Self>) {
        let end = self.shown_commit();
        let Some(state) = &mut self.files else { return };
        let path = state.files[f].info.filename.clone();
        if state.rich.contains_key(&path) {
            return;
        }
        let Some(from) = state.from.clone() else {
            // Only GitHub knows where the branch left the other one.
            if let Some(want) = self.merge_base_want()
                && self.files.as_ref().is_some_and(|s| !s.aside.contains(&want.key()))
            {
                self.want_aside(want, AGE, cx);
            }
            return;
        };
        let rich = Rich { ends: (from, end), waiting: vec![], body: None };
        state.rich.insert(path.clone(), rich);
        self.make_rich(path, true, cx);
    }

    /// The comparison that says where the pull request starts, when its commits don't.
    pub(super) fn merge_base_want(&self) -> Option<Want> {
        let state = self.files.as_ref()?;
        let base = &self.model.pull.as_ref()?.base.sha;
        (state.span == Span::All && !base.is_empty())
            .then(|| code::compare(&self.subject.repo, &format!("{base}...{}", self.shown_commit())))
    }

    /// Compares both versions once they are here. `ask` gets what is missing.
    fn make_rich(&mut self, path: String, ask: bool, cx: &mut Context<Self>) {
        let (repo, account, palette) = (self.subject.repo.clone(), self.subject.account, cx.palette());
        let Some(state) = &self.files else { return };
        let Some(file) = state.files.iter().find(|f| f.info.filename == path) else { return };
        let (Some(kind), Some(rich)) = (kind_of(&path), state.rich.get(&path)) else { return };
        let (ends, info) = (rich.ends.clone(), &file.info);
        let want = |rev: &str, path: &str| match kind {
            Kind::Picture => code::contents(&repo, rev, path),
            Kind::Document => code::blob_html(&repo, rev, path),
            _ => code::blob_raw(&repo, rev, path),
        };
        let before = info.previous_filename.clone().unwrap_or(path.clone());
        let old = (info.status != "added").then(|| (want(&ends.0, &before), ends.0.clone(), before));
        let new = (info.status != "removed").then(|| (want(&ends.1, &path), ends.1.clone(), path.clone()));
        let store = hub(cx).read(cx).store.clone();
        // A clone has the text, but neither GitHub's HTML nor what it says about a picture.
        let dir = hub(cx).read(cx).clone_of(&repo).map(|c| c.path.clone());
        let dir = dir.filter(|_| !matches!(kind, Kind::Picture | Kind::Document));
        let work = cx.background_spawn({
            let path = path.clone();
            async move {
                let mut missing = vec![];
                let mut read = |side: Option<(Want, String, String)>| {
                    let (want, commit, path) = side?;
                    let clone = dir.clone().map(|dir| (dir, commit, path));
                    let text = read_side(&store, account, &want, clone.as_ref());
                    if text.is_none() {
                        missing.push(want);
                    }
                    text
                };
                let (old, new) = (read(old), read(new));
                if missing.is_empty() { Ok(make(kind, &path, old, new, palette)) } else { Err(missing) }
            }
        });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| {
                let current = this.files.as_mut().and_then(|s| s.rich.get_mut(&path)).filter(|r| r.ends == ends);
                let Some(rich) = current else { return };
                match made {
                    Err(missing) => {
                        rich.waiting = missing.clone();
                        for want in missing.into_iter().filter(|_| ask) {
                            this.want_aside(want, AGE, cx);
                        }
                        cx.notify();
                        return;
                    }
                    Ok(made) => {
                        rich.waiting.clear();
                        rich.body = Some(match made {
                            Made::Body(body) => body,
                            Made::Pictures(old, new) => {
                                let mut side = |side: Option<(Picture, u64)>| {
                                    side.map(|(picture, bytes)| Side { _held: hold(&picture, cx), picture, bytes })
                                };
                                Body::Pictures(Pictures {
                                    old: side(old),
                                    new: side(new),
                                    way: Way::Beside,
                                    at: 0.5,
                                    dragging: false,
                                    track: Arc::default(),
                                })
                            }
                        });
                    }
                }
                this.arrange_files(cx);
            });
        })
        .detach();
    }

    /// Whether a saved answer belongs to a file that shows as what it is.
    pub(in crate::thread) fn rich_arrived(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(state) = &self.files else { return false };
        let waits = |rich: &Rich| rich.waiting.iter().any(|want| want.key() == key);
        let paths: Vec<String> = state.rich.iter().filter(|(_, r)| waits(r)).map(|(path, _)| path.clone()).collect();
        for path in &paths {
            self.make_rich(path.clone(), false, cx);
        }
        self.cell_arrived(key, cx) || !paths.is_empty()
    }

    /// GitHub has turned the Markdown of a cell into HTML.
    fn cell_arrived(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if !key.starts_with("markdown:") {
            return false;
        }
        let (repo, account) = (&self.subject.repo, self.subject.account);
        let store = hub(cx).read(cx).store.clone();
        let Some(state) = &mut self.files else { return false };
        let mut found = false;
        for rich in state.rich.values_mut() {
            let Some(Body::Notebook { cells, .. }) = &mut rich.body else { continue };
            for (_, cell) in cells {
                let Shown::Markdown { source, blocks, done } = cell else { continue };
                if !*done
                    && previews::preview(repo, source).key() == key
                    && let Ok(Some(page)) = store.page(account, key)
                {
                    (*blocks, *done, found) = (Block::Quote(html::parse(&page.body)), true, true);
                }
            }
        }
        if found {
            state.list.remeasure();
            cx.notify();
        }
        found
    }

    /// A number for the document, which the ids of folded parts need.
    fn rich_id(path: &str) -> u64 {
        let mut hash = DefaultHasher::new();
        path.hash(&mut hash);
        hash.finish() | 1 << 63
    }

    /// The text of a row strictly between two places, for copying.
    pub(super) fn rich_text(
        &self,
        index: usize,
        f: usize,
        n: usize,
        from: u64,
        to: u64,
        cx: &App,
    ) -> Vec<SharedString> {
        let Some(state) = &self.files else { return vec![] };
        let path = &state.files[f].info.filename;
        let block = match state.rich.get(path).and_then(|r| r.body.as_ref()) {
            Some(Body::Document(blocks)) => blocks.get(n).map(|(_, block)| block),
            Some(Body::Notebook { cells, .. }) => cells.get(n).and_then(|(_, cell)| cell.block()),
            _ => None,
        };
        let Some(block) = block else { return vec![] };
        let draw = Draw::new(self.subject.account, Self::rich_id(path), &self.folds, Rc::new(|_, _, _| {}), 0.);
        let texts = draw.at(n, index as u64 | NEW_SIDE >> PART).texts(block, cx).into_iter();
        texts.filter(|(order, _)| from < *order && *order < to).map(|(_, text)| text).collect()
    }

    pub(super) fn rich_row(
        &mut self,
        index: usize,
        f: usize,
        n: usize,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Not while drawing: what is saved already changes the rows.
        if self.files.as_ref().is_some_and(|s| !s.rich.contains_key(&s.files[f].info.filename)) {
            cx.defer_in(window, move |this, _, cx| {
                if this.files.as_ref().is_some_and(|s| s.rows.contains(&FileRow::Rich(f, 0))) {
                    this.want_rich(f, cx);
                }
            });
        }
        let p = cx.palette();
        let notice = |text: &str| {
            div().p(px(24.)).text_center().text_color(color(p.fg_muted)).child(text.to_string()).into_any_element()
        };
        let state = self.files.as_ref().expect("drawing files");
        let path = &state.files[f].info.filename;
        let rich = state.rich.get(path);
        let failed = |want: &Want| {
            let engine = &hub(cx).read(cx).engine;
            engine.page_state(self.subject.account, &want.key()).error
        };
        let on_fold: OnFold = {
            let view = cx.weak_entity();
            Rc::new(move |fold, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if !this.folds.remove(&fold) {
                        this.folds.insert(fold);
                    }
                    this.remeasure_files();
                    cx.notify();
                });
            })
        };
        let draw = |width: f32| {
            Draw::new(self.subject.account, Self::rich_id(path), &self.folds, on_fold.clone(), width)
                .at(n, index as u64 | NEW_SIDE >> PART)
        };
        let marked = |mark: Mark, content: Div| {
            let (line, back) = match mark {
                Mark::Same => (None, None),
                Mark::Added => (Some(p.fg_success), Some(p.diff_blob_addition_line_bg)),
                Mark::Removed => (Some(p.fg_danger), Some(p.diff_blob_deletion_line_bg)),
            };
            content
                .border_l_4()
                .border_color(line.map_or(transparent_black(), color))
                .when_some(back, |d, back| d.bg(color(back)))
        };
        let content = match rich.and_then(|r| r.body.as_ref()) {
            None => {
                let base = if state.from.is_none() { self.merge_base_want() } else { None };
                let error = rich.into_iter().flat_map(|r| &r.waiting).chain(&base).find_map(failed);
                match error {
                    Some(error) => notice(&format!("Couldn't load both versions. {error}")),
                    None => notice("Loading both versions…"),
                }
            }
            Some(Body::Failed(why)) => notice(why),
            Some(Body::Pictures(pictures)) => self.pictures_row(f, pictures, width, cx),
            Some(Body::Document(blocks)) => {
                let Some((mark, block)) = blocks.get(n) else { return div().into_any_element() };
                let content = draw(width - 60.).block(block, Some(window), cx);
                let inner = div().px(px(24.)).pt(px(8.)).pb(px(8.)).flex().flex_col().child(content);
                marked(*mark, inner).into_any_element()
            }
            Some(Body::Table(table)) => self.table_row(table, n, width, cx),
            Some(Body::Notebook { cells, colors }) => {
                let Some((mark, cell)) = cells.get(n) else { return div().into_any_element() };
                if let Shown::Markdown { source, done: false, .. } = cell {
                    let want = previews::preview(&self.subject.repo, source);
                    cx.defer_in(window, move |this, _, cx| {
                        // It may be saved already.
                        if !this.cell_arrived(&want.key(), cx) {
                            this.want_aside(want, RULES_AGE, cx);
                        }
                    });
                }
                let label = match cell {
                    Shown::Code { count, .. } => format!("[{}]", count.map_or(" ".into(), |n| n.to_string())),
                    _ => String::new(),
                };
                let number = div()
                    .w(px(56.))
                    .flex_none()
                    .pr(px(12.))
                    .text_right()
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(label);
                let colors = colors.get(n).map_or(&[][..], |c| c);
                let body = cell.draw(colors, draw(width - 120.), window, cx);
                let row = div().flex().px(px(16.)).py(px(8.)).child(number).child(body.flex_1().min_w_0());
                marked(*mark, row).into_any_element()
            }
        };
        div()
            .w_full()
            .border_l_1()
            .border_r_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .child(content)
            .into_any_element()
    }

    fn table_row(&self, table: &TableRows, n: usize, width: f32, cx: &App) -> AnyElement {
        let p = cx.palette();
        let Some(row) = table.rows.get(n) else { return div().into_any_element() };
        let columns = columns_in(&table.order, width - 60.);
        let hidden = table.order.len() - columns.len();
        let (line, tint) = match row.mark {
            Mark::Same => (None, p.fg_muted),
            Mark::Added => (Some(p.diff_blob_addition_line_bg), p.fg_success),
            Mark::Removed => (Some(p.diff_blob_deletion_line_bg), p.fg_danger),
        };
        let sign = match row.mark {
            Mark::Same => "",
            Mark::Added => "+",
            Mark::Removed => "−",
        };
        let cells = columns.iter().map(|&c| {
            let (mark, text) = row.cells.get(c).map_or((Mark::Same, ""), |(mark, text)| (*mark, text.as_str()));
            let cut: String = text.chars().take(LONGEST_CELL).collect();
            let cut = if cut.len() < text.len() { cut + "…" } else { cut };
            div()
                .flex_1()
                .flex_basis(px(0.))
                .min_w_0()
                .px(px(8.))
                .py(px(4.))
                .border_l_1()
                .border_color(color(p.border_muted))
                .when(mark == Mark::Added, |d| d.bg(color(p.diff_blob_addition_word_bg)))
                .when(mark == Mark::Removed, |d| d.bg(color(p.diff_blob_deletion_word_bg)))
                .when(row.line == 1, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(cut)
        });
        let quiet = |text: String| {
            div()
                .px(px(12.))
                .py(px(2.))
                .bg(color(p.bg_muted))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child(text)
        };
        let number = div()
            .w(px(56.))
            .flex_none()
            .px(px(8.))
            .py(px(4.))
            .flex()
            .justify_between()
            .text_size(px(12.))
            .text_color(color(tint))
            .child(sign)
            .child(row.line.to_string());
        div()
            .when(n == 0 && hidden > 0, |d| {
                d.child(quiet(format!("{hidden} more columns have no room here. The source has them.")))
            })
            .when(row.gap, |d| d.child(quiet("Rows without changes".into())))
            .child(
                div()
                    .flex()
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .when_some(line, |d, line| d.bg(color(line)))
                    .child(number)
                    .children(cells),
            )
            .into_any_element()
    }

    fn pictures_row(&self, f: usize, pictures: &Pictures, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let side = |side: &Option<Side>| side.as_ref().map(|side| self.source_of(side, cx));
        let (old, new) = (side(&pictures.old), side(&pictures.new));
        let both = old.is_some() && new.is_some();
        // Both need a size to lie over each other.
        let sizes = old.as_ref().and_then(|o| o.size).zip(new.as_ref().and_then(|n| n.size));
        let way = if sizes.is_some() { pictures.way } else { Way::Beside };
        let frame = |border: u32, d: Div| d.border_1().border_color(color(border)).bg(white());
        let content = match (way, sizes) {
            (Way::Slider | Way::Over, Some((a, b))) => {
                let full = (a.0.max(b.0), a.1.max(b.1));
                let scale = ((width - 64.) / full.0).min(HIGHEST / full.1).min(1.);
                let (w, h) = (full.0 * scale, full.1 * scale);
                let picture = |source: &Source, size: (f32, f32)| {
                    source.image().map(|i| i.w(px(size.0 * scale)).h(px(size.1 * scale)).object_fit(ObjectFit::Fill))
                };
                let (below, above) =
                    (old.as_ref().and_then(|o| picture(o, a)), new.as_ref().and_then(|n| picture(n, b)));
                let cut = if way == Way::Slider { w * pictures.at } else { 0. };
                let above = div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(cut))
                    .w(px(w - cut))
                    .overflow_hidden()
                    // Without this the old picture shows through where the new one is clear.
                    .when(way == Way::Slider, |d| d.bg(white()))
                    .when(way == Way::Over, |d| d.opacity(pictures.at))
                    .child(div().absolute().top_0().left(px(-cut)).children(above));
                let line = (way == Way::Slider).then(|| {
                    div().absolute().top_0().bottom_0().left(px(cut - 1.)).w(px(2.)).bg(color(p.bg_accent_emphasis))
                });
                let shown = frame(p.border_default, div().relative().w(px(w)).h(px(h)))
                    .child(div().absolute().inset_0().children(below))
                    .child(above)
                    .children(line);
                hstack(0.).flex_col().gap(px(16.)).items_center().child(shown).child(self.slider(
                    f,
                    pictures,
                    w.clamp(160., 480.),
                    cx,
                ))
            }
            _ => {
                let room = if both { (width - 96.) / 2. } else { width - 64. };
                let one = |source: Source, name: &'static str, tint: u32| {
                    let size = source.size;
                    let scale = size.map_or(1., |(w, h)| (room / w).min(HIGHEST / h).min(1.));
                    let about = match size {
                        Some((w, h)) => format!("{} × {} pixels, {}", w.round(), h.round(), bytes(source.bytes)),
                        None => bytes(source.bytes),
                    };
                    let picture = source.image().map(|image| match size {
                        Some((w, h)) => image.w(px(w * scale)).h(px(h * scale)).object_fit(ObjectFit::Fill),
                        None => image.max_w(px(room)).max_h(px(HIGHEST)).object_fit(ObjectFit::Contain),
                    });
                    let missing = if source.broken { "This picture can't be shown." } else { "Loading the picture…" };
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.))
                        .child(div().text_color(color(tint)).font_weight(FontWeight::SEMIBOLD).child(name))
                        .child(match picture {
                            Some(picture) => frame(tint, div()).child(picture),
                            None => div().p(px(24.)).text_color(color(p.fg_muted)).child(missing),
                        })
                        .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(about))
                };
                hstack(32.)
                    .items_start()
                    .justify_center()
                    .children(old.map(|s| one(s, "Deleted", p.fg_danger)))
                    .children(new.map(|s| one(s, "Added", p.fg_success)))
            }
        };
        let ways = sizes.map(|_| {
            let button = |id: &'static str, name: &'static str, to: Way| {
                Button::new((id, f)).small().label(name).when(way != to, |b| b.ghost()).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(pictures) = this.files.as_mut().and_then(|s| s.pictures(f)) {
                            pictures.way = to;
                        }
                        this.remeasure_files();
                        cx.notify();
                    },
                ))
            };
            hstack(4.)
                .justify_center()
                .child(button("beside", "Side by side", Way::Beside))
                .child(button("slider", "Slider", Way::Slider))
                .child(button("over", "Over each other", Way::Over))
        });
        div()
            .p(px(24.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(16.))
            .bg(color(p.bg_inset))
            .child(content)
            .children(ways)
            .into_any_element()
    }

    /// Moves the edge between two pictures, or how clear the upper one is.
    fn slider(&self, f: usize, pictures: &Pictures, width: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let (track, at) = (pictures.track.clone(), pictures.at);
        let set = move |this: &mut Self, x: Option<Pixels>, cx: &mut Context<Self>| {
            let Some(pictures) = this.files.as_mut().and_then(|s| s.pictures(f)) else { return };
            pictures.dragging = x.is_some();
            if let Some(x) = x {
                let bounds = *pictures.track.lock().unwrap_or_else(PoisonError::into_inner);
                pictures.at = ((x - bounds.left()) / bounds.size.width.max(px(1.))).clamp(0., 1.);
            }
            cx.notify();
        };
        let view = cx.weak_entity();
        let dragging = pictures.dragging;
        div()
            .id(("picture-slider", f))
            .role(Role::Slider)
            .aria_label("Compare the pictures")
            .relative()
            .w(px(width))
            .h(px(20.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    set(this, Some(event.position.x), cx);
                }),
            )
            .child(
                canvas(
                    move |bounds, _, _| *track.lock().unwrap_or_else(PoisonError::into_inner) = bounds,
                    move |_, _, window, _| {
                        if !dragging {
                            return;
                        }
                        // The pointer may leave the slider while it is held.
                        let up = view.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                            let x = (event.pressed_button == Some(MouseButton::Left)).then_some(event.position.x);
                            let _ = view.update(cx, |this, cx| set(this, x, cx));
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                            let _ = up.update(cx, |this, cx| set(this, None, cx));
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(div().absolute().top(px(8.)).w_full().h(px(4.)).rounded(px(2.)).bg(color(p.border_default)))
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(px((width - 16.) * at))
                    .size(px(16.))
                    .rounded_full()
                    .bg(color(p.bg_accent_emphasis)),
            )
    }

    fn source_of(&self, side: &Side, cx: &App) -> Source {
        let engine = &hub(cx).read(cx).engine;
        let (image, size) = match &side.picture {
            Picture::Here(image, w, h) => (Some(image.clone().into()), Some((*w, *h))),
            Picture::There(url) => match engine.image(self.subject.account, url) {
                Some(picture) => (Some(picture.file.into()), picture.size),
                None => (None, None),
            },
            Picture::Broken => (None, None),
        };
        Source { image, size, bytes: side.bytes, broken: matches!(side.picture, Picture::Broken) }
    }
}

struct Source {
    image: Option<ImageSource>,
    size: Option<(f32, f32)>,
    bytes: u64,
    broken: bool,
}

impl Source {
    fn image(&self) -> Option<Img> {
        self.image.clone().map(img)
    }
}

/// Lets go of a picture when the file isn't shown any more.
fn hold(picture: &Picture, cx: &mut Context<ThreadPage>) -> Option<Entity<Held>> {
    let Picture::Here(image, ..) = picture else { return None };
    Some(cx.new(|cx: &mut Context<Held>| {
        cx.on_release(|held, cx| picture::forget(&held.0, cx)).detach();
        Held(image.clone())
    }))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn names_say_what_a_file_is() {
        assert_eq!(kind_of("a/b.PNG"), Some(Kind::Picture));
        assert_eq!(kind_of("a.b/README.md"), Some(Kind::Document));
        assert_eq!(kind_of("x.ipynb"), Some(Kind::Notebook));
        assert_eq!((kind_of("a.png/file"), kind_of("png"), kind_of("a.rs")), (None, None, None));
    }

    #[test]
    fn columns_with_changes_keep_their_room() {
        let table = |last: &str| csv::Table::parse(&format!("a,b,c,d\n1,2,3,{last}\n"), ',');
        let Body::Table(table) = table_body(compare::tables(&table("4"), &table("5"))) else { panic!("no table") };
        assert_eq!(table.order, [3, 0, 1, 2]);
        assert_eq!(columns_in(&table.order, 2.5 * COLUMN), [0, 3]);
        assert_eq!(columns_in(&table.order, 10.), [3]);
        assert_eq!(columns_in(&table.order, 5_000.), [0, 1, 2, 3]);
    }

    #[test]
    fn sizes_have_units() {
        assert_eq!((bytes(12), bytes(1_500), bytes(2_340_000)), ("12 bytes".into(), "1.5 KB".into(), "2.3 MB".into()));
    }
}
