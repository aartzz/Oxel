//! One branch onto another, whichever is checked out: what dragging one onto the other asks for.

use crate::run::validate_name;
use crate::{GitError, Repo, Result};

impl Repo {
    /// Merges `from`, a full name such as `refs/remotes/origin/main`, into the local branch `into`, and leaves `into`
    /// checked out.
    pub fn merge_into(&self, from: &str, into: &str) -> Result<()> {
        self.full_branch(from)?;
        self.while_on(into, || self.merge(from, false))
    }

    /// Rebases the local `branch` onto `onto`, a full name too, and leaves `branch` checked out.
    pub fn rebase_branch(&self, branch: &str, onto: &str) -> Result<()> {
        self.full_branch(onto)?;
        self.while_on(branch, || self.rebase(onto))
    }

    fn full_branch(&self, full: &str) -> Result<()> {
        if full.starts_with("refs/heads/") || full.starts_with("refs/remotes/") {
            return Ok(());
        }
        Err(GitError::InvalidInput(format!("not a branch: {full}")))
    }

    /// Switches to `branch` first. If `act` is refused before it began, goes back to where it was.
    fn while_on(&self, branch: &str, act: impl FnOnce() -> Result<()>) -> Result<()> {
        validate_name(branch, "branch name")?;
        if self.operation()?.is_some() {
            return Err(GitError::InvalidInput("Finish or abort what is under way first".into()));
        }
        let before = self.head()?;
        if before.branch.as_deref() == Some(branch) {
            return act();
        }
        let local = self.git_read_raw(["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")])?;
        if !local.status.success() {
            return Err(GitError::NotFound(format!("There is no local branch {branch}")));
        }
        self.arrive(self.switch(branch), |head| head.branch.as_deref() == Some(branch))?;
        let done = act();
        if done.is_err() && self.operation()?.is_none() {
            // The refusal says more than a failed way back, and the page shows the branch.
            let _ = match (&before.branch, &before.oid) {
                (Some(name), _) => self.switch(name),
                (None, Some(oid)) => self.switch_detached(oid),
                (None, None) => Ok(()),
            };
        }
        done
    }
}
