//! Picking diff lines and turning them into line comments or suggestions.

use gpui_kit::{prelude::*, *};
use sync::{Edit, LineComment, Verdict, reviews::PendingOn};

use super::{FileRow, Lines, review::Draft};
use crate::{
    hub,
    thread::{Target, ThreadPage, Writing},
};

impl ThreadPage {
    pub(super) fn pick_lines(&mut self, file: usize, row: usize, old_side: bool, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.files {
            state.picking = Some(Lines { file, old_side, from: row, to: row, whole: false });
            cx.notify();
        }
    }

    pub(super) fn extend_pick(&mut self, file: usize, row: usize, cx: &mut Context<Self>) {
        if let Some(Lines { file: f, to, .. }) = self.files.as_mut().and_then(|s| s.picking.as_mut())
            && *f == file
            && *to != row
        {
            *to = row;
            cx.notify();
        }
    }

    pub(super) fn finish_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(lines) = self.files.as_mut().and_then(|s| s.picking.take()) {
            self.write_in_diff(lines, window, cx);
        }
    }

    pub(super) fn comment_on_file(&mut self, file: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.write_in_diff(Lines { file, old_side: false, from: 0, to: 0, whole: true }, window, cx);
    }

    fn write_in_diff(&mut self, lines: Lines, window: &mut Window, cx: &mut Context<Self>) {
        self.write(Target::Lines(lines), "", window, cx);
        // A field outside the visible part can't take the focus.
        self.reveal_field();
        // Its height is known after the first frame.
        cx.on_next_frame(window, |this, _, cx| {
            this.reveal_field();
            cx.notify();
        });
    }

    pub(in crate::thread) fn path_of(&self, lines: Lines) -> Option<String> {
        Some(self.files.as_ref()?.files.get(lines.file)?.info.filename.clone())
    }

    fn reveal_field(&self) {
        if let Some(state) = &self.files
            && let Some(row) = state.rows.iter().position(|r| *r == FileRow::Write)
        {
            state.list.scroll_to_reveal_item(row);
        }
    }

    /// The first and the last picked line that can take a comment.
    fn commented(&self, lines: Lines) -> Option<(u32, u32)> {
        if lines.whole {
            return None;
        }
        let file = self.files.as_ref()?.files.get(lines.file)?;
        let around = |row: usize| {
            let row = file.diff.rows.get(row)?;
            let number = if lines.old_side { row.old } else { row.new }?;
            Some((number, file.limits.around(lines.old_side, number)?))
        };
        let (first, last) = (lines.from.min(lines.to), lines.from.max(lines.to));
        // A pick can start or end on a line that isn't on this side.
        let (line, run) = (first..=last).rev().find_map(around)?;
        // GitHub wants all lines from one part of its diff.
        let start = (first..=last).find_map(|row| around(row).filter(|(n, _)| run.contains(n)))?.0;
        Some((start, line))
    }

    /// What GitHub needs to know about picked lines.
    pub(in crate::thread) fn line_comment(&self, lines: Lines, body: String) -> Option<LineComment> {
        let file = self.files.as_ref()?.files.get(lines.file)?;
        let (start, line) = self.commented(lines)?;
        let start = Some(start).filter(|s| *s < line);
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
    pub(in crate::thread) fn picked_suggestion(&self, lines: Lines) -> Option<String> {
        if lines.old_side {
            return None;
        }
        let (start, line) = self.commented(lines)?;
        let diff = &self.files.as_ref()?.files.get(lines.file)?.diff;
        let (first, last) = (lines.from.min(lines.to), lines.from.max(lines.to));
        let picked = |row: &usize| diff.rows.get(*row).is_some_and(|r| r.new.is_some_and(|n| start <= n && n <= line));
        let out: Vec<&str> = (first..=last).filter(picked).map(|row| diff.line(row)).collect();
        (!out.is_empty()).then(|| out.join("\n"))
    }

    pub(in crate::thread) fn finish_line_comment(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Writing { on: on @ Target::Lines(lines), editor, .. }) = &self.writing else { return };
        let body = editor.read(cx).value(cx).trim().to_string();
        let (on, lines) = (*on, *lines);
        if body.is_empty() {
            return;
        }
        let (reviewing, local) = (self.model.reviewing, self.keeps_drafts_local(cx));
        let commit = self.shown_commit();
        // While a review is pending, GitHub refuses comments on code that aren't part of it.
        let now = now && !reviewing;
        if lines.whole {
            let Some(path) = self.path_of(lines) else { return };
            self.done_writing(on, window, cx);
            if now || local && !reviewing {
                self.act(Edit::FileComment { path, commit, body }, cx);
            } else {
                self.add_pending(PendingOn::File(path), commit, body, cx);
            }
            self.arrange(cx);
            return;
        }
        let Some(mut comment) = self.line_comment(lines, body) else { return };
        let at_head = self.is_at_head();
        self.done_writing(on, window, cx);
        if now || !at_head && !reviewing {
            let review =
                Edit::Review { verdict: Verdict::Comment, body: String::new(), commit, comments: vec![comment] };
            self.act(review, cx);
        } else if at_head && !local {
            let body = std::mem::take(&mut comment.body);
            self.add_pending(PendingOn::Lines(comment), commit, body, cx);
        } else if let Some(state) = &mut self.files {
            // Lines of an older commit go out after the review of the newest one.
            state.drafts.push(Draft { commit, at: comment });
            self.keep_review(cx);
        }
        self.arrange(cx);
    }

    fn done_writing(&mut self, on: Target, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_writing(on, cx);
        self.writing = None;
        self.focus.clone().focus(window, cx);
    }

    /// Whether comments wait in Oxel alone, instead of in a review on GitHub.
    pub(super) fn keeps_drafts_local(&self, cx: &App) -> bool {
        hub(cx).read(cx).settings.reviews.keep_drafts_local
    }
}
