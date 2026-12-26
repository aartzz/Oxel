//! One branch onto another, whichever is checked out: what dragging one onto the other asks for.

use crate::run::validate_name;
use crate::{GitError, Repo, Result};

impl Repo {
    /// Merges `from` into the local branch `into`, and leaves `into` checked out.
    pub fn merge_into(&self, from: &str, into: &str) -> Result<()> {
        let from = self.exact_branch(from)?;
        self.while_on(into, || self.merge(&from, false))
    }

    /// Rebases the local `branch` onto `onto`, and leaves `branch` checked out.
    pub fn rebase_branch(&self, branch: &str, onto: &str) -> Result<()> {
        let onto = self.exact_branch(onto)?;
        self.while_on(branch, || self.rebase(&onto))
    }

    /// The name that git can't take for a tag of the same name.
    fn exact_branch(&self, name: &str) -> Result<String> {
        validate_name(name, "branch name")?;
        let tag = self.git_read_raw(["show-ref", "--verify", "--quiet", &format!("refs/tags/{name}")])?;
        if !tag.status.success() {
            return Ok(name.to_owned());
        }
        let local = self.git_read_raw(["show-ref", "--verify", "--quiet", &format!("refs/heads/{name}")])?;
        Ok(format!("{}/{name}", if local.status.success() { "heads" } else { "remotes" }))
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
