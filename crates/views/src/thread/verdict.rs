//! What can still be done about a submitted review: dismissing it, and committing what it suggests in one go.

use github::graph::LatestReview;
use gpui_kit::{prelude::*, *};
use sync::{Edit, Suggestion};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Octicon, PopupMenuItem, Textarea, TextareaState,
    Tooltip, WindowExt, color,
};

use super::ThreadPage;
use crate::bits::{hstack, icon_button, vstack};

fn overlap(a: &Suggestion, b: &Suggestion) -> bool {
    a.path == b.path && a.from <= b.to && b.from <= a.to
}

impl ThreadPage {
    /// A protected branch can still say no.
    pub(super) fn can_dismiss(&self) -> bool {
        self.can_write() && self.model.pull.as_ref().is_some_and(|pull| pull.is_open())
    }

    pub(super) fn verdict_menu(&self, review: u64, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        Button::new(("verdict", review)).ghost().small().icon(Octicon::KebabHorizontal).tooltip("More").dropdown_menu(
            move |menu, _, _| {
                let view = view.clone();
                menu.item(PopupMenuItem::new("Dismiss review…").danger().on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.ask_dismiss(review, window, cx));
                }))
            },
        )
    }

    pub(super) fn dismiss_button(
        &self,
        review: &LatestReview,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let id = review.database_id?;
        if !self.can_dismiss() || !matches!(review.state.as_str(), "APPROVED" | "CHANGES_REQUESTED") {
            return None;
        }
        let button = icon_button(("dismiss", index), Octicon::X, "Dismiss review", cx.palette())
            .size(px(24.))
            .tooltip(|window, cx| Tooltip::new("Dismiss review").build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.ask_dismiss(id, window, cx)));
        Some(button)
    }

    /// GitHub wants a reason, and shows it to everyone.
    pub(super) fn ask_dismiss(&mut self, review: u64, window: &mut Window, cx: &mut Context<Self>) {
        let reason = cx.new(|cx| TextareaState::new(window, cx).placeholder("Why doesn't it count any more?").rows(3));
        reason.update(cx, |reason, cx| reason.focus(window, cx));
        let title = match self.model.reviewers.get(&review) {
            Some(who) => format!("Dismiss the review by {who}?"),
            None => "Dismiss this review?".into(),
        };
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let p = cx.palette();
            let said = !reason.read(cx).value().trim().is_empty();
            let go = {
                let (view, reason) = (view.clone(), reason.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let message = reason.read(cx).value().trim().to_string();
                    if message.is_empty() {
                        return;
                    }
                    window.close_dialog(cx);
                    let _ = view.update(cx, |this, cx| this.act(Edit::Dismiss { review, message }, cx));
                }
            };
            let buttons = hstack(8.)
                .justify_end()
                .child(Button::new("keep-review").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(Button::new("dismiss-review").danger().label("Dismiss review").disabled(!said).on_click(go));
            let warning = "It stays in the conversation, but its verdict doesn't count any more. This can't be undone.";
            let inner = vstack(16.)
                .py(px(8.))
                .child(div().text_color(color(p.fg_muted)).child(warning))
                .child(Textarea::new(&reason).aria_label("Reason"))
                .child(buttons);
            dialog.title(title.clone()).w(px(460.)).child(inner)
        });
    }

    /// The suggestions of the batch that can still be committed.
    fn batched(&self) -> Vec<Suggestion> {
        let open = |item: &&Suggestion| {
            let has = |t: &&super::model::LineThread| {
                t.posts.iter().any(|p| p.on == Some(sync::Remark::ReviewComment(item.comment)))
            };
            let thread = self.model.threads.iter().find(has);
            thread.is_some_and(|t| !t.resolved && !t.outdated) && !self.model.committing.contains(&item.comment)
        };
        self.batch.iter().filter(open).cloned().collect()
    }

    pub(super) fn batch_buttons(
        &self,
        item: Suggestion,
        block: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let batch = self.batched();
        let inside = batch.contains(&item);
        let clash = !inside && batch.iter().any(|other| overlap(other, &item));
        let commit = (inside && batch.len() > 1).then(|| {
            Button::new(("commit-batch", block))
                .small()
                .primary()
                .label(format!("Commit {} suggestions", batch.len()))
                .on_click(cx.listener(|this, _, window, cx| this.confirm_batch(window, cx)))
        });
        let toggle = Button::new(("batch", block))
            .small()
            .label(if inside { "Remove from batch" } else { "Add to batch" })
            .disabled(clash)
            .when(clash, |b| b.tooltip("The batch already changes these lines"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.batch = this.batched();
                match this.batch.iter().position(|other| *other == item) {
                    Some(at) => drop(this.batch.remove(at)),
                    None => this.batch.push(item.clone()),
                }
                this.arrange(cx);
            }));
        hstack(8.).children(commit).child(toggle)
    }

    fn confirm_batch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (items, head) = (self.batched(), self.model.sha().to_string());
        let Some(first) = items.first() else { return };
        let mut paths: Vec<&str> = items.iter().map(|item| item.path.as_str()).collect();
        paths.sort_unstable();
        paths.dedup();
        let about = format!(
            "One commit on the branch {} of {} changes {}. It is called “Apply suggestions from code review”.",
            first.branch,
            first.repo,
            paths.join(", ")
        );
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, items, head) = (view.clone(), items.clone(), head.clone());
            dialog
                .title(format!("Commit {} suggestions?", items.len()))
                .description(about.clone())
                .show_cancel(true)
                .ok_text("Commit")
                .on_ok(move |_, _, cx| {
                    let edit = Edit::SuggestAll { items: items.clone(), head: head.clone() };
                    let _ = view.update(cx, |this, cx| {
                        this.batch.clear();
                        this.act(edit, cx);
                    });
                    true
                })
        });
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn only_suggestions_for_the_same_lines_of_a_file_clash() {
        let item = |path: &str, from, to| Suggestion {
            comment: 1,
            thread: None,
            repo: "o/r".into(),
            branch: "b".into(),
            path: path.into(),
            commit: "c".into(),
            from,
            to,
            text: None,
            message: String::new(),
        };
        let first = item("a", 3, 5);
        assert!(overlap(&first, &item("a", 5, 9)) && overlap(&item("a", 1, 3), &first));
        assert!(!overlap(&first, &item("a", 6, 6)) && !overlap(&first, &item("b", 3, 5)));
    }
}
