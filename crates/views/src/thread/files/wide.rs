//! Lines around the changes, which GitHub's diff leaves out.

use std::{ops::Range, sync::Arc};

use gpui_kit::{prelude::*, *};
use render::{compare::moved, diff::RowKind};
use sync::code;
use ui::{ActiveLook, Octicon, Tooltip, color, octicon};

use super::{Lines, color::work_out_colors, load::reshape};
use crate::{
    hub,
    thread::{Target, ThreadPage, Writing},
};

/// Lines that one click adds, as on github.com.
const STEP: u32 = 20;
/// To the end of the file, however long it is.
const ALL: u32 = u32::MAX;

/// Added and deleted files show whole already.
pub(super) fn can_widen(status: &str) -> bool {
    !matches!(status, "added" | "removed")
}

impl ThreadPage {
    pub(super) fn show_whole_file(&mut self, f: usize, cx: &mut Context<Self>) {
        self.show_lines(f, 1..ALL, cx);
    }

    pub(super) fn show_lines(&mut self, f: usize, lines: Range<u32>, cx: &mut Context<Self>) {
        let Some(file) = self.files.as_mut().and_then(|s| s.files.get_mut(f)) else { return };
        file.shown.push(lines);
        if file.text.is_some() {
            self.widen(f, cx);
        } else {
            self.find_text(f, cx);
        }
    }

    /// Takes the file from a saved answer or a clone, and asks GitHub when neither has it.
    fn find_text(&mut self, f: usize, cx: &mut Context<Self>) {
        let commit = self.shown_commit();
        let Some(path) = self.files.as_ref().and_then(|s| s.files.get(f)).map(|f| f.info.filename.clone()) else {
            return;
        };
        let want = code::blob_raw(&self.subject.repo, &commit, &path);
        let (store, account) = (hub(cx).read(cx).store.clone(), self.subject.account);
        let clone = hub(cx).read(cx).clone_of(&self.subject.repo).map(|c| c.path.clone());
        let load = cx.background_spawn({
            let (key, path, commit) = (want.key(), path.clone(), commit.clone());
            async move {
                let saved = store.page(account, &key).ok().flatten().map(|page| page.body);
                saved.or_else(|| {
                    let bytes = git::Repo::open(clone?).ok()?.blob(&commit, &path).ok()?;
                    String::from_utf8(bytes).ok()
                })
            }
        });
        cx.spawn(async move |this, cx| {
            let text = load.await;
            let _ = this.update(cx, |this, cx| {
                // Other commits may show by now.
                if this.shown_commit() != commit {
                    return;
                }
                let Some(state) = &mut this.files else { return };
                let Some(f) = state.files.iter().position(|f| f.info.filename == path) else { return };
                match text {
                    Some(text) => {
                        let file = &mut state.files[f];
                        file.length = Some(text.lines().count() as u32);
                        file.text = Some(text.into());
                        this.widen(f, cx);
                    }
                    None => {
                        state.texts.insert(want.key(), path);
                        // The file of a commit never changes.
                        this.want_aside(want, 30 * 24 * 3600, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Whether a saved answer is the text of a file that was asked for here.
    pub(in crate::thread) fn text_arrived(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(state) = &mut self.files else { return false };
        let Some(path) = state.texts.remove(key) else { return false };
        if let Some(f) = state.files.iter().position(|f| f.info.filename == path) {
            self.find_text(f, cx);
        }
        true
    }

    fn widen(&mut self, f: usize, cx: &mut Context<Self>) {
        let palette = cx.palette();
        let Some(state) = &self.files else { return };
        let Some(file) = state.files.get(f) else { return };
        let (sent, text, shown, quiet) = (file.sent.clone(), file.text.clone(), file.shown.clone(), state.quiet);
        let tab_width = state.tab_width;
        let (path, colored) = (file.info.filename.clone(), file.colors.is_some());
        let work = cx.background_spawn({
            let (sent, shown, path) = (sent.clone(), shown.clone(), path.clone());
            async move {
                let wide = reshape(&sent, quiet, text.as_deref(), &shown)?;
                let colors = colored.then(|| Arc::new(work_out_colors(&wide, &path, palette, tab_width)));
                Some((Arc::new(wide.split()), Arc::new(moved(&wide)), Arc::new(wide), colors))
            }
        });
        cx.spawn(async move |this, cx| {
            let wide = work.await;
            let _ = this.update(cx, |this, cx| {
                let Some(state) = &mut this.files else { return };
                let theme = state.theme;
                let quiet_now = state.quiet;
                let Some(file) = state.files.get_mut(f) else { return };
                // Another click or another diff came first.
                if quiet_now != quiet || !Arc::ptr_eq(&file.sent, &sent) || file.shown != shown {
                    return;
                }
                let Some((pairs, moved_rows, diff, colors)) = wide else {
                    // The text belongs to another version. Without it the arrows lead nowhere.
                    (file.stuck, file.text) = (true, None);
                    file.shown.clear();
                    cx.notify();
                    return;
                };
                let before = std::mem::replace(&mut file.diff, diff.clone());
                (file.pairs, file.moved) = (pairs, moved_rows);
                let colors = colors.filter(|_| theme == palette.id);
                file.asked = colors.is_some();
                file.colors = colors;
                // Rows moved, and what is being written moves along.
                let place = |row: usize| {
                    let old = before.rows.get(row)?;
                    diff.rows.iter().position(|r| (r.kind, r.old, r.new) == (old.kind, old.old, old.new))
                };
                let follow = |lines: &mut Lines| {
                    if lines.file == f
                        && let (Some(from), Some(to)) = (place(lines.from), place(lines.to))
                    {
                        (lines.from, lines.to) = (from, to);
                    }
                };
                state.picking = None;
                if let Some(Writing { on: Target::Lines(lines), .. }) = &mut this.writing
                    && !lines.whole
                {
                    follow(lines);
                }
                this.arrange_files(cx);
            });
        })
        .detach();
    }

    /// The arrows in place of the line numbers. `row` is the line with `@@`, and `None` is the file's end.
    pub(super) fn arrows(&self, f: usize, row: Option<usize>, width: f32, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let box_ = || div().w(px(width)).flex_none().self_stretch().flex().bg(color(p.diff_blob_hunk_line_bg));
        let file = &self.files.as_ref().expect("drawing files").files[f];
        if file.stuck || !can_widen(&file.info.status) || file.diff.text.starts_with("@@@") {
            return box_();
        }
        let gap = match row {
            Some(row) => file.diff.gap(row),
            None => file.diff.end()..file.length.map_or(ALL, |l| l + 1),
        };
        let mut steps: Vec<(Octicon, &'static str, Range<u32>)> = vec![];
        if gap.len() as u32 <= STEP {
            steps.extend((!gap.is_empty()).then(|| (Octicon::Unfold, "Show the lines between", gap.clone())));
        } else {
            // The first gap has nothing above it to go on from.
            if gap.start > 1 {
                steps.push((Octicon::FoldDown, "Show more lines below", gap.start..gap.start + STEP));
            }
            if row.is_some() {
                steps.push((Octicon::FoldUp, "Show more lines above", gap.end - STEP..gap.end));
            }
        }
        let at = (f as u64) << 32 | row.map_or(u64::from(u32::MAX), |r| r as u64);
        box_().children(steps.into_iter().enumerate().map(|(n, (icon, name, lines))| {
            div()
                .id(("arrow", at << 1 | n as u64))
                .role(Role::Button)
                .aria_label(name)
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(color(p.diff_blob_hunk_num_bg_rest)))
                .on_click(cx.listener(move |this, _, _, cx| this.show_lines(f, lines.clone(), cx)))
                .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                .child(octicon(icon, p.fg_muted).size(px(14.)))
        }))
    }

    /// Whether a line can take a comment. Lines that were added around the changes can't.
    pub(super) fn takes_comments(&self, f: usize, row: usize, old_side: bool) -> bool {
        let Some(file) = self.files.as_ref().and_then(|s| s.files.get(f)) else { return false };
        let line = &file.diff.rows[row];
        let number = if old_side { line.old } else { line.new };
        line.kind != RowKind::Hunk && number.is_some_and(|n| file.limits.around(old_side, n).is_some())
    }
}
