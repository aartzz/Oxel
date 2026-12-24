//! Changes tab: staged/unstaged/conflicted file lists, syntax-highlighted diff with line/hunk picking, and commit box.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use git::{CommitOptions, FileStatus, Kind};
use gpui_kit::{prelude::*, *};
use render::diff::{FileDiff, RowKind, emphasis};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, Octicon, Palette, RichText, Scrollbar, Spinner,
    Switch, TextBetween, Textarea, TextareaState, WindowExt, color, keep_selection, octicon,
};

use super::{BusyOp, LocalPage, util::open_in_editor};
use crate::{
    bits::{counter, diff_colors, hstack, icon_button, shown_text, tag, vstack},
    hub,
};

const MAX_COLORED: usize = 20_000;
type Colors = Vec<Vec<(Range<usize>, Hsla)>>;
type Words = HashMap<usize, Vec<Range<usize>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub old_path: Option<String>,
    pub kind: Kind,
    pub staged: bool,
    pub conflicted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupedFiles {
    pub conflicts: Vec<FileEntry>,
    pub staged: Vec<FileEntry>,
    pub unstaged: Vec<FileEntry>,
}

/// Groups `git status` files into Conflicts (on top), Staged, and Changes (unstaged).
pub fn group_files(files: &[FileStatus]) -> GroupedFiles {
    let mut out = GroupedFiles::default();
    for f in files {
        if f.conflicted {
            out.conflicts.push(FileEntry {
                path: f.path.clone(),
                old_path: f.old_path.clone(),
                kind: Kind::Modified,
                staged: false,
                conflicted: true,
            });
            continue;
        }
        if let Some(kind) = f.staged {
            out.staged.push(FileEntry {
                path: f.path.clone(),
                old_path: f.old_path.clone(),
                kind,
                staged: true,
                conflicted: false,
            });
        }
        if let Some(kind) = f.unstaged {
            out.unstaged.push(FileEntry {
                path: f.path.clone(),
                old_path: f.old_path.clone(),
                kind,
                staged: false,
                conflicted: false,
            });
        }
    }
    out
}

pub fn status_letter(kind: Kind, conflicted: bool) -> &'static str {
    if conflicted {
        return "U";
    }
    match kind {
        Kind::Added => "A",
        Kind::Modified => "M",
        Kind::Deleted => "D",
        Kind::Renamed => "R",
        Kind::TypeChanged => "T",
        Kind::Untracked => "?",
    }
}

fn status_color(kind: Kind, conflicted: bool, p: &Palette) -> u32 {
    if conflicted {
        return p.fg_danger;
    }
    match kind {
        Kind::Added | Kind::Untracked => p.fg_success,
        Kind::Deleted => p.fg_danger,
        Kind::Modified | Kind::Renamed | Kind::TypeChanged => p.fg_attention,
    }
}

/// Returns `(first_line_char_count, is_long)` for commit subject guidance.
pub fn subject_hint(message: &str) -> (usize, bool) {
    let len = message.lines().next().unwrap_or("").chars().count();
    (len, len > 50)
}

fn lines(n: usize) -> String {
    if n == 1 { "1 line".into() } else { format!("{n} lines") }
}

/// Tracks picked diff rows (indices into `FileDiff::rows`) for partial stage/unstage/discard.
#[derive(Debug, Default, Clone)]
pub struct LinePicker {
    pub selected: HashSet<usize>,
    pub anchor: Option<usize>,
    pub dragging: bool,
    pub drag_add: bool,
}

impl LinePicker {
    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.dragging = false;
    }

    pub fn is_pickable(diff: &FileDiff, row: usize) -> bool {
        diff.rows.get(row).is_some_and(|r| matches!(r.kind, RowKind::Added | RowKind::Removed))
    }

    /// Range of rows belonging to the hunk starting at `hunk_row` (exclusive of the header).
    pub fn hunk_body(diff: &FileDiff, hunk_row: usize) -> Range<usize> {
        let start = (hunk_row + 1).min(diff.rows.len());
        let mut end = start;
        while end < diff.rows.len() && diff.rows[end].kind != RowKind::Hunk {
            end += 1;
        }
        start..end
    }

    /// Toggles a single row, or extends from `anchor` when `shift` is held, or toggles a whole hunk.
    pub fn click(&mut self, row: usize, shift: bool, diff: &FileDiff) {
        let Some(meta) = diff.rows.get(row) else { return };
        if meta.kind == RowKind::Hunk {
            let body = Self::hunk_body(diff, row);
            let pickable: Vec<usize> = body.filter(|&r| Self::is_pickable(diff, r)).collect();
            let all_selected = !pickable.is_empty() && pickable.iter().all(|r| self.selected.contains(r));
            for r in pickable {
                if all_selected {
                    self.selected.remove(&r);
                } else {
                    self.selected.insert(r);
                }
            }
            self.anchor = None;
            return;
        }
        if !Self::is_pickable(diff, row) {
            return;
        }
        if shift && let Some(anchor) = self.anchor {
            let (lo, hi) = (anchor.min(row), anchor.max(row));
            for r in lo..=hi {
                if Self::is_pickable(diff, r) {
                    self.selected.insert(r);
                }
            }
        } else {
            if !self.selected.remove(&row) {
                self.selected.insert(row);
            }
            self.anchor = Some(row);
        }
    }

    pub fn drag_start(&mut self, row: usize, shift: bool, diff: &FileDiff) {
        if shift {
            self.click(row, true, diff);
            return;
        }
        if !Self::is_pickable(diff, row) {
            self.click(row, false, diff);
            return;
        }
        let add = !self.selected.contains(&row);
        if add {
            self.selected.insert(row);
        } else {
            self.selected.remove(&row);
        }
        self.anchor = Some(row);
        self.dragging = true;
        self.drag_add = add;
    }

    pub fn drag_to(&mut self, row: usize, diff: &FileDiff) {
        if !self.dragging {
            return;
        }
        let Some(anchor) = self.anchor else { return };
        let (lo, hi) = (anchor.min(row), anchor.max(row));
        for r in lo..=hi {
            if Self::is_pickable(diff, r) {
                if self.drag_add {
                    self.selected.insert(r);
                } else {
                    self.selected.remove(&r);
                }
            }
        }
    }

    pub fn drag_end(&mut self) {
        self.dragging = false;
    }

    /// Maps selected `FileDiff` row indices to 0-based line indices into the raw patch text.
    pub fn raw_rows(&self, diff: &FileDiff) -> Vec<usize> {
        let mut out: Vec<usize> = self.selected.iter().filter_map(|&row| raw_line_index(diff, row)).collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Computes the 0-based line index in `diff.text` for `FileDiff` row `row`.
pub fn raw_line_index(diff: &FileDiff, row: usize) -> Option<usize> {
    let meta = diff.rows.get(row)?;
    let start = (meta.text.start as usize).min(diff.text.len());
    Some(diff.text.as_bytes()[..start].iter().filter(|&&b| b == b'\n').count())
}

fn after_tabs(line: &str, at: usize) -> usize {
    at + 3 * line.as_bytes()[..at.min(line.len())].iter().filter(|b| **b == b'\t').count()
}

fn work_out_colors(diff: &FileDiff, path: &str, palette: &Palette) -> (Colors, Words) {
    let lines: Vec<String> = (0..diff.rows.len()).map(|i| shown_text(diff, i)).collect();
    let mut colors: Colors = vec![vec![]; lines.len()];
    if let Some(language) = ui::language(path).filter(|_| lines.len() <= MAX_COLORED) {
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

pub(crate) struct ChangesState {
    pub selected: Option<(String, bool, bool)>, // (path, staged, conflicted)
    pub diff_patch: String,
    pub diff: Option<Arc<FileDiff>>,
    pub diff_colors: Option<Arc<(Colors, Words)>>,
    pub diff_theme: &'static str,
    pub diff_loading: bool,
    pub diff_list: ListState,
    pub picker: LinePicker,
    pub commit_msg: Entity<TextareaState>,
    pub amend: bool,
    diff_seq: u64,
}

impl ChangesState {
    pub fn new(window: &mut Window, cx: &mut Context<LocalPage>) -> Self {
        let commit_msg = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).placeholder("Commit message"));
        cx.observe(&commit_msg, |_, _, cx| cx.notify()).detach();
        Self {
            selected: None,
            diff_patch: String::new(),
            diff: None,
            diff_colors: None,
            diff_theme: "",
            diff_loading: false,
            diff_list: ListState::new(0, ListAlignment::Top, px(600.)),
            picker: LinePicker::default(),
            commit_msg,
            amend: false,
            diff_seq: 0,
        }
    }
}

impl LocalPage {
    pub(crate) fn grouped_files(&self) -> GroupedFiles {
        self.status.as_ref().map_or_default(|s| group_files(&s.files))
    }

    fn flat_entries(&self) -> Vec<FileEntry> {
        let g = self.grouped_files();
        g.conflicts.into_iter().chain(g.staged).chain(g.unstaged).collect()
    }

    pub(crate) fn sync_changes_selection(&mut self, cx: &mut Context<Self>) {
        let flat = self.flat_entries();
        let valid = self
            .changes
            .selected
            .as_ref()
            .is_some_and(|(p, s, c)| flat.iter().any(|e| e.path == *p && e.staged == *s && e.conflicted == *c));
        if !valid {
            self.changes.selected = flat.first().map(|e| (e.path.clone(), e.staged, e.conflicted));
            self.changes.picker.clear();
        }
        self.reload_selected_diff(cx);
    }

    pub(crate) fn select_change(&mut self, path: String, staged: bool, conflicted: bool, cx: &mut Context<Self>) {
        let key = (path, staged, conflicted);
        if self.changes.selected.as_ref() != Some(&key) {
            self.changes.selected = Some(key);
            self.changes.picker.clear();
            self.reload_selected_diff(cx);
        }
        cx.notify();
    }

    pub(crate) fn reload_selected_diff(&mut self, cx: &mut Context<Self>) {
        let Some((path, staged, conflicted)) = self.changes.selected.clone() else {
            self.changes.diff = None;
            self.changes.diff_patch.clear();
            self.changes.diff_colors = None;
            self.changes.diff_list.reset(0);
            return;
        };
        if conflicted {
            self.changes.diff = None;
            self.changes.diff_patch.clear();
            self.changes.diff_colors = None;
            self.changes.diff_list.reset(0);
            return;
        }
        let Some(repo) = self.repo.clone() else { return };
        let entry = self.flat_entries().into_iter().find(|e| e.path == path && e.staged == staged);
        let old = entry.and_then(|e| e.old_path);
        self.changes.diff_seq += 1;
        let seq = self.changes.diff_seq;
        self.changes.diff_loading = true;
        let palette = cx.palette();

        let work = cx.background_spawn(async move {
            let patch = repo.diff_file(&path, old.as_deref(), staged)?;
            let diff = Arc::new(FileDiff::parse(patch.clone().into()));
            let colors = Arc::new(work_out_colors(&diff, &path, palette));
            Ok::<_, git::GitError>((patch, diff, colors, palette.id))
        });
        cx.spawn(async move |this, cx| {
            let res = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.changes.diff_seq != seq {
                    return;
                }
                this.changes.diff_loading = false;
                match res {
                    // Another file changed. Keep the place and the picked lines.
                    Ok((patch, _, _, theme_id))
                        if this.changes.diff.is_some()
                            && this.changes.diff_patch == patch
                            && this.changes.diff_theme == theme_id => {}
                    Ok((patch, diff, colors, theme_id)) => {
                        let rows = diff.rows.len();
                        this.changes.diff_patch = patch;
                        this.changes.diff = Some(diff);
                        this.changes.diff_colors = Some(colors);
                        this.changes.diff_theme = theme_id;
                        this.changes.diff_list.reset(rows);
                        this.changes.picker.clear();
                    }
                    Err(err) => {
                        this.changes.diff = None;
                        this.changes.diff_patch.clear();
                        this.changes.diff_list.reset(0);
                        this.set_git_error(err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn step_change(&mut self, by: isize, cx: &mut Context<Self>) {
        let flat = self.flat_entries();
        if flat.is_empty() {
            return;
        }
        let cur = self
            .changes
            .selected
            .as_ref()
            .and_then(|(p, s, c)| flat.iter().position(|e| e.path == *p && e.staged == *s && e.conflicted == *c));
        let next = match cur {
            Some(i) => i.saturating_add_signed(by).min(flat.len() - 1),
            None => 0,
        };
        let e = &flat[next];
        self.select_change(e.path.clone(), e.staged, e.conflicted, cx);
    }

    pub(crate) fn toggle_selected_stage(&mut self, cx: &mut Context<Self>) {
        let Some((path, staged, conflicted)) = self.changes.selected.clone() else { return };
        if conflicted {
            return;
        }
        self.toggle_file_stage(path, staged, cx);
    }

    pub(crate) fn toggle_file_stage(&mut self, path: String, staged: bool, cx: &mut Context<Self>) {
        // A rename is two changes to git: one file gone, one added.
        let entries = self.flat_entries();
        let old = entries.into_iter().find(|e| e.path == path && e.staged == staged).and_then(|e| e.old_path);
        self.run_mutation(
            BusyOp::Stage,
            false,
            move |repo| {
                let paths: Vec<&str> = old.iter().chain([&path]).map(String::as_str).collect();
                if staged { repo.unstage(&paths) } else { repo.stage(&paths) }
            },
            cx,
        );
    }

    pub(crate) fn open_selected_change_in_editor(&mut self, cx: &mut Context<Self>) {
        let Some((path, _, _)) = self.changes.selected.clone() else { return };
        let full = self.path.join(&path);
        let editor = hub(cx).read(cx).settings.git.editor.clone();
        if let Err(msg) = open_in_editor(&editor, &full, None) {
            self.set_plain_error(msg, cx);
        }
    }

    pub(crate) fn confirm_discard_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, staged, conflicted)) = self.changes.selected.clone() else { return };
        if staged || conflicted {
            return;
        }
        self.confirm_discard_file(path, window, cx);
    }

    pub(crate) fn confirm_discard_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let label = path.clone();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let path = path.clone();
            dialog
                .title(format!("Discard changes in {label}?"))
                .description(
                    "All unstaged edits in this file (or the file itself if untracked) will be discarded. \
                     Oxel saves a working-tree snapshot before discarding so it can be recovered.",
                )
                .show_cancel(true)
                .ok_text("Discard")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let path = path.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.run_mutation(BusyOp::Discard, false, move |repo| repo.discard(&[path.as_str()]), cx);
                    });
                    true
                })
        });
    }

    fn apply_picked_lines(&mut self, reverse: bool, cx: &mut Context<Self>) {
        let Some((path, _, _)) = self.changes.selected.clone() else { return };
        let Some(diff) = self.changes.diff.clone() else { return };
        let rows = self.changes.picker.raw_rows(&diff);
        if rows.is_empty() {
            return;
        }
        let patch = self.changes.diff_patch.clone();
        self.changes.picker.clear();
        self.run_mutation(BusyOp::Stage, false, move |repo| repo.stage_lines(&path, &patch, &rows, reverse), cx);
    }

    fn apply_hunk(&mut self, hunk_row: usize, reverse: bool, cx: &mut Context<Self>) {
        let Some((path, _, _)) = self.changes.selected.clone() else { return };
        let Some(diff) = self.changes.diff.clone() else { return };
        let Some(raw_row) = raw_line_index(&diff, hunk_row) else { return };
        let patch = self.changes.diff_patch.clone();
        self.changes.picker.clear();
        self.run_mutation(BusyOp::Stage, false, move |repo| repo.stage_lines(&path, &patch, &[raw_row], reverse), cx);
    }

    fn confirm_discard_lines(
        &mut self,
        raw_rows: Vec<usize>,
        count_label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if raw_rows.is_empty() {
            return;
        }
        let Some((path, _, _)) = self.changes.selected.clone() else { return };
        let patch = self.changes.diff_patch.clone();
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let path = path.clone();
            let patch = patch.clone();
            let raw_rows = raw_rows.clone();
            dialog
                .title(format!("Discard {count_label}?"))
                .description(
                    "The selected lines will be reverted in your working tree. \
                     Oxel saves a working-tree snapshot before discarding so it can be recovered.",
                )
                .show_cancel(true)
                .ok_text("Discard")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let path = path.clone();
                    let patch = patch.clone();
                    let raw_rows = raw_rows.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.changes.picker.clear();
                        this.run_mutation(
                            BusyOp::Discard,
                            false,
                            move |repo| repo.discard_lines(&path, &patch, &raw_rows),
                            cx,
                        );
                    });
                    true
                })
        });
    }

    pub(crate) fn focus_commit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.changes.commit_msg.update(cx, |input, cx| input.focus(window, cx));
    }

    fn toggle_amend(&mut self, amend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.changes.amend = amend;
        if amend
            && self.changes.commit_msg.read(cx).value().trim().is_empty()
            && let Some(repo) = self.repo.clone()
        {
            let work = cx.background_spawn(async move { repo.last_message() });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Some(msg)) = work.await {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.changes.amend && this.changes.commit_msg.read(cx).value().trim().is_empty() {
                            this.changes
                                .commit_msg
                                .update(cx, |t, cx| t.set_value(msg.trim_end().to_owned(), window, cx));
                        }
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    pub(crate) fn do_commit(&mut self, also_push: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let message = self.changes.commit_msg.read(cx).value().trim().to_string();
        if message.is_empty() {
            self.set_plain_error("Write a commit message first.".into(), cx);
            return;
        }
        let grouped = self.grouped_files();
        if grouped.staged.is_empty() && !self.changes.amend {
            self.set_plain_error("Stage at least one file before committing.".into(), cx);
            return;
        }
        let Some(repo) = self.repo.clone() else { return };
        let amend = self.changes.amend;
        let prev_undo = self.last_seen_undo.clone();

        self.busy = Some(BusyOp::Commit);
        self.error = None;
        cx.notify();

        let work = cx.background_spawn(async move {
            let opts = CommitOptions { message, amend, sign: None, all: false };
            repo.commit(&opts)?;
            Ok::<_, git::GitError>(repo.undo_log().ok().and_then(|v| v.into_iter().last()))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(new_undo) => {
                        this.changes.commit_msg.update(cx, |t, cx| t.set_value("", window, cx));
                        this.changes.amend = false;
                        if new_undo.is_some() && new_undo != prev_undo {
                            this.undo_banner = new_undo.clone();
                        }
                        this.last_seen_undo = new_undo;
                        this.refresh(cx);
                        // On its own, so that a refused push doesn't look like a failed commit.
                        if also_push {
                            this.do_push(false, cx);
                        }
                    }
                    Err(err) => {
                        this.set_git_error(err, cx);
                        this.refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_file_row(&self, ix: usize, entry: &FileEntry, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let active = self.changes.selected.as_ref() == Some(&(entry.path.clone(), entry.staged, entry.conflicted));
        let letter = status_letter(entry.kind, entry.conflicted);
        let letter_col = status_color(entry.kind, entry.conflicted, p);
        let display = match &entry.old_path {
            Some(old) => format!("{old} → {}", entry.path),
            None => entry.path.clone(),
        };
        let path_click = entry.path.clone();
        let path_check = entry.path.clone();
        let path_discard = entry.path.clone();
        let staged = entry.staged;
        let conflicted = entry.conflicted;
        let busy = self.busy.is_some();

        let checkbox = (!conflicted).then(|| {
            div()
                .id(("chg-chk", ix))
                .role(Role::CheckBox)
                .aria_label(if staged { format!("Unstage {}", entry.path) } else { format!("Stage {}", entry.path) })
                .aria_selected(staged)
                .size(px(14.))
                .flex_none()
                .rounded(px(3.))
                .border_1()
                .border_color(color(if staged { p.bg_accent_emphasis } else { p.border_emphasis }))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(staged, |d| {
                    d.bg(color(p.bg_accent_emphasis)).child(octicon(Octicon::Check, p.fg_on_emphasis).size(px(10.)))
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !busy {
                        this.toggle_file_stage(path_check.clone(), staged, cx);
                    }
                }))
        });

        let row = hstack(6.)
            .id(("chg-row", ix))
            .group(SharedString::from(format!("chg-g-{ix}")))
            .role(Role::ListItem)
            .aria_label(display.clone())
            .aria_selected(active)
            .w_full()
            .h(px(32.))
            .px(px(16.))
            .cursor_pointer()
            .when(active, |d| d.bg(color(p.control_transparent_bg_selected)))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_change(path_click.clone(), staged, conflicted, cx);
            }))
            .children(checkbox)
            .child(
                div()
                    .w(px(14.))
                    .flex_none()
                    .text_center()
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(letter_col))
                    .child(letter),
            )
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).child(display))
            .when(!staged && !conflicted, |d| {
                d.child(
                    div()
                        .invisible()
                        .group_hover(SharedString::from(format!("chg-g-{ix}")), |s| s.visible())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(icon_button(("chg-disc", ix), Octicon::Trash, "Discard file changes", p).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.confirm_discard_file(path_discard.clone(), window, cx);
                            }),
                        )),
                )
            });
        if entry.kind == Kind::Untracked {
            self.ignore_menu(row, entry.path.clone(), cx)
        } else {
            row.into_any_element()
        }
    }

    fn render_diff_row(&self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(diff) = &self.changes.diff else {
            return Empty.into_any_element();
        };
        let Some(line) = diff.rows.get(row) else {
            return Empty.into_any_element();
        };
        let p = cx.palette();
        let look = cx.look().clone();
        let staged = self.changes.selected.as_ref().is_some_and(|(_, s, _)| *s);
        let picked = self.changes.picker.selected.contains(&row);
        let (mut bg, mut gutter) = diff_colors(line.kind, p);
        if picked {
            bg = p.bg_attention_muted;
            gutter = p.bg_attention_muted;
        }
        let hunk = line.kind == RowKind::Hunk;
        let pickable = LinePicker::is_pickable(diff, row);
        let busy = self.busy.is_some();

        let text = SharedString::from(shown_text(diff, row));
        let mut marks: Vec<(Range<usize>, HighlightStyle)> = vec![];
        if let Some(colors) = &self.changes.diff_colors {
            let words = match line.kind {
                RowKind::Added => p.diff_blob_addition_word_bg,
                _ => p.diff_blob_deletion_word_bg,
            };
            let syntax = colors
                .0
                .get(row)
                .into_iter()
                .flatten()
                .map(|(range, c)| (range.clone(), HighlightStyle { color: Some(*c), ..Default::default() }));
            let changed = colors.1.get(&row).into_iter().flatten().map(|range| {
                (range.clone(), HighlightStyle { background_color: Some(color(words)), ..Default::default() })
            });
            marks = combine_highlights(syntax, changed).collect();
        }
        let rich = RichText {
            id: ("local-diff-code", row as u64).into(),
            order: row as u64,
            styled: StyledText::new(text.clone()).with_highlights(marks),
            text,
            code: vec![],
            links: [].into(),
            on_link: Rc::new(|_, _, _, _| {}),
        };

        let num_col = hstack(0.)
            .id(("diff-gutter", row))
            .flex_none()
            .bg(color(gutter))
            .when(pickable || hunk, |d| {
                d.cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if let Some(diff) = this.changes.diff.clone() {
                                this.changes.picker.drag_start(row, e.modifiers.shift, &diff);
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                        if e.pressed_button == Some(MouseButton::Left)
                            && let Some(diff) = this.changes.diff.clone()
                        {
                            this.changes.picker.drag_to(row, &diff);
                            cx.notify();
                        }
                    }))
            })
            .child(
                div()
                    .w(px(44.))
                    .pr(px(8.))
                    .text_right()
                    .text_color(color(p.fg_muted))
                    .child(line.old.map(|n| n.to_string()).unwrap_or_default()),
            )
            .child(
                div()
                    .w(px(44.))
                    .pr(px(8.))
                    .text_right()
                    .text_color(color(p.fg_muted))
                    .child(line.new.map(|n| n.to_string()).unwrap_or_default()),
            );

        let sign = match line.kind {
            RowKind::Added => "+",
            RowKind::Removed => "−",
            _ => "",
        };

        let hunk_actions = hunk.then(|| {
            let diff_for_discard = diff.clone();
            hstack(4.)
                .flex_none()
                .pr(px(8.))
                .child(
                    Button::new(("hunk-stage", row))
                        .xsmall()
                        .label(if staged { "Unstage hunk" } else { "Stage hunk" })
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| this.apply_hunk(row, staged, cx))),
                )
                .when(!staged, |d| {
                    d.child(
                        Button::new(("hunk-discard", row))
                            .xsmall()
                            .ghost()
                            .label("Discard hunk")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(raw) = raw_line_index(&diff_for_discard, row) {
                                    this.confirm_discard_lines(vec![raw], "this hunk".into(), window, cx);
                                }
                            })),
                    )
                })
        });

        div()
            .id(("local-diff-row", row))
            .w_full()
            .flex()
            .items_center()
            .bg(color(bg))
            .font_family(look.code_font)
            .text_size(look.code_size)
            .line_height(look.code_size * 1.667)
            .child(num_col)
            .child(div().w(px(18.)).flex_none().pl(px(6.)).text_color(color(p.fg_muted)).child(sign))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pr(px(8.))
                    .when(hunk, |d| d.text_color(color(p.diff_blob_hunk_line_fg)))
                    .child(rich),
            )
            .children(hunk_actions)
            .into_any_element()
    }

    pub(crate) fn render_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let theme = p.id;
        if self.changes.diff.is_some() && self.changes.diff_theme != theme && !self.changes.diff_loading {
            self.reload_selected_diff(cx);
        }

        let grouped = self.grouped_files();
        let busy = self.busy.is_some();
        let msg_val = self.changes.commit_msg.read(cx).value().to_string();
        let (subj_len, subj_long) = subject_hint(&msg_val);
        let can_commit = !busy && !msg_val.trim().is_empty() && (!grouped.staged.is_empty() || self.changes.amend);

        let mut row_idx = 0usize;
        let mut sections = vstack(0.).flex_1().min_h_0().id("changes-file-list").overflow_y_scroll();

        if !grouped.conflicts.is_empty() {
            sections = sections.child(
                hstack(6.)
                    .px(px(16.))
                    .py(px(6.))
                    .bg(color(p.bg_danger_muted))
                    .border_b_1()
                    .border_color(color(p.border_danger_muted))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(p.fg_danger))
                            .child("Conflicts"),
                    )
                    .child(counter(grouped.conflicts.len(), p)),
            );
            for entry in &grouped.conflicts {
                sections = sections.child(self.render_file_row(row_idx, entry, cx));
                row_idx += 1;
            }
        }

        sections = sections.child(
            hstack(6.)
                .px(px(16.))
                .py(px(6.))
                .bg(color(p.bg_muted))
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(div().flex_1().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child("Staged"))
                .child(counter(grouped.staged.len(), p))
                .when(!grouped.staged.is_empty(), |d| {
                    d.child(Button::new("unstage-all").xsmall().ghost().label("Unstage all").disabled(busy).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.run_mutation(BusyOp::Stage, false, |repo| repo.unstage_all(), cx);
                        }),
                    ))
                }),
        );
        for entry in &grouped.staged {
            sections = sections.child(self.render_file_row(row_idx, entry, cx));
            row_idx += 1;
        }

        sections = sections.child(
            hstack(6.)
                .px(px(16.))
                .py(px(6.))
                .bg(color(p.bg_muted))
                .border_t_1()
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(div().flex_1().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child("Changes"))
                .child(counter(grouped.unstaged.len(), p))
                .when(grouped.unstaged.iter().any(|f| f.kind == Kind::Untracked), |d| {
                    d.child(
                        Button::new("clean")
                            .xsmall()
                            .label("Clean…")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.ask_clean(window, cx))),
                    )
                })
                .when(!grouped.unstaged.is_empty(), |d| {
                    d.child(Button::new("stage-all").xsmall().ghost().label("Stage all").disabled(busy).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.run_mutation(BusyOp::Stage, false, |repo| repo.stage_all(), cx);
                        }),
                    ))
                }),
        );
        for entry in &grouped.unstaged {
            sections = sections.child(self.render_file_row(row_idx, entry, cx));
            row_idx += 1;
        }

        let commit_box = vstack(8.)
            .px(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(
                hstack(6.)
                    .justify_between()
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Commit message (⌘↩)"))
                    .when(subj_len > 0, |d| {
                        let tint = if subj_len > 72 {
                            p.fg_danger
                        } else if subj_long {
                            p.fg_attention
                        } else {
                            p.fg_muted
                        };
                        d.child(div().text_size(px(12.)).text_color(color(tint)).child(format!("{subj_len}/50")))
                    }),
            )
            .child(Textarea::new(&self.changes.commit_msg))
            .child(
                hstack(6.)
                    .justify_between()
                    .child(
                        hstack(6.)
                            .child(Switch::new("commit-amend").checked(self.changes.amend).disabled(busy).on_click(
                                cx.listener(|this, on: &bool, window, cx| {
                                    this.toggle_amend(*on, window, cx);
                                }),
                            ))
                            .child(div().text_size(px(12.)).child("Amend")),
                    )
                    .child(
                        hstack(6.)
                            .child(
                                Button::new("commit-btn")
                                    .small()
                                    .primary()
                                    .label(if self.changes.amend { "Amend" } else { "Commit" })
                                    .loading(self.busy == Some(BusyOp::Commit))
                                    .disabled(!can_commit)
                                    .on_click(cx.listener(|this, _, window, cx| this.do_commit(false, window, cx))),
                            )
                            .child(
                                Button::new("commit-push-btn")
                                    .small()
                                    .label("Commit & push")
                                    .disabled(!can_commit)
                                    .on_click(cx.listener(|this, _, window, cx| this.do_commit(true, window, cx))),
                            ),
                    ),
            );

        let left = vstack(0.)
            .w(px(320.))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(color(p.border_default))
            .child(sections)
            .child(commit_box);

        let right: AnyElement = match self.changes.selected.clone() {
            None => vstack(8.)
                .flex_1()
                .items_center()
                .justify_center()
                .child(octicon(Octicon::CheckCircle, p.fg_success).size(px(24.)))
                .child(div().text_color(color(p.fg_muted)).child("Working tree is clean."))
                .into_any_element(),
            Some((path, _, true)) => self.render_conflict_pane(&path, window, cx),
            Some((path, staged, false)) => {
                let picked_count = self.changes.picker.selected.len();
                let path_edit = path.clone();
                let path_discard = path.clone();

                let diff_header = hstack(8.)
                    .px(px(16.))
                    .py(px(8.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(cx.look().code_font.clone())
                            .text_size(px(12.))
                            .child(path),
                    )
                    .child(tag(
                        if staged { "Staged" } else { "Unstaged" },
                        if staged { p.fg_success } else { p.fg_attention },
                        if staged { p.border_success_muted } else { p.border_attention_muted },
                    ))
                    .when(picked_count > 0, |d| {
                        d.child(
                            Button::new("stage-picked")
                                .small()
                                .primary()
                                .label(if staged {
                                    format!("Unstage {}", lines(picked_count))
                                } else {
                                    format!("Stage {}", lines(picked_count))
                                })
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _, cx| this.apply_picked_lines(staged, cx))),
                        )
                        .when(!staged, |d| {
                            d.child(
                                Button::new("discard-picked")
                                    .small()
                                    .danger()
                                    .label(format!("Discard {}", lines(picked_count)))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(diff) = this.changes.diff.clone() {
                                            let raw = this.changes.picker.raw_rows(&diff);
                                            let label = if raw.len() == 1 {
                                                "1 selected line".into()
                                            } else {
                                                lines(raw.len())
                                            };
                                            this.confirm_discard_lines(raw, label, window, cx);
                                        }
                                    })),
                            )
                        })
                    })
                    .child(Button::new("diff-open-editor").small().ghost().icon(Octicon::Code).label("Edit").on_click(
                        cx.listener(move |this, _, _, cx| {
                            let full = this.path.join(&path_edit);
                            let editor = hub(cx).read(cx).settings.git.editor.clone();
                            if let Err(msg) = open_in_editor(&editor, &full, None) {
                                this.set_plain_error(msg, cx);
                            }
                        }),
                    ))
                    .when(!staged, |d| {
                        d.child(
                            Button::new("diff-discard-file")
                                .small()
                                .ghost()
                                .icon(Octicon::Trash)
                                .label("Discard")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.confirm_discard_file(path_discard.clone(), window, cx);
                                })),
                        )
                    });

                let diff_body: AnyElement = if self.changes.diff_loading && self.changes.diff.is_none() {
                    vstack(8.).flex_1().items_center().justify_center().child(Spinner::new()).into_any_element()
                } else if self.changes.diff.as_ref().is_none_or(|d| d.rows.is_empty()) {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(color(p.fg_muted))
                        .child("Binary file or no text changes to display.")
                        .into_any_element()
                } else {
                    let view = cx.entity();
                    let rows = list(self.changes.diff_list.clone(), move |i, _, cx| {
                        view.update(cx, |this, cx| this.render_diff_row(i, cx))
                    })
                    .size_full();
                    let view = cx.entity();
                    let between: TextBetween = Rc::new(move |from, to, cx| {
                        let Some(diff) = &view.read(cx).changes.diff else { return vec![] };
                        (from as usize + 1..to as usize).map(|row| shown_text(diff, row).into()).collect()
                    });
                    let name = self.changes.selected.as_ref().map(|(path, staged, _)| format!("{staged} {path:?}"));
                    let rows = keep_selection(name.unwrap_or_default(), between, rows);
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if this.changes.picker.dragging {
                                    this.changes.picker.drag_end();
                                    cx.notify();
                                }
                            }),
                        )
                        .child(rows)
                        .child(Scrollbar::vertical(&self.changes.diff_list))
                        .into_any_element()
                };

                vstack(0.).flex_1().min_w_0().h_full().child(diff_header).child(diff_body).into_any_element()
            }
        };

        div().flex().size_full().child(left).child(right).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    const PATCH: &str = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n@@ -9,2 +9,3 @@\n nine\n+ten\n eleven\n";

    fn file(path: &str, staged: Option<Kind>, unstaged: Option<Kind>, conflicted: bool) -> FileStatus {
        FileStatus { path: path.into(), old_path: None, staged, unstaged, conflicted }
    }

    #[test]
    fn a_file_can_be_in_both_lists() {
        let files = [
            file("both", Some(Kind::Modified), Some(Kind::Modified), false),
            file("new", None, Some(Kind::Untracked), false),
            file("clash", Some(Kind::Modified), Some(Kind::Modified), true),
        ];
        let groups = group_files(&files);
        let names = |list: &[FileEntry]| list.iter().map(|e| e.path.clone()).collect::<Vec<_>>();
        assert_eq!(names(&groups.conflicts), ["clash"]);
        assert_eq!(names(&groups.staged), ["both"]);
        assert_eq!(names(&groups.unstaged), ["both", "new"]);
    }

    #[test]
    fn picked_rows_are_lines_of_the_patch() {
        let diff = FileDiff::parse(PATCH.into());
        let lines: Vec<&str> = PATCH.lines().collect();
        let row = |text: &str| (0..diff.rows.len()).find(|&i| diff.line(i) == text).unwrap();
        let mut picker = LinePicker::default();
        picker.click(row("TWO"), false, &diff);
        assert_eq!(picker.raw_rows(&diff).iter().map(|&i| lines[i]).collect::<Vec<_>>(), ["+TWO"]);
        // Shift takes everything changed in between.
        picker.click(row("ten"), true, &diff);
        assert_eq!(picker.raw_rows(&diff).iter().map(|&i| lines[i]).collect::<Vec<_>>(), ["+TWO", "+ten"]);
        // Unchanged lines can't be picked.
        picker.clear();
        picker.click(row("one"), false, &diff);
        assert!(picker.raw_rows(&diff).is_empty());
    }

    #[test]
    fn a_click_on_the_header_takes_the_hunk() {
        let diff = FileDiff::parse(PATCH.into());
        let hunk = diff.rows.iter().position(|r| r.kind == RowKind::Hunk).unwrap();
        let mut picker = LinePicker::default();
        picker.click(hunk, false, &diff);
        assert_eq!(picker.selected.len(), 2);
        picker.click(hunk, false, &diff);
        assert!(picker.selected.is_empty());
    }

    #[test]
    fn dragging_picks_or_unpicks() {
        let diff = FileDiff::parse(PATCH.into());
        let rows: Vec<usize> = (0..diff.rows.len()).filter(|&i| LinePicker::is_pickable(&diff, i)).collect();
        let mut picker = LinePicker::default();
        picker.drag_start(rows[0], false, &diff);
        picker.drag_to(rows[2], &diff);
        picker.drag_end();
        assert_eq!(picker.selected.len(), 3);
        picker.drag_start(rows[0], false, &diff);
        picker.drag_to(rows[1], &diff);
        picker.drag_end();
        assert_eq!(picker.selected.len(), 1);
    }
}
