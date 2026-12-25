//! Taking a remote, worktree or stash away, and the banner that brings it back.

use std::sync::{Arc, Mutex};

use git::{RemovedRemote, RemovedWorktree, Repo};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Octicon, color, octicon};

use super::{BusyOp, LocalPage, remotes::gone_words, util::display_path};
use crate::bits::hstack;

#[derive(Debug, Clone)]
pub(crate) enum Gone {
    Remote(RemovedRemote),
    Pruned(RemovedRemote),
    Worktree(RemovedWorktree),
    Stash(git::Stash),
    Tag(git::Tag),
    Changes(git::Discarded),
    Edited(git::Discarded),
    Applied(git::AppliedChanges),
}

impl Gone {
    fn words(&self) -> String {
        match self {
            Self::Remote(removed) => gone_words(removed, true),
            Self::Pruned(removed) => gone_words(removed, false),
            Self::Stash(s) => format!("Dropped the stash \"{}\".", s.message),
            Self::Tag(t) => format!("Deleted the tag {}.", t.name),
            Self::Changes(gone) => {
                let paths: Vec<&str> = gone.paths().collect();
                format!("Discarded changes in {}.", paths.join(", "))
            }
            Self::Edited(gone) => format!("Edited {}.", gone.paths().collect::<Vec<_>>().join(", ")),
            Self::Worktree(removed) => format!("Removed the worktree {}.", display_path(&removed.path)),
            Self::Applied(applied) => {
                if applied.conflicts {
                    "The patch is applied. Some files have conflicts.".into()
                } else {
                    "The patch is applied.".into()
                }
            }
        }
    }

    fn bring_back(&self, repo: &Repo) -> git::Result<()> {
        match self {
            Self::Remote(removed) | Self::Pruned(removed) => repo.restore_remote(removed),
            Self::Stash(s) => repo.stash_restore(s),
            Self::Tag(t) => repo.restore_tag(t),
            Self::Changes(gone) | Self::Edited(gone) => repo.undo_discard(gone),
            Self::Worktree(removed) => repo.restore_worktree(removed),
            Self::Applied(applied) => repo.take_back_changes(applied),
        }
    }
}

/// The last thing that was taken away. Git's thread writes it, the page reads it.
pub(crate) type LastGone = Arc<Mutex<Option<Gone>>>;

impl LocalPage {
    /// Takes something away and remembers it for `Undo`.
    pub(super) fn take_away(
        &mut self,
        op: BusyOp,
        away: impl FnOnce(&Repo) -> git::Result<Gone> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let last = self.gone.clone();
        let run = move |repo: &Repo| {
            let gone = away(repo)?;
            *last.lock().unwrap() = Some(gone);
            Ok(())
        };
        self.run_mutation(op, false, run, cx);
    }

    fn bring_back(&mut self, cx: &mut Context<Self>) {
        let last = self.gone.clone();
        let run = move |repo: &Repo| {
            let Some(gone) = last.lock().unwrap().clone() else { return Ok(()) };
            gone.bring_back(repo)?;
            *last.lock().unwrap() = None;
            Ok(())
        };
        self.run_mutation(BusyOp::Undo, false, run, cx);
    }

    /// An applied patch can only be taken back while nothing else happened. Everything else stays until it's dismissed.
    pub(super) fn forget_applied(&self, op: &BusyOp) {
        let mut last = self.gone.lock().unwrap();
        if *op != BusyOp::Undo && matches!(*last, Some(Gone::Applied(_))) {
            *last = None;
        }
    }

    /// Reads something in the background before a question can be asked.
    pub(super) fn look_first<T: Send + 'static>(
        &mut self,
        op: BusyOp,
        look: impl FnOnce(&Repo) -> git::Result<T> + Send + 'static,
        then: impl FnOnce(T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone().filter(|_| self.busy.is_none()) else { return };
        self.busy = Some(op);
        self.error = None;
        cx.notify();
        let work = cx.background_spawn(async move { look(&repo) });
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match found {
                    Ok(found) => then(found, window, cx),
                    Err(e) => this.set_git_error(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_gone_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        let words = self.gone.lock().unwrap().as_ref()?.words();
        let p = cx.palette();
        let undo = Button::new("bring-back")
            .small()
            .label("Undo")
            .loading(self.busy == Some(BusyOp::Undo))
            .disabled(self.busy.is_some())
            .on_click(cx.listener(|this, _, _, cx| this.bring_back(cx)));
        let close =
            Button::new("leave-gone").small().ghost().icon(Octicon::X).accessibility_label("Dismiss undo").on_click(
                cx.listener(|this, _, _, cx| {
                    *this.gone.lock().unwrap() = None;
                    cx.notify();
                }),
            );
        let banner = hstack(8.)
            .px(px(16.))
            .py(px(6.))
            .bg(color(p.bg_accent_muted))
            .border_b_1()
            .border_color(color(p.border_accent_muted))
            .child(octicon(Octicon::History, p.fg_accent))
            .child(div().flex_1().min_w_0().child(words))
            .child(undo)
            .child(close);
        Some(banner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn banner_names_the_dropped_stash() {
        let stash = git::Stash { index: 2, oid: "abc".into(), message: "draft".into(), time: 0 };
        assert_eq!(Gone::Stash(stash).words(), "Dropped the stash \"draft\".");
    }

    #[test]
    fn banner_names_the_deleted_tag() {
        let tag = git::Tag {
            name: "v1".into(),
            oid: "1234567".into(),
            object: "abcdef0".into(),
            message: None,
            signed: false,
            time: 0,
        };
        assert_eq!(Gone::Tag(tag).words(), "Deleted the tag v1.");
    }
}
