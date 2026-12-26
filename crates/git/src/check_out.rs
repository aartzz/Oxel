//! Git also ends with an error when everything went well and only the `post-checkout` hook failed. The one of LFS does so
//! wherever `git-lfs` is missing. So an error alone doesn't say that nothing happened.

use crate::status::Head;
use crate::{Repo, Result};

pub(crate) const NO_HOOKS: [&str; 2] = ["-c", "core.hooksPath=/dev/null"];

/// For what can be done twice, such as writing files: after an error it runs once more, without hooks, and that counts.
pub(crate) fn whatever_the_hook_says<T>(run: impl Fn(&[&str]) -> Result<T>) -> Result<T> {
    run(&[]).or_else(|_| run(&NO_HOOKS))
}

impl Repo {
    /// Checks out a commit or a branch. Git moves HEAD last, so if HEAD `arrived`, the files are there too.
    pub(crate) fn check_out(&self, args: &[&str], arrived: impl Fn(&Head) -> bool) -> Result<()> {
        // A branch without a commit has its name before anything is checked out.
        let arrived = |head: &Head| head.oid.is_some() && arrived(head);
        if arrived(&self.head()?) {
            // HEAD was there before, so it can't say whether git did anything. Once more doesn't hurt.
            return whatever_the_hook_says(|first| self.git_write([first, args].concat()).map(drop));
        }
        self.arrive(self.git_write(args).map(drop), arrived)
    }

    /// Only for a HEAD that wasn't there before.
    pub(crate) fn arrive(&self, done: Result<()>, arrived: impl Fn(&Head) -> bool) -> Result<()> {
        done.or_else(|err| if self.head().is_ok_and(|head| arrived(&head)) { Ok(()) } else { Err(err) })
    }

    /// `git checkout` or `git restore` for single files, which run the hook as well.
    pub(crate) fn write_files(&self, args: &[&str]) -> Result<()> {
        whatever_the_hook_says(|first| self.git_write([first, args].concat()).map(drop))
    }
}
