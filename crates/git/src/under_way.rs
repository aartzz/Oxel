//! What a stopped merge, rebase or pick would do to the files and branches when it is given up or goes on. Asked
//! before git is, because files may have come and branches may have moved while it waited.

use crate::{GitError, Operation, Repo, Result};
use std::collections::HashSet;
use std::fs;

const STEPS: [&str; 15] =
    ["p", "pick", "r", "reword", "e", "edit", "s", "squash", "f", "fixup", "m", "merge", "t", "reset", "revert"];

impl Repo {
    /// Before aborting puts everything back to where it was.
    pub(crate) fn can_abort(&self, operation: &Operation) -> Result<()> {
        let to = match operation {
            Operation::Rebase { .. } => {
                self.stays_reachable()?;
                self.of_the_rebase("orig-head")
            }
            Operation::Patches { .. } => {
                // What git goes by, on a branch or not.
                self.commit_named("ORIG_HEAD").ok()
            }
            Operation::CherryPick | Operation::Revert => self.in_git_dir("sequencer/head"),
            Operation::Merge | Operation::Bisect => None,
        };
        let mut files = self.replaced_from_index(to.as_deref().unwrap_or("HEAD"))?;
        files.extend(self.replaced_on_disk()?);
        files.extend(self.replaced_by_autostash(operation)?);
        self.none_in_the_way(once(files))
    }

    /// Before the steps that are left. Skipping first puts back what the current one did.
    pub(crate) fn can_go_on(&self, operation: &Operation, skip: bool) -> Result<()> {
        let mut files = Vec::new();
        if skip {
            files.extend(self.replaced_from_index("HEAD")?);
            files.extend(self.replaced_on_disk()?);
        }
        match operation {
            Operation::Merge | Operation::Bisect => {}
            Operation::Patches { .. } => files.extend(self.replaced_by_patches()?),
            Operation::Rebase { .. } => match self.in_git_dir("rebase-merge/git-rebase-todo") {
                Some(todo) => files.extend(self.replaced_by_steps(&todo)?),
                None => files.extend(self.replaced_by_whole_rebase()?),
            },
            Operation::CherryPick | Operation::Revert => {
                // The first line is the one that it stopped at.
                let todo = self.in_git_dir("sequencer/todo").unwrap_or_default();
                files.extend(self.replaced_by_steps(todo.split_once('\n').map_or("", |(_, rest)| rest))?);
            }
        }
        files.extend(self.replaced_by_autostash(operation)?);
        self.none_in_the_way(once(files))
    }

    fn in_git_dir(&self, name: &str) -> Option<String> {
        let text = fs::read(self.git_dir().join(name)).ok()?;
        Some(String::from_utf8_lossy(&text).trim().to_owned())
    }

    /// Git keeps the state of a rebase in one of two folders.
    pub(crate) fn of_the_rebase(&self, name: &str) -> Option<String> {
        ["rebase-merge", "rebase-apply"].iter().find_map(|dir| self.in_git_dir(&format!("{dir}/{name}")))
    }

    /// What the commits in git's list of steps would write.
    fn replaced_by_steps(&self, todo: &str) -> Result<Vec<String>> {
        let (mut picks, mut reverts, mut jumps) = (String::new(), String::new(), false);
        for line in todo.lines() {
            let mut words = line.split_whitespace();
            let Some(step) = words.next().filter(|step| STEPS.contains(step)) else { continue };
            jumps |= matches!(step, "m" | "merge" | "t" | "reset");
            let oid = words.find(|word| word.len() >= 4 && word.bytes().all(|b| b.is_ascii_hexdigit()));
            if let Some(oid) = oid.filter(|_| !matches!(step, "t" | "reset")) {
                let oids = if step == "revert" { &mut reverts } else { &mut picks };
                oids.push_str(oid);
                oids.push('\n');
            }
        }
        let mut files = if jumps { self.replaced_by_whole_rebase()? } else { Vec::new() };
        for (oids, filter) in [(picks, "--diff-filter=AMT"), (reverts, "--diff-filter=DMT")] {
            if oids.is_empty() {
                continue;
            }
            let args = ["log", "--no-walk=unsorted", "--stdin", "--ignore-missing", "--no-show-signature", "--format="];
            let args = args.into_iter().chain(["--raw", "-z", "-m", "--no-renames", "--root", filter]);
            let raw = self.git_write_env(args, &[], Some(oids.as_bytes()))?.stdout_string();
            files.extend(self.replaced_by(&raw)?);
        }
        Ok(files)
    }

    /// Where the steps that are left can't be told: anything that the rebase writes at all.
    fn replaced_by_whole_rebase(&self) -> Result<Vec<String>> {
        let (Some(onto), Some(from)) = (self.of_the_rebase("onto"), self.of_the_rebase("orig-head")) else {
            return Ok(Vec::new());
        };
        let mut files = self.in_the_way("HEAD", &onto)?;
        // Also what they change: where it is gone from the new base, git writes the file for the conflict.
        files.extend(self.in_the_way_of_changes(&format!("{onto}..{from}"), "--diff-filter=ADMT")?);
        Ok(files)
    }

    fn replaced_by_patches(&self) -> Result<Vec<String>> {
        let number = |name: &str| self.of_the_rebase(name).and_then(|text| text.parse::<usize>().ok());
        let (Some(next), Some(last)) = (number("next"), number("last")) else { return Ok(Vec::new()) };
        let mut files = Vec::new();
        // The current one is in the files already.
        for n in next + 1..=last {
            let Ok(mail) = fs::read(self.git_dir().join(format!("rebase-apply/{n:04}"))) else { continue };
            // Git stops at one that can't be read.
            let Ok(patch) = self.read_patch(&mail) else { continue };
            files.extend(self.untracked_among(patch.paths().into_iter())?);
        }
        Ok(files)
    }

    /// Changes that git put aside at the start come back at the end.
    fn replaced_by_autostash(&self, operation: &Operation) -> Result<Vec<String>> {
        let stash = match operation {
            Operation::Rebase { .. } => self.of_the_rebase("autostash"),
            Operation::Merge => {
                let said = self.git_read_raw(["rev-parse", "-q", "--verify", "MERGE_AUTOSTASH"])?.stdout_string();
                Some(said.trim().to_owned())
            }
            _ => None,
        };
        match stash.filter(|oid| !oid.is_empty()) {
            Some(stash) => self.replaced_by_stash(&stash),
            None => Ok(Vec::new()),
        }
    }

    /// Aborting a rebase puts its branch back, wherever it is by now. Refuses if commits would hang on nothing then.
    fn stays_reachable(&self) -> Result<()> {
        let (Some(name), Some(old)) = (self.of_the_rebase("head-name"), self.of_the_rebase("orig-head")) else {
            return Ok(());
        };
        let Some(branch) = name.strip_prefix("refs/heads/") else { return Ok(()) };
        let Some(now) = self.local_branch_oid(branch).filter(|now| *now != old) else { return Ok(()) };
        let lost = self.leaves(&now, &old)?;
        let Some(newest) = lost.first() else { return Ok(()) };
        let args =
            ["for-each-ref", "--format=%(refname)", "--contains", &now, "refs/heads", "refs/remotes", "refs/tags"];
        if self.git_read(args)?.stdout_string().lines().any(|other| other != name) {
            return Ok(());
        }
        let more = if lost.len() == 1 { String::new() } else { format!(" and {} more", lost.len() - 1) };
        Err(GitError::InvalidInput(format!(
            "{branch} got new commits since the rebase began, and aborting would lose “{newest}”{more}. \
             Make another branch at {} first.",
            &now[..now.len().min(7)]
        )))
    }
}

pub(crate) fn once(mut files: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    files.retain(|file| seen.insert(file.clone()));
    files
}
