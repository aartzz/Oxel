//! The one place that reads `[diff]` settings, plus shared helpers for tabs and whitespace counts.

use std::rc::Rc;

use gpui_kit::App;
use render::{
    diff::{FileDiff, RowKind},
    tabs,
};
use settings::{Diff, DiffView};
use ui::CopyRange;

use crate::hub;

/// Minimum content width (in points) for `diff.view = "width"` to use split view.
pub const SPLIT_MIN_WIDTH: f32 = 1000.;

/// Longer lines are cut: one line of 200,000 characters would stall drawing.
pub const MAX_LINE: usize = 2_000;

/// The current `[diff]` settings. Every diff and file view reads them through here.
pub fn current(cx: &App) -> Diff {
    hub(cx).read(cx).settings.diff.clone()
}

/// Lines around a change where parts of it can be staged. Without any, `git::Pick` can't check
/// where a new line belongs and refuses it.
pub fn context_to_stage(cx: &App) -> u8 {
    current(cx).context.max(1)
}

/// Whether a diff should draw side-by-side for the given setting and available width.
pub fn is_split(view: DiffView, width: f32) -> bool {
    match view {
        DiffView::Unified => false,
        DiffView::Split => true,
        DiffView::Width => width >= SPLIT_MIN_WIDTH,
    }
}

/// The raw text of a diff line, cut at `MAX_LINE`, with tabs intact (for copying).
pub fn raw_diff_line(diff: &FileDiff, row: usize) -> String {
    let line = diff.line(row);
    let cut = line.floor_char_boundary(MAX_LINE);
    let mut text = line[..cut].to_string();
    if line.len() > MAX_LINE {
        text.push('…');
    }
    text
}

/// The text of a diff line as drawn, with tabs expanded to column stops of `tab_width`.
pub fn shown_diff_line(diff: &FileDiff, row: usize, tab_width: u8) -> String {
    let line = diff.line(row);
    let cut = line.floor_char_boundary(MAX_LINE);
    let mut text = tabs::expand(&line[..cut], tab_width as usize);
    if line.len() > MAX_LINE {
        text.push('…');
    }
    text
}

/// Maps a selected byte range in the expanded line back to raw text with tabs intact.
/// Returns `None` when the line has no tabs, so plain lines pay no extra allocation.
pub fn copy_for_tabs(raw: &str, tab_width: u8) -> Option<CopyRange> {
    if !raw.contains('\t') {
        return None;
    }
    let raw = raw.to_string();
    let width = tab_width as usize;
    Some(Rc::new(move |range| tabs::copy_slice(&raw, range, width)))
}

/// Maps a selected byte range in a slice of an expanded line (starting at `offset` in the expanded line)
/// back to raw text with tabs intact.
pub fn copy_for_tabs_at(raw: &str, offset: usize, tab_width: u8) -> Option<CopyRange> {
    if !raw.contains('\t') {
        return None;
    }
    let raw = raw.to_string();
    let width = tab_width as usize;
    Some(Rc::new(move |range| tabs::copy_slice(&raw, (offset + range.start)..(offset + range.end), width)))
}

/// How many added/removed lines in `sent` are no longer shown as changed in `shown`.
pub fn hidden_whitespace_lines(sent: &FileDiff, shown: &FileDiff) -> usize {
    let count = |d: &FileDiff| d.rows.iter().filter(|r| matches!(r.kind, RowKind::Added | RowKind::Removed)).count();
    count(sent).saturating_sub(count(shown))
}

/// Label describing how many whitespace-only changed lines are hidden.
pub fn whitespace_label(hidden: usize) -> String {
    match hidden {
        0 => "Whitespace changes hidden".into(),
        1 => "1 whitespace line hidden".into(),
        n => format!("{n} whitespace lines hidden"),
    }
}
