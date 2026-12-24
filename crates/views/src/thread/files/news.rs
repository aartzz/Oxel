//! Commits that arrive while someone reads: what shows stays, and everything written stays with its commit.

use gpui_kit::{prelude::*, *};
use sync::wants;
use ui::{ActiveLook, Button, color};

use super::{File, bar::BAR, review::Draft, span::Span, tree::TREE};
use crate::{
    bits::{gutter, hstack},
    thread::{Tab, Target, ThreadPage, Writing},
};

const STRIP: Pixels = px(44.);

impl ThreadPage {
    /// The newest commit as far as the shown files go.
    pub(in crate::thread) fn shown_head(&self) -> &str {
        let state = self.files.as_ref();
        let of = state.filter(|s| s.span == Span::All).and_then(|s| s.of.as_deref());
        let known = || state.and_then(|s| s.ends.as_ref()).map(|(head, _)| head.as_str());
        of.or_else(known).unwrap_or(self.model.sha())
    }

    /// Whether other files would pull something away from under the user.
    fn is_reading(&self) -> bool {
        let Some(state) = &self.files else { return false };
        if matches!(&self.writing, Some(Writing { on: Target::Lines(lines), .. }) if !lines.whole) {
            return true;
        }
        let top = state.list.logical_scroll_top();
        let moved = top.item_ix > 0 || top.offset_in_item > px(0.);
        self.tab == Tab::Files
            && state.loaded
            && !state.refreshing
            && (state.news || moved || state.review.is_some() || state.picking.is_some())
    }

    /// The branch or its base may have moved.
    pub(in crate::thread) fn follow_ends(&mut self, known: (String, String), cx: &mut Context<Self>) {
        let reading = self.is_reading();
        let Some(state) = &mut self.files else { return };
        let before = state.ends.clone();
        if before.as_ref() == Some(&known) && !state.news {
            return;
        }
        if before.is_some() && reading {
            state.news = true;
            return;
        }
        state.news = false;
        state.ends = Some(known);
        if before.is_some() {
            self.ask_pushed(cx);
        }
        self.load_files(cx);
    }

    fn ask_pushed(&mut self, cx: &App) {
        let (repo, number) = (self.subject.repo.clone(), self.subject.number);
        self.want(wants::review_comments(&repo, number), 0, cx);
        self.want(wants::commits(&repo, number), 0, cx);
        self.want(wants::files(&repo, number), 0, cx);
        self.want(wants::pull(&repo, number), 0, cx);
    }

    /// Whether files that were just read may take the place of those that show.
    pub(super) fn takes_files(&mut self, files: &[File], of: Option<&str>, cx: &App) -> bool {
        let reading = self.is_reading();
        let newest = of.is_none_or(|of| of == self.model.sha());
        let Some(state) = &mut self.files else { return false };
        let pushed = of.is_some() && state.of.is_some() && of != state.of.as_deref();
        if pushed && reading {
            state.news = true;
            return false;
        }
        if let Some(Writing { on: Target::Lines(lines), .. }) = &mut self.writing {
            let now = state.files.get(lines.file);
            let at = now.and_then(|now| files.iter().position(|f| f.info.filename == now.info.filename));
            let same = |at: usize| now.is_some_and(|now| std::sync::Arc::ptr_eq(&now.sent, &files[at].sent));
            match at {
                Some(at) if lines.whole || same(at) => lines.file = at,
                // The file doesn't change any more. The text stays among the drafts.
                _ if lines.whole => {
                    self.keep_writing(cx);
                    self.writing = None;
                }
                _ => {
                    state.news = true;
                    return false;
                }
            }
        }
        if let Some(state) = &mut self.files {
            state.refreshing &= !newest;
        }
        true
    }

    /// Shows what was pushed. A comment being written on lines joins the review, at the commit it is about.
    pub(super) fn show_pushed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Writing { on: on @ Target::Lines(lines), editor, .. }) = &self.writing
            && !lines.whole
        {
            let (on, lines) = (*on, *lines);
            let body = editor.read(cx).value(cx).trim().to_string();
            if !body.is_empty() {
                let Some(at) = self.line_comment(lines, body) else { return };
                let draft = Draft { commit: self.shown_commit(), at };
                let Some(state) = &mut self.files else { return };
                state.drafts.push(draft);
                self.keep_review(cx);
            }
            self.forget_writing(on, cx);
            self.writing = None;
            self.focus.clone().focus(window, cx);
        }
        let Some(state) = &mut self.files else { return };
        (state.news, state.refreshing) = (false, true);
        if let Some(pull) = &self.model.pull {
            state.ends = Some((pull.head.sha.clone(), pull.base.name.clone()));
        }
        self.ask_pushed(cx);
        self.load_files(cx);
        self.arrange(cx);
    }

    pub(super) fn strip_height(&self) -> Pixels {
        if self.files.as_ref().is_some_and(|s| s.news) { STRIP } else { px(0.) }
    }

    pub(super) fn push_strip(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let state = self.files.as_ref().filter(|s| s.news)?;
        let p = cx.palette();
        let with_tree = state.show_tree && window.viewport_size().width >= px(900.);
        let strip = hstack(12.)
            .id("new-changes")
            .absolute()
            .top(self.covered() + BAR)
            .left(px(if with_tree { TREE } else { 0. }))
            .right_0()
            .h(STRIP)
            .px(gutter(window))
            .bg(color(p.bg_default))
            .child(
                hstack(12.)
                    .w_full()
                    .h(px(36.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_accent_muted))
                    .bg(color(p.bg_accent_muted))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("New changes"))
                    .child(div().min_w_0().truncate().child("Your comments stay with the commit they are about."))
                    .child(div().flex_1())
                    .child(
                        Button::new("show-pushed")
                            .small()
                            .label("Refresh")
                            .on_click(cx.listener(|this, _, window, cx| this.show_pushed(window, cx))),
                    ),
            );
        Some(strip)
    }
}
