//! Syntax highlighting and changed-word emphasis for diff lines.

use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc};

use gpui_kit::{prelude::*, *};
use render::diff::{FileDiff, RowKind, emphasis};
use ui::{ActiveLook, Palette, RichText, color};

use super::File;
use crate::{bits::shown_text, diff_look, thread::ThreadPage};

/// Files highlighted at the same time.
const WORKERS: usize = 3;
/// Longer files stay plain: coloring them takes seconds.
const MAX_COLORED: usize = 20_000;

pub(super) type Colors = Vec<Vec<(Range<usize>, Hsla)>>;

/// Changed parts of a line, by row.
pub(super) type Words = HashMap<usize, Vec<Range<usize>>>;

pub(super) fn work_out_colors(diff: &FileDiff, path: &str, palette: &Palette, tab_width: u8) -> (Colors, Words) {
    let lines: Vec<String> = (0..diff.rows.len()).map(|i| shown_text(diff, i, tab_width)).collect();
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
        let ranges = ranges.into_iter().map(|r| {
            let r = render::tabs::map_range(line, r, tab_width as usize);
            r.start.min(end)..r.end.min(end)
        });
        (row, ranges.filter(|r| r.start < r.end).collect())
    });
    (colors, words.collect())
}

impl ThreadPage {
    // Syntax colors

    pub(super) fn want_colors(&mut self, file: usize, cx: &mut Context<Self>) {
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
            let tab_width = state.tab_width;
            let (diff, path) = (file.diff.clone(), file.info.filename.clone());
            let work = cx.background_spawn({
                let (diff, path) = (diff.clone(), path.clone());
                async move { work_out_colors(&diff, &path, palette, tab_width) }
            });
            cx.spawn(async move |this, cx| {
                let colors = Arc::new(work.await);
                let _ = this.update(cx, |this, cx| {
                    let Some(state) = &mut this.files else { return };
                    state.working -= 1;
                    let current = |f: &&mut File| f.info.filename == path && Arc::ptr_eq(&f.diff, &diff);
                    // The files, theme or tab width may have changed in the meantime.
                    if palette.id == state.theme
                        && tab_width == state.tab_width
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

    pub(super) fn code(&self, file: usize, row: usize, order: u64, cx: &App) -> RichText {
        let p = cx.palette();
        let state = self.files.as_ref().expect("drawing files");
        let tab_width = state.tab_width;
        let file = &state.files[file];
        let raw = diff_look::raw_diff_line(&file.diff, row);
        let text = SharedString::from(shown_text(&file.diff, row, tab_width));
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
            copy: diff_look::copy_for_tabs(&raw, tab_width),
        }
    }
}

#[cfg(test)]
mod tests {
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn colors_and_words_match_the_shown_text() {
        let patch = "@@ -1,2 +1,2 @@\n-\tlet a = 1;\n+\tlet a = 2;\n \treturn;";
        let diff = FileDiff::parse(patch.into());
        for tab_width in [2, 4, 8] {
            let (colors, words) = work_out_colors(&diff, "x.rs", ui::theme::palette("light").unwrap(), tab_width);
            assert_eq!(colors.len(), diff.rows.len());
            let text = shown_text(&diff, 2, tab_width);
            assert_eq!(words[&2].iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(), ["2"]);
            assert!(colors[2].iter().all(|(r, _)| text.get(r.clone()).is_some()));
            assert!(!colors[2].is_empty());
        }
    }
}
