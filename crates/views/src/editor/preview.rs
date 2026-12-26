//! The Preview tab: the text as GitHub will show it, or a simple version until its answer is here.

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    ops::Range,
    rc::Rc,
    time::Duration,
};

use gpui_kit::{prelude::*, *};
use render::html::Block;
use store::Change;
use sync::{Priority, Want};
use ui::{ActiveLook, Spinner, TextBetween, color, keep_selection};

use super::{MarkdownEditor, simple};
use crate::{
    bits::{hstack, vstack},
    content::{Draw, Fold, OnFold, OnJump, come_into_view, text_between},
    hub,
};

/// How long GitHub may take before the simple version shows.
const PATIENCE: Duration = Duration::from_secs(1);
/// The same text looks the same for a day.
const FRESH: u64 = 24 * 3600;
/// Room between the frame and the text.
const PAD: f32 = 16.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Waiting,
    Simple,
    GitHub,
}

pub(super) struct Preview {
    text: String,
    want: Want,
    /// What was selected in the text, in the units of the field.
    selection: Range<usize>,
    source: Source,
    blocks: Vec<Block>,
    folds: HashSet<Fold>,
    focus: FocusHandle,
    /// How wide the text can be, known after the first time it's drawn.
    room: Rc<Cell<f32>>,
    /// Where the blocks were drawn.
    places: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// The block that a link in the text leads to, until it was drawn.
    jump: Option<usize>,
    _changes: Subscription,
    _patience: Task<()>,
}

impl MarkdownEditor {
    pub(super) fn show_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.is_some() || self.outside.is_some() {
            return;
        }
        let (text, _) = self.current_selection(window, cx);
        let selection = self
            .textarea
            .update(cx, |t, cx| t.selected_text_range(true, window, cx).map(|s| s.range))
            .unwrap_or_default();
        let want = Want::Markdown { repo: self.repo.clone(), text: text.clone() };
        let key = want.key();
        let hub_ent = hub(cx).clone();
        if !text.trim().is_empty() {
            hub_ent.read(cx).engine.want(self.account, want.clone(), Priority::Now, FRESH);
        }
        let changes = cx.subscribe(&hub_ent, move |this, _, change: &Change, cx| {
            if matches!(change, Change::Page(account, page) if *account == this.account && *page == key) {
                this.read_preview(false, cx);
            }
        });
        let patience = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update(cx, |this, cx| this.read_preview(true, cx));
        });
        let focus = cx.focus_handle();
        // The field isn't drawn now, and shortcuts only work where something drawn has the keyboard.
        focus.focus(window, cx);
        self.completion = None;
        self.preview = Some(Preview {
            text,
            want,
            selection,
            source: Source::Waiting,
            blocks: vec![],
            folds: HashSet::new(),
            focus,
            room: Rc::new(Cell::new(640.)),
            places: Rc::default(),
            jump: None,
            _changes: changes,
            _patience: patience,
        });
        self.read_preview(false, cx);
    }

    /// Back to the text, with the cursor and the selection where they were.
    pub(super) fn show_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self.preview.take() else { return };
        self.textarea.update(cx, |t, cx| {
            t.set_selected_text_range(preview.selection, window, cx);
            t.focus(window, cx);
        });
        cx.notify();
    }

    /// Takes GitHub's answer if there is one. `late` when it should have been there by now.
    fn read_preview(&mut self, late: bool, cx: &mut Context<Self>) {
        let Some(preview) = &mut self.preview else { return };
        if preview.source == Source::GitHub {
            return;
        }
        let hub = hub(cx).read(cx);
        let key = preview.want.key();
        let saved = hub.store.page(self.account, &key).ok().flatten();
        let refused = hub.engine.page_state(self.account, &key).error.is_some();
        let (source, html) = match saved {
            Some(page) => (Source::GitHub, page.body),
            None if late || refused => (Source::Simple, simple::html(&preview.text)),
            None => return,
        };
        if source != preview.source {
            preview.source = source;
            preview.blocks = render::html::parse(&html);
            cx.notify();
        }
    }

    pub(super) fn preview_focus(&self) -> Option<FocusHandle> {
        self.preview.as_ref().map(|preview| preview.focus.clone())
    }

    /// Footnotes and headings. A page that scrolls as a whole goes there at once, a list when it's drawn next.
    fn jump_in_preview(&mut self, place: &str, cx: &mut Context<Self>) {
        let Some(preview) = &mut self.preview else { return };
        let Some(block) = render::html::place_of(&preview.blocks, place) else { return };
        let around = self.scroll.bounds();
        if around.size.height > px(0.) {
            let Some(at) = preview.places.borrow().get(block).copied() else { return };
            let offset = self.scroll.offset();
            let y = offset.y - (at.top() - around.top() - px(PAD));
            self.scroll.set_offset(point(offset.x, y.min(px(0.)).max(-self.scroll.max_offset().y)));
        } else {
            preview.jump = Some(block);
        }
        cx.notify();
    }

    /// For the page around the field, if it scrolls as a whole: `track_scroll`.
    pub fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    pub(super) fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let shown = self.preview.is_some();
        let tab = |id: &'static str, name: &'static str, on: bool| {
            div()
                .id(id)
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(on)
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .cursor_pointer()
                .text_size(px(14.))
                .map(|d| match on {
                    true => d.bg(color(p.bg_default)).border_color(color(p.border_default)),
                    false => d
                        .border_color(transparent_black())
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_default))),
                })
                .child(name)
        };
        let write = tab("editor-write", "Write", !shown);
        let preview = tab("editor-preview", "Preview", shown);
        hstack(2.)
            .child(write.on_click(cx.listener(|this, _, window, cx| this.show_text(window, cx))))
            .child(preview.on_click(cx.listener(|this, _, window, cx| this.show_preview(window, cx))))
    }

    pub(super) fn preview_body(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let jump = self.preview.as_mut()?.jump.take();
        let preview = self.preview.as_ref()?;
        let p = cx.palette();
        let weak = cx.weak_entity();
        let on_fold: OnFold = Rc::new(move |fold, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                let Some(preview) = &mut this.preview else { return };
                if !preview.folds.remove(&fold) {
                    preview.folds.insert(fold);
                }
                cx.notify();
            });
        });
        let weak = cx.weak_entity();
        let on_jump: OnJump = Rc::new(move |place, cx| {
            let _ = weak.update(cx, |this, cx| this.jump_in_preview(place, cx));
        });
        let note = |text: &'static str| div().text_color(color(p.fg_muted)).child(text).into_any_element();
        let body = match preview.source {
            _ if preview.text.trim().is_empty() => note("Nothing to preview"),
            Source::Waiting => hstack(8.).child(Spinner::new()).child(note("Loading preview…")).into_any_element(),
            _ => {
                let doc = cx.entity_id().as_u64();
                let own = crate::autolink::of(self.account, &self.repo, cx);
                let blocks = preview.blocks.iter().enumerate().map(|(i, block)| {
                    let draw =
                        Draw::new(self.account, doc, &preview.folds, on_fold.clone(), preview.room.get() - 2. * PAD);
                    let mut draw = draw.autolinks(own.clone()).jumps(on_jump.clone()).at(i, i as u64);
                    let block = draw.block(block, Some(window), cx);
                    if jump == Some(i) { come_into_view(block) } else { block }
                });
                let blocks = blocks.collect::<Vec<_>>();
                let places = preview.places.clone();
                let blocks = vstack(16.)
                    .on_children_prepainted(move |bounds, _, _| *places.borrow_mut() = bounds)
                    .w_full()
                    .children(blocks);
                let view = cx.entity();
                let between: TextBetween = Rc::new(move |from, to, cx| {
                    let this = view.read(cx);
                    let Some(preview) = &this.preview else { return vec![] };
                    text_between(from, to, cx, |i| {
                        let draw = Draw::new(this.account, doc, &preview.folds, Rc::new(|_, _, _| {}), 0.);
                        Some((draw.at(i as usize, i), preview.blocks.get(i as usize)?))
                    })
                });
                let blocks = keep_selection(format!("preview {doc}"), between, blocks);
                let simple = (preview.source == Source::Simple).then(|| {
                    div()
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child("Simple preview. GitHub didn't answer, so names, numbers and emoji look as typed.")
                });
                vstack(12.).w_full().children(simple).child(blocks).into_any_element()
            }
        };
        let room = preview.room.clone();
        Some(
            div()
                .on_children_prepainted(move |bounds, _, _| {
                    if let Some(bounds) = bounds.first() {
                        room.set(f32::from(bounds.size.width));
                    }
                })
                .id("editor-preview-body")
                .track_focus(&preview.focus)
                .w_full()
                .min_h(px(96.))
                .child(div().w_full().p(px(PAD)).child(body))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::files::tests::editor, *};

    fn shown(window: WindowHandle<MarkdownEditor>, cx: &mut TestAppContext) -> Source {
        window.update(cx, |editor, _, _| editor.preview.as_ref().unwrap().source).unwrap()
    }

    fn open(text: &'static str, window: WindowHandle<MarkdownEditor>, cx: &mut TestAppContext) {
        window
            .update(cx, |editor, window, cx| {
                editor.set_value(text, window, cx);
                editor.textarea.update(cx, |t, cx| t.set_selected_text_range(2..5, window, cx));
                editor.show_preview(window, cx);
            })
            .unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_simple_version_shows_when_github_is_late(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let window = editor(dir.path(), cx);
        cx.executor().allow_parking();
        open("é **bold**", window, cx);
        cx.executor().advance_clock(PATIENCE);
        cx.run_until_parked();
        assert_eq!(shown(window, cx), Source::Simple);
        window
            .update(cx, |editor, window, cx| {
                assert!(editor.focus_handle(cx).is_focused(window));
                editor.show_text(window, cx);
                let range = editor.textarea.update(cx, |t, cx| t.selected_text_range(true, window, cx).unwrap().range);
                assert_eq!(range, 2..5);
                assert!(editor.is_focused(window, cx));
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn an_answer_from_before_shows_at_once(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let window = editor(dir.path(), cx);
        cx.executor().allow_parking();
        let want = Want::Markdown { repo: "acme/rocket".into(), text: "Hi @ada-l".into() };
        let mona = github::models::User { id: 1, login: "mona-dev".into(), ..Default::default() };
        cx.update(|cx| hub(cx).read(cx).store.save_account(&mona)).unwrap();
        cx.update(|cx| hub(cx).read(cx).store.save_page(1, &want.key(), "<p>Hi Ada</p>", None, None)).unwrap();
        open("Hi @ada-l", window, cx);
        assert_eq!(shown(window, cx), Source::GitHub);
        // Sending empties the field, and it's ready for the next comment.
        window.update(cx, |editor, window, cx| editor.set_value("", window, cx)).unwrap();
        window.update(cx, |editor, _, _| assert!(editor.preview.is_none())).unwrap();
    }
}
