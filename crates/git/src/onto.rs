//! One branch onto another, whichever is checked out: what dragging one onto the other asks for.

use crate::run::validate_name;
use crate::{GitError, Repo, Result};

impl Repo {
    /// Merges `from`, a full name such as `refs/remotes/origin/main`, into the local branch `into`, and leaves `into`
    /// checked out.
    pub fn merge_into(&self, from: &str, into: &str) -> Result<()> {
        let from = self.exact_branch(from)?;
        self.while_on(into, || self.merge(&from, false))
    }

    /// Rebases the local `branch` onto `onto`, a full name too, and leaves `branch` checked out.
    pub fn rebase_branch(&self, branch: &str, onto: &str) -> Result<()> {
        let onto = self.exact_branch(onto)?;
        self.while_on(branch, || self.rebase(&onto))
    }

    /// The short name, for the words in messages, unless git would take it for something else.
    fn exact_branch(&self, full: &str) -> Result<String> {
        let odd = || GitError::InvalidInput(format!("not a branch: {full}"));
        let (name, others, exact): (_, &[&str], _) = if let Some(name) = full.strip_prefix("refs/heads/") {
            (name, &["refs/tags/"], format!("heads/{name}"))
        } else {
            let name = full.strip_prefix("refs/remotes/").ok_or_else(odd)?;
            (name, &["refs/tags/", "refs/heads/"], format!("remotes/{name}"))
        };
        validate_name(name, "branch name")?;
        for other in others {
            let taken = self.git_read_raw(["show-ref", "--verify", "--quiet", &format!("{other}{name}")])?;
            if taken.status.success() {
                return Ok(exact);
            }
        }
        Ok(name.to_owned())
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
        self.switch(branch)?;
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
