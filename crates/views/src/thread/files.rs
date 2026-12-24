//! The Files changed tab: diffs, comments on lines, and reviewing.

mod bar;
mod color;
mod draw;
mod pick;
mod review;
mod tree;

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use github::models::PullFile;
use gpui_kit::{prelude::*, *};
use render::diff::{FileDiff, RowKind};
use sync::{Edit, LineComment, wants};
use ui::{ActiveLook, Scrollbar, TextBetween, color, keep_selection};

use super::{At, Row, Target, ThreadPage, Writing, model::LineThread};
use crate::{bits::gutter, hub};
use bar::BAR;
use color::{Colors, Words};
use review::{ReviewForm, review_key};
use tree::{Branch, TREE, tree};

struct File {
    info: PullFile,
    diff: Arc<FileDiff>,
    /// Rows next to each other in the split view.
    pairs: Vec<(Option<u32>, Option<u32>)>,
    /// Syntax colors and changed words, once worked out.
    colors: Option<Arc<(Colors, Words)>>,
    asked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileRow {
    /// Room for the top of the page.
    Top,
    Head(usize),
    Line(usize, usize),
    Pair(usize, usize),
    /// Why there is nothing to see.
    Message(usize),
    /// A thread about the line above, drawn as in the conversation.
    Thread(Row),
    /// A comment that is part of the review being written.
    Draft(usize),
    Write,
    End(usize),
}

/// Lines being commented on: rows of one file, on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lines {
    file: usize,
    old_side: bool,
    from: usize,
    to: usize,
}

pub(super) struct Files {
    files: Vec<File>,
    loaded: bool,
    rows: Vec<FileRow>,
    list: ListState,
    tree: Rc<Vec<Branch>>,
    split: bool,
    show_tree: bool,
    /// Files the user folded or unfolded. Others are folded once viewed.
    folded: HashMap<String, bool>,
    /// Waiting for colors. The last one goes first, because it was scrolled to last.
    queue: Vec<usize>,
    working: usize,
    /// The theme the colors are for.
    theme: &'static str,
    picking: Option<Lines>,
    drafts: Vec<LineComment>,
    review: Option<ReviewForm>,
}

impl Files {
    fn new() -> Self {
        Self {
            files: vec![],
            loaded: false,
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(800.)),
            tree: Rc::default(),
            split: false,
            show_tree: true,
            folded: HashMap::new(),
            queue: vec![],
            working: 0,
            theme: "",
            picking: None,
            drafts: vec![],
            review: None,
        }
    }

    fn is_folded(&self, path: &str, viewed: &HashSet<String>) -> bool {
        self.folded.get(path).copied().unwrap_or(viewed.contains(path))
    }

    /// The file a list row belongs to. The page's top belongs to the first.
    fn file_at(&self, row: usize) -> Option<usize> {
        let row = row.min(self.rows.len().checked_sub(1)?).max(1);
        self.rows.get(..=row)?.iter().rev().find_map(|r| match r {
            FileRow::Head(f) | FileRow::Line(f, _) | FileRow::Pair(f, _) | FileRow::End(f) | FileRow::Message(f) => {
                Some(*f)
            }
            _ => None,
        })
    }
}

impl ThreadPage {
    fn files_key(&self) -> String {
        wants::files(&self.subject.repo, self.subject.number).key()
    }

    pub(super) fn open_files(&mut self, cx: &mut Context<Self>) {
        if self.files.is_some() {
            return;
        }
        let mut files = Files::new();
        let store = hub(cx).read(cx).store.clone();
        files.drafts = store.setting(&review_key(&self.subject)).ok().flatten().unwrap_or_default();
        files.split = store.setting("split_diff").ok().flatten().unwrap_or(false);
        self.files = Some(files);
        self.load_files(cx);
    }

    /// Whether a saved answer is the list of files, which only this tab uses.
    pub(super) fn is_files_key(&self, key: &str) -> bool {
        key == self.files_key()
    }

    pub(super) fn load_files(&mut self, cx: &mut Context<Self>) {
        let (store, account, key) = (hub(cx).read(cx).store.clone(), self.subject.account, self.files_key());
        let load = cx.background_spawn(async move {
            let files: Vec<PullFile> = store.list(account, &key).ok().flatten()?;
            let files = files.into_iter().map(|mut info| {
                let diff = FileDiff::parse(info.patch.take().unwrap_or_default().into());
                File { pairs: diff.split(), diff: Arc::new(diff), info, colors: None, asked: false }
            });
            let files: Vec<_> = files.collect();
            let tree = tree(&files);
            Some((files, tree))
        });
        cx.spawn(async move |this, cx| {
            let Some((mut files, tree)) = load.await else { return };
            let _ = this.update(cx, |this, cx| {
                let Some(state) = &mut this.files else { return };
                for file in &mut files {
                    let same =
                        state.files.iter().find(|f| f.info.filename == file.info.filename && f.diff == file.diff);
                    file.colors = same.and_then(|f| f.colors.clone());
                    file.asked = file.colors.is_some();
                }
                state.queue.clear();
                (state.files, state.tree, state.loaded) = (files, Rc::new(tree), true);
                this.arrange_files(cx);
            });
        })
        .detach();
    }

    pub(super) fn arrange_files(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.files else { return };
        let writing = match &self.writing {
            Some(Writing { on: Target::Lines(lines), .. }) => Some(*lines),
            _ => None,
        };
        let mut rows = if state.files.is_empty() { vec![] } else { vec![FileRow::Top] };
        for (f, file) in state.files.iter().enumerate() {
            rows.push(FileRow::Head(f));
            if state.is_folded(&file.info.filename, &self.model.viewed) {
                rows.push(FileRow::End(f));
                continue;
            }
            if file.diff.rows.is_empty() {
                rows.push(FileRow::Message(f));
            }
            let path = &file.info.filename;
            let threads: Vec<_> =
                (0..self.model.threads.len()).filter(|&t| self.model.threads[t].path == *path).collect();
            let drafts: Vec<_> = (0..state.drafts.len()).filter(|&d| state.drafts[d].path == *path).collect();
            // What hangs under a row of the diff.
            let below = |rows: &mut Vec<FileRow>, row: usize| {
                let line = &file.diff.rows[row];
                let here = |old_side: bool, at: Option<u32>| {
                    let number = if old_side { line.old } else { line.new };
                    let side = if old_side { line.kind != RowKind::Added } else { line.kind != RowKind::Removed };
                    at.is_some() && number == at && side
                };
                if writing.is_some_and(|w| w.file == f && w.from.max(w.to) == row) {
                    rows.push(FileRow::Write);
                }
                for &t in &threads {
                    let thread: &LineThread = &self.model.threads[t];
                    if !thread.outdated && here(thread.old_side, thread.line) {
                        rows.extend(self.thread_rows(t, false).into_iter().map(FileRow::Thread));
                    }
                }
                for &d in &drafts {
                    if here(state.drafts[d].side == "LEFT", Some(state.drafts[d].line)) {
                        rows.push(FileRow::Draft(d));
                    }
                }
            };
            if state.split {
                for (n, (left, right)) in file.pairs.iter().enumerate() {
                    rows.push(FileRow::Pair(f, n));
                    left.iter().for_each(|&l| below(&mut rows, l as usize));
                    right.iter().filter(|r| *left != Some(**r)).for_each(|&r| below(&mut rows, r as usize));
                }
            } else {
                for row in 0..file.diff.rows.len() {
                    rows.push(FileRow::Line(f, row));
                    below(&mut rows, row);
                }
            }
            rows.push(FileRow::End(f));
        }
        let Some(state) = &mut self.files else { return };
        let same = state.rows.iter().zip(&rows).take_while(|(a, b)| a == b).count();
        let max = state.rows.len().min(rows.len()) - same;
        let tail = state.rows.iter().rev().zip(rows.iter().rev()).take(max).take_while(|(a, b)| a == b).count();
        state.list.splice(same..state.rows.len() - tail, rows.len() - tail - same);
        state.list.remeasure();
        state.rows = rows;
        cx.notify();
    }

    pub(super) fn files_list(&self) -> Option<&ListState> {
        self.files.as_ref().map(|state| &state.list)
    }

    pub(super) fn remeasure_files(&self) {
        if let Some(state) = &self.files {
            state.list.remeasure();
        }
    }

    fn set_viewed(&mut self, file: usize, cx: &mut Context<Self>) {
        let Some(state) = &mut self.files else { return };
        let path = state.files[file].info.filename.clone();
        let Some(pull) = self.model.extra.pull_request.as_ref().map(|p| p.id.clone()) else { return };
        // Folding follows from viewing again.
        state.folded.remove(&path);
        let viewed = !self.model.viewed.contains(&path);
        self.act(Edit::Viewed { pull, path, viewed }, cx);
    }

    fn fold_file(&mut self, file: usize, cx: &mut Context<Self>) {
        let Some(state) = &mut self.files else { return };
        let path = state.files[file].info.filename.clone();
        let folded = state.is_folded(&path, &self.model.viewed);
        state.folded.insert(path, !folded);
        self.arrange_files(cx);
    }

    fn go_to_file(&mut self, file: usize, cx: &mut Context<Self>) {
        let Some(state) = &self.files else { return };
        if let Some(row) = state.rows.iter().position(|r| *r == FileRow::Head(file)) {
            state.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
            cx.notify();
        }
    }

    pub(super) fn step_file(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(state) = &self.files else { return };
        let top = state.list.logical_scroll_top();
        let Some(at) = state.file_at(top.item_ix) else { return };
        let inside = state.rows.get(top.item_ix) != Some(&FileRow::Head(at)) || top.offset_in_item > px(1.);
        let to = match (forward, inside) {
            _ if top.item_ix == 0 => at,
            (true, _) => (at + 1).min(state.files.len() - 1),
            (false, true) => at,
            (false, false) => at.saturating_sub(1),
        };
        self.go_to_file(to, cx);
    }

    pub(super) fn view_current(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.files else { return };
        if let Some(file) = state.file_at(state.list.logical_scroll_top().item_ix) {
            self.set_viewed(file, cx);
        }
    }

    /// Shows a thread at its place in the diff.
    pub(super) fn go_to_line(&mut self, thread: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.set_tab(super::Tab::Files, window, cx);
        let Some(state) = &self.files else { return };
        let row = state.rows.iter().position(|r| *r == FileRow::Thread(Row::ThreadHead(thread)));
        let path = &self.model.threads[thread].path;
        let head = state.files.iter().position(|f| f.info.filename == *path);
        let head = head.and_then(|f| state.rows.iter().position(|r| *r == FileRow::Head(f)));
        if let Some(row) = row.map(|r| r.saturating_sub(4)).or(head) {
            state.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
        }
    }

    pub(super) fn files_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.palette().id;
        let Some(state) = &mut self.files else { return div().into_any_element() };
        if state.theme != theme {
            state.theme = theme;
            state.queue.clear();
            state.files.iter_mut().for_each(|f| (f.colors, f.asked) = (None, false));
        }
        if !state.loaded {
            return self.nothing_yet(cx);
        }
        let total = f32::from(window.viewport_size().width);
        let show_tree = state.show_tree && total >= 900.;
        let width = total - if show_tree { TREE } else { 0. } - f32::from(gutter(window)) * 2.;
        let top = state.list.logical_scroll_top();
        let current = state.file_at(top.item_ix);
        // The name of a file stays in view while its lines scroll past.
        let head_visible =
            matches!(state.rows.get(top.item_ix), Some(FileRow::Head(_))) && top.offset_in_item < px(16.);
        let ending = matches!(state.rows.get(top.item_ix), Some(FileRow::End(_) | FileRow::Top));
        let stuck = current.filter(|_| !head_visible && !ending);
        let (list_state, tree) = (state.list.clone(), state.tree.clone());
        let p = cx.palette();
        let view = cx.entity();
        let list = list(list_state.clone(), move |index, window, cx| {
            view.update(cx, |this, cx| this.file_row(index, width, window, cx))
        })
        .size_full();
        let view = cx.entity();
        let between: TextBetween = Rc::new(move |from, to, cx| view.read(cx).files_text(from, to, cx));
        let list = keep_selection("files", between, list);
        let stuck = stuck.map(|f| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .px(gutter(window))
                .bg(color(p.bg_default))
                .child(self.file_head(f, true, cx).rounded(px(0.)))
        });
        let form = self.files.as_ref().and_then(|s| s.review.as_ref());
        let form = form.map(|form| deferred(self.review_form(form, cx)).with_priority(1));
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, window, cx| this.finish_pick(window, cx)))
            .child(
                div()
                    .absolute()
                    .top(BAR)
                    .bottom_0()
                    .left(px(if show_tree { TREE } else { 0. }))
                    .right_0()
                    .overflow_hidden()
                    .child(list)
                    .children(stuck)
                    .child(div().absolute().inset_0().child(Scrollbar::vertical(&list_state))),
            )
            // These move up with the page's top, over the list, and stay at its end.
            .when(show_tree, |d| d.child(self.file_tree(tree, current, window, cx)))
            .child(self.files_bar(window, cx))
            .children(form)
            .into_any_element()
    }

    /// The rows of one thread, here and in the conversation.
    pub(super) fn thread_rows(&self, t: usize, with_code: bool) -> Vec<Row> {
        let thread = &self.model.threads[t];
        let mut rows = vec![Row::ThreadHead(t)];
        if thread.resolved && !self.unfolded.contains(&thread.root) {
            return rows;
        }
        rows.extend(with_code.then_some(Row::Hunk(t)));
        for (n, post) in thread.posts.iter().enumerate() {
            rows.extend(self.post_rows(At::Reply(t, n), post));
        }
        rows.push(Row::ThreadFoot(t));
        rows
    }
}
