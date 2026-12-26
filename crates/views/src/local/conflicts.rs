//! Three-way conflict resolver: parses conflict blocks, shows ours/base/theirs, edits result, and writes via `resolve`.

use git::{Conflict, Side};
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, InputEvent, Octicon, Spinner, Textarea, TextareaState, color,
    octicon,
};

use super::{BusyOp, LocalPage, memory::Memory};
use crate::bits::{hstack, strong, tag, vstack};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictBlock {
    pub ours_label: String,
    pub theirs_label: String,
    pub ours: String,
    pub base: Option<String>,
    pub theirs: String,
    pub resolved: Option<String>,
    /// All of it as it was in the file, markers included.
    raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictSegment {
    Common(String),
    Conflict(ConflictBlock),
}

impl ConflictBlock {
    pub fn use_ours(&mut self) {
        self.resolved = Some(self.ours.clone());
    }

    pub fn use_theirs(&mut self) {
        self.resolved = Some(self.theirs.clone());
    }

    pub fn use_both(&mut self) {
        self.resolved = Some(format!("{}{}", self.ours, self.theirs));
    }
}

/// Parses 2-way (`<<<<<<<` / `=======` / `>>>>>>>`) and diff3 (`|||||||`) conflict markers,
/// preserving exact line endings so `render_conflicts` round-trips byte-for-byte.
pub fn parse_conflicts(text: &str) -> Vec<ConflictSegment> {
    enum State {
        Common,
        Ours,
        Base,
        Theirs,
    }

    let mut segments = Vec::new();
    let mut common = String::new();
    let mut state = State::Common;
    let mut cur: Option<ConflictBlock> = None;

    for line in text.split_inclusive('\n') {
        let stripped = line.strip_suffix('\n').unwrap_or(line);
        let stripped = stripped.strip_suffix('\r').unwrap_or(stripped);

        if let Some(block) = cur.as_mut() {
            block.raw.push_str(line);
        }
        match state {
            State::Common => {
                if let Some(rest) = stripped.strip_prefix("<<<<<<<") {
                    if !common.is_empty() {
                        segments.push(ConflictSegment::Common(std::mem::take(&mut common)));
                    }
                    cur = Some(ConflictBlock {
                        ours_label: rest.trim().to_owned(),
                        theirs_label: String::new(),
                        ours: String::new(),
                        base: None,
                        theirs: String::new(),
                        resolved: None,
                        raw: line.to_owned(),
                    });
                    state = State::Ours;
                } else {
                    common.push_str(line);
                }
            }
            State::Ours => {
                if stripped.starts_with("|||||||") {
                    if let Some(b) = cur.as_mut() {
                        b.base = Some(String::new());
                    }
                    state = State::Base;
                } else if stripped == "=======" {
                    state = State::Theirs;
                } else if let Some(b) = cur.as_mut() {
                    b.ours.push_str(line);
                }
            }
            State::Base => {
                if stripped == "=======" {
                    state = State::Theirs;
                } else if let Some(b) = cur.as_mut()
                    && let Some(base) = b.base.as_mut()
                {
                    base.push_str(line);
                }
            }
            State::Theirs => {
                if let Some(rest) = stripped.strip_prefix(">>>>>>>") {
                    if let Some(mut b) = cur.take() {
                        b.theirs_label = rest.trim().to_owned();
                        segments.push(ConflictSegment::Conflict(b));
                    }
                    state = State::Common;
                } else if let Some(b) = cur.as_mut() {
                    b.theirs.push_str(line);
                }
            }
        }
    }

    // If a marker was left unclosed, preserve what we saw as common text.
    if let Some(b) = cur {
        common.push_str(&b.raw);
    }
    if !common.is_empty() {
        segments.push(ConflictSegment::Common(common));
    }
    segments
}

/// The unchanged lines next to a conflict, with the ones further away left out.
fn around(text: &str, conflict_above: bool, conflict_below: bool) -> String {
    const NEAR: usize = 3;
    let lines: Vec<&str> = text.lines().collect();
    let top = if conflict_above { NEAR } else { 0 };
    let bottom = if conflict_below { NEAR } else { 0 };
    if lines.len() <= top + bottom + 1 {
        return lines.join("\n");
    }
    let hidden = lines.len() - top - bottom;
    let mut near = lines[..top].to_vec();
    let gap = format!("⋯ {hidden} unchanged lines");
    near.push(&gap);
    near.extend(&lines[lines.len() - bottom..]);
    near.join("\n")
}

/// Renders conflict segments back to file content. Unresolved blocks keep their markers.
pub fn render_conflicts(segments: &[ConflictSegment]) -> String {
    let mut out = String::new();
    for seg in segments {
        match seg {
            ConflictSegment::Common(s) => out.push_str(s),
            ConflictSegment::Conflict(b) => match &b.resolved {
                Some(res) => out.push_str(res),
                None => out.push_str(&b.raw),
            },
        }
    }
    out
}

/// A conflict that can't be settled line by line: one side deleted the file, or it isn't text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Whole {
    pub why: &'static str,
    pub ours_deleted: bool,
    pub theirs_deleted: bool,
}

/// Whether a conflicted file has to be settled as a whole.
fn whole(conflict: &Conflict, segments: &[ConflictSegment]) -> Option<Whole> {
    let (ours_deleted, theirs_deleted) = (conflict.ours.is_none(), conflict.theirs.is_none());
    let why = match (ours_deleted, theirs_deleted) {
        (true, true) => "Both sides deleted or moved this file.",
        (true, false) => "Our side deleted this file. The other side changed it.",
        (false, true) => "The other side deleted this file. Our side changed it.",
        _ if segments.iter().any(|s| matches!(s, ConflictSegment::Conflict(_))) => return None,
        _ => "This file can't be merged line by line.",
    };
    Some(Whole { why, ours_deleted, theirs_deleted })
}

pub(crate) struct ConflictState {
    pub path: Option<String>,
    pub loading: bool,
    pub segments: Vec<ConflictSegment>,
    pub whole: Option<Whole>,
    /// The file as it was read, to notice changes made in an editor.
    text: Option<String>,
    /// One editable result textarea per conflict segment index.
    pub editors: Vec<(usize, Entity<TextareaState>)>,
    pub(super) memory: Option<Memory>,
    seq: u64,
}

/// The text box drops nothing, but a last line without its line break would join the next one.
fn whole_lines(mut text: String, block: &ConflictBlock) -> String {
    let ends = |s: &str| s.is_empty() || s.ends_with('\n');
    if !ends(&text) && ends(&block.ours) && ends(&block.theirs) {
        text.push('\n');
    }
    text
}

impl ConflictState {
    fn blocks_left(&self) -> usize {
        let open = |s: &&ConflictSegment| matches!(s, ConflictSegment::Conflict(b) if b.resolved.is_none());
        self.segments.iter().filter(open).count()
    }

    pub fn new() -> Self {
        Self {
            path: None,
            loading: false,
            segments: vec![],
            whole: None,
            text: None,
            editors: vec![],
            memory: None,
            seq: 0,
        }
    }
}

impl LocalPage {
    /// Forgets the file on screen when it is settled, or changed somewhere else before any choice was
    /// made here.
    pub(crate) fn sync_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.conflicts.path.clone() else { return };
        let open = self.grouped_files().conflicts.iter().any(|f| f.path == path);
        let chosen = self
            .conflicts
            .segments
            .iter()
            .any(|s| matches!(s, ConflictSegment::Conflict(ConflictBlock { resolved: Some(_), .. })));
        let changed = !chosen && std::fs::read_to_string(self.path.join(&path)).ok() != self.conflicts.text;
        if !open || changed {
            self.conflicts = ConflictState { seq: self.conflicts.seq + 1, ..ConflictState::new() };
            cx.notify();
        }
    }

    fn load_conflict_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.conflicts.path.as_deref() == Some(path) {
            return;
        }
        let Some(repo) = self.repo.clone() else { return };
        let seq = self.conflicts.seq + 1;
        let path = path.to_owned();
        self.conflicts = ConflictState { path: Some(path.clone()), loading: true, seq, ..ConflictState::new() };

        let work = cx.background_spawn(async move {
            // `None` for files that aren't text.
            let text = std::fs::read_to_string(repo.path().join(&path)).ok();
            let conflict = repo.conflicts()?.into_iter().find(|c| c.path == path);
            let memory = Memory::read(&repo, &path);
            Ok::<_, git::GitError>((text, conflict, memory))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.conflicts.seq != seq {
                    return;
                }
                this.conflicts.loading = false;
                match result {
                    Ok((text, conflict, memory)) => {
                        this.conflicts.memory = memory;
                        let segments = text.as_deref().map(parse_conflicts).unwrap_or_default();
                        let filled = this.conflicts.memory.as_ref().is_some_and(|m| m.filled.is_some());
                        this.conflicts.whole = conflict.as_ref().filter(|_| !filled).and_then(|c| whole(c, &segments));
                        let blocks = segments.iter().enumerate();
                        let blocks = blocks.filter(|(_, s)| matches!(s, ConflictSegment::Conflict(_)));
                        this.conflicts.editors =
                            blocks.map(|(i, _)| (i, this.conflict_editor(i, window, cx))).collect();
                        this.conflicts.segments = segments;
                        this.conflicts.text = text;
                    }
                    Err(err) => this.set_git_error(err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn conflict_editor(&self, segment: usize, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let editor =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 16).placeholder("Nothing: both are left out"));
        cx.subscribe(&editor, move |this, editor, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(ConflictSegment::Conflict(block)) = this.conflicts.segments.get_mut(segment)
                && block.resolved.is_some()
            {
                let text = editor.read(cx).value().to_string();
                block.resolved = Some(whole_lines(text, block));
                cx.notify();
            }
        })
        .detach();
        editor
    }

    fn apply_conflict_choice(&mut self, seg_idx: usize, choice: u8, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ConflictSegment::Conflict(block)) = self.conflicts.segments.get_mut(seg_idx) else {
            return;
        };
        match choice {
            0 => block.use_ours(),
            1 => block.use_theirs(),
            _ => block.use_both(),
        }
        let val = block.resolved.clone().unwrap_or_default();
        if let Some((_, ed)) = self.conflicts.editors.iter().find(|(i, _)| *i == seg_idx) {
            ed.update(cx, |t, cx| t.set_value(val, window, cx));
        }
        cx.notify();
    }

    fn mark_conflict_resolved(&mut self, path: String, cx: &mut Context<Self>) {
        if self.conflicts.blocks_left() > 0 {
            return;
        }
        if self.conflicts.memory.as_ref().is_some_and(|m| m.filled.is_some()) {
            // What is on disk is the solution, and it needn't be text that was read here.
            self.run_mutation(BusyOp::Resolve, false, move |repo| repo.accept_solution(&path), cx);
            return;
        }
        let content = render_conflicts(&self.conflicts.segments);
        self.run_mutation(BusyOp::Resolve, false, move |repo| repo.resolve(&path, content.as_bytes()), cx);
    }

    fn take_side(&mut self, path: String, side: Side, cx: &mut Context<Self>) {
        self.run_mutation(BusyOp::Resolve, false, move |repo| repo.take_side(&path, side), cx);
    }

    /// The choices for a file that is taken as a whole.
    fn whole_file(&self, path: &str, whole: &Whole, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let label = |side: &str, deleted: bool| {
            if deleted { format!("Delete it, like {side}s") } else { format!("Keep {side} version") }
        };
        let (ours, theirs) = (path.to_owned(), path.to_owned());
        vstack(12.)
            .p(px(24.))
            .items_start()
            .child(div().text_color(color(p.fg_muted)).child(whole.why))
            .child(
                hstack(8.)
                    .child(
                        Button::new("whole-ours")
                            .label(label("our", whole.ours_deleted))
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| this.take_side(ours.clone(), Side::Ours, cx))),
                    )
                    .child(
                        Button::new("whole-theirs")
                            .label(label("their", whole.theirs_deleted))
                            .disabled(busy)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.take_side(theirs.clone(), Side::Theirs, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_conflict_pane(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.load_conflict_file(path, window, cx);
        let p = cx.palette();
        let busy = self.busy.is_some();
        let path_owned = path.to_owned();

        let left = self.conflicts.blocks_left();
        let block_count = self.conflicts.segments.iter().filter(|s| matches!(s, ConflictSegment::Conflict(_))).count();

        let header = hstack(8.)
            .px(px(16.))
            .py(px(8.))
            .bg(color(p.bg_danger_muted))
            .border_b_1()
            .border_color(color(p.border_danger_muted))
            .child(octicon(Octicon::Alert, p.fg_danger))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .child(path_owned.clone()),
            )
            .when(block_count > 0, |d| {
                let done = left == 0;
                d.child(tag(
                    match (block_count, left) {
                        (_, 0) => "Nothing left to choose".into(),
                        (1, _) => "1 conflict".into(),
                        (all, left) if all == left => format!("{all} conflicts"),
                        (all, left) => format!("{left} of {all} conflicts left"),
                    },
                    if done { p.fg_success } else { p.fg_danger },
                    if done { p.border_success_muted } else { p.border_danger_muted },
                ))
            })
            .when(self.conflicts.whole.is_none(), |d| {
                d.child(
                    Button::new("conflict-resolve")
                        .small()
                        .primary()
                        .icon(Octicon::Check)
                        .label("Mark as resolved")
                        .loading(self.busy == Some(BusyOp::Resolve))
                        .disabled(busy || self.conflicts.loading || left > 0)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.mark_conflict_resolved(path_owned.clone(), cx)),
                        ),
                )
            });

        if self.conflicts.loading {
            return vstack(0.)
                .flex_1()
                .h_full()
                .child(header)
                .child(vstack(8.).flex_1().items_center().justify_center().child(Spinner::new()))
                .into_any_element();
        }

        if let Some(whole) = self.conflicts.whole.clone() {
            let choices = self.whole_file(path, &whole, cx);
            return vstack(0.).flex_1().min_w_0().h_full().child(header).child(choices).into_any_element();
        }
        let memory = self.memory_bar(path, cx);
        if let Some(filled) = self.filled_in(cx) {
            return vstack(0.)
                .flex_1()
                .min_w_0()
                .h_full()
                .child(header)
                .children(memory)
                .child(filled)
                .into_any_element();
        }

        let code_font = cx.look().code_font.clone();
        let code_size = cx.look().code_size;
        let mut content = vstack(12.).p(px(16.));
        let mut conflict_num = 0usize;

        for (seg_idx, seg) in self.conflicts.segments.iter().enumerate() {
            match seg {
                ConflictSegment::Common(text) => {
                    let preview = around(text, seg_idx > 0, seg_idx + 1 < self.conflicts.segments.len());
                    if !preview.trim().is_empty() {
                        content = content.child(
                            div()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(6.))
                                .bg(color(p.bg_muted))
                                .font_family(code_font.clone())
                                .font_features(cx.look().code_features())
                                .text_size(code_size)
                                .text_color(color(p.fg_muted))
                                .child(preview),
                        );
                    }
                }
                ConflictSegment::Conflict(block) => {
                    conflict_num += 1;
                    let ed = self.conflicts.editors.iter().find(|(i, _)| *i == seg_idx).map(|(_, e)| e.clone());
                    let side_box = |title: String, body: String, bg: u32, border: u32| {
                        vstack(4.)
                            .flex_1()
                            .min_w_0()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(color(border))
                            .bg(color(bg))
                            .overflow_hidden()
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(4.))
                                    .border_b_1()
                                    .border_color(color(border))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .p(px(8.))
                                    .font_family(code_font.clone())
                                    .font_features(cx.look().code_features())
                                    .text_size(code_size)
                                    .child(if body.is_empty() { "(empty)".to_string() } else { body }),
                            )
                    };

                    let ours_title = if block.ours_label.is_empty() {
                        "Ours".into()
                    } else {
                        format!("Ours ({})", block.ours_label)
                    };
                    let theirs_title = if block.theirs_label.is_empty() {
                        "Theirs".into()
                    } else {
                        format!("Theirs ({})", block.theirs_label)
                    };
                    let base_box =
                        block.base.as_ref().map(|b| side_box("Base".into(), b.clone(), p.bg_muted, p.border_default));

                    content = content.child(
                        vstack(8.)
                            .p(px(12.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(color(p.border_default))
                            .bg(color(p.bg_default))
                            .child(
                                hstack(8.)
                                    .child(strong(format!("Conflict #{conflict_num}")))
                                    .child(div().flex_1())
                                    .child(Button::new(("cf-ours", seg_idx)).xsmall().label("Use ours").on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            this.apply_conflict_choice(seg_idx, 0, window, cx);
                                        }),
                                    ))
                                    .child(Button::new(("cf-theirs", seg_idx)).xsmall().label("Use theirs").on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            this.apply_conflict_choice(seg_idx, 1, window, cx);
                                        }),
                                    ))
                                    .child(Button::new(("cf-both", seg_idx)).xsmall().label("Use both").on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            this.apply_conflict_choice(seg_idx, 2, window, cx);
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .child(side_box(
                                        ours_title,
                                        block.ours.clone(),
                                        p.diff_blob_addition_line_bg,
                                        p.border_success_muted,
                                    ))
                                    .children(base_box)
                                    .child(side_box(
                                        theirs_title,
                                        block.theirs.clone(),
                                        p.bg_note_muted,
                                        p.border_note_muted,
                                    )),
                            )
                            .when(block.resolved.is_some(), |d| {
                                d.child(
                                    vstack(4.)
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(color(p.fg_muted))
                                                .child("Result, which you can edit"),
                                        )
                                        .children(ed.map(|e| Textarea::new(&e))),
                                )
                            }),
                    );
                }
            }
        }

        vstack(0.)
            .flex_1()
            .min_w_0()
            .h_full()
            .child(header)
            .children(memory)
            .child(div().id("conflicts-scroll").flex_1().min_h_0().overflow_y_scroll().child(content))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    const TEXT: &str = "one\n<<<<<<< HEAD\nours\n||||||| base\nold\n=======\ntheirs\n>>>>>>> side\ntwo\r\n";

    fn conflict(ours: Option<&[u8]>, theirs: Option<&[u8]>) -> Conflict {
        Conflict { path: "f".into(), base: None, ours: ours.map(Into::into), theirs: theirs.map(Into::into) }
    }

    #[test]
    fn conflicts_survive_reading_and_writing() {
        for text in [
            TEXT,
            "",
            "plain\n",
            "<<<<<<< a\nnever closed\n",
            "<<<<<<< a\r\nx\r\n=======\r\n>>>>>>> b\r\n",
            "a\n=======\nb",
        ] {
            assert_eq!(render_conflicts(&parse_conflicts(text)), text);
        }
    }

    #[test]
    fn a_choice_replaces_the_markers() {
        let pick = |choice: fn(&mut ConflictBlock)| {
            let mut segments = parse_conflicts(TEXT);
            let Some(ConflictSegment::Conflict(block)) = segments.get_mut(1) else { panic!("no conflict") };
            choice(block);
            render_conflicts(&segments)
        };
        assert_eq!(pick(ConflictBlock::use_ours), "one\nours\ntwo\r\n");
        assert_eq!(pick(ConflictBlock::use_theirs), "one\ntheirs\ntwo\r\n");
        assert_eq!(pick(ConflictBlock::use_both), "one\nours\ntheirs\ntwo\r\n");
    }

    #[test]
    fn edited_text_keeps_its_last_line_break() {
        let segments = parse_conflicts(TEXT);
        let ConflictSegment::Conflict(block) = &segments[1] else { panic!("no conflict") };
        assert_eq!(whole_lines("edited".into(), block), "edited\n");
        assert_eq!(whole_lines("edited\n".into(), block), "edited\n");
        assert_eq!(whole_lines(String::new(), block), "");
    }

    #[test]
    fn deleted_and_binary_files_are_taken_whole() {
        let segments = parse_conflicts(TEXT);
        assert_eq!(whole(&conflict(Some(b"a"), Some(b"b")), &segments), None);
        assert!(whole(&conflict(Some(b"a"), None), &segments).is_some_and(|w| w.theirs_deleted));
        assert!(whole(&conflict(Some(&[0, 159]), Some(&[0, 158])), &[]).is_some());
    }

    #[test]
    fn only_lines_near_a_conflict_show() {
        let text: String = (1..=20).map(|i| format!("{i}\n")).collect();
        assert_eq!(around(&text, true, true), "1\n2\n3\n⋯ 14 unchanged lines\n18\n19\n20");
        assert_eq!(around(&text, false, true), "⋯ 17 unchanged lines\n18\n19\n20");
        assert_eq!(around("a\nb\n", true, true), "a\nb");
    }
}
