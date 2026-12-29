//! How far a fork is from where it came from, and what to do about it.

use git::{GitError, Repo};
use gpui_kit::{prelude::*, *};
use serde::Deserialize;
use store::OutboxState;
use sync::{Action, repos as wants};
use ui::{ActiveLook, Button, Disableable, Octicon, color, octicon};

use crate::{
    How, Route,
    bits::{hstack, leads_to, vstack},
    hub,
    local::util::describe_git_error,
    refused,
    repos::git_address,
};

/// The two numbers of a comparison.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct Apart {
    pub ahead_by: u64,
    pub behind_by: u64,
}

impl Apart {
    /// "This branch is 3 commits ahead of and 12 commits behind acme/website."
    pub(super) fn words(self) -> String {
        let commits = |n: u64| if n == 1 { "1 commit".to_string() } else { format!("{n} commits") };
        match (self.ahead_by, self.behind_by) {
            (0, 0) => "This branch is up to date with".into(),
            (ahead, 0) => format!("This branch is {} ahead of", commits(ahead)),
            (0, behind) => format!("This branch is {} behind", commits(behind)),
            (ahead, behind) => format!("This branch is {} ahead of and {} behind", commits(ahead), commits(behind)),
        }
    }
}

pub struct ForkBar<'a> {
    pub account: u64,
    pub repo: &'a str,
    pub upstream: &'a str,
    pub branch: &'a str,
    pub apart: Apart,
}

/// Merges the upstream's branch in a clone, where conflicts can be solved. The page of the clone
/// shows them.
fn merge_in_clone(repo: &str, upstream: &str, branch: &str, window: &mut Window, cx: &mut App) {
    let Some(path) = hub(cx).read(cx).clone_of(repo).map(|c| c.path.clone()) else {
        // Without a clone, making one is the first step.
        let url = git_address(repo, false);
        hub(cx).clone().update(cx, |hub, cx| {
            hub.clone_prefill = Some(url);
            hub.open_as(How::Tab, 0, Route::Clones, cx);
        });
        return;
    };
    let (upstream, branch) = (upstream.to_string(), branch.to_string());
    let folder = path.clone();
    let work = cx.background_spawn(async move { merge_upstream(&Repo::open(&folder)?, &upstream, &branch) });
    window
        .spawn(cx, async move |cx| {
            let result = work.await;
            let _ = cx.update(|window, cx| {
                if let Err(e) = result
                    && !matches!(e, GitError::Conflict(_))
                {
                    let (summary, details) = describe_git_error(&e);
                    let text = details.map(|d| format!("{summary} {d}")).unwrap_or(summary);
                    ui::WindowExt::push_notification(window, ui::Notification::error(text), cx);
                }
                hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Tab, 0, Route::Local { path }, cx));
            });
        })
        .detach();
}

fn merge_upstream(clone: &Repo, upstream: &str, branch: &str) -> Result<(), GitError> {
    let known = clone.remotes()?.into_iter().find(|r| r.github.as_deref() == Some(upstream)).map(|r| r.name);
    let remote = match known {
        Some(name) => name,
        None => {
            clone.add_remote("upstream", &git_address(upstream, false))?;
            "upstream".into()
        }
    };
    clone.fetch(&remote, &mut |_| {})?;
    if clone.head()?.branch.as_deref() != Some(branch) {
        clone.switch(branch)?;
    }
    clone.merge(&format!("refs/remotes/{remote}/{branch}"), false)
}

impl ForkBar<'_> {
    pub fn draw(self, cx: &App) -> Div {
        let p = cx.palette();
        let Self { account, repo, upstream, branch, apart } = self;
        let hub_now = hub(cx).read(cx);
        // The last try, if GitHub couldn't do it or hasn't answered.
        let tries = hub_now.store.outbox(Some(account)).unwrap_or_default();
        let entry = tries.into_iter().rev().find(|entry| {
            let action = serde_json::from_str::<Action>(&entry.action);
            matches!(action, Ok(Action::SyncFork { repo: r, branch: b, .. }) if r == repo && b == branch)
        });
        let failed = entry.as_ref().filter(|e| e.state == OutboxState::Failed).cloned();
        let busy = entry.is_some() && failed.is_none();

        let link = leads_to(div().id("upstream"), account, Route::Repo(upstream.into()));
        let line = hstack(4.).flex_1().min_w_0().flex_wrap().child(apart.words()).child(
            hstack(0.)
                .child(link.text_color(color(p.fg_link)).hover(|s| s.underline()).child(upstream.to_string()))
                .child("."),
        );
        let owner = repo.split('/').next().unwrap_or_default();
        let pull = Route::NewPull { repo: upstream.into(), range: format!("{branch}...{owner}:{branch}") };
        let contribute = Button::new("contribute").icon(Octicon::GitPullRequest).label("Contribute");
        let contribute = contribute.tooltip(format!("Open a pull request in {upstream}")).on_click(move |e, _, cx| {
            let (pull, background) = (pull.clone(), e.modifiers().secondary(cx));
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, pull, background, cx));
        });
        let action = Action::SyncFork { repo: repo.into(), upstream: upstream.into(), branch: branch.into() };
        let sync = Button::new("sync-fork").icon(Octicon::Sync).label("Sync fork").loading(busy).disabled(busy);
        let old = failed.clone();
        let sync = sync.on_click(move |_, _, cx| {
            let engine = &hub(cx).read(cx).engine;
            if let Some(old) = &old {
                let _ = engine.discard(old);
            }
            let _ = engine.act(account, action.clone());
        });

        let conflict = failed.map(|entry| {
            let error = entry.error.clone().unwrap_or_default();
            let both = error.contains("409") || error.to_lowercase().contains("conflict");
            let text = if both {
                format!("GitHub can't sync this branch: you and {upstream} changed the same lines. ")
                    + ui::mac!("Merge them on this Mac, then push.")
            } else {
                format!("GitHub couldn't sync this branch: {}.", refused::why(&error))
            };
            let (repo, upstream, branch) = (repo.to_string(), upstream.to_string(), branch.to_string());
            let has_clone = hub_now.clone_of(&repo).is_some();
            let merge =
                Button::new("merge-here").small().label(if has_clone { "Merge in the clone" } else { "Clone it…" });
            hstack(12.)
                .px(px(16.))
                .py(px(8.))
                .border_t_1()
                .border_color(color(p.border_default))
                .child(octicon(Octicon::Alert, p.fg_attention))
                .child(div().flex_1().min_w_0().child(text))
                .when(both, |d| {
                    d.child(merge.on_click(move |_, window, cx| merge_in_clone(&repo, &upstream, &branch, window, cx)))
                })
                .child(Button::new("forget-sync").small().label("Dismiss").on_click(move |_, _, cx| {
                    let _ = hub(cx).read(cx).engine.discard(&entry);
                }))
        });
        let top = hstack(8.)
            .px(px(16.))
            .py(px(8.))
            .child(line)
            .when(apart.ahead_by > 0, |d| d.child(contribute))
            .when(apart.behind_by > 0, |d| d.child(sync));
        vstack(0.)
            .mb(px(16.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .child(top)
            .children(conflict)
    }
}

/// What the page asks for to know `Apart`.
pub fn want(repo: &str, upstream: &str, branch: &str) -> sync::Want {
    wants::behind(repo, upstream, branch)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn conflicts_with_upstream_wait_in_the_clone() {
        let root = std::env::temp_dir().join(format!("oxel-fork-test-{}", std::process::id()));
        let clone = root.join("clone");
        std::fs::create_dir_all(&clone).unwrap();
        let server = format!("{}/upstream.git", root.display());
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            // The address is GitHub's, but git goes to the folder.
            let here = format!("url.{server}.insteadOf=https://github.com/acme/app.git");
            assert!(git.current_dir(&clone).args(["-c", &here]).args(args).status().unwrap().success(), "{args:?}");
        };
        let write = |text: &str| std::fs::write(clone.join("a.txt"), text).unwrap();
        git(&["init", "-q", "-b", "main"]);
        git(&["init", "-q", "--bare", &server]);
        for (key, value) in [("user.name", "Test"), ("user.email", "test@oxel.dev"), ("commit.gpgsign", "false")] {
            git(&["config", key, value]);
        }
        git(&["config", &format!("url.{server}.insteadOf"), "https://github.com/acme/app.git"]);
        git(&["remote", "add", "theirs", "https://github.com/acme/app.git"]);
        let commit = |text: &str| {
            write(text);
            git(&["add", "."]);
            git(&["commit", "-qm", text]);
        };
        commit("start");
        commit("from upstream");
        git(&["push", "-q", "theirs", "main"]);
        git(&["reset", "-q", "--hard", "HEAD~1"]);
        commit("from the fork");

        let repo = Repo::open(&clone).unwrap();
        assert!(matches!(merge_upstream(&repo, "acme/app", "main"), Err(GitError::Conflict(_))));
        assert_eq!(repo.conflicts().unwrap().len(), 1);
        assert_eq!(repo.remotes().unwrap().len(), 1, "the remote it has is used, whatever its name");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn says_how_far_a_fork_is() {
        let words = |ahead_by, behind_by| Apart { ahead_by, behind_by }.words();
        assert_eq!(words(3, 12), "This branch is 3 commits ahead of and 12 commits behind");
        assert_eq!(words(1, 0), "This branch is 1 commit ahead of");
        assert_eq!(words(0, 1), "This branch is 1 commit behind");
        assert_eq!(words(0, 0), "This branch is up to date with");
    }
}
