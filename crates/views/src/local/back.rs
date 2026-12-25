//! Putting a branch back where it was, and bringing back closed stashes.

use super::{
    BusyOp, LocalPage,
    remotes::{counted, listed},
};
use crate::releases::{Field, ask_for};
use git::{LostCommit, Position, Stash};
use gpui_kit::{prelude::*, *};
use ui::WindowExt;

/// What the dialog says before a branch moves. `leaves` are the commits that it loses.
fn leaving(branch: &str, here: bool, leaves: &[String]) -> String {
    let mut text = match leaves.len() {
        0 => format!("No commit leaves {branch}."),
        n => format!("{} {branch}: {}.", counted(n, "commit leaves", "commits leave"), listed(leaves, 5)),
    };
    if here {
        text += " What you haven't committed stays, and a snapshot of it is taken first.";
    }
    text + "\n\nUndo brings the branch back to where it is now. Nothing changes on GitHub until you push."
}

impl LocalPage {
    /// Reads which commits the branch would lose, then asks. `now` is where the list showed it.
    pub(super) fn ask_go_back(
        &mut self,
        branch: String,
        now: String,
        to: Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = self.status.as_ref().is_some_and(|s| s.head.branch.as_ref() == Some(&branch));
        let (from, back) = (now.clone(), to.oid.clone());
        let then = move |leaves: Vec<String>, window: &mut Window, cx: &mut Context<Self>| {
            let view = cx.weak_entity();
            let text = leaving(&branch, here, &leaves);
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let (view, branch, now, oid) = (view.clone(), branch.clone(), now.clone(), to.oid.clone());
                dialog
                    .title(format!("Go back to “{}”?", crate::bits::one_line(&to.subject)))
                    .description(text.clone())
                    .show_cancel(true)
                    .ok_text("Go back")
                    .on_ok(move |_, _, cx| {
                        let (branch, now, oid) = (branch.clone(), now.clone(), oid.clone());
                        let go = move |repo: &git::Repo| repo.go_back(&branch, &now, &oid);
                        let _ = view.update(cx, |this, cx| this.run_mutation(BusyOp::Operation, true, go, cx));
                        true
                    })
            });
        };
        self.look_first(BusyOp::Operation, move |repo| repo.leaves(&from, &back), then, window, cx);
    }

    /// A new branch on a commit that is only known by its id.
    pub(super) fn ask_branch_at(
        &mut self,
        oid: String,
        title: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let go = move |values: &[String], cx: &mut App| {
            let name = values.first().cloned().unwrap_or_default();
            if name.is_empty() {
                return Some("Give the branch a name.");
            }
            let oid = oid.clone();
            let _ = view.update(cx, |this, cx| {
                this.run_mutation(BusyOp::Branch, false, move |repo| repo.create_branch(&name, Some(&oid), false), cx)
            });
            None
        };
        let field = Field { label: "New branch", hint: "found-again", value: String::new() };
        ask_for(title, "Create branch", vec![field], go, window, cx);
    }

    /// Puts it back into the list of stashes. The files stay as they are.
    pub(super) fn reopen_stash(&mut self, lost: &LostCommit, cx: &mut Context<Self>) {
        let stash = Stash { index: 0, oid: lost.oid.clone(), message: lost.subject.clone(), time: lost.time };
        self.run_mutation(BusyOp::Stash, false, move |repo| repo.stash_restore(&stash), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::leaving;
    use core::prelude::v1::test;

    #[test]
    fn the_dialog_names_the_commits_that_leave() {
        let text = leaving("main", true, &["Fix login".into(), "Add tests".into()]);
        assert!(text.starts_with("2 commits leave main: Fix login, Add tests. What you haven't"), "{text}");
        let text = leaving("topic", false, &[]);
        assert!(text.starts_with("No commit leaves topic.\n\nUndo"), "{text}");
    }
}
