//! Comparing any two states of a clone.

use crate::patch::FileChange;
use crate::run::validate_name;
use crate::{GitError, Repo, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compared {
    /// Any commit, or the full name of a branch or tag: `refs/heads/main`.
    Commit(String),
    Stash(String),
    /// What is on disk, with files that aren't added yet.
    Files,
}

impl Repo {
    /// What has to change to get from one to the other. With `since_split`, two commits are compared from the point
    /// where their histories parted, as in a pull request: what only the first one has doesn't show.
    pub fn compare(&self, from: &Compared, to: &Compared, since_split: bool) -> Result<Vec<(FileChange, String)>> {
        self.compare_with_context(from, to, since_split, 3)
    }

    pub fn compare_with_context(
        &self,
        from: &Compared,
        to: &Compared,
        since_split: bool,
        context: u8,
    ) -> Result<Vec<(FileChange, String)>> {
        let to_tree = self.tree_of(to)?;
        if since_split && let (Compared::Commit(a), Compared::Commit(b)) = (from, to) {
            validate_name(a, "commit")?;
            validate_name(b, "commit")?;
            let base = self.git_read_raw(["merge-base", a, b])?.stdout_string().trim().to_owned();
            if base.is_empty() {
                return Err(GitError::InvalidInput("These two have no history in common.".into()));
            }
            return self.diff_range_with_context(&base, &to_tree, context);
        }
        self.diff_range_with_context(&self.tree_of(from)?, &to_tree, context)
    }

    fn tree_of(&self, side: &Compared) -> Result<String> {
        let tree = |name: &str| -> Result<String> {
            validate_name(name, "commit")?;
            let out = self.git_read_raw(["rev-parse", "-q", "--verify", &format!("{name}^{{tree}}")])?;
            if !out.status.success() {
                return Err(GitError::NotFound(name.to_owned()));
            }
            Ok(out.stdout_string().trim().to_owned())
        };
        match side {
            Compared::Commit(name) => tree(name),
            Compared::Files => self.with_own_index(true, |env| {
                self.git_write_env(["add", "-A"], env, None)?;
                Ok(self.git_write_env(["write-tree"], env, None)?.stdout_string().trim().to_owned())
            }),
            Compared::Stash(oid) => {
                let files = tree(oid)?;
                // Files that weren't added are in a third parent.
                let Ok(untracked) = tree(&format!("{oid}^3")) else { return Ok(files) };
                let list = self.git_read(["ls-tree", "-r", "-z", "--full-tree", &untracked])?.stdout;
                self.with_own_index(false, |env| {
                    self.git_write_env(["read-tree", &files], env, None)?;
                    self.git_write_env(["update-index", "-z", "--index-info"], env, Some(&list))?;
                    Ok(self.git_write_env(["write-tree"], env, None)?.stdout_string().trim().to_owned())
                })
            }
        }
    }
}
