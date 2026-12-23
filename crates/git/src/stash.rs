use crate::{Repo, Result};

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

    pub fn stash_apply(&self, index: usize, drop: bool) -> Result<()> {
        let selector = format!("stash@{{{index}}}");
        let cmd = if drop { "pop" } else { "apply" };
        self.git_write(["stash", cmd, &selector])?;
        Ok(())
    }

    pub fn stash_drop(&self, index: usize) -> Result<()> {
        let selector = format!("stash@{{{index}}}");
        self.git_write(["stash", "drop", &selector])?;
        Ok(())
    }

    /// Unified diff of a stash entry (including untracked files when present).
    pub fn stash_diff(&self, index: usize) -> Result<String> {
        let selector = format!("stash@{{{index}}}");
        let out =
            self.git_read(["stash", "show", "-p", "--include-untracked", "--no-ext-diff", "--no-color", &selector])?;
        Ok(out.stdout_string())
    }
}
