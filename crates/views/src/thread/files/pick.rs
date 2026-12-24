//! Picking diff lines and turning them into line comments or suggestions.

use gpui_kit::{prelude::*, *};
use render::diff::RowKind;
use sync::{Edit, LineComment, Verdict};

use super::{FileRow, Lines};
use crate::thread::{Target, ThreadPage, Writing};

impl ThreadPage {
    pub(super) fn pick_lines(&mut self, file: usize, row: usize, old_side: bool, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.files {
            state.picking = Some(Lines { file, old_side, from: row, to: row });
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
    pub(in crate::thread) fn picked_suggestion(&self, lines: Lines) -> Option<String> {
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

    pub(in crate::thread) fn finish_line_comment(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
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
}
