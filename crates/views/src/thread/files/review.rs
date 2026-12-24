//! Writing and submitting a pull request review.

use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use sync::{
    Edit, LineComment, Verdict,
    reviews::{PendingChange, PendingOn},
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Textarea, TextareaState, color};

use super::bar::BAR;
use crate::{
    bits::{hstack, tag, vstack},
    hub,
    thread::{Subject, Target, ThreadPage, Writing, model::short},
};

/// A comment on lines that waits for its review. It stays with the commit whose lines the user saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Draft {
    #[serde(default)]
    pub commit: String,
    #[serde(flatten)]
    pub at: LineComment,
}

/// What to send for a review: comments on older commits go before it, because GitHub takes one commit each.
fn sendings(verdict: Verdict, body: String, head: &str, drafts: Vec<Draft>) -> Vec<Edit> {
    let mut groups: Vec<(String, Vec<LineComment>)> = vec![];
    for Draft { commit, at } in drafts {
        match groups.iter_mut().find(|(c, _)| *c == commit) {
            Some((_, comments)) => comments.push(at),
            None => groups.push((commit, vec![at])),
        }
    }
    let now = groups.iter().position(|(c, _)| c == head).map(|i| groups.remove(i).1).unwrap_or_default();
    let review = |verdict, body, commit, comments| Edit::Review { verdict, body, commit, comments };
    let mut all: Vec<Edit> =
        groups.into_iter().map(|(commit, at)| review(Verdict::Comment, String::new(), commit, at)).collect();
    if verdict != Verdict::Comment || !body.is_empty() || !now.is_empty() {
        all.push(review(verdict, body, head.into(), now));
    }
    all
}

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

    /// Shows the form, if it doesn't show yet.
    pub(in crate::thread) fn open_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.as_ref().is_some_and(|s| s.review.is_none()) {
            self.toggle_review(window, cx);
        }
    }

    /// Whether the text field for the whole review has the focus.
    pub(in crate::thread) fn is_reviewing(&self, window: &Window, cx: &App) -> bool {
        let form = self.files.as_ref().and_then(|s| s.review.as_ref());
        form.is_some_and(|f| f.text.focus_handle(cx).is_focused(window))
    }

    /// What a review still needs. GitHub wants a reason, except for an approval.
    fn missing(&self, form: &ReviewForm, cx: &App) -> Option<&'static str> {
        let reason = match form.verdict {
            Verdict::RequestChanges => "A request for changes needs a summary.",
            _ => "Write a summary, or comment on a line first.",
        };
        (!self.can_submit(form, cx)).then_some(reason)
    }

    fn can_submit(&self, form: &ReviewForm, cx: &App) -> bool {
        let said = !form.text.read(cx).value().trim().is_empty();
        let head = self.shown_head();
        let drafts = self.files.as_ref().map_or(&[][..], |s| &s.drafts);
        said || match form.verdict {
            Verdict::Approve => true,
            Verdict::Comment => !drafts.is_empty() || self.model.pending_count > 0,
            Verdict::RequestChanges if self.model.reviewing => false,
            // Comments on older commits go out as reviews of their own.
            Verdict::RequestChanges => drafts.iter().any(|d| d.commit == head),
        }
    }

    pub(in crate::thread) fn submit_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.clone().focus(window, cx);
        // Not of something newer that the user hasn't seen.
        let head = self.shown_head().to_string();
        if !self.files.as_ref().and_then(|s| s.review.as_ref()).is_some_and(|form| self.can_submit(form, cx)) {
            return;
        }
        let Some(state) = &mut self.files else { return };
        let Some(form) = state.review.take() else { return };
        let comments = std::mem::take(&mut state.drafts);
        let body = form.text.read(cx).value().trim().to_string();
        let edits = match self.has_review(cx) {
            true => self.submittings(form.verdict, body, &head, comments, cx),
            false => sendings(form.verdict, body, &head, comments),
        };
        for edit in edits {
            self.act(edit, cx);
        }
        self.keep_review(cx);
        self.arrange(cx);
    }

    /// What submits the review on GitHub, with everything that only waited here.
    fn submittings(
        &mut self,
        verdict: Verdict,
        body: String,
        head: &str,
        drafts: Vec<Draft>,
        cx: &mut Context<Self>,
    ) -> Vec<Edit> {
        // A comment that is being changed goes out as it is typed now.
        if matches!(&self.writing, Some(Writing { on: Target::Pending(_), .. })) {
            self.save_pending(cx);
        }
        let (now, older): (Vec<_>, Vec<_>) = drafts.into_iter().partition(|d| d.commit == head);
        let count = self.count_pending(cx) + now.len() as u64;
        for Draft { commit, mut at } in now {
            let body = std::mem::take(&mut at.body);
            self.add_pending(PendingOn::Lines(at), commit, body, cx);
        }
        let submit = PendingChange::Submit { verdict, body, commit: head.into(), count };
        // GitHub allows one review at a time, so comments on older commits follow it.
        std::iter::once(Edit::Pending(submit)).chain(sendings(Verdict::Comment, String::new(), head, older)).collect()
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
        let name = draft.at.path.rsplit('/').next().unwrap_or_default();
        let mut place = match draft.at.start_line.filter(|start| *start < draft.at.line) {
            Some(start) => format!("{name}:{start}-{}", draft.at.line),
            None => format!("{name}:{}", draft.at.line),
        };
        if draft.commit != self.shown_commit() {
            place += &format!(" in {}", short(&draft.commit));
        }
        let place = div().text_size(px(12.)).text_color(color(p.fg_muted)).child(place);
        let head = hstack(8.)
            .child(tag("Pending", p.fg_attention, p.border_attention_muted))
            .child(place)
            .child(div().flex_1());
        let card = vstack(4.)
            .max_w(px(760.))
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_attention_muted))
            .bg(color(p.bg_default))
            .child(head.child(remove))
            .child(div().child(draft.at.body.clone()));
        self.hanging(cx).child(card).into_any_element()
    }

    pub(super) fn review_form(&self, form: &ReviewForm, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let own = self.model.author().is_some_and(|a| a.id == self.subject.account);
        let drafts = self.files.as_ref().map_or(0, |s| s.drafts.len()) + self.model.pending_count as usize;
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .children(self.missing(form, cx)),
                    )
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

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn draft(commit: &str, body: &str) -> Draft {
        let at = serde_json::json!({ "path": "a.rs", "line": 3, "side": "RIGHT", "body": body });
        Draft { commit: commit.into(), at: serde_json::from_value(at).unwrap() }
    }

    fn sent(edits: Vec<Edit>) -> Vec<(Verdict, String, Vec<String>)> {
        let one = |edit| match edit {
            Edit::Review { verdict, commit, comments, .. } => {
                (verdict, commit, comments.into_iter().map(|c| c.body).collect())
            }
            _ => panic!("only reviews"),
        };
        edits.into_iter().map(one).collect()
    }

    #[test]
    fn comments_go_out_with_the_commit_they_were_written_on() {
        let drafts = vec![draft("old", "1"), draft("new", "2"), draft("old", "3")];
        let got = sent(sendings(Verdict::Approve, String::new(), "new", drafts));
        let old = (Verdict::Comment, "old".to_string(), vec!["1".to_string(), "3".into()]);
        assert_eq!(got, [old, (Verdict::Approve, "new".into(), vec!["2".into()])]);
        // GitHub refuses an empty review.
        let got = sent(sendings(Verdict::Comment, String::new(), "new", vec![draft("old", "1")]));
        assert_eq!(got, [(Verdict::Comment, "old".into(), vec!["1".into()])]);
    }

    #[test]
    fn drafts_of_older_versions_are_read() {
        let saved = r#"[{"path":"a.rs","line":3,"side":"RIGHT","body":"x"}]"#;
        let read: Vec<Draft> = serde_json::from_str(saved).unwrap();
        assert_eq!(read, [draft("", "x")]);
        let again: Vec<Draft> = serde_json::from_str(&serde_json::to_string(&[draft("c", "x")]).unwrap()).unwrap();
        assert_eq!(again, [draft("c", "x")]);
    }
}
