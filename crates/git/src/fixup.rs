//! Adding staged changes to an earlier commit, and finding the commit that they belong to.
//!
//! The changes first become a commit of their own, and a rebase melts it into the right one.

use crate::rebase::RebaseAction;
use crate::rewrite::{Note, Range, step};
use crate::run::validate_name;
use crate::{GitError, Repo, Result};
use std::collections::BTreeMap;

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

impl Repo {
    /// Adds what is staged to an earlier commit of this branch and rewrites the ones after it. Branches in between
    /// move along. What isn't staged stays. A conflict leaves a rebase under way, and aborting it brings the
    /// staged changes back.
    pub fn add_to_commit(&self, target: &str) -> Result<()> {
        validate_name(target, "commit")?;
        self.can_rewrite()?;
        if self.git_read_raw(["diff", "--cached", "--quiet", "--no-ext-diff"])?.status.success() {
            return Err(GitError::InvalidInput("Nothing is staged. Stage what belongs to that commit.".into()));
        }
        let Range { branch, head, parent, oids: after, others } = self.range_from(&[target.to_owned()])?;
        let target = &after[0];

        self.take_snapshot("before adding to a commit")?;
        let tree = self.git_write(["write-tree"])?.stdout_string().trim().to_owned();
        let subject = self.git_read(["log", "-1", "--no-show-signature", "--format=%s", target, "--"])?.stdout_string();
        let message = format!("fixup! {}", subject.trim());
        let made =
            self.git_write(["commit-tree", &tree, "-p", &head, "-m", &message])?.stdout_string().trim().to_owned();

        let mut steps = Vec::new();
        for oid in &after {
            steps.push(step(RebaseAction::Pick, oid));
            if oid == target {
                steps.push(step(RebaseAction::Fixup, &made));
            }
        }
        let name = format!("refs/heads/{branch}");
        // From here on the index and the branch are the same, so only what isn't staged is a change.
        self.git_write(["update-ref", "-m", "fixup: the staged changes", &name, &made, &head])?;
        let note = Note { what: "fixup".into(), branch, before: head, made, others, staged: None };
        self.rewrite_with(parent.as_deref(), &steps, note)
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
