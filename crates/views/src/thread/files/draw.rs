//! Drawing file headers, diff rows, and inline line-comment editors.

use gpui_kit::{prelude::*, *};
use render::{diff::RowKind, paths::Dull};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Octicon, Tooltip, color, octicon};

use super::{FileRow, HEAD, wide::can_widen};
use crate::{
    Route,
    bits::{diff_colors, gutter, hstack, icon_button, line_counts, tag, vstack},
    content::PART,
    diff_look, hub,
    local::util::open_in_editor,
    thread::{At, NEW_SIDE, Row, Target, ThreadPage, Writing},
};

impl ThreadPage {
    /// One side of a diff line: number, sign and text.
    fn half(&self, at: usize, f: usize, row: usize, old_side: bool, both: bool, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let state = self.files.as_ref().expect("drawing files");
        let line = &state.files[f].diff.rows[row];
        let (background, gutter) = diff_colors(line.kind, p);
        let picked = state.picking.or(match &self.writing {
            Some(Writing { on: Target::Lines(lines), .. }) if !lines.whole => Some(*lines),
            _ => None,
        });
        let picked = picked.is_some_and(|l| {
            l.file == f && l.old_side == old_side && (l.from.min(l.to)..=l.from.max(l.to)).contains(&row)
        });
        let is_moved = state.files[f].moved.get(row) == Some(&true);
        let (background, gutter) = if is_moved { (p.bg_done_muted, p.bg_done_muted) } else { (background, gutter) };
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
        let number_on_side = if old_side { line.old } else { line.new };
        let label = match (line.kind, number_on_side) {
            (RowKind::Added, Some(n)) => format!("Added, line {n}"),
            (RowKind::Removed, Some(n)) => format!("Removed, line {n}"),
            (RowKind::Context, Some(n)) => format!("Context, line {n}"),
            (RowKind::Hunk, _) => "Diff section".into(),
            _ => "No newline at end of file".into(),
        };
        let group = SharedString::from(format!("line-{f}-{row}-{old_side}"));
        let add = self.takes_comments(f, row, old_side).then(|| {
            div()
                .id(("add", (f as u64) << 32 | (row as u64) << 1 | u64::from(old_side)))
                .role(Role::Button)
                .aria_label(format!("Comment on this line. {label}"))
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
        let code = self.code(f, row, order, cx);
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
            .map(|d| match (hunk, both) {
                (true, _) => d.child(self.arrows(f, Some(row), if both { 96. } else { 48. }, cx)),
                (_, true) => d.child(number(line.old)).child(number(line.new)),
                (_, false) => d.child(number(if old_side { line.old } else { line.new })),
            })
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
                    .id(("diff-text", order))
                    .role(Role::Group)
                    .aria_label(format!("{label}. {}", code.text))
                    .child(code),
            )
    }

    pub(super) fn file_head(&self, f: usize, stuck: bool, cx: &mut Context<Self>) -> Stateful<Div> {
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
        let file = &state.files[f];
        let rich = state.is_rich(f);
        let whole = !folded
            && !rich
            && !file.stuck
            && !file.diff.rows.is_empty()
            && can_widen(&info.status)
            && !file.whole
            && !file.shown.iter().any(|s| s.start == 1 && s.end == u32::MAX);
        let owners = (!file.owners.is_empty()).then(|| {
            let names = file.owners.join(", ");
            let text = if file.mine { format!("Owned by you, as one of {names}") } else { format!("Owned by {names}") };
            let tint = if file.mine { p.fg_accent } else { p.fg_muted };
            div()
                .id("owners")
                .flex_none()
                .child(octicon(Octicon::ShieldLock, tint))
                .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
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
            .h(px(HEAD))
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
                    let (route, background) = (route.clone(), e.modifiers().secondary(cx));
                    hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
                })
            }))
            .children((state.has_both(f) && !folded).then(|| {
                let (icon, name) = match rich {
                    true => (Octicon::Code, "Show the source"),
                    false => (Octicon::File, "Show what it looks like"),
                };
                icon_button("rich", icon, name, p)
                    .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| this.switch_rich(f, cx)))
            }))
            .children(whole.then(|| {
                icon_button("whole-file", Octicon::Unfold, "Show the whole file", p)
                    .tooltip(|window, cx| Tooltip::new("Show the whole file").build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| this.show_whole_file(f, cx)))
            }))
            .child(
                icon_button("comment-file", Octicon::Comment, "Comment on this file", p)
                    .tooltip(|window, cx| Tooltip::new("Comment on this file").build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| this.comment_on_file(f, window, cx))),
            )
            .children(owners)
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
    pub(super) fn files_text(&self, from: u64, to: u64, cx: &App) -> Vec<SharedString> {
        let Some(state) = &self.files else { return vec![] };
        let (new_side, place) = (from & NEW_SIDE, |order: u64| ((order & !NEW_SIDE) >> PART) as usize);
        let mut texts = vec![];
        for index in place(from)..=place(to) {
            let line = |f: usize, row: usize| {
                let order = (index as u64) << PART | new_side;
                (from < order && order < to).then(|| diff_look::raw_diff_line(&state.files[f].diff, row).into())
            };
            match state.rows.get(index) {
                Some(FileRow::Line(f, row)) => texts.extend(line(*f, *row)),
                Some(FileRow::Pair(f, n)) => {
                    let (left, right) = state.files[*f].pairs[*n];
                    let row = if new_side == 0 { left } else { right };
                    texts.extend(row.and_then(|row| line(*f, row as usize)));
                }
                Some(FileRow::Rich(f, n)) => texts.extend(self.rich_text(index, *f, *n, from, to, cx)),
                Some(FileRow::Thread(Row::Block(at, block))) => {
                    texts.extend(self.block_text(index, *at, *block, from, to, cx));
                }
                _ => {}
            }
        }
        texts
    }

    pub(super) fn file_row(
        &mut self,
        index: usize,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                .font_features(look.code_features())
                .text_size(look.code_size)
                .line_height(look.code_size * 1.667)
        };
        let content = match row {
            FileRow::Top => return div().w_full().h(self.room()).into_any_element(),
            FileRow::Head(f) => div()
                .pt(px(16.))
                .child(self.file_head(f, false, cx))
                .children(self.what_it_is(f, cx))
                .into_any_element(),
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
            FileRow::More(f) => {
                let width = if self.files.as_ref().is_some_and(|s| s.split) { 48. } else { 96. };
                let arrows = self.arrows(f, None, width, cx);
                let bar = div().flex().h(look.code_size * 1.667).bg(color(p.diff_blob_hunk_line_bg)).child(arrows);
                code(div()).child(bar).into_any_element()
            }
            FileRow::Closed(f) => {
                let text = match self.files.as_ref().and_then(|s| s.files[f].dull) {
                    Some(Dull::Lock) => "Lock files start closed.",
                    Some(Dull::Vendored) => "Code from elsewhere starts closed.",
                    _ => "Generated files start closed.",
                };
                sides(div().w_full())
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .text_color(color(p.fg_muted))
                    .child(
                        Button::new(("load-diff", f))
                            .label("Load diff")
                            .on_click(cx.listener(move |this, _, _, cx| this.open_closed(f, cx))),
                    )
                    .child(text)
                    .into_any_element()
            }
            FileRow::Cut => div()
                .py(px(24.))
                .text_center()
                .text_color(color(p.fg_muted))
                .child("GitHub sends only the first 3,000 files of a pull request.")
                .into_any_element(),
            FileRow::Nothing => div()
                .pt(px(48.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .text_color(color(p.fg_muted))
                .child("No files match the filter.")
                .child(
                    Button::new("clear-file-filters")
                        .small()
                        .label("Clear filters")
                        .accessibility_label("Clear filters")
                        .on_click(cx.listener(|this, _, window, cx| this.clear_filters(window, cx))),
                )
                .into_any_element(),
            FileRow::Message(f) => {
                let file = self.files.as_ref().map(|s| &s.files[f]);
                let quiet = file.is_some_and(|f| !f.sent.rows.is_empty());
                let text: String = match file.map(|f| &f.info) {
                    _ if quiet => {
                        let hidden = file.map_or(0, |f| diff_look::hidden_whitespace_lines(&f.sent, &f.diff));
                        match hidden {
                            0 => "Only whitespace changed.".into(),
                            1 => "Only whitespace changed (1 line hidden).".into(),
                            n => format!("Only whitespace changed ({n} lines hidden)."),
                        }
                    }
                    Some(i) if i.status == "renamed" && i.changes == 0 => "Renamed without changes.".into(),
                    // GitHub doesn't say more than that.
                    Some(i) if i.changes == 0 && i.status == "modified" => {
                        "No text changed: the file isn't text, or only its mode is different.".into()
                    }
                    Some(i) if i.status == "changed" => "Only the mode of this file changed.".into(),
                    Some(i) if i.changes == 0 => "This file has no text changes to show.".into(),
                    _ => "This diff is too large for GitHub to send. Open the pull request in the browser to see it."
                        .into(),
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
                let last = match row {
                    Row::Foot(At::Pending(i)) | Row::Editor(At::Pending(i)) => self.is_apart(i),
                    row => matches!(row, Row::ThreadFoot(_)),
                };
                sides(div().w_full())
                    .bg(color(p.bg_inset))
                    .when(last, |d| d.pb(px(12.)))
                    .child(content)
                    .into_any_element()
            }
            FileRow::Note(f, n) => self.check_mark(f, n, cx),
            FileRow::Rich(f, n) => self.rich_row(index, f, n, width, window, cx),
            FileRow::Packages(f) => self.packages(f, cx),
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
    pub(super) fn hanging(&self, cx: &App) -> Div {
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

    fn line_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(writing) = &self.writing else { return div().into_any_element() };
        let empty = writing.editor.read(cx).value(cx).trim().is_empty();
        let whole = matches!(writing.on, Target::Lines(lines) if lines.whole);
        let reviewing = self.model.reviewing;
        // Drafts that only wait in Oxel are about lines.
        let can_wait = reviewing || if whole { !self.keeps_drafts_local(cx) } else { self.is_at_head() };
        let started = reviewing || self.files.as_ref().is_some_and(|s| !s.drafts.is_empty());
        let buttons = hstack(8.)
            .justify_end()
            .child(
                Button::new("cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| this.finish_writing(false, window, cx))),
            )
            // While a review is pending, GitHub refuses comments on code that aren't part of it.
            .children((!reviewing).then(|| {
                Button::new("comment-now")
                    .label(if whole { "Comment" } else { "Comment now" })
                    .when(!can_wait, |b| b.primary())
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.finish_line_comment(true, window, cx)))
            }))
            .children(can_wait.then(|| {
                Button::new("add-to-review")
                    .primary()
                    .label(if started { "Add to review" } else { "Start a review" })
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.finish_line_comment(false, window, cx)))
            }));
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
}
