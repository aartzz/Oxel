//! The Files changed tab: diffs, comments on lines, and reviewing.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use github::models::PullFile;
use gpui_kit::{prelude::*, *};
use render::diff::{FileDiff, RowKind, emphasis};
use sync::{Edit, LineComment, Verdict, wants};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Octicon, Palette, RichText, Scrollbar, TextBetween, Textarea,
    TextareaState, color, keep_selection, octicon,
};

use super::{At, NEW_SIDE, Row, Subject, Target, ThreadPage, Writing, model::LineThread};
use crate::{
    Route,
    bits::{counter, diff_colors, gutter, hstack, icon_button, line_counts, row_height, shown_text, tag, vstack},
    content::PART,
    hub,
    local::util::open_in_editor,
};

/// Files highlighted at the same time.
const WORKERS: usize = 3;
/// Longer files stay plain: coloring them takes seconds.
const MAX_COLORED: usize = 20_000;
const TREE: f32 = 296.;
/// Height of the bar above the files.
const BAR: Pixels = px(48.);

type Colors = Vec<Vec<(Range<usize>, Hsla)>>;

struct File {
    info: PullFile,
    diff: Arc<FileDiff>,
    /// Rows next to each other in the split view.
    pairs: Vec<(Option<u32>, Option<u32>)>,
    /// Syntax colors and changed words, once worked out.
    colors: Option<Arc<(Colors, Words)>>,
    asked: bool,
}

/// Changed parts of a line, by row.
type Words = HashMap<usize, Vec<Range<usize>>>;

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

struct ReviewForm {
    text: Entity<TextareaState>,
    verdict: Verdict,
}

/// One line of the file list on the left.
enum Branch {
    Folder { name: String, depth: usize },
    Leaf { file: usize, name: String, depth: usize },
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

/// Folders first, and folders with a single folder inside on one line, as on github.com.
fn tree(files: &[File]) -> Vec<Branch> {
    #[derive(Default)]
    struct Folder<'a> {
        folders: BTreeMap<&'a str, Folder<'a>>,
        files: Vec<(&'a str, usize)>,
    }
    fn walk(folder: &Folder, depth: usize, out: &mut Vec<Branch>) {
        for (name, mut inner) in &folder.folders {
            let mut name = name.to_string();
            while let (true, Some((next, deeper))) =
                (inner.files.is_empty() && inner.folders.len() == 1, inner.folders.iter().next())
            {
                name = format!("{name}/{next}");
                inner = deeper;
            }
            out.push(Branch::Folder { name, depth });
            walk(inner, depth + 1, out);
        }
        out.extend(folder.files.iter().map(|(name, file)| Branch::Leaf { file: *file, name: (*name).into(), depth }));
    }
    let mut root = Folder::default();
    for (i, file) in files.iter().enumerate() {
        let (folders, name) = file.info.filename.rsplit_once('/').unwrap_or(("", &file.info.filename));
        let mut at = &mut root;
        for part in folders.split('/').filter(|p| !p.is_empty()) {
            at = at.folders.entry(part).or_default();
        }
        at.files.push((name, i));
    }
    let mut out = vec![];
    walk(&root, 0, &mut out);
    out
}

/// Where a byte of the original line ended up once tabs became spaces.
fn after_tabs(line: &str, at: usize) -> usize {
    at + 3 * line.as_bytes()[..at.min(line.len())].iter().filter(|b| **b == b'\t').count()
}

fn work_out_colors(diff: &FileDiff, path: &str, palette: &Palette) -> (Colors, Words) {
    let lines: Vec<String> = (0..diff.rows.len()).map(|i| shown_text(diff, i)).collect();
    let mut colors: Colors = vec![vec![]; lines.len()];
    if let Some(language) = ui::language(path).filter(|_| lines.len() <= MAX_COLORED) {
        // Old and new code are colored apart, or a removed quote would run into added lines.
        for changed in [RowKind::Removed, RowKind::Added] {
            let part = |i: &usize| [RowKind::Context, changed].contains(&diff.rows[*i].kind);
            let rows: Vec<usize> = (0..lines.len()).filter(part).collect();
            let text: Vec<String> = rows.iter().map(|&i| lines[i].clone()).collect();
            for (row, line) in rows.iter().zip(ui::highlight(language, &text, palette)) {
                colors[*row] = line;
            }
        }
    }
    let words = emphasis(diff, 0..diff.rows.len()).into_iter().map(|(row, ranges)| {
        let line = diff.line(row);
        let end = lines[row].len();
        let ranges = ranges.into_iter().map(|r| after_tabs(line, r.start).min(end)..after_tabs(line, r.end).min(end));
        (row, ranges.filter(|r| r.start < r.end).collect())
    });
    (colors, words.collect())
}

fn review_key(subject: &Subject) -> String {
    format!("review:{}:{}#{}", subject.account, subject.repo, subject.number)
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

    // Syntax colors

    fn want_colors(&mut self, file: usize, cx: &mut Context<Self>) {
        let Some(state) = &mut self.files else { return };
        if !std::mem::replace(&mut state.files[file].asked, true) {
            state.queue.push(file);
            self.color_next(cx);
        }
    }

    fn color_next(&mut self, cx: &mut Context<Self>) {
        let palette = cx.palette();
        let Some(state) = &mut self.files else { return };
        while state.working < WORKERS
            && let Some(index) = state.queue.pop()
        {
            let Some(file) = state.files.get(index) else { continue };
            state.working += 1;
            let (diff, path) = (file.diff.clone(), file.info.filename.clone());
            let work = cx.background_spawn({
                let (diff, path) = (diff.clone(), path.clone());
                async move { work_out_colors(&diff, &path, palette) }
            });
            cx.spawn(async move |this, cx| {
                let colors = Arc::new(work.await);
                let _ = this.update(cx, |this, cx| {
                    let Some(state) = &mut this.files else { return };
                    state.working -= 1;
                    let current = |f: &&mut File| f.info.filename == path && Arc::ptr_eq(&f.diff, &diff);
                    // The files or the theme may have changed in the meantime.
                    if palette.id == state.theme
                        && let Some(file) = state.files.iter_mut().find(current)
                    {
                        file.colors = Some(colors);
                    }
                    this.color_next(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    // Reviewing

    fn pick_lines(&mut self, file: usize, row: usize, old_side: bool, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.files {
            state.picking = Some(Lines { file, old_side, from: row, to: row });
            cx.notify();
        }
    }

    fn extend_pick(&mut self, file: usize, row: usize, cx: &mut Context<Self>) {
        if let Some(Lines { file: f, to, .. }) = self.files.as_mut().and_then(|s| s.picking.as_mut())
            && *f == file
            && *to != row
        {
            *to = row;
            cx.notify();
        }
    }

    fn finish_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(lines) = self.files.as_mut().and_then(|s| s.picking.take()) {
            self.write(Target::Lines(lines), "", window, cx);
            // A field outside the visible part can't take the focus.
            self.reveal_field();
            // Its height is known after the first frame.
            cx.on_next_frame(window, |this, _, cx| {
                this.reveal_field();
                cx.notify();
            });
        }
    }

    fn reveal_field(&self) {
        if let Some(state) = &self.files
            && let Some(row) = state.rows.iter().position(|r| *r == FileRow::Write)
        {
            state.list.scroll_to_reveal_item(row);
        }
    }

    /// What GitHub needs to know about picked lines.
    fn line_comment(&self, lines: Lines, body: String) -> Option<LineComment> {
        let file = self.files.as_ref()?.files.get(lines.file)?;
        let number = |row: usize| {
            let row = file.diff.rows.get(row)?;
            if lines.old_side { row.old } else { row.new }
        };
        let (first, last) = (lines.from.min(lines.to), lines.from.max(lines.to));
        // A pick can start or end on a line that isn't on this side.
        let line = (first..=last).rev().find_map(number)?;
        let start = (first..=last).find_map(number).filter(|s| *s < line);
        let side = if lines.old_side { "LEFT" } else { "RIGHT" };
        Some(LineComment {
            path: file.info.filename.clone(),
            line,
            side: side.into(),
            start_line: start,
            start_side: start.map(|_| side.into()),
            body,
        })
    }

    /// Extracts the code of picked lines on the new side, for "Suggest a change".
    pub(super) fn picked_suggestion(&self, lines: Lines) -> Option<String> {
        if lines.old_side {
            return None;
        }
        let file = self.files.as_ref()?.files.get(lines.file)?;
        let (first, last) = (lines.from.min(lines.to), lines.from.max(lines.to));
        let mut out = Vec::new();
        for row in first..=last {
            let Some(meta) = file.diff.rows.get(row) else { continue };
            if meta.new.is_some() && meta.kind != RowKind::Removed {
                out.push(file.diff.line(row));
            }
        }
        (!out.is_empty()).then(|| out.join("\n"))
    }

    pub(super) fn finish_line_comment(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Writing { on: on @ Target::Lines(lines), editor, .. }) = &self.writing else { return };
        let body = editor.read(cx).value(cx).trim().to_string();
        let on = *on;
        let Some(comment) = self.line_comment(*lines, body).filter(|c| !c.body.is_empty()) else { return };
        self.forget_writing(on, cx);
        self.writing = None;
        self.focus.clone().focus(window, cx);
        if now {
            let commit = self.model.sha().to_string();
            let review =
                Edit::Review { verdict: Verdict::Comment, body: String::new(), commit, comments: vec![comment] };
            self.act(review, cx);
        } else if let Some(state) = &mut self.files {
            state.drafts.push(comment);
            self.keep_review(cx);
        }
        self.arrange(cx);
    }

    /// A review being written survives closing the app.
    fn keep_review(&self, cx: &App) {
        if let Some(state) = &self.files {
            let _ = hub(cx).read(cx).store.set_setting(&review_key(&self.subject), &state.drafts);
        }
    }

    fn toggle_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = &mut self.files else { return };
        if state.review.take().is_some() {
            self.focus.clone().focus(window, cx);
        } else {
            let text =
                cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 12).placeholder("Say something about it"));
            text.update(cx, |text, cx| text.focus(window, cx));
            cx.observe(&text, |_, _, cx| cx.notify()).detach();
            state.review = Some(ReviewForm { text, verdict: Verdict::Comment });
        }
        cx.notify();
    }

    /// Whether the text field for the whole review has the focus.
    pub(super) fn is_reviewing(&self, window: &Window, cx: &App) -> bool {
        let form = self.files.as_ref().and_then(|s| s.review.as_ref());
        form.is_some_and(|f| f.text.focus_handle(cx).is_focused(window))
    }

    /// GitHub wants a reason, except for an approval.
    fn can_submit(&self, form: &ReviewForm, cx: &App) -> bool {
        let said = !form.text.read(cx).value().trim().is_empty();
        said || form.verdict == Verdict::Approve || self.files.as_ref().is_some_and(|s| !s.drafts.is_empty())
    }

    pub(super) fn submit_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.clone().focus(window, cx);
        let commit = self.model.sha().to_string();
        if !self.files.as_ref().and_then(|s| s.review.as_ref()).is_some_and(|form| self.can_submit(form, cx)) {
            return;
        }
        let Some(state) = &mut self.files else { return };
        let Some(form) = state.review.take() else { return };
        let comments = std::mem::take(&mut state.drafts);
        let body = form.text.read(cx).value().trim().to_string();
        self.act(Edit::Review { verdict: form.verdict, body, commit, comments }, cx);
        self.keep_review(cx);
        self.arrange(cx);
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

    // Drawing

    fn code(&self, file: usize, row: usize, order: u64, cx: &App) -> RichText {
        let p = cx.palette();
        let state = self.files.as_ref().expect("drawing files");
        let file = &state.files[file];
        let text = SharedString::from(shown_text(&file.diff, row));
        let kind = file.diff.rows[row].kind;
        let mut marks: Vec<(Range<usize>, HighlightStyle)> = vec![];
        if let Some(colors) = &file.colors {
            let words = match kind {
                RowKind::Added => p.diff_blob_addition_word_bg,
                _ => p.diff_blob_deletion_word_bg,
            };
            let syntax =
                colors.0.get(row).into_iter().flatten().map(|(range, color)| {
                    (range.clone(), HighlightStyle { color: Some(*color), ..Default::default() })
                });
            let changed = colors.1.get(&row).into_iter().flatten().map(|range| {
                (range.clone(), HighlightStyle { background_color: Some(color(words)), ..Default::default() })
            });
            marks = combine_highlights(syntax, changed).collect();
        }
        RichText {
            id: ("code", order).into(),
            order,
            styled: StyledText::new(text.clone()).with_highlights(marks),
            text,
            code: vec![],
            links: [].into(),
            on_link: Rc::new(|_, _, _, _| {}),
        }
    }

    /// One side of a diff line: number, sign and text.
    fn half(&self, at: usize, f: usize, row: usize, old_side: bool, both: bool, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let state = self.files.as_ref().expect("drawing files");
        let line = &state.files[f].diff.rows[row];
        let (background, gutter) = diff_colors(line.kind, p);
        let picked = state.picking.or(match &self.writing {
            Some(Writing { on: Target::Lines(lines), .. }) => Some(*lines),
            _ => None,
        });
        let picked = picked.is_some_and(|l| {
            l.file == f && l.old_side == old_side && (l.from.min(l.to)..=l.from.max(l.to)).contains(&row)
        });
        let (background, gutter) =
            if picked { (p.bg_attention_muted, p.bg_attention_muted) } else { (background, gutter) };
        let number = |n: Option<u32>| {
            div()
                .w(px(48.))
                .flex_none()
                .pr(px(10.))
                .text_right()
                .bg(color(gutter))
                .text_color(color(p.fg_muted))
                .child(n.map(|n| n.to_string()).unwrap_or_default())
        };
        let sign = match line.kind {
            RowKind::Added => "+",
            RowKind::Removed => "−",
            _ => "",
        };
        let hunk = line.kind == RowKind::Hunk;
        let group = SharedString::from(format!("line-{f}-{row}-{old_side}"));
        let add = (!hunk && line.kind != RowKind::NoNewline).then(|| {
            div()
                .id(("add", (f as u64) << 32 | (row as u64) << 1 | u64::from(old_side)))
                .role(Role::Button)
                .aria_label("Comment on this line")
                .absolute()
                .left(px(-11.))
                .top_0()
                .size(px(20.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .bg(color(p.bg_accent_emphasis))
                .cursor_pointer()
                .invisible()
                .group_hover(group.clone(), |s| s.visible())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pick_lines(f, row, old_side, cx);
                    }),
                )
                .child(octicon(Octicon::Plus, p.fg_on_emphasis).size(px(14.)))
        });
        // Next to each other, a selection stays on the side where it started.
        let order = (at as u64) << PART | if old_side && !both { 0 } else { NEW_SIDE };
        div()
            .group(group)
            .flex()
            .min_w_0()
            .bg(color(background))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.extend_pick(f, row, cx);
                }
            }))
            .when(both, |d| d.child(number(line.old)).child(number(line.new)))
            .when(!both, |d| d.child(number(if old_side { line.old } else { line.new })))
            .child(
                div()
                    .relative()
                    .w(px(20.))
                    .flex_none()
                    .pl(px(8.))
                    .text_color(color(p.fg_muted))
                    .children(add)
                    .child(sign),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pr(px(8.))
                    .when(hunk, |d| d.text_color(color(p.diff_blob_hunk_line_fg)))
                    .child(self.code(f, row, order, cx)),
            )
    }

    fn file_head(&self, f: usize, stuck: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = cx.palette();
        let state = self.files.as_ref().expect("drawing files");
        let info = &state.files[f].info;
        let viewed = self.model.viewed.contains(&info.filename);
        let folded = state.is_folded(&info.filename, &self.model.viewed);
        let name = match &info.previous_filename {
            Some(old) if info.status == "renamed" => format!("{old} → {}", info.filename),
            _ => info.filename.clone(),
        };
        let copy = info.filename.clone();
        let clone_open = hub(cx).read(cx).clone_of(&self.subject.repo).map(|c| {
            let full = c.path.join(&info.filename);
            let first_line = state.files[f]
                .diff
                .rows
                .iter()
                .find(|r| matches!(r.kind, RowKind::Added | RowKind::Removed))
                .and_then(|r| r.new.or(r.old))
                .map(|n| n as usize);
            (full, first_line)
        });
        // The branch the changes are on, which can be in a fork.
        let edit =
            self.model.pull.as_ref().filter(|pull| pull.is_open() && info.status != "removed").and_then(|pull| {
                let repo = pull.head.repo.as_ref()?.full_name.clone();
                let (rev, path) = (pull.head.name.clone(), info.filename.clone());
                (!repo.is_empty() && !rev.is_empty()).then_some(Route::EditFile { repo, rev, path })
            });
        let account = self.subject.account;
        let mark = div()
            .size(px(13.))
            .rounded(px(3.))
            .border_1()
            .border_color(color(if viewed { p.bg_accent_emphasis } else { p.border_emphasis }))
            .when(viewed, |d| {
                d.bg(color(p.bg_accent_emphasis)).child(octicon(Octicon::Check, p.fg_on_emphasis).size(px(11.)))
            });
        let status = match info.status.as_str() {
            "added" => Some("New"),
            "removed" => Some("Deleted"),
            "renamed" => Some("Renamed"),
            _ => None,
        };
        hstack(8.)
            .id(("file", f as u64 | u64::from(stuck) << 32))
            .w_full()
            .h(px(44.))
            .px(px(8.))
            .bg(color(p.bg_muted))
            .border_1()
            .border_color(color(p.border_default))
            .map(|d| if folded { d.rounded(px(6.)) } else { d.rounded_t(px(6.)) })
            .child(
                icon_button("fold", if folded { Octicon::ChevronRight } else { Octicon::ChevronDown }, "Fold", p)
                    .on_click(cx.listener(move |this, _, _, cx| this.fold_file(f, cx))),
            )
            .child(div().min_w_0().truncate().font_family(cx.look().code_font.clone()).text_size(px(12.)).child(name))
            .child(
                icon_button("copy", Octicon::Copy, "Copy path", p)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))),
            )
            .children(clone_open.map(|(full, line)| {
                icon_button("open-in-editor", Octicon::Code, "Open in editor", p).on_click(move |_, _, cx| {
                    let editor = hub(cx).read(cx).settings.git.editor.clone();
                    let _ = open_in_editor(&editor, &full, line);
                })
            }))
            .children(edit.map(|route| {
                let name = "Edit this file on the branch of this pull request";
                icon_button("edit-file", Octicon::Pencil, name, p).on_click(move |e, _, cx| {
                    let (route, background) = (route.clone(), e.modifiers().platform);
                    hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
                })
            }))
            .children(status.map(|s| tag(s, p.fg_muted, p.border_default)))
            .child(div().flex_1())
            .child(line_counts(info.additions, info.deletions, p))
            .child(
                hstack(6.)
                    .id("viewed")
                    .role(Role::CheckBox)
                    .aria_label("Viewed")
                    .aria_selected(viewed)
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_viewed(f, cx)))
                    .child(mark)
                    .child("Viewed"),
            )
    }

    /// The text strictly between two places in the reading order, for copying.
    fn files_text(&self, from: u64, to: u64, cx: &App) -> Vec<SharedString> {
        let Some(state) = &self.files else { return vec![] };
        let (new_side, place) = (from & NEW_SIDE, |order: u64| ((order & !NEW_SIDE) >> PART) as usize);
        let mut texts = vec![];
        for index in place(from)..=place(to) {
            let line = |f: usize, row: usize| {
                let order = (index as u64) << PART | new_side;
                (from < order && order < to).then(|| shown_text(&state.files[f].diff, row).into())
            };
            match state.rows.get(index) {
                Some(FileRow::Line(f, row)) => texts.extend(line(*f, *row)),
                Some(FileRow::Pair(f, n)) => {
                    let (left, right) = state.files[*f].pairs[*n];
                    let row = if new_side == 0 { left } else { right };
                    texts.extend(row.and_then(|row| line(*f, row as usize)));
                }
                Some(FileRow::Thread(Row::Block(at, block))) => {
                    texts.extend(self.block_text(index, *at, *block, from, to, cx));
                }
                _ => {}
            }
        }
        texts
    }

    fn file_row(&mut self, index: usize, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = &self.files else { return div().into_any_element() };
        let Some(row) = state.rows.get(index).copied() else { return div().into_any_element() };
        if let FileRow::Line(f, _) | FileRow::Pair(f, _) = row {
            self.want_colors(f, cx);
        }
        let p = cx.palette();
        let look = cx.look().clone();
        let sides = |d: Div| d.border_l_1().border_r_1().border_color(color(p.border_default));
        let code = |d: Div| {
            sides(d.w_full())
                .font_family(look.code_font.clone())
                .text_size(look.code_size)
                .line_height(look.code_size * 1.667)
        };
        let content = match row {
            FileRow::Top => return div().w_full().h(self.room()).into_any_element(),
            FileRow::Head(f) => div().pt(px(16.)).child(self.file_head(f, false, cx)).into_any_element(),
            FileRow::Line(f, row) => {
                let old_side = self.files.as_ref().is_some_and(|s| s.files[f].diff.rows[row].kind == RowKind::Removed);
                code(div()).child(self.half(index, f, row, old_side, true, cx).w_full()).into_any_element()
            }
            FileRow::Pair(f, n) => {
                let (left, right) = self.files.as_ref().map_or((None, None), |s| s.files[f].pairs[n]);
                let whole = left == right;
                let empty = || div().bg(color(p.diff_blob_empty_line_bg));
                let mut side = |row: Option<u32>, old_side: bool| match row {
                    Some(row) => self.half(index, f, row as usize, old_side, false, cx),
                    None => empty(),
                };
                let hunk = self
                    .files
                    .as_ref()
                    .zip(left)
                    .is_some_and(|(s, l)| s.files[f].diff.rows[l as usize].kind == RowKind::Hunk);
                if whole && hunk {
                    code(div()).child(side(left, true).w_full()).into_any_element()
                } else {
                    let (left, right) = (side(left, true), side(right, false));
                    code(div())
                        .flex()
                        .child(left.flex_1().flex_basis(px(0.)))
                        .child(right.flex_1().flex_basis(px(0.)).border_l_1().border_color(color(p.border_muted)))
                        .into_any_element()
                }
            }
            FileRow::Message(f) => {
                let info = self.files.as_ref().map(|s| &s.files[f].info);
                let text = match info {
                    Some(i) if i.status == "renamed" && i.changes == 0 => "Renamed without changes.",
                    Some(i) if i.changes == 0 => "This file has no text changes to show.",
                    _ => "This diff is too large for GitHub to send. Open the pull request in the browser to see it.",
                };
                sides(div().w_full())
                    .p(px(24.))
                    .text_center()
                    .text_color(color(p.fg_muted))
                    .child(text)
                    .into_any_element()
            }
            FileRow::Thread(row) => {
                let content = match row {
                    Row::ThreadHead(t) => self.thread_head(t, cx),
                    Row::Head(at) => self.head(at, cx),
                    Row::Block(at, block) => self.block(index, at, block, width, window, cx),
                    Row::Editor(at) => self.editor(at, width, cx),
                    Row::Foot(at) => self.foot(at, width, cx),
                    Row::ThreadFoot(t) => self.thread_foot(t, cx),
                    _ => div().into_any_element(),
                };
                let last = matches!(row, Row::ThreadFoot(_));
                sides(div().w_full())
                    .bg(color(p.bg_inset))
                    .when(last, |d| d.pb(px(12.)))
                    .child(content)
                    .into_any_element()
            }
            FileRow::Draft(d) => self.draft(d, cx),
            FileRow::Write => self.line_editor(cx),
            FileRow::End(f) => {
                let folded =
                    self.files.as_ref().is_some_and(|s| s.is_folded(&s.files[f].info.filename, &self.model.viewed));
                let line = sides(div().w_full().h(px(6.))).border_b_1().rounded_b(px(6.));
                if folded { div().into_any_element() } else { line.into_any_element() }
            }
        };
        div()
            .id(("file-row", index))
            .w_full()
            .px(gutter(window))
            .flex()
            .flex_col()
            .text_size(look.text_size)
            .line_height(look.text_size * 1.5)
            .child(content)
            .into_any_element()
    }

    /// The box around something hanging under a line.
    fn hanging(&self, cx: &App) -> Div {
        let p = cx.palette();
        div()
            .w_full()
            .px(px(16.))
            .py(px(12.))
            .bg(color(p.bg_inset))
            .border_l_1()
            .border_r_1()
            .border_color(color(p.border_default))
    }

    fn draft(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(draft) = self.files.as_ref().and_then(|s| s.drafts.get(index)) else {
            return div().into_any_element();
        };
        let remove = Button::new(("remove-draft", index)).ghost().small().label("Remove").on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(state) = &mut this.files {
                    state.drafts.remove(index);
                }
                this.keep_review(cx);
                this.arrange(cx);
            },
        ));
        let head = hstack(8.).child(tag("Pending", p.fg_attention, p.border_attention_muted)).child(div().flex_1());
        let card = vstack(4.)
            .max_w(px(760.))
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_attention_muted))
            .bg(color(p.bg_default))
            .child(head.child(remove))
            .child(div().child(draft.body.clone()));
        self.hanging(cx).child(card).into_any_element()
    }

    fn line_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(writing) = &self.writing else { return div().into_any_element() };
        let empty = writing.editor.read(cx).value(cx).trim().is_empty();
        let started = self.files.as_ref().is_some_and(|s| !s.drafts.is_empty());
        let buttons = hstack(8.)
            .justify_end()
            .child(
                Button::new("cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| this.finish_writing(false, window, cx))),
            )
            .child(
                Button::new("comment-now")
                    .label("Comment now")
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.finish_line_comment(true, window, cx))),
            )
            .child(
                Button::new("add-to-review")
                    .primary()
                    .label(if started { "Add to review" } else { "Start a review" })
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.finish_line_comment(false, window, cx))),
            );
        let card = vstack(8.)
            .max_w(px(760.))
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .child(writing.editor.clone())
            .child(buttons);
        self.hanging(cx).child(card).into_any_element()
    }

    fn review_form(&self, form: &ReviewForm, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let own = self.model.author().is_some_and(|a| a.id == self.subject.account);
        let drafts = self.files.as_ref().map_or(0, |s| s.drafts.len());
        let choice = |verdict: Verdict, name: &'static str, text: &'static str| {
            // GitHub refuses reviews of your own work.
            let off = own && verdict != Verdict::Comment;
            let chosen = form.verdict == verdict;
            let ring = div()
                .mt(px(3.))
                .size(px(14.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(color(if chosen { p.bg_accent_emphasis } else { p.border_emphasis }))
                .when(chosen, |d| d.border_4());
            div()
                .id(name)
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_selected(chosen)
                .flex()
                .gap(px(8.))
                .when(off, |d| d.opacity(0.5))
                .when(!off, |d| {
                    d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = this.files.as_mut().and_then(|s| s.review.as_mut()) {
                            form.verdict = verdict;
                            cx.notify();
                        }
                    }))
                })
                .child(ring)
                .child(
                    vstack(0.)
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                        .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text)),
                )
        };
        let title = match drafts {
            0 => "Finish your review".to_string(),
            1 => "Finish your review with 1 comment".into(),
            n => format!("Finish your review with {n} comments"),
        };
        vstack(12.)
            .id("review")
            .occlude()
            .absolute()
            .top(self.covered() + BAR)
            .right(px(24.))
            .w(px(480.))
            .p(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(Textarea::new(&form.text))
            .child(choice(Verdict::Comment, "Comment", "General feedback without approving."))
            .child(choice(Verdict::Approve, "Approve", "Feedback, and it can be merged."))
            .child(choice(Verdict::RequestChanges, "Request changes", "Feedback that has to be addressed first."))
            .child(
                hstack(8.)
                    .justify_end()
                    .child(
                        Button::new("cancel-review")
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_review(window, cx))),
                    )
                    .child(
                        Button::new("submit-review")
                            .primary()
                            .label("Submit review")
                            .disabled(!self.can_submit(form, cx))
                            .on_click(cx.listener(|this, _, window, cx| this.submit_review(window, cx))),
                    ),
            )
    }

    fn file_tree(
        &self,
        tree: Rc<Vec<Branch>>,
        current: Option<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = cx.palette();
        let count = tree.len();
        let rows = cx.processor(move |this, range: Range<usize>, _, cx: &mut Context<Self>| {
            let p = cx.palette();
            range
                .map(|i| {
                    let row = |depth: usize| {
                        hstack(8.)
                            .w_full()
                            .h(row_height(32., 26., cx))
                            .pl(px(8. + 12. * depth as f32))
                            .pr(px(8.))
                            .rounded(px(6.))
                    };
                    match &tree[i] {
                        Branch::Folder { name, depth } => row(*depth)
                            .text_color(color(p.fg_muted))
                            .child(octicon(Octicon::FileDirectoryFill, p.fg_muted))
                            .child(div().min_w_0().truncate().child(name.clone()))
                            .into_any_element(),
                        Branch::Leaf { file, name, depth } => {
                            let file = *file;
                            let info = this.files.as_ref().and_then(|s| s.files.get(file)).map(|f| &f.info);
                            let status = info.map_or("", |i| i.status.as_str());
                            let viewed = info.is_some_and(|i| this.model.viewed.contains(&i.filename));
                            let (icon, tint) = match status {
                                "added" => (Octicon::FileAdded, p.fg_success),
                                "removed" => (Octicon::FileRemoved, p.fg_danger),
                                "renamed" => (Octicon::FileMoved, p.fg_muted),
                                _ => (Octicon::FileDiff, p.fg_attention),
                            };
                            row(*depth)
                                .id(("leaf", i))
                                .role(Role::Button)
                                .aria_label(name.clone())
                                .cursor_pointer()
                                .when(viewed, |d| d.text_color(color(p.fg_muted)))
                                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                                .when(current == Some(file), |d| d.bg(color(p.control_transparent_bg_selected)))
                                .on_click(cx.listener(move |this, _, _, cx| this.go_to_file(file, cx)))
                                .child(octicon(icon, tint))
                                .child(div().min_w_0().truncate().child(name.clone()))
                                .into_any_element()
                        }
                    }
                })
                .collect::<Vec<_>>()
        });
        div()
            .absolute()
            .top(self.covered() + BAR)
            .bottom_0()
            .left_0()
            .w(px(TREE))
            .bg(color(p.bg_default))
            .py(px(8.))
            .pl(gutter(window) - px(8.))
            .pr(px(8.))
            .border_r_1()
            .border_color(color(p.border_default))
            .child(uniform_list("file-tree", count, rows).size_full())
    }

    fn files_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let state = self.files.as_ref().expect("drawing files");
        let total = state.files.len();
        let viewed = state.files.iter().filter(|f| self.model.viewed.contains(&f.info.filename)).count();
        let drafts = state.drafts.len();
        let mode = |id: &'static str, split: bool, name: &'static str| {
            let on = state.split == split;
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(name)
                .aria_selected(on)
                .px(px(12.))
                .h(px(28.))
                .flex()
                .items_center()
                .rounded(px(5.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| d.bg(color(p.bg_default)).font_weight(FontWeight::SEMIBOLD))
                .when(!on, |d| d.text_color(color(p.fg_muted)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(state) = &mut this.files {
                        state.split = split;
                        let _ = hub(cx).read(cx).store.set_setting("split_diff", &split);
                    }
                    this.arrange_files(cx);
                }))
                .child(name)
        };
        hstack(12.)
            .absolute()
            .top(self.covered())
            .left_0()
            .right_0()
            .h(BAR)
            .bg(color(p.bg_default))
            .pl(gutter(window) - px(6.))
            .pr(gutter(window))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(icon_button("tree", Octicon::SidebarCollapse, "Show or hide the file list", p).on_click(
                cx.listener(|this, _, _, cx| {
                    if let Some(state) = &mut this.files {
                        state.show_tree = !state.show_tree;
                        state.list.remeasure();
                    }
                    cx.notify();
                }),
            ))
            .child(div().text_color(color(p.fg_muted)).child(format!("{viewed} of {total} viewed")))
            .child(div().flex_1())
            .child(
                hstack(2.)
                    .p(px(2.))
                    .rounded(px(6.))
                    .bg(color(p.bg_neutral_muted))
                    .child(mode("unified", false, "Unified"))
                    .child(mode("split", true, "Split")),
            )
            .child(
                hstack(6.).children((drafts > 0).then(|| counter(drafts, p))).child(
                    Button::new("review-changes")
                        .primary()
                        .label("Review changes")
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_review(window, cx))),
                ),
            )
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

#[cfg(test)]
mod tests {
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    use super::*;

    fn file(name: &str) -> File {
        let info = PullFile { filename: name.into(), ..Default::default() };
        File { info, diff: Arc::new(FileDiff::parse("".into())), pairs: vec![], colors: None, asked: false }
    }

    #[test]
    fn folders_with_one_folder_share_a_line() {
        let files = ["a/b/c/x.rs", "a/b/c/y.rs", "z.md", "a/d.rs"].map(file);
        let lines: Vec<_> = tree(&files)
            .iter()
            .map(|b| match b {
                Branch::Folder { name, depth } => format!("{depth} {name}/"),
                Branch::Leaf { name, depth, file } => format!("{depth} {name} {file}"),
            })
            .collect();
        assert_eq!(lines, ["0 a/", "1 b/c/", "2 x.rs 0", "2 y.rs 1", "1 d.rs 3", "0 z.md 2"]);
    }

    #[test]
    fn changed_words_follow_wider_tabs() {
        assert_eq!(after_tabs("\tab", 0), 0);
        assert_eq!(after_tabs("\tab", 1), 4);
        assert_eq!(after_tabs("\ta\tb", 3), 9);
    }

    #[test]
    fn colors_and_words_match_the_shown_text() {
        let patch = "@@ -1,2 +1,2 @@\n-\tlet a = 1;\n+\tlet a = 2;\n \treturn;";
        let diff = FileDiff::parse(patch.into());
        let (colors, words) = work_out_colors(&diff, "x.rs", ui::theme::palette("light").unwrap());
        assert_eq!(colors.len(), diff.rows.len());
        let text = shown_text(&diff, 2);
        assert_eq!(words[&2].iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(), ["2"]);
        assert!(colors[2].iter().all(|(r, _)| text.get(r.clone()).is_some()));
        assert!(!colors[2].is_empty());
    }
}
