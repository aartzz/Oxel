//! Writing and submitting a pull request review.

use gpui_kit::{prelude::*, *};
use sync::{Edit, Verdict};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Textarea, TextareaState, color};

use super::bar::BAR;
use crate::{
    bits::{hstack, tag, vstack},
    hub,
    thread::{Subject, ThreadPage},
};

pub(super) struct ReviewForm {
    text: Entity<TextareaState>,
    verdict: Verdict,
}

pub(super) fn review_key(subject: &Subject) -> String {
    format!("review:{}:{}#{}", subject.account, subject.repo, subject.number)
}

impl ThreadPage {
    /// A review being written survives closing the app.
    pub(super) fn keep_review(&self, cx: &App) {
        if let Some(state) = &self.files {
            let _ = hub(cx).read(cx).store.set_setting(&review_key(&self.subject), &state.drafts);
        }
    }

    pub(super) fn toggle_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = &mut self.files else { return };
        if state.review.take().is_some() {
            self.focus.clone().focus(window, cx);
        } else {
            let text =
                cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 12).placeholder("Say something about it"));
            text.update(cx, |text, cx| text.focus(window, cx));
            cx.observe(&text, |_, _, cx| cx.notify()).detach();
            state.review = Some(ReviewForm { text, verdict: Verdict::Comment });
        }
        cx.notify();
    }

    /// Whether the text field for the whole review has the focus.
    pub(in crate::thread) fn is_reviewing(&self, window: &Window, cx: &App) -> bool {
        let form = self.files.as_ref().and_then(|s| s.review.as_ref());
        form.is_some_and(|f| f.text.focus_handle(cx).is_focused(window))
    }

    /// GitHub wants a reason, except for an approval.
    fn can_submit(&self, form: &ReviewForm, cx: &App) -> bool {
        let said = !form.text.read(cx).value().trim().is_empty();
        said || form.verdict == Verdict::Approve || self.files.as_ref().is_some_and(|s| !s.drafts.is_empty())
    }

    pub(in crate::thread) fn submit_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.clone().focus(window, cx);
        let commit = self.model.sha().to_string();
        if !self.files.as_ref().and_then(|s| s.review.as_ref()).is_some_and(|form| self.can_submit(form, cx)) {
            return;
        }
        let Some(state) = &mut self.files else { return };
        let Some(form) = state.review.take() else { return };
        let comments = std::mem::take(&mut state.drafts);
        let body = form.text.read(cx).value().trim().to_string();
        self.act(Edit::Review { verdict: form.verdict, body, commit, comments }, cx);
        self.keep_review(cx);
        self.arrange(cx);
    }

    pub(super) fn draft(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(draft) = self.files.as_ref().and_then(|s| s.drafts.get(index)) else {
            return div().into_any_element();
        };
        let remove = Button::new(("remove-draft", index)).ghost().small().label("Remove").on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(state) = &mut this.files {
                    state.drafts.remove(index);
                }
                this.keep_review(cx);
                this.arrange(cx);
            },
        ));
        let head = hstack(8.).child(tag("Pending", p.fg_attention, p.border_attention_muted)).child(div().flex_1());
        let card = vstack(4.)
            .max_w(px(760.))
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_attention_muted))
            .bg(color(p.bg_default))
            .child(head.child(remove))
            .child(div().child(draft.body.clone()));
        self.hanging(cx).child(card).into_any_element()
    }

    pub(super) fn review_form(&self, form: &ReviewForm, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let own = self.model.author().is_some_and(|a| a.id == self.subject.account);
        let drafts = self.files.as_ref().map_or(0, |s| s.drafts.len());
        let choice = |verdict: Verdict, name: &'static str, text: &'static str| {
            // GitHub refuses reviews of your own work.
            let off = own && verdict != Verdict::Comment;
            let chosen = form.verdict == verdict;
            let ring = div()
                .mt(px(3.))
                .size(px(14.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(color(if chosen { p.bg_accent_emphasis } else { p.border_emphasis }))
                .when(chosen, |d| d.border_4());
            div()
                .id(name)
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_selected(chosen)
                .flex()
                .gap(px(8.))
                .when(off, |d| d.opacity(0.5))
                .when(!off, |d| {
                    d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = this.files.as_mut().and_then(|s| s.review.as_mut()) {
                            form.verdict = verdict;
                            cx.notify();
                        }
                    }))
                })
                .child(ring)
                .child(
                    vstack(0.)
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                        .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text)),
                )
        };
        let title = match drafts {
            0 => "Finish your review".to_string(),
            1 => "Finish your review with 1 comment".into(),
            n => format!("Finish your review with {n} comments"),
        };
        vstack(12.)
            .id("review")
            .occlude()
            .absolute()
            .top(self.covered() + BAR)
            .right(px(24.))
            .w(px(480.))
            .p(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(Textarea::new(&form.text))
            .child(choice(Verdict::Comment, "Comment", "General feedback without approving."))
            .child(choice(Verdict::Approve, "Approve", "Feedback, and it can be merged."))
            .child(choice(Verdict::RequestChanges, "Request changes", "Feedback that has to be addressed first."))
            .child(
                hstack(8.)
                    .justify_end()
                    .child(
                        Button::new("cancel-review")
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_review(window, cx))),
                    )
                    .child(
                        Button::new("submit-review")
                            .primary()
                            .label("Submit review")
                            .disabled(!self.can_submit(form, cx))
                            .on_click(cx.listener(|this, _, window, cx| this.submit_review(window, cx))),
                    ),
            )
    }
}
