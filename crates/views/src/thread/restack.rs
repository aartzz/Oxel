use super::{ThreadPage, branch, stack::entries_top_to_bottom};
use crate::{Route, hub};
use gpui_kit::{prelude::*, *};
use std::path::PathBuf;
use ui::{Button, WindowExt};

#[derive(Default)]
pub(super) struct State {
    checked: Option<(PathBuf, Vec<String>, String)>,
    busy: bool,
    stale: bool,
    error: Option<String>,
}
impl ThreadPage {
    fn layers(&self) -> Option<(String, Vec<String>)> {
        if !self.can_push() {
            return None;
        }
        let stack = self.stack()?;
        let pulls = entries_top_to_bottom(stack);
        if pulls.len() != stack.entries.nodes.len() {
            return None;
        }
        let mut open = pulls.into_iter().rev().filter(|p| p.state == "OPEN");
        let first = open.next()?;
        let mut names = vec![first.head_ref_name.clone()];
        for pr in open {
            if names.last() != Some(&pr.base_ref_name) {
                return None;
            }
            names.push(pr.head_ref_name.clone());
        }
        (names.len() > 1).then(|| (first.base_ref_name.clone(), names))
    }
    pub(super) fn check_stack(&mut self, cx: &mut Context<Self>) {
        let Some((_, names)) = self.layers() else { return };
        let repo = self.subject.repo.clone();
        let Some(path) = hub(cx).read(cx).clone_of(&repo).map(|c| c.path.clone()) else { return };
        let key =
            (path.clone(), names.clone(), self.model.pull.as_ref().map(|p| p.head.sha.clone()).unwrap_or_default());
        if self.restack.busy || self.restack.checked.as_ref() == Some(&key) {
            return;
        }
        self.restack = State { busy: true, checked: Some(key), ..Default::default() };
        let job = cx.background_spawn(async move { git::Repo::open(path)?.stack_stale(&repo, &names) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.restack.busy = false;
                match result {
                    Ok(stale) => this.restack.stale = stale,
                    Err(e) => this.restack.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach()
    }
    pub(super) fn restack_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (base, names) = self.layers()?;
        let repo = self.subject.repo.clone();
        let Some(path) = hub(cx).read(cx).clone_of(&repo).map(|c| c.path.clone()) else {
            return Some(
                Button::new("clone-stack")
                    .label("Clone to check stack…")
                    .on_click(move |_, _, cx| {
                        hub(cx).clone().update(cx, |h, cx| {
                            h.clone_prefill = Some(format!("https://github.com/{repo}.git"));
                            h.open(0, Route::Clones, false, cx)
                        });
                    })
                    .into_any_element(),
            );
        };
        if self.restack.busy {
            return Some(div().child("Working on stack…").into_any_element());
        }
        if !self.restack.stale || self.restack.error.is_some() {
            return Some(
                Button::new("check-stack")
                    .label(self.restack.error.clone().map_or("Check stack".into(), |e| format!("{e} Retry")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.restack.checked = None;
                        this.check_stack(cx);
                        cx.notify()
                    }))
                    .into_any_element(),
            );
        }
        let description = format!(
            "This rewrites commits on {} branches ({}) onto {base} in a separate worktree. Review before pushing.",
            names.len(),
            names.join(", ")
        );
        let button = Button::new("rebase-stack").label("Rebase the stack");
        Some(
            button
                .on_click(cx.listener(move |_, _, window, cx| {
                    let view = cx.weak_entity();
                    let args = (path.clone(), repo.clone(), base.clone(), names.clone());
                    let description = description.clone();
                    window.open_alert_dialog(cx, move |dialog, _, _| {
                        let (path, repo, base, names) = args.clone();
                        let view = view.clone();
                        dialog
                            .title("Rebase the stack?")
                            .description(description.clone())
                            .show_cancel(true)
                            .ok_text("Rebase")
                            .on_ok(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.start_stack(path.clone(), repo.clone(), base.clone(), names.clone(), cx)
                                });
                                true
                            })
                    });
                }))
                .into_any_element(),
        )
    }
    fn start_stack(&mut self, path: PathBuf, repo: String, base: String, names: Vec<String>, cx: &mut Context<Self>) {
        self.restack.busy = true;
        cx.notify();
        let job = cx.background_spawn(async move {
            let beside = branch::beside(&path, &format!("stack-{}", store::now()));
            git::Repo::open(path)?.rebase_stack(&repo, &base, &names, &beside).map(|_| beside)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.restack.busy = false;
                match result {
                    Ok(path) => hub(cx).clone().update(cx, |h, cx| h.open(0, Route::Local { path }, false, cx)),
                    Err(e) => this.restack.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach()
    }
}
