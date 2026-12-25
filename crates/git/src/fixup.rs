//! Adding staged changes to an earlier commit, and finding the commit that they belong to.
//!
//! The changes first become a commit of their own, and a rebase melts it into the right one. What it needs to know
//! after a conflict lies in git's own folder for the rebase, so it goes away with it.

use crate::rebase::{RebaseAction, RebaseStep};
use crate::run::validate_name;
use crate::undo::{Moved, UndoEntry};
use crate::{GitError, Repo, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

const MOST_FILES: usize = 200;

/// A commit that staged changes could belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixupTarget {
    pub oid: String,
    pub subject: String,
    /// How many of the changed places come from it.
    pub places: usize,
    pub files: Vec<String>,
    /// A branch on a remote that has it already, as in `origin/main`.
    pub pushed: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Fixup {
    branch: String,
    /// The branch before anything happened.
    before: String,
    /// The same with the staged changes as a commit of their own.
    made: String,
    /// Other branches that move along, and where they were.
    others: Vec<(String, String)>,
}

impl Repo {
    /// Adds what is staged to an earlier commit of this branch and rewrites the ones after it. Branches in between
    /// move along. What isn't staged stays. A conflict leaves a rebase under way, and aborting it brings the
    /// staged changes back.
    pub fn add_to_commit(&self, target: &str) -> Result<()> {
        validate_name(target, "commit")?;
        let refuse = |why: &str| Err(GitError::InvalidInput(why.into()));
        if self.operation()?.is_some() || !self.conflicts()?.is_empty() {
            return refuse("Finish or abort what is under way first.");
        }
        let Some((branch, head)) = self.current_branch_oid() else {
            return refuse("Switch to a branch first.");
        };
        if self.git_read_raw(["diff", "--cached", "--quiet", "--no-ext-diff"])?.status.success() {
            return refuse("Nothing is staged. Stage what belongs to that commit.");
        }
        let target = self.commit_id(target)?;
        if !self.git_read_raw(["merge-base", "--is-ancestor", &target, &head])?.status.success() {
            return refuse("This commit isn't on the branch that is checked out.");
        }
        let parent = self.git_read_raw(["rev-parse", "-q", "--verify", &format!("{target}^1")])?;
        let parent = parent.status.success().then(|| parent.stdout_string().trim().to_owned());
        let range = match &parent {
            Some(parent) => format!("{parent}..{head}"),
            None => head.clone(),
        };
        if !self.git_read(["rev-list", "--merges", "--max-count=1", &range, "--"])?.stdout.is_empty() {
            return refuse("There is a merge in between, and rewriting would flatten it.");
        }
        let after = self.git_read(["rev-list", "--reverse", "--topo-order", &range, "--"])?.stdout_string();
        let others = self.branches_in(&range, &branch)?;

        // The commits are checked out one after the other, and git replaces ignored files without a word.
        let args = ["log", "--format=", "--name-only", "-z", "--no-renames", "--diff-filter=A", &range, "--"];
        let added = self.git_read(args)?.stdout_string();
        let added = added.split('\0').map(str::trim_start).filter(|p| !p.is_empty());
        if let Some(first) = self.untracked_among(added)?.first() {
            return Err(GitError::InvalidInput(format!(
                "{first} would be overwritten, and git doesn't know this file. Move it first."
            )));
        }

        self.take_snapshot("before adding to a commit")?;
        let tree = self.git_write(["write-tree"])?.stdout_string().trim().to_owned();
        let subject =
            self.git_read(["log", "-1", "--no-show-signature", "--format=%s", &target, "--"])?.stdout_string();
        let message = format!("fixup! {}", subject.trim());
        let made =
            self.git_write(["commit-tree", &tree, "-p", &head, "-m", &message])?.stdout_string().trim().to_owned();

        let mut steps = Vec::new();
        for oid in after.lines() {
            steps.push(step(RebaseAction::Pick, oid));
            if oid == target {
                steps.push(step(RebaseAction::Fixup, &made));
            }
        }
        let fixup = Fixup { branch: branch.clone(), before: head.clone(), made: made.clone(), others };
        let name = format!("refs/heads/{branch}");
        // From here on the index and the branch are the same, so only what isn't staged is a change.
        self.git_write(["update-ref", "-m", "fixup: the staged changes", &name, &made, &head])?;
        let result = self.rebase_with(parent.as_deref(), &steps, Some(&fixup.others));
        if self.operation()?.is_some() {
            let note = serde_json::to_vec(&fixup).map_err(|e| GitError::Gix(e.to_string()))?;
            fs::write(self.fixup_file(), note)?;
            return result;
        }
        match result {
            Ok(()) => self.fixup_done(fixup),
            Err(err) => {
                self.fixup_given_up(&fixup)?;
                Err(err)
            }
        }
    }

    /// The note of a rebase that `add_to_commit` started. To be read before git goes on, because it goes with the rebase.
    pub(crate) fn fixup_under_way(&self) -> Option<Fixup> {
        serde_json::from_slice(&fs::read(self.fixup_file()).ok()?).ok()
    }

    /// Records what a finished rebase did.
    pub(crate) fn fixup_done(&self, fixup: Fixup) -> Result<()> {
        if let Some((branch, now)) = self.current_branch_oid().filter(|(branch, _)| *branch == fixup.branch) {
            let moved = |(name, old): (String, String)| {
                let new = self.local_branch_oid(&name)?;
                (new != old).then_some(Moved { branch: name, old_oid: old, new_oid: new })
            };
            let also = fixup.others.into_iter().filter_map(moved).collect();
            let entry = UndoEntry::now("fixup", &branch, &fixup.before, &now);
            self.push_undo(UndoEntry { also, with_staged: Some(fixup.made), ..entry })?;
        }
        if !self.conflicts()?.is_empty() {
            return Err(GitError::Conflict(
                "The changes are in that commit. What wasn't staged conflicts with it now, and is kept as a stash too."
                    .into(),
            ));
        }
        Ok(())
    }

    /// After an abort the branch still has the extra commit. Without it the changes are staged again.
    pub(crate) fn fixup_given_up(&self, fixup: &Fixup) -> Result<()> {
        let name = format!("refs/heads/{}", fixup.branch);
        self.git_write(["update-ref", "-m", "fixup: given up", &name, &fixup.before, &fixup.made]).map(|_| ())
    }

    fn fixup_file(&self) -> PathBuf {
        self.git_dir().join("rebase-merge/oxel-fixup")
    }

    fn commit_id(&self, name: &str) -> Result<String> {
        let out = self.git_read_raw(["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")])?;
        if !out.status.success() {
            return Err(GitError::NotFound(name.to_owned()));
        }
        Ok(out.stdout_string().trim().to_owned())
    }

    /// Branches on the commits of a range. Not the current one, and none that another working copy has checked out.
    fn branches_in(&self, range: &str, current: &str) -> Result<Vec<(String, String)>> {
        let oids = self.git_read(["rev-list", range, "--"])?.stdout_string();
        let oids: std::collections::HashSet<&str> = oids.lines().collect();
        let elsewhere: Vec<String> = self.worktrees()?.into_iter().filter_map(|t| t.branch).collect();
        let all = self.branches()?.into_iter().filter(|b| b.remote.is_none() && b.name != current);
        let all = all.filter(|b| oids.contains(b.oid.as_str()) && !elsewhere.contains(&b.name));
        Ok(all.map(|b| (b.name, b.oid)).collect())
    }

    /// A branch on a remote that has this commit already. Rewriting it means that others have both.
    pub fn pushed_to(&self, oid: &str) -> Result<Option<String>> {
        validate_name(oid, "commit")?;
        let args = ["for-each-ref", "--count=1", "--format=%(refname:short)", "--contains", oid, "refs/remotes/"];
        Ok(self.git_read(args)?.stdout_string().lines().next().map(str::to_owned))
    }

    /// The commits that last changed the lines which the staged changes touch, the best one first. Only those that
    /// `add_to_commit` can change.
    pub fn fixup_targets(&self) -> Result<Vec<FixupTarget>> {
        let files = self.git_read(["diff", "--cached", "--name-status", "-z", "-M", "--no-ext-diff", "HEAD"])?;
        let files = crate::patch::parse_name_status_z(&files.stdout);
        if files.is_empty() {
            return Err(GitError::InvalidInput("Nothing is staged. Stage what belongs together.".into()));
        }
        if files.len() > MOST_FILES {
            return Err(GitError::InvalidInput(format!("More than {MOST_FILES} files are staged. Stage fewer.")));
        }
        // Everything after the last merge.
        let merge = self.git_read(["rev-list", "--merges", "--max-count=1", "HEAD", "--"])?.stdout_string();
        let range = match merge.trim() {
            "" => "HEAD".to_owned(),
            merge => format!("{merge}..HEAD"),
        };
        let mine = self.git_read(["rev-list", &range, "--"])?.stdout_string();
        let mine: BTreeMap<&str, usize> = mine.lines().enumerate().map(|(i, oid)| (oid, i)).collect();

        let mut found: BTreeMap<String, FixupTarget> = BTreeMap::new();
        for file in &files {
            let old = file.old_path.as_deref().unwrap_or(&file.path);
            let args = ["--literal-pathspecs", "diff", "--cached", "-U0", "-M", "--no-ext-diff", "--no-textconv"];
            let args = args.into_iter().chain(["--no-color", "HEAD", "--", old, file.path.as_str()]);
            let places = changed_places(&self.git_read(args)?.stdout_string());
            if places.is_empty() {
                continue;
            }
            // A new file has no lines that could tell.
            let Ok(lines) = self.blame(old, "HEAD") else { continue };
            for (from, count) in places {
                // Lines that were only added lie between two others.
                let touched = if count == 0 { from.saturating_sub(1)..from + 1 } else { from - 1..from - 1 + count };
                let oids = touched.filter_map(|i| lines.get(i)).filter(|l| mine.contains_key(l.oid.as_str()));
                // The newest one, because an older one doesn't know the lines of the newer.
                let Some(line) = oids.min_by_key(|l| mine[l.oid.as_str()]) else { continue };
                let target = found.entry(line.oid.clone()).or_insert_with(|| FixupTarget {
                    oid: line.oid.clone(),
                    subject: line.subject.clone(),
                    places: 0,
                    files: Vec::new(),
                    pushed: None,
                });
                target.places += 1;
                if !target.files.contains(&file.path) {
                    target.files.push(file.path.clone());
                }
            }
        }
        let mut found: Vec<FixupTarget> = found.into_values().collect();
        found.sort_by_key(|t| (usize::MAX - t.places, mine[t.oid.as_str()]));
        for target in &mut found {
            target.pushed = self.pushed_to(&target.oid)?;
        }
        Ok(found)
    }
}

fn step(action: RebaseAction, oid: &str) -> RebaseStep {
    RebaseStep { action, oid: oid.to_owned(), subject: String::new(), body: String::new() }
}

/// The first line and the number of lines on the old side of each change. Without lines there, `from` is the line
/// before.
fn changed_places(diff: &str) -> Vec<(usize, usize)> {
    let read = |line: &str| {
        let old = line.strip_prefix("@@ -")?.split(' ').next()?;
        let (from, count) = old.split_once(',').unwrap_or((old, "1"));
        Some((from.parse().ok()?, count.parse().ok()?))
    };
    diff.lines().filter_map(read).filter(|(from, count)| *from > 0 || *count == 0).collect()
}
