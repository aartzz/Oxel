//! A commit message from a command that the user set up. Oxel has none of its own.

use crate::{GitError, Repo, Result, Stop, hooks::watch};
use std::time::Duration;

/// Bigger files are only named, as in `check_staged`.
const READ_UP_TO: &str = "core.bigFileThreshold=10m";
/// No commit message is longer.
const MOST: usize = 64 * 1024;
/// An app that was started from the Dock doesn't know where these programs are.
#[cfg(not(target_os = "macos"))]
const MORE_PLACES: &str = "";
#[cfg(target_os = "macos")]
const MORE_PLACES: &str = r#"PATH="$PATH:/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin"; export PATH"#;

impl Repo {
    /// Runs `command` in a shell, gives it what would be committed as a diff, and returns what it prints. With `only`,
    /// that is what `commit_group` would commit of these files, otherwise what is staged. `None` if it was stopped.
    ///
    /// Everything that the command started ends with it, after `limit` at the latest.
    pub fn message_from(
        &self,
        command: &str,
        only: Option<&[&str]>,
        stop: &Stop,
        limit: Duration,
    ) -> Result<Option<String>> {
        if command.trim().is_empty() {
            return Err(GitError::InvalidInput("No command is set.".into()));
        }
        let args = ["-c", READ_UP_TO, "diff", "--cached", "--no-color", "--no-ext-diff", "--no-textconv", "-M"];
        let diff = match only {
            None => self.git_read(args)?.stdout,
            Some(paths) => self.group_diff(paths, &args)?,
        };
        if diff.is_empty() {
            return Err(GitError::InvalidInput("Nothing is staged, so there is nothing to write about.".into()));
        }
        let mut shell = crate::run::quiet(crate::shell::sh()?);
        // On a line of its own, so that a comment at the end of the command does no harm.
        shell.arg("-c").arg(format!("{MORE_PLACES}\n{command}\n")).current_dir(self.path());
        let failed = |said: String| GitError::Program { what: "The command for commit messages".into(), said };
        let ended = watch(shell, Some(diff), Some(limit), stop, &mut |_| {}).map_err(|e| failed(e.to_string()))?;
        let Some(ended) = ended.filter(|_| !stop.is_asked()) else { return Ok(None) };
        if ended.too_long {
            return Err(failed(format!("It was stopped, because it took longer than {} seconds.", limit.as_secs())));
        }
        if !ended.status.success() {
            let said = [ended.said.trim(), ended.printed.trim()].into_iter().find(|s| !s.is_empty()).unwrap_or("");
            return Err(failed(format!("{said}\n\nIt ended with {}.", ended.status).trim().into()));
        }
        let message = ended.printed.replace("\r\n", "\n").trim().to_owned();
        match message.len() {
            0 => Err(failed("It printed nothing.".into())),
            MOST.. => Err(failed("It printed far more than a commit message.".into())),
            _ => Ok(Some(message)),
        }
    }
}
