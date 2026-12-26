use std::{cell::RefCell, rc::Rc};

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Input, InputEvent, InputState, WindowExt, color};

use super::{BusyOp, LocalPage};
use crate::bits::{hstack, vstack};

pub(super) enum Prompt {
    Stash(String),
    Branch,
    NewList,
    RenameList(String),
}

pub(super) fn ask_name(
    prompt: Prompt,
    go: impl FnOnce(&mut LocalPage, String, &mut Context<LocalPage>) + 'static,
    window: &mut Window,
    cx: &mut Context<LocalPage>,
) {
    let required = !matches!(prompt, Prompt::Stash(_));
    let old = if let Prompt::RenameList(old) = &prompt { old.clone() } else { String::new() };
    let (title, words, action, hint) = match prompt {
        Prompt::Stash(words) => ("Stash changes", words, "Stash", "Name (optional)"),
        Prompt::Branch => (
            "Branch from this stash",
            "Makes a branch at the commit where this was stashed, switches to it and applies the stash there. \
             The stash is dropped then."
                .into(),
            "Create branch",
            "Branch name",
        ),
        Prompt::NewList => (
            "New changelist",
            ui::mac!("A group of changed files that you commit on its own. It's kept on this Mac.").into(),
            "Create",
            "Name",
        ),
        Prompt::RenameList(old) => ("Rename changelist", format!("“{old}” gets another name."), "Rename", "Name"),
    };
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(old));
    let page = cx.weak_entity();
    let go = RefCell::new(Some(go));
    let submit = Rc::new(
        move |page: &mut LocalPage, input: &Entity<InputState>, window: &mut Window, cx: &mut Context<LocalPage>| {
            let name = input.read(cx).value().trim().to_string();
            if page.busy.is_some() || (required && name.is_empty()) {
                return;
            }
            if let Some(go) = go.take() {
                go(page, name, cx);
                window.close_dialog(cx);
            }
        },
    );
    let enter = submit.clone();
    cx.subscribe_in(&input, window, move |this, input, event: &InputEvent, window, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            enter(this, input, window, cx);
        }
    })
    .detach();
    let focus = input.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let page = page.clone();
        let submit = submit.clone();
        let field = input.clone();
        let buttons = hstack(8.)
            .justify_end()
            .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("submit").primary().label(action).on_click(move |_, window, cx| {
                let _ = page.update(cx, |this, cx| submit(this, &field, window, cx));
            }));
        dialog.title(title).w(px(480.)).child(
            vstack(16.)
                .py(px(8.))
                .child(div().text_color(color(cx.palette().fg_muted)).child(words.clone()))
                .child(Input::new(&input).aria_label(hint))
                .child(buttons),
        )
    });
    window.defer(cx, move |window, cx| focus.update(cx, |input, cx| input.focus(window, cx)));
}

impl LocalPage {
    pub(super) fn ask_stash(
        &self,
        words: String,
        stash: impl FnOnce(&git::Repo, Option<&str>) -> git::Result<()> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ask_name(
            Prompt::Stash(words),
            move |this, name, cx| {
                this.changes.picker.clear();
                this.run_mutation(
                    BusyOp::Stash,
                    false,
                    move |repo| stash(repo, (!name.is_empty()).then_some(name.as_str())),
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn ask_stash_branch(&self, oid: String, window: &mut Window, cx: &mut Context<Self>) {
        ask_name(
            Prompt::Branch,
            move |this, name, cx| {
                this.refs.selected_stash = None;
                this.run_mutation(BusyOp::Branch, false, move |repo| repo.stash_branch(&oid, &name).map(drop), cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn ask_apply_files(&mut self, oid: String, window: &mut Window, cx: &mut Context<Self>) {
        let source = oid.clone();
        self.look_first(
            BusyOp::Stash,
            move |repo| repo.stash_files_in(&source),
            move |files, window, cx| {
                let page = cx.weak_entity();
                let files = files.into_iter().map(|f| (f.path, false)).collect();
                let form = cx.new(|_| ApplyFiles { page, oid, files });
                window.open_dialog(cx, move |dialog, _, _| {
                    dialog.title("Apply some files").w(px(560.)).child(form.clone())
                });
            },
            window,
            cx,
        );
    }
}

struct ApplyFiles {
    page: WeakEntity<LocalPage>,
    oid: String,
    files: Vec<(String, bool)>,
}

impl Render for ApplyFiles {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = vstack(6.).id("stash-files").max_h(px(300.)).overflow_y_scroll();
        for (i, (path, picked)) in self.files.iter().enumerate() {
            rows = rows.child(Checkbox::new(("stash-file", i)).label(path.clone()).checked(*picked).on_change(
                cx.listener(move |this, on: &bool, _, cx| {
                    this.files[i].1 = *on;
                    cx.notify();
                }),
            ));
        }
        let apply =
            Button::new("apply").primary().label("Apply").disabled(!self.files.iter().any(|(_, on)| *on)).on_click(
                cx.listener(|this, _, window, cx| {
                    let paths: Vec<_> = this.files.iter().filter(|(_, on)| *on).map(|(path, _)| path.clone()).collect();
                    let oid = this.oid.clone();
                    let _ = this.page.update(cx, |page, cx| {
                        if page.busy.is_some() || paths.is_empty() {
                            return;
                        }
                        page.run_mutation(
                            BusyOp::Stash,
                            false,
                            move |repo| {
                                let paths: Vec<_> = paths.iter().map(String::as_str).collect();
                                repo.stash_apply_files(&oid, &paths)
                            },
                            cx,
                        );
                        window.close_dialog(cx);
                    });
                }),
            );
        vstack(12.)
            .child(
                div()
                    .text_color(color(cx.palette().fg_muted))
                    .child("Only the selected files are applied. The stash is kept."),
            )
            .child(rows)
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(apply),
            )
    }
}
