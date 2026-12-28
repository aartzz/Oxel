//! Changing the past: the message, author or date of an earlier commit, melting commits together, dropping, splitting,
//! and moving files from one commit to another. All of it is a rebase of the checked out branch, and other branches on
//! the rewritten commits move along.
//!
//! What it needs to know after a conflict lies in git's own folder for the rebase, so it goes away with it.

use crate::rebase::{Amend, RebaseAction, RebaseStep};
use crate::run::validate_name;
use crate::undo::{Moved, UndoEntry};
use crate::{FileChange, GitError, Repo, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

/// The names of these changes in the list of what can be undone.
pub(crate) const WHAT: [&str; 6] = ["message", "author", "squash", "drop", "split", "move files"];

/// What to do with the commits that `look_at_rewriting` looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The whole new message.
    Message(String),
    /// The date as in `2026-12-26 14:30:00 +0100`. `None` keeps it.
    Author {
        name: String,
        email: String,
        date: Option<String>,
    },
    /// Melts all of them into the oldest one, with this message.
    Squash(String),
    Drop,
    /// The first commit gets these files, the second one the others.
    Split {
        files: Vec<String>,
        first: String,
        second: String,
    },
    /// Takes these files' changes out of `from` and adds them to `to`.
    MoveFiles {
        files: Vec<String>,
        from: String,
        to: String,
    },
}

/// What rewriting some commits means, to ask before it. `rewrite` refuses if the branch moved since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rewriting {
    /// The oldest first.
    pub commits: Vec<RewrittenCommit>,
    pub branch: String,
    pub head: String,
    /// How many commits get a new SHA, those after them too.
    pub count: usize,
    /// A branch on a remote that has the oldest one already, as in `origin/main`.
    pub pushed: Option<String>,
    /// Other branches that move along.
    pub along: Vec<String>,
    /// Other branches that keep the commits as they are now.
    pub staying: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewrittenCommit {
    pub oid: String,
    pub message: String,
    pub author: String,
    pub email: String,
    /// As in `2026-12-26 14:30:00 +0100`.
    pub date: String,
    pub files: Vec<FileChange>,
}

/// The commits of the checked out branch from one on.
pub(crate) struct Range {
    pub branch: String,
    pub head: String,
    /// `None` if it starts with the first commit of all.
    pub parent: Option<String>,
    /// The oldest first.
    pub oids: Vec<String>,
    /// Other branches on them, and where they are.
    pub others: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Note {
    pub what: String,
    pub branch: String,
    /// The branch before anything happened.
    pub before: String,
    /// Where it was when the rebase started: with the staged changes on top, for a fixup.
    pub made: String,
    /// Other branches that move along, and where they were.
    pub others: Vec<(String, String)>,
    /// The tree of what was staged, which `--autostash` forgets.
    pub staged: Option<String>,
}

impl Repo {
    /// What rewriting these commits would touch. Refuses what `rewrite` can't do.
    pub fn look_at_rewriting(&self, oids: &[String]) -> Result<Rewriting> {
        self.can_rewrite()?;
        let range = self.range_from(oids)?;
        let chosen = self.commit_ids(oids)?;
        let commits = range.oids.iter().filter(|oid| chosen.contains(*oid));
        let commits = commits.map(|oid| self.rewritten_commit(oid)).collect::<Result<_>>()?;
        let along: Vec<String> = range.others.iter().map(|(name, _)| name.clone()).collect();
        let args = ["for-each-ref", "--format=%(refname:lstrip=2)", "--contains", &range.oids[0], "refs/heads/"];
        let staying = self.git_read(args)?.stdout_string();
        let staying = staying.lines().filter(|name| *name != range.branch && !along.iter().any(|a| a == name));
        Ok(Rewriting {
            commits,
            staying: staying.map(str::to_owned).collect(),
            along,
            pushed: self.pushed_to(&range.oids[0])?,
            count: range.oids.len(),
            branch: range.branch,
            head: range.head,
        })
    }

    /// The commits of this branch that can be rewritten, the newest first: those after the last merge, at most 200.
    pub fn rewritable(&self) -> Result<Vec<(String, String)>> {
        let merge = self.git_read(["rev-list", "--merges", "--max-count=1", "HEAD", "--"])?.stdout_string();
        let range = match merge.trim() {
            "" => "HEAD".to_owned(),
            merge => format!("{merge}..HEAD"),
        };
        let args = ["log", "-z", "--topo-order", "--max-count=200", "--no-show-signature", "--format=%H %s", &range];
        let list = self.git_read(args.into_iter().chain(["--"]))?.stdout_string();
        let commits = list.split('\0').filter_map(|line| line.split_once(' '));
        Ok(commits.map(|(oid, subject)| (oid.to_owned(), subject.to_owned())).collect())
    }

    /// Changes the past as shown before. A conflict leaves a rebase under way. If a hook or signing says no, everything
    /// is as before.
    pub fn rewrite(&self, seen: &Rewriting, change: &Change) -> Result<()> {
        self.can_rewrite()?;
        let oids: Vec<String> = seen.commits.iter().map(|c| c.oid.clone()).collect();
        let range = self.range_from(&oids)?;
        // Somebody may have pushed it meanwhile, and the warning would be missing.
        if range.branch != seen.branch || range.head != seen.head || self.pushed_to(&range.oids[0])? != seen.pushed {
            return Err(GitError::Changed(seen.branch.clone()));
        }
        let can_conflict = matches!(change, Change::Squash(_) | Change::Drop | Change::MoveFiles { .. });
        if can_conflict
            && let Some(file) = self.status()?.files.iter().find(|f| f.staged.is_some() && f.unstaged.is_some())
        {
            return refuse(&format!("{} is staged and was changed again since. Commit or stash it first.", file.path));
        }
        let (what, steps) = self.steps_for(seen, &range, change)?;
        self.take_snapshot("before changing the past")?;
        let tree = self.git_write(["write-tree"])?.stdout_string().trim().to_owned();
        let staged = (tree != self.tree_in(&range.head)?).then_some(tree);
        let Range { branch, head, parent, others, .. } = range;
        let note = Note { what: what.into(), branch, made: head.clone(), before: head, others, staged };
        self.rewrite_with(parent.as_deref(), &steps, note)
    }

    /// The steps of the rebase. An `Amend` only follows a step that can't conflict: after skipping that one, it would
    /// change the commit before.
    fn steps_for(&self, seen: &Rewriting, range: &Range, change: &Change) -> Result<(&'static str, Vec<RebaseStep>)> {
        let one = || match seen.commits.as_slice() {
            [one] => Ok(one),
            _ => refuse("Choose one commit."),
        };
        let all = |f: &dyn Fn(&str) -> Vec<RebaseStep>| range.oids.iter().flat_map(|oid| f(oid)).collect();
        let pick = |oid: &str| step(RebaseAction::Pick, oid);
        let amend = |amend: Amend| step(RebaseAction::Amend(amend), &range.oids[0]);
        let say = |message: &str| amend(Amend { message: Some(message.to_owned()), ..Amend::default() });
        let is_chosen = |oid: &str| seen.commits.iter().any(|c| c.oid == oid);
        Ok(match change {
            Change::Message(message) => {
                let target = one()?;
                check_message(message)?;
                let steps = |oid: &str| match oid == target.oid {
                    true => vec![pick(oid), say(message)],
                    false => vec![pick(oid)],
                };
                ("message", all(&steps))
            }
            Change::Author { name, email, date } => {
                let target = one()?;
                let author = author(name, email)?;
                if date.as_deref().is_some_and(|date| !valid_date(date)) {
                    return refuse("Write the date as in 2026-12-26 14:30:00 +0100.");
                }
                let change = Amend { message: None, author: Some(author), date: date.clone() };
                let steps = |oid: &str| match oid == target.oid {
                    true => vec![pick(oid), amend(change.clone())],
                    false => vec![pick(oid)],
                };
                ("author", all(&steps))
            }
            Change::Squash(message) => {
                check_message(message)?;
                let Some((first, others)) = seen.commits.split_first().filter(|(_, others)| !others.is_empty()) else {
                    return refuse("Choose two commits or more.");
                };
                let steps = |oid: &str| {
                    if oid == first.oid {
                        let others = others.iter().map(|c| step(RebaseAction::Fixup, &c.oid));
                        [pick(oid)].into_iter().chain(others).chain([say(message)]).collect()
                    } else if is_chosen(oid) {
                        vec![step(RebaseAction::Gone, oid)]
                    } else {
                        vec![pick(oid)]
                    }
                };
                ("squash", all(&steps))
            }
            Change::Drop => {
                if range.parent.is_none() {
                    let kept = range.oids.iter().position(|oid| !is_chosen(oid));
                    let Some(kept) = kept else { return refuse("The branch would have no commit left.") };
                    if range.others.iter().any(|(_, oid)| range.oids[..kept].contains(oid)) {
                        return refuse("Another branch is on this commit, and would have no commit left.");
                    }
                }
                let steps = |oid: &str| match is_chosen(oid) {
                    true => vec![step(RebaseAction::Drop, oid)],
                    false => vec![pick(oid)],
                };
                ("drop", all(&steps))
            }
            Change::Split { files, first, second } => {
                let target = one()?;
                check_message(first)?;
                check_message(second)?;
                let (a, b) = self.halves(target, files)?;
                let steps = |oid: &str| match oid == target.oid {
                    // Each is made once more, so that git signs it as the settings say.
                    true => vec![pick(&a), say(first), pick(&b), say(second), step(RebaseAction::Gone, oid)],
                    false => vec![pick(oid)],
                };
                ("split", all(&steps))
            }
            Change::MoveFiles { files, from, to } => {
                let [older, newer] = seen.commits.as_slice() else { return refuse("Choose two commits.") };
                let ends = [older.oid.as_str(), newer.oid.as_str()];
                if from == to || !ends.contains(&from.as_str()) || !ends.contains(&to.as_str()) {
                    return refuse("Choose two commits.");
                }
                let (source, later) = if older.oid == *from { (older, true) } else { (newer, false) };
                // Two commits instead of one, the part that moves on the side of where it goes.
                let (rest, part) = if later {
                    let moves = |f: &&FileChange| files.contains(&f.path);
                    check_files(source, files)?;
                    let stay = source.files.iter().filter(|f| !moves(f)).map(|f| f.path.clone()).collect::<Vec<_>>();
                    self.halves(source, &stay)?
                } else {
                    let (part, rest) = self.halves(source, files)?;
                    (rest, part)
                };
                let steps = |oid: &str| {
                    if oid == from {
                        let mut steps = vec![pick(&rest)];
                        // Git takes this one as it is, without signing it, because nothing before it changed.
                        if later {
                            steps.push(amend(Amend::default()));
                        }
                        steps.push(step(RebaseAction::Gone, oid));
                        steps
                    } else if oid == to {
                        vec![pick(oid), step(RebaseAction::Fixup, &part)]
                    } else {
                        vec![pick(oid)]
                    }
                };
                ("move files", all(&steps))
            }
        })
    }

    /// Two commits in a row that do what `commit` does. The first one has the changes of `files`.
    fn halves(&self, commit: &RewrittenCommit, files: &[String]) -> Result<(String, String)> {
        check_files(commit, files)?;
        let oid = &commit.oid;
        let parent = self.parent_of(oid)?;
        let mut paths: HashSet<&str> = HashSet::new();
        for file in commit.files.iter().filter(|f| files.contains(&f.path)) {
            paths.insert(&file.path);
            // A copy leaves the other file as it is, and then it isn't in the list below.
            paths.extend(file.old_path.as_deref());
        }
        let args = ["diff-tree", "-r", "-z", "--raw", "--no-abbrev", "--no-renames", "--no-commit-id", "--root", oid];
        let raw = self.git_read(args)?.stdout;
        let mut parts = raw.split(|b| *b == 0);
        let (mut gone, mut new) = (Vec::new(), Vec::new());
        let mut wanted: BTreeSet<Vec<u8>> = BTreeSet::new();
        while let (Some(meta), Some(path)) = (parts.next().filter(|m| !m.is_empty()), parts.next()) {
            if !paths.contains(&*String::from_utf8_lossy(path)) {
                continue;
            }
            wanted.insert(path.to_vec());
            // `:old-mode new-mode old-oid new-oid status`
            let meta = String::from_utf8_lossy(meta);
            let fields: Vec<&str> = meta.split(' ').collect();
            let [_, mode, _, blob, _] = fields[..] else {
                return Err(GitError::Gix(format!("git diff-tree said {meta}")));
            };
            let list = if mode == "000000" { &mut gone } else { &mut new };
            list.extend_from_slice(format!("{mode} {blob}\t").as_bytes());
            list.extend_from_slice(path);
            list.push(0);
        }
        // Removed ones first, because a folder may take a file's place.
        gone.extend(new);
        let tree = self.with_own_index(false, |env| {
            self.git_write_env(["read-tree", parent.as_deref().unwrap_or("--empty")], env, None)?;
            self.git_write_env(["update-index", "-z", "--index-info"], env, Some(&gone))?;
            Ok(self.git_write_env(["write-tree"], env, None)?.stdout_string().trim().to_owned())
        })?;
        // Where a file became a folder, git also takes out the one that wasn't chosen.
        let empty = self.git_write_env(["hash-object", "-t", "tree", "--stdin"], &[], Some(b""))?.stdout_string();
        let below = parent.as_deref().unwrap_or(empty.trim());
        let args = ["diff-tree", "-r", "-z", "--name-only", "--no-renames", below, &tree, "--"];
        let changed = self.git_read(args)?.stdout;
        let changed: BTreeSet<Vec<u8>> = changed.split(|b| *b == 0).filter(|p| !p.is_empty()).map(Vec::from).collect();
        if changed != wanted {
            return refuse("A file and a folder change places in this commit. Choose both, or neither.");
        }
        let env = [("NAME", &commit.author), ("EMAIL", &commit.email), ("DATE", &commit.date)];
        let env = env.map(|(key, value)| (format!("GIT_AUTHOR_{key}"), OsString::from(value)));
        let env: Vec<(&str, OsString)> = env.iter().map(|(key, value)| (key.as_str(), value.clone())).collect();
        let make = |tree: &str, parent: Option<&str>| {
            let mut args = vec!["commit-tree", tree];
            args.extend(parent.map(|p| ["-p", p]).into_iter().flatten());
            let out = self.git_write_env(args, &env, Some(commit.message.as_bytes()))?;
            Ok::<_, GitError>(out.stdout_string().trim().to_owned())
        };
        let first = make(&tree, parent.as_deref())?;
        let second = make(&self.tree_in(oid)?, Some(&first))?;
        Ok((first, second))
    }

    fn rewritten_commit(&self, oid: &str) -> Result<RewrittenCommit> {
        let format = "--format=%an%x00%ae%x00%ad%x00%B";
        let args = ["log", "-1", "--no-show-signature", "--no-mailmap", "--encoding=UTF-8", "--date=iso", format, oid];
        let out = self.git_read(args.into_iter().chain(["--"]))?.stdout_string();
        let mut parts = out.splitn(4, '\0').map(str::to_owned);
        let mut next = || parts.next().unwrap_or_default();
        let (author, email, date, message) = (next(), next(), next(), next().trim_end().to_owned());
        let args = ["diff-tree", "-r", "-z", "-M", "--name-status", "--no-commit-id", "--root", oid];
        let files = crate::patch::parse_name_status_z(&self.git_read(args)?.stdout);
        Ok(RewrittenCommit { oid: oid.to_owned(), message, author, email, date, files })
    }

    /// Nothing else is under way.
    pub(crate) fn can_rewrite(&self) -> Result<()> {
        if self.operation()?.is_some() || !self.conflicts()?.is_empty() {
            return refuse("Finish or abort what is under way first.");
        }
        Ok(())
    }

    /// Everything from the oldest of these commits to the end of the branch.
    pub(crate) fn range_from(&self, commits: &[String]) -> Result<Range> {
        let Some((branch, head)) = self.current_branch_oid() else {
            return refuse("Switch to a branch first.");
        };
        let mut oldest: Option<(usize, String)> = None;
        for oid in self.commit_ids(commits)? {
            if !self.git_read_raw(["merge-base", "--is-ancestor", &oid, &head])?.status.success() {
                return refuse("This commit isn't on the branch that is checked out.");
            }
            let after = self.git_read(["rev-list", "--count", &format!("{oid}..{head}"), "--"])?.stdout_string();
            let after = after.trim().parse().map_err(|_| GitError::Gix(format!("git rev-list said {after}")))?;
            if oldest.as_ref().is_none_or(|(most, _)| after > *most) {
                oldest = Some((after, oid));
            }
        }
        let Some((_, oldest)) = oldest else { return refuse("Choose a commit.") };
        let parent = self.parent_of(&oldest)?;
        let range = match &parent {
            Some(parent) => format!("{parent}..{head}"),
            None => head.clone(),
        };
        if !self.git_read(["rev-list", "--merges", "--max-count=1", &range, "--"])?.stdout.is_empty() {
            return refuse("There is a merge in between, and rewriting would flatten it.");
        }
        let oids = self.git_read(["rev-list", "--reverse", "--topo-order", &range, "--"])?.stdout_string();
        let others = self.branches_in(&range, &branch)?;
        Ok(Range { branch, head, parent, oids: oids.lines().map(str::to_owned).collect(), others })
    }

    /// `None` for the first commit of all. Refuses where the clone only doesn't have the parent.
    fn parent_of(&self, oid: &str) -> Result<Option<String>> {
        let parent = self.git_read_raw(["rev-parse", "-q", "--verify", &format!("{oid}^1")])?;
        if parent.status.success() {
            return Ok(Some(parent.stdout_string().trim().to_owned()));
        }
        if self.git_read(["rev-parse", "--is-shallow-repository"])?.stdout_string().trim() == "true" {
            return refuse("This clone doesn't have the commits before this one. Get the whole history first.");
        }
        Ok(None)
    }

    pub(crate) fn tree_in(&self, commit: &str) -> Result<String> {
        let name = format!("{commit}^{{tree}}");
        Ok(self.git_read(["rev-parse", "-q", "--verify", &name])?.stdout_string().trim().to_owned())
    }

    fn commit_ids(&self, names: &[String]) -> Result<BTreeSet<String>> {
        let id = |name: &String| {
            validate_name(name, "commit")?;
            let out = self.git_read_raw(["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")])?;
            if !out.status.success() {
                return Err(GitError::NotFound(name.to_owned()));
            }
            Ok(out.stdout_string().trim().to_owned())
        };
        names.iter().map(id).collect()
    }

    /// Branches on the commits of a range. Not the current one, and none that another working copy has checked out.
    fn branches_in(&self, range: &str, current: &str) -> Result<Vec<(String, String)>> {
        let oids = self.git_read(["rev-list", range, "--"])?.stdout_string();
        let oids: HashSet<&str> = oids.lines().collect();
        let elsewhere: Vec<String> = self.worktrees()?.into_iter().filter_map(|t| t.branch).collect();
        let all = self.branches()?.into_iter().filter(|b| b.remote.is_none() && b.name != current);
        let all = all.filter(|b| oids.contains(b.oid.as_str()) && !elsewhere.contains(&b.name));
        Ok(all.map(|b| (b.name, b.oid)).collect())
    }

    /// Runs the rebase and leaves the note if it stops at a conflict. Stopped by anything else, it is given up.
    pub(crate) fn rewrite_with(&self, onto: Option<&str>, steps: &[RebaseStep], note: Note) -> Result<()> {
        let result = self.rebase_with(onto, steps, Some(&note.others));
        if self.operation()?.is_some() {
            if !self.conflicts()?.is_empty() {
                let text = serde_json::to_vec(&note).map_err(|e| GitError::Gix(e.to_string()))?;
                crate::run::atomic_write(&self.note_file(), &text)?;
                return result;
            }
            self.git_write(["rebase", "--abort"])?;
            self.clean_rebase_files();
            self.rewrite_given_up(&note)?;
            return Err(match result {
                Ok(()) => GitError::InvalidInput("Git stopped in the middle, so nothing was changed.".into()),
                Err(err) => without_advice(err),
            });
        }
        match result {
            Ok(()) => {
                // Only dropping and a fixup may end with other files. Taking a commit's place in the order can bring back
                // what one in between removed, without any conflict.
                let same = matches!(note.what.as_str(), "drop" | "fixup")
                    || self.tree_in("HEAD")? == self.tree_in(&note.before)?;
                let again = Note { others: Vec::new(), ..note.clone() };
                let done = self.rewrite_done(note);
                if !same {
                    self.undo_last()?;
                    self.stage_again(&again)?;
                    return refuse(
                        "The commits in between change the same lines, and the files would end up different. Nothing was changed.",
                    );
                }
                done?;
                Ok(())
            }
            Err(err) => {
                self.rewrite_given_up(&note)?;
                Err(err)
            }
        }
    }

    /// The note of a rebase that `rewrite_with` started. To be read before git goes on, because it goes with the rebase.
    pub(crate) fn rewrite_under_way(&self) -> Option<Note> {
        serde_json::from_slice(&fs::read(self.note_file()).ok()?).ok()
    }

    /// Records what a finished rebase did.
    pub(crate) fn rewrite_done(&self, note: Note) -> Result<()> {
        let conflicts = !self.conflicts()?.is_empty();
        if let Some((branch, now)) = self.current_branch_oid().filter(|(branch, _)| *branch == note.branch) {
            if !conflicts {
                self.stage_again(&note)?;
            }
            let moved = |(name, old): (String, String)| {
                let new = self.local_branch_oid(&name)?;
                (new != old).then_some(Moved { branch: name, old_oid: old, new_oid: new })
            };
            let also = note.others.into_iter().filter_map(moved).collect();
            let with_staged = (note.what == "fixup").then_some(note.made);
            if now != note.before {
                let entry = UndoEntry::now(&note.what, &branch, &note.before, &now);
                self.push_undo(UndoEntry { also, with_staged, ..entry })?;
            }
        }
        if conflicts {
            return Err(GitError::Conflict(
                "The commits are rewritten. What wasn't committed conflicts with them now, and is kept as a stash too."
                    .into(),
            ));
        }
        Ok(())
    }

    /// After an abort, a fixup's branch still has the extra commit. Without it the changes are staged again.
    pub(crate) fn rewrite_given_up(&self, note: &Note) -> Result<()> {
        if note.made != note.before {
            let name = format!("refs/heads/{}", note.branch);
            self.git_write(["update-ref", "-m", "fixup: given up", &name, &note.before, &note.made])?;
        }
        self.stage_again(note)
    }

    /// Git keeps what was staged as a change that isn't. Only with the same files below can it be staged as it was.
    fn stage_again(&self, note: &Note) -> Result<()> {
        let Some(staged) = &note.staged else { return Ok(()) };
        if self.conflicts()?.is_empty() && self.tree_in("HEAD")? == self.tree_in(&note.before)? {
            self.git_write(["read-tree", staged])?;
            self.git_write_raw(["update-index", "-q", "--refresh"])?;
        }
        Ok(())
    }

    fn note_file(&self) -> PathBuf {
        self.git_dir().join("rebase-merge/oxel-rewrite")
    }
}

fn refuse<T>(why: &str) -> Result<T> {
    Err(GitError::InvalidInput(why.into()))
}

pub(crate) fn step(action: RebaseAction, oid: &str) -> RebaseStep {
    RebaseStep { action, oid: oid.to_owned(), subject: String::new(), body: String::new() }
}

fn check_message(message: &str) -> Result<()> {
    if message.trim().is_empty() || message.contains('\0') {
        return refuse("A commit needs a message.");
    }
    Ok(())
}

fn check_files(commit: &RewrittenCommit, files: &[String]) -> Result<()> {
    let chosen = commit.files.iter().filter(|f| files.contains(&f.path)).count();
    if chosen == 0 || chosen == commit.files.len() || files.iter().any(|f| commit.files.iter().all(|c| c.path != *f)) {
        return refuse("Choose some of the commit's files, but not all of them.");
    }
    Ok(())
}

fn author(name: &str, email: &str) -> Result<String> {
    let (name, email) = (name.trim(), email.trim());
    let bad = |text: &str| text.is_empty() || text.contains(|c: char| c.is_control() || matches!(c, '<' | '>'));
    if bad(name) || bad(email) {
        return refuse("A name and an email address are needed, without < and >.");
    }
    Ok(format!("{name} <{email}>"))
}

/// Whether it is a date as in `2026-12-26 14:30:00 +0100`. Git takes the time of now for anything it can't read.
pub fn valid_date(text: &str) -> bool {
    let shape = "dddd-dd-dd dd:dd:dd sdddd";
    let fits = |(c, s): (char, char)| match s {
        'd' => c.is_ascii_digit(),
        's' => matches!(c, '+' | '-'),
        s => c == s,
    };
    if text.len() != shape.len() || !text.chars().zip(shape.chars()).all(fits) {
        return false;
    }
    let number = |at: std::ops::Range<usize>| text[at].parse::<u32>().unwrap_or(u32::MAX);
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1971..2100).contains(&year)
        && (1..=days).contains(&day)
        && number(11..13) < 24
        && number(14..16) < 60
        && number(17..19) < 60
        && number(21..23) <= 14
        && number(23..25) < 60
}

/// Git's advice to go on with the rebase is wrong once it was given up.
fn without_advice(err: GitError) -> GitError {
    let cut = |text: String| {
        let said = text.split("warning: execution failed:").next().unwrap_or_default();
        // How far git is and what it runs. What comes after it is from the hook, or why git refused.
        let own = |line: &&str| !line.contains("Executing: ") && !line.trim_start().starts_with("Rebasing (");
        let said = said.split(['\n', '\r']).filter(own).collect::<Vec<_>>().join("\n").trim().to_owned();
        match said.is_empty() {
            true => "A hook or git refused the commit, and didn't say why. Nothing was changed.".to_owned(),
            false => format!("{said}\n\nNothing was changed."),
        }
    };
    match err {
        GitError::Command { stderr, .. } if stderr.contains("Executing: git commit") => {
            GitError::Program { what: "Making the new commit".into(), said: cut(stderr) }
        }
        GitError::Command { what, stderr } => GitError::Command { what, stderr: cut(stderr) },
        GitError::HookFailed(said) => GitError::HookFailed(cut(said)),
        GitError::Signing { why, said } => GitError::Signing { why, said: cut(said) },
        err => err,
    }
}
