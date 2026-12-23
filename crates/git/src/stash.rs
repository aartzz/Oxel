use crate::{GitError, Repo, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    pub index: usize,
    pub oid: String,
    pub message: String,
    pub time: i64,
}

impl Repo {
    pub fn stashes(&self) -> Result<Vec<Stash>> {
        let out = self.git_read(["stash", "list", "--format=%gd%x00%H%x00%ct%x00%gs"])?;
        let mut stashes = Vec::new();
        for line in out.stdout_string().lines() {
            let mut parts = line.split('\0');
            let Some(selector) = parts.next() else { continue };
            let Some(oid) = parts.next() else { continue };
            let Some(time_str) = parts.next() else { continue };
            let Some(message) = parts.next() else { continue };

            let index = selector
                .strip_prefix("stash@{")
                .and_then(|s| s.strip_suffix('}'))
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(stashes.len());
            let time = time_str.parse::<i64>().unwrap_or(0);
            stashes.push(Stash { index, oid: oid.to_owned(), message: message.to_owned(), time });
        }
        Ok(stashes)
    }

    pub fn stash(&self, message: Option<&str>, untracked: bool) -> Result<()> {
        let mut args = vec!["stash", "push"];
        if untracked {
            args.push("-u");
        }
        if let Some(msg) = message {
            args.push("-m");
            args.push(msg);
        }
        self.git_write(args)?;
        Ok(())
    }

    /// Where a stash is now. Another program may have added or dropped one since it was listed.
    fn stash_selector(&self, oid: &str) -> Result<String> {
        let stash = self.stashes()?.into_iter().find(|s| s.oid == oid);
        let stash = stash.ok_or_else(|| GitError::NotFound("this stash is no longer there".into()))?;
        Ok(format!("stash@{{{}}}", stash.index))
    }

    pub fn stash_apply(&self, oid: &str, drop: bool) -> Result<()> {
        let selector = self.stash_selector(oid)?;
        let cmd = if drop { "pop" } else { "apply" };
        self.git_write(["stash", cmd, &selector])?;
        Ok(())
    }

    pub fn stash_drop(&self, oid: &str) -> Result<()> {
        let selector = self.stash_selector(oid)?;
        self.git_write(["stash", "drop", &selector])?;
        Ok(())
    }

    /// Unified diff of a stash entry (including untracked files when present).
    pub fn stash_diff(&self, oid: &str) -> Result<String> {
        let selector = self.stash_selector(oid)?;
        let out =
            self.git_read(["stash", "show", "-p", "--include-untracked", "--no-ext-diff", "--no-color", &selector])?;
        Ok(out.stdout_string())
    }
}
