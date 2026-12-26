//! Editing the lines of a hunk, saved to the file.

use std::sync::Arc;

use git::{GitError, HunkText, Repo, hunk_text};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, InputEvent, Textarea, TextareaState, WindowExt, color};

use super::{BusyOp, LocalPage, changes::raw_line_index, gone::Gone, util::describe_git_error};
use crate::bits::{hstack, vstack};

impl LocalPage {
    pub(super) fn ask_edit(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some((path, false, false))) = (self.repo.clone(), self.changes.selected.clone()) else {
            return;
        };
        let Some(raw) = self.changes.diff.as_ref().and_then(|diff| raw_line_index(diff, row)) else { return };
        let patch = self.changes.diff_patch.clone();
        let Some(HunkText { first_line, text }) = hunk_text(&patch, raw) else {
            let words = "These lines can’t be edited here. Use your editor for this file.";
            return self.set_plain_error(words.into(), cx);
        };
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 18).default_value(text.clone()));
        // A field that changes what it gets would change the file too.
        if input.read(cx).value().as_ref() != text {
            let words = "These lines can’t be edited here. Use your editor for this file.";
            return self.set_plain_error(words.into(), cx);
        }
        let title = format!("Edit {path} from line {first_line}");
        let page = cx.weak_entity();
        let form = cx.new(|cx| {
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            Edit { page, repo, path, patch, row: raw, text, input: input.clone(), saving: false, problem: None }
        });
        window.open_dialog(cx, move |dialog, _, _| dialog.title(title.clone()).w(px(760.)).child(form.clone()));
        input.update(cx, |input, cx| input.focus(window, cx));
    }
}

struct Edit {
    page: WeakEntity<LocalPage>,
    repo: Arc<Repo>,
    path: String,
    patch: String,
    /// Of the hunk's header, in the patch.
    row: usize,
    /// As it is in the file.
    text: String,
    input: Entity<TextareaState>,
    saving: bool,
    problem: Option<String>,
}

impl Edit {
    /// Closes only when it worked, so that nothing typed is lost.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let started = self.page.update(cx, |page, cx| {
            let free = page.busy.is_none();
            if free {
                page.busy = Some(BusyOp::Edit);
                cx.notify();
            }
            free
        });
        if !started.unwrap_or(false) {
            return;
        }
        (self.saving, self.problem) = (true, None);
        cx.notify();
        let (repo, path, patch, row) = (self.repo.clone(), self.path.clone(), self.patch.clone(), self.row);
        let work = cx.background_spawn(async move { repo.edit_hunk(&path, &patch, row, &text) });
        let page = self.page.clone();
        cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            // The page first: the dialog may be gone.
            let result = page.update(cx, |page, cx| {
                page.busy = None;
                let result = done.map(|gone| {
                    page.changes.picker.clear();
                    *page.gone.lock().unwrap() = Some(Gone::Edited(gone));
                });
                page.refresh(cx);
                cx.notify();
                result
            });
            let Ok(result) = result else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(()) => window.close_dialog(cx),
                    Err(GitError::Changed(_)) => {
                        this.problem = Some(
                            "The file changed since these lines were shown, so nothing was saved. Copy what you \
                             typed, close this and edit the lines again."
                                .into(),
                        );
                    }
                    Err(why) => this.problem = Some(describe_git_error(&why).0),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Edit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let look = cx.look();
        let same = self.input.read(cx).value().as_ref() == self.text;
        let field = div()
            .font_family(look.code_font.clone())
            .font_features(look.code_features())
            .text_size(look.code_size)
            .child(Textarea::new(&self.input).aria_label("Lines").disabled(self.saving));
        let words = "This changes the file. Nothing is staged.";
        vstack(12.)
            .child(field)
            .children(self.problem.clone().map(|why| div().text_color(color(p.fg_danger)).child(why)))
            .child(
                hstack(8.)
                    .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(color(p.fg_muted)).child(words))
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        Button::new("save-lines")
                            .primary()
                            .label("Save")
                            .loading(self.saving)
                            .disabled(self.saving || same)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
