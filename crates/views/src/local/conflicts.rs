//! Three-way conflict resolver: parses conflict blocks, shows ours/base/theirs, edits result, and writes via `resolve`.

use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Octicon, Sizable, Spinner, Textarea, TextareaState, color, octicon,
};

use super::{BusyOp, LocalPage};
use crate::bits::{hstack, strong, tag, vstack};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictBlock {
    pub ours_label: String,
    pub base_label: Option<String>,
    pub theirs_label: String,
    pub ours: String,
    pub base: Option<String>,
    pub theirs: String,
    pub resolved: Option<String>,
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

        match state {
            State::Common => {
                if let Some(rest) = stripped.strip_prefix("<<<<<<<") {
                    if !common.is_empty() {
                        segments.push(ConflictSegment::Common(std::mem::take(&mut common)));
                    }
                    cur = Some(ConflictBlock {
                        ours_label: rest.trim().to_owned(),
                        base_label: None,
                        theirs_label: String::new(),
                        ours: String::new(),
                        base: None,
                        theirs: String::new(),
                        resolved: None,
                    });
                    state = State::Ours;
                } else {
                    common.push_str(line);
                }
            }
            State::Ours => {
                if let Some(rest) = stripped.strip_prefix("|||||||") {
                    if let Some(b) = cur.as_mut() {
                        b.base_label = Some(rest.trim().to_owned());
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
        common.push_str(&format_unresolved(&b));
    }
    if !common.is_empty() {
        segments.push(ConflictSegment::Common(common));
    }
    segments
}

fn format_unresolved(b: &ConflictBlock) -> String {
    let mut out = String::new();
    if b.ours_label.is_empty() {
        out.push_str("<<<<<<<\n");
    } else {
        out.push_str(&format!("<<<<<<< {}\n", b.ours_label));
    }
    out.push_str(&b.ours);
    if let Some(base) = &b.base {
        match b.base_label.as_deref() {
            Some(l) if !l.is_empty() => out.push_str(&format!("||||||| {l}\n")),
            _ => out.push_str("|||||||\n"),
        }
        out.push_str(base);
    }
    out.push_str("=======\n");
    out.push_str(&b.theirs);
    if b.theirs_label.is_empty() {
        out.push_str(">>>>>>>\n");
    } else {
        out.push_str(&format!(">>>>>>> {}\n", b.theirs_label));
    }
    out
}

/// Renders conflict segments back to file content. Unresolved blocks keep their markers.
pub fn render_conflicts(segments: &[ConflictSegment]) -> String {
    let mut out = String::new();
    for seg in segments {
        match seg {
            ConflictSegment::Common(s) => out.push_str(s),
            ConflictSegment::Conflict(b) => match &b.resolved {
                Some(res) => out.push_str(res),
                None => out.push_str(&format_unresolved(b)),
            },
        }
    }
    out
}

pub(crate) struct ConflictState {
    pub path: Option<String>,
    pub loading: bool,
    pub segments: Vec<ConflictSegment>,
    pub base_blob: Option<String>,
    /// One editable result textarea per conflict segment index.
    pub editors: Vec<(usize, Entity<TextareaState>)>,
    seq: u64,
}

impl ConflictState {
    pub fn new() -> Self {
        Self { path: None, loading: false, segments: vec![], base_blob: None, editors: vec![], seq: 0 }
    }
}

impl LocalPage {
    fn load_conflict_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.conflicts.path.as_deref() == Some(path) {
            return;
        }
        let Some(repo) = self.repo.clone() else { return };
        let path_owned = path.to_owned();
        self.conflicts.path = Some(path_owned.clone());
        self.conflicts.loading = true;
        self.conflicts.segments.clear();
        self.conflicts.editors.clear();
        self.conflicts.base_blob = None;
        self.conflicts.seq += 1;
        let seq = self.conflicts.seq;

        let work = cx.background_spawn(async move {
            let full = repo.path().join(&path_owned);
            let working = std::fs::read_to_string(&full).ok();
            let list = repo.conflicts().unwrap_or_default();
            let entry = list.into_iter().find(|c| c.path == path_owned);
            (working, entry)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (working, entry) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.conflicts.seq != seq {
                    return;
                }
                this.conflicts.loading = false;
                let base_text =
                    entry.as_ref().and_then(|c| c.base.as_deref()).map(|b| String::from_utf8_lossy(b).into_owned());
                this.conflicts.base_blob = base_text.clone();

                let mut segments = working.as_deref().map(parse_conflicts).unwrap_or_default();
                let has_blocks = segments.iter().any(|s| matches!(s, ConflictSegment::Conflict(_)));
                if !has_blocks && let Some(c) = entry {
                    segments = vec![ConflictSegment::Conflict(ConflictBlock {
                        ours_label: "ours".into(),
                        base_label: c.base.as_ref().map(|_| "base".into()),
                        theirs_label: "theirs".into(),
                        ours: c.ours.as_deref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default(),
                        base: base_text,
                        theirs: c
                            .theirs
                            .as_deref()
                            .map(|b| String::from_utf8_lossy(b).into_owned())
                            .unwrap_or_default(),
                        resolved: None,
                    })];
                }

                let mut editors = Vec::new();
                for (seg_idx, seg) in segments.iter().enumerate() {
                    if let ConflictSegment::Conflict(b) = seg {
                        let initial = b.resolved.clone().unwrap_or_else(|| b.ours.clone());
                        let ed = cx.new(|cx| {
                            TextareaState::new(window, cx)
                                .auto_grow(2, 16)
                                .placeholder("Resolved result…")
                                .default_value(initial)
                        });
                        cx.observe(&ed, move |this, ed, cx| {
                            let val = ed.read(cx).value().to_string();
                            if let Some(ConflictSegment::Conflict(block)) = this.conflicts.segments.get_mut(seg_idx) {
                                block.resolved = Some(val);
                            }
                            cx.notify();
                        })
                        .detach();
                        editors.push((seg_idx, ed));
                    }
                }
                this.conflicts.segments = segments;
                this.conflicts.editors = editors;
                cx.notify();
            });
        })
        .detach();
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
        // Ensure every conflict block takes its editor's text before writing.
        for (seg_idx, ed) in &self.conflicts.editors {
            let val = ed.read(cx).value().to_string();
            if let Some(ConflictSegment::Conflict(block)) = self.conflicts.segments.get_mut(*seg_idx)
                && block.resolved.is_none()
            {
                block.resolved = Some(val);
            }
        }
        let content = render_conflicts(&self.conflicts.segments);
        self.conflicts.path = None;
        self.run_mutation(BusyOp::Resolve, false, move |repo| repo.resolve(&path, content.as_bytes()), cx);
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

        let block_count = self.conflicts.segments.iter().filter(|s| matches!(s, ConflictSegment::Conflict(_))).count();

        let header = hstack(8.)
            .px(px(14.))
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
            .child(tag(
                if block_count == 1 { "1 conflict".into() } else { format!("{block_count} conflicts") },
                p.fg_danger,
                p.border_danger_muted,
            ))
            .child(
                Button::new("conflict-resolve")
                    .small()
                    .primary()
                    .icon(Octicon::Check)
                    .label("Mark as resolved")
                    .loading(self.busy == Some(BusyOp::Resolve))
                    .disabled(busy || self.conflicts.loading)
                    .on_click(cx.listener(move |this, _, _, cx| this.mark_conflict_resolved(path_owned.clone(), cx))),
            );

        if self.conflicts.loading {
            return vstack(0.)
                .flex_1()
                .h_full()
                .child(header)
                .child(vstack(8.).flex_1().items_center().justify_center().child(Spinner::new()))
                .into_any_element();
        }

        let code_font = cx.look().code_font.clone();
        let code_size = cx.look().code_size;
        let mut content = vstack(12.).p(px(16.));
        let mut conflict_num = 0usize;

        for (seg_idx, seg) in self.conflicts.segments.iter().enumerate() {
            match seg {
                ConflictSegment::Common(text) => {
                    let preview: String = text.lines().take(6).collect::<Vec<_>>().join("\n");
                    if !preview.trim().is_empty() {
                        content = content.child(
                            div()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(6.))
                                .bg(color(p.bg_muted))
                                .font_family(code_font.clone())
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
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .p(px(8.))
                                    .font_family(code_font.clone())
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
                                        p.bg_accent_muted,
                                        p.border_accent_muted,
                                    )),
                            )
                            .child(
                                vstack(4.)
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(color(p.fg_muted))
                                            .child("Result (editable)"),
                                    )
                                    .children(ed.map(|e| Textarea::new(&e))),
                            ),
                    );
                }
            }
        }

        vstack(0.)
            .flex_1()
            .min_w_0()
            .h_full()
            .child(header)
            .child(div().id("conflicts-scroll").flex_1().min_h_0().overflow_y_scroll().child(content))
            .into_any_element()
    }
}
