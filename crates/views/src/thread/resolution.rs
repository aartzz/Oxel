//! Prepare a separate checkout for the local conflict editor.
use super::{ThreadPage, branch};
use crate::{Route, bits::hstack, hub, local::util::describe_git_error};
use git::{Prepared, PullTarget, Repo};
use gpui_kit::{prelude::*, *};
use std::path::PathBuf;
use ui::Button;

#[derive(Default)]
pub(super) struct State {
    waiting: bool,
    progress: Option<&'static str>,
    error: Option<String>,
}

fn allowed(fork: bool, author: bool, edits: bool, push: bool) -> bool {
    if fork { author || (edits && push) } else { push }
}

impl ThreadPage {
    fn resolution_target(&self) -> Option<PullTarget> {
        let pull = self.model.pull.as_ref().filter(|p| p.is_open())?;
        let extra = self.model.extra.pull_request.as_ref();
        let conflict = extra.is_some_and(|e| e.mergeable == "CONFLICTING" || e.merge_state_status == "DIRTY")
            || pull.mergeable_state == "dirty"
            || pull.mergeable == Some(false);
        let head_repo = &pull.head.repo.as_ref()?.full_name;
        if !conflict
            || pull.head.name.is_empty()
            || pull.base.name.is_empty()
            || head_repo.is_empty()
            || head_repo.starts_with('/')
        {
            return None;
        }
        let account = self.subject.account;
        let author = pull.user.as_ref().is_some_and(|u| account != 0 && u.id == account)
            || extra.is_some_and(|e| e.viewer_did_author);
        let fork = !head_repo.eq_ignore_ascii_case(&self.subject.repo);
        allowed(fork, author, pull.maintainer_can_modify, self.can_push()).then(|| PullTarget {
            repo: self.subject.repo.clone(),
            account,
            number: self.subject.number,
            base: pull.base.name.clone(),
            head_repo: head_repo.clone(),
            head: pull.head.name.clone(),
        })
    }

    pub(super) fn clone_ready(&mut self, cx: &mut Context<Self>) {
        if self.resolution.waiting && hub(cx).read(cx).clone_of(&self.subject.repo).is_some() {
            self.resolution.waiting = false;
            let route =
                Route::Pull { repo: self.subject.repo.clone(), number: self.subject.number, tab: Default::default() };
            hub(cx).clone().update(cx, |h, cx| h.open(self.subject.account, route, false, cx));
            self.resolve_here(cx);
        }
        cx.notify();
    }

    fn resolve_here(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.resolution_target() else { return };
        let clone = hub(cx).read(cx).clone_of(&target.repo).map(|c| c.path.clone());
        self.resolution.error = None;
        let Some(path) = clone else {
            self.resolution.waiting = true;
            hub(cx).clone().update(cx, |h, cx| {
                h.clone_prefill = Some(format!("https://github.com/{}.git", target.repo));
                h.open(0, Route::Clones, false, cx);
            });
            cx.notify();
            return;
        };
        self.resolution.progress = Some("Fetching both branches and merging the base in a worktree…");
        cx.notify();
        let work = cx.background_spawn(async move {
            let beside = branch::beside(&path, &target.branch());
            Repo::open(path)?.prepare_resolution(target, &beside)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.resolution.progress = None;
                match result {
                    Ok(prepared) => hub(cx).clone().update(cx, |h, cx| {
                        let blocked = matches!(prepared, Prepared::Busy(_));
                        let (Prepared::Busy(path) | Prepared::Open(path)) = prepared;
                        h.blocked_tree = blocked.then(|| path.clone());
                        h.open(0, Route::Local { path }, false, cx);
                    }),
                    Err(git::GitError::Changed(why)) => this.resolution.error = Some(why),
                    Err(e) => this.resolution.error = Some(describe_git_error(&e).0),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn resolve_control(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hub = hub(cx).read(cx);
        let row = hstack(8.).p(px(16.)).children(self.resolution.error.clone().map(|why| div().flex_1().child(why)));
        if let Some(words) = self.resolution.progress {
            return Some(row.child(words).into_any_element());
        }
        if let Some((target, path, tip)) = hub.pushed_resolutions.iter().find(|(t, _, _)| {
            t.account == self.subject.account && t.repo == self.subject.repo && t.number == self.subject.number
        }) {
            let (path, tip, branch) = (path.clone(), tip.clone(), target.branch());
            return Some(
                row.child(div().flex_1().child(format!("Pushed from {}.", path.display())))
                    .child(Button::new("remove-resolution").small().label("Remove worktree").on_click(cx.listener(
                        move |this, _, _, cx| this.remove_resolution(path.clone(), branch.clone(), tip.clone(), cx),
                    )))
                    .into_any_element(),
            );
        }
        if self.resolution_target().is_none() {
            return self.resolution.error.as_ref().map(|_| row.into_any_element());
        }
        Some(
            row.child(
                Button::new("resolve-here")
                    .small()
                    .label("Resolve in Oxel")
                    .on_click(cx.listener(|this, _, _, cx| this.resolve_here(cx))),
            )
            .when(self.resolution.waiting, |d| d.child("Waiting for the clone…"))
            .into_any_element(),
        )
    }

    fn remove_resolution(&mut self, path: PathBuf, branch: String, tip: String, cx: &mut Context<Self>) {
        self.resolution.progress = Some("Removing the worktree…");
        self.resolution.error = None;
        cx.notify();
        let folder = path.clone();
        let work = cx.background_spawn(async move {
            let tree = Repo::open(&folder)?;
            let head = tree.head()?;
            if head.branch != Some(branch) || head.oid != Some(tip) || !tree.unsaved()?.ignored.is_empty() {
                return Err(git::GitError::Changed(
                    "The worktree changed or contains ignored files. Review it before removing it.".into(),
                ));
            }
            let main = tree
                .worktrees()?
                .into_iter()
                .find(|w| w.main)
                .ok_or_else(|| git::GitError::NotFound("Main checkout".into()))?;
            Repo::open(main.path)?.remove_worktree(folder, false)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.resolution.progress = None;
                match result {
                    Ok(_) => hub(cx).clone().update(cx, |h, cx| {
                        h.pushed_resolutions.retain(|(_, p, _)| p != &path);
                        h.clones.retain(|c| c.path != path);
                        cx.emit(crate::ClonesChanged);
                        cx.emit(crate::CloneGone(path));
                    }),
                    Err(git::GitError::Changed(why)) => this.resolution.error = Some(why),
                    Err(e) => this.resolution.error = Some(describe_git_error(&e).0),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::allowed;
    #[test]
    fn only_people_allowed_to_push_get_the_offer() {
        assert!(!allowed(false, true, true, false));
        assert!(allowed(false, false, false, true));
        assert!(!allowed(true, false, false, true));
        assert!(!allowed(true, false, true, false));
        assert!(allowed(true, true, false, false));
        assert!(allowed(true, false, true, true));
    }
}
