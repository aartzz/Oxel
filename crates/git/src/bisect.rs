//! Finding the commit that broke something. Git keeps the state, so it is still there after a restart. What git doesn't
//! know, the changes that were stashed first, is in `.git/oxel/bisect.json`.

use crate::hooks::watch;
use crate::run::validate_name;
use crate::{GitError, Operation, Repo, Result, Stop};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const STASH: &str = "Before the bisect";
const LEFT_OVER: &str = "Changed during the bisect";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Good,
    Bad,
    Skip,
}

/// A commit and its subject.
type Named = (String, String);

/// How far a bisect is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bisect {
    /// The checked out commit, and its subject.
    pub at: (String, String),
    /// The branch or commit that it ends on.
    pub start: String,
    /// What git calls the two sides: "good" and "bad", unless it was started in a terminal with other words.
    pub good: String,
    pub bad: String,
    /// How many commits can still be the one, and about how many answers that takes. `None` until both sides are known.
    pub left: Option<(usize, usize)>,
    /// The commit that broke it, and its subject.
    pub found: Option<(String, String)>,
    /// If only skipped commits are left, it is one of these.
    pub maybe: Vec<(String, String)>,
    /// Changes wait in a stash until the end.
    pub stashed: bool,
    log: String,
}

impl Bisect {
    pub fn is_over(&self) -> bool {
        self.found.is_some() || !self.maybe.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BisectRun {
    /// `Bisect` says what was found.
    Over,
    Stopped,
}

/// What git doesn't remember about a bisect.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    stash: Option<String>,
    /// Where the branch was, in case that it is deleted meanwhile.
    tip: String,
    /// The start of git's log. If it differs, this belongs to an earlier bisect that was ended elsewhere.
    log: String,
}

impl Repo {
    fn bisect_file(&self) -> Result<PathBuf> {
        Ok(self.oxel_dir()?.join("bisect.json"))
    }

    fn bisect_log(&self) -> String {
        fs::read_to_string(self.git_dir().join("BISECT_LOG")).unwrap_or_default()
    }

    fn bisect_kept(&self) -> Option<Kept> {
        let kept: Kept = serde_json::from_str(&fs::read_to_string(self.bisect_file().ok()?).ok()?).ok()?;
        self.bisect_log().starts_with(&kept.log).then_some(kept)
    }

    fn keep_bisect(&self, kept: &Kept) -> Result<()> {
        let text = serde_json::to_string(kept).map_err(|e| GitError::Gix(e.to_string()))?;
        Ok(fs::write(self.bisect_file()?, text)?)
    }

    /// The bisect in progress. With the last answer in `known`, nothing is counted again if nothing changed.
    pub fn bisect(&self, known: Option<&Bisect>) -> Result<Option<Bisect>> {
        if self.operation()? != Some(Operation::Bisect) {
            return Ok(None);
        }
        let read = |name: &str| fs::read_to_string(self.git_dir().join(name)).unwrap_or_default().trim().to_owned();
        let log = self.bisect_log();
        let oid = self.head()?.oid.unwrap_or_default();
        if let Some(known) = known.filter(|k| k.log == log && k.at.0 == oid) {
            return Ok(Some(known.clone()));
        }
        let terms = read("BISECT_TERMS");
        let mut terms = terms.lines().map(str::to_owned);
        let bad = terms.next().unwrap_or_else(|| "bad".into());
        let good = terms.next().unwrap_or_else(|| "good".into());
        let subject = self.git_read(["log", "-1", "--no-show-signature", "--format=%s", &oid, "--"])?.stdout_string();
        let (found, maybe) = ending(&log, &bad);
        let refs = self.git_read(["for-each-ref", "--format=%(refname)", "refs/bisect/"])?.stdout_string();
        let (bad_ref, good_refs) = (format!("refs/bisect/{bad}"), format!("refs/bisect/{good}-"));
        let goods: Vec<&str> = refs.lines().filter(|r| r.starts_with(&good_refs)).collect();
        let left = if refs.lines().any(|r| r == bad_ref) && !goods.is_empty() {
            let mut args = vec!["rev-list", "--bisect-vars", &bad_ref, "--not"];
            args.extend(goods);
            args.push("--");
            count(&self.git_read(args)?.stdout_string())
        } else {
            None
        };
        Ok(Some(Bisect {
            at: (oid, subject.trim_end().to_owned()),
            start: read("BISECT_START"),
            left,
            found,
            maybe,
            stashed: self.bisect_kept().is_some_and(|k| k.stash.is_some()),
            good,
            bad,
            log,
        }))
    }

    /// The newest commit of the checked out branch that is older than `time`, for "It worked last week".
    pub fn commit_before(&self, time: i64) -> Result<Option<String>> {
        let args = ["rev-list", "-1", "--first-parent", &format!("--before={time}"), "HEAD", "--"];
        let oid = self.git_read(args)?.stdout_string().trim().to_owned();
        Ok(Some(oid).filter(|o| !o.is_empty()))
    }

    /// Checks out a commit in the middle between the two. Changes are stashed first, and `bisect_end` brings them back.
    /// Files that git doesn't track stay, since one of them may be the test.
    pub fn bisect_start(&self, bad: &str, good: &str) -> Result<()> {
        let refuse = |why: String| Err(GitError::InvalidInput(why));
        if self.operation()?.is_some() {
            return refuse("Finish or abort what is in progress first.".into());
        }
        let commit = |name: &str| -> Result<String> {
            validate_name(name, "commit")?;
            let out = self.git_read_raw(["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")])?;
            if !out.status.success() {
                return Err(GitError::InvalidInput(format!("There is no commit “{name}”.")));
            }
            Ok(out.stdout_string().trim().to_owned())
        };
        let (bad, good) = (commit(bad)?, commit(good)?);
        if bad == good {
            return refuse("Both are the same commit.".into());
        }
        let older = |a: &str, b: &str| -> Result<bool> {
            Ok(self.git_read_raw(["merge-base", "--is-ancestor", a, b])?.status.success())
        };
        if older(&bad, &good)? {
            return refuse("The commit that worked is newer than the one that doesn't. Swap them.".into());
        }
        let base = self.git_read_raw(["merge-base", &good, &bad])?.stdout_string().trim().to_owned();
        if base.is_empty() {
            return refuse("These two commits have no history in common.".into());
        }
        if let Some(file) = self.replaced_between(&base, &bad)? {
            return refuse(format!("{file} would be overwritten, and git doesn't know this file. Move it first."));
        }

        let head = self.head()?;
        let mut kept = Kept { stash: None, tip: head.oid.unwrap_or_default(), log: String::new() };
        if self.status()?.files.iter().any(|f| f.conflicted) {
            return refuse("Resolve the conflicts first.".into());
        }
        let newest = || -> Result<Option<String>> { Ok(self.stashes()?.into_iter().next().map(|s| s.oid)) };
        let before = newest()?;
        self.stash(Some(STASH), false)?;
        kept.stash = newest()?.filter(|now| Some(now) != before.as_ref());
        let started = self.keep_bisect(&kept).and_then(|()| {
            self.git_write(["bisect", "start", &bad, &good, "--"])?;
            // Everything after this is added at the end.
            kept.log = self.bisect_log();
            self.keep_bisect(&kept)
        });
        if let Err(err) = started {
            // As if it had never begun.
            if self.operation()? == Some(Operation::Bisect) {
                self.bisect_end()?;
            } else {
                self.bring_back(&kept)?;
            }
            return Err(err);
        }
        Ok(())
    }

    /// A file on disk that git doesn't track, ignored ones too, and that some commit after `base` up to `bad` has.
    fn replaced_between(&self, base: &str, bad: &str) -> Result<Option<String>> {
        let untracked = self.git_read(["ls-files", "-o", "-z"])?.stdout_string();
        let untracked: HashSet<&str> = untracked.split('\0').filter(|p| !p.is_empty()).collect();
        if untracked.is_empty() {
            return Ok(None);
        }
        // Also what stands where a commit has a folder.
        let hit = |path: &str| {
            let above = path.match_indices('/').map(|(i, _)| &path[..i]);
            above.chain([path]).find(|p| untracked.contains(p)).map(str::to_owned)
        };
        let tree = self.git_read(["ls-tree", "-r", "-z", "--name-only", "--full-tree", bad])?.stdout_string();
        if let Some(file) = tree.split('\0').find_map(hit) {
            return Ok(Some(file));
        }
        let range = format!("{base}..{bad}");
        // What a commit in between has and the last one doesn't was removed on the way.
        let args = ["log", "--no-show-signature", "--format=", "--name-only", "-z", "-m", "--no-renames"];
        let args = args.into_iter().chain(["--diff-filter=D", &range, "--"]);
        let removed = self.git_read(args)?.stdout_string();
        Ok(removed.split('\0').map(|p| p.trim_start_matches('\n')).find_map(hit))
    }

    /// Answers for the commit `seen`, and checks out the next one. Refuses if another one is checked out by now.
    pub fn bisect_mark(&self, verdict: Verdict, seen: &str) -> Result<()> {
        let refuse = |why: &str| Err(GitError::InvalidInput(why.into()));
        let Some(now) = self.bisect(None)? else {
            return refuse("The bisect has ended.");
        };
        if now.at.0 != seen {
            return refuse("Another commit is checked out by now. Look at it again.");
        }
        if now.is_over() {
            return refuse("The bisect has its answer already.");
        }
        let word = match verdict {
            Verdict::Good => &now.good,
            Verdict::Bad => &now.bad,
            Verdict::Skip => "skip",
        };
        match self.git_write(["bisect", word]) {
            Ok(_) => Ok(()),
            // Git also fails when only skipped commits are left, which is an answer too.
            Err(err) => match self.bisect(None)? {
                Some(b) if b.is_over() => Ok(()),
                _ => Err(err),
            },
        }
    }

    /// Lets a command answer until the commit is found, as `git bisect run` does: 0 is good, 125 skips, anything else up
    /// to 127 is bad. It isn't git's own loop, so a quit or a Stop leaves the clone on the commit it is at.
    pub fn bisect_run(&self, command: &str, stop: &Stop, output: &mut dyn FnMut(&str)) -> Result<BisectRun> {
        if command.trim().is_empty() {
            return Err(GitError::InvalidInput("Write a command first.".into()));
        }
        loop {
            let Some(now) = self.bisect(None)? else {
                return Err(GitError::InvalidInput("The bisect has ended.".into()));
            };
            if now.is_over() {
                return Ok(BisectRun::Over);
            }
            let (oid, subject) = &now.at;
            output(&format!("▸ {} {subject}\n", &oid[..oid.len().min(7)]));
            // The user's shell, because an app has no `PATH` of a terminal. Its output goes where it is read at once.
            let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
            let mut run = Command::new("/bin/sh");
            run.args(["-c", r#"exec "$0" -l -c "$1" 1>&2"#]).arg(shell).arg(command).current_dir(self.path());
            let ended = watch(run, None, None, stop, output)?;
            if stop.is_asked() {
                return Ok(BisectRun::Stopped);
            }
            let failed = |what: String, said: String| Err(GitError::Program { what, said });
            let Some(ended) = ended else { return Ok(BisectRun::Stopped) };
            let (verdict, word) = match ended.status.code() {
                Some(0) => (Verdict::Good, &now.good),
                Some(125) => (Verdict::Skip, &"skipped".to_owned()),
                // The shell's own answers. Taken as "bad", they would blame a commit for a typing mistake.
                Some(126 | 127) => return failed("Starting the command".into(), ended.said),
                Some(1..=127) => (Verdict::Bad, &now.bad),
                _ => return failed("The command crashed, so it gave no answer. It".into(), ended.said),
            };
            output(&format!("{word}\n\n"));
            self.bisect_mark(verdict, oid)?;
        }
    }

    /// Ends it, found or not: checks out the branch as it was before, and brings the stashed changes back.
    pub fn bisect_end(&self) -> Result<()> {
        if self.operation()? != Some(Operation::Bisect) {
            return Err(GitError::InvalidInput("The bisect has ended.".into()));
        }
        let kept = self.bisect_kept().unwrap_or_default();
        let start = fs::read_to_string(self.git_dir().join("BISECT_START")).unwrap_or_default().trim().to_owned();
        let there = |name: &str| -> Result<Option<String>> {
            if name.is_empty() {
                return Ok(None);
            }
            validate_name(name, "branch")?;
            let out = self.git_read_raw(["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")])?;
            Ok(out.status.success().then(|| out.stdout_string().trim().to_owned()))
        };
        // A branch named like a tag is still the branch.
        let to = match there(&format!("refs/heads/{start}"))? {
            Some(oid) => Some(oid),
            None => there(&start)?,
        };
        let gone = to.is_none();
        let to = to.unwrap_or_else(|| kept.tip.clone());
        let now = self.head()?.oid.unwrap_or_default();
        if !to.is_empty()
            && let Some(file) = self.in_the_way(&now, &to)?.first()
        {
            return Err(GitError::InvalidInput(format!(
                "{file} would be overwritten, and git doesn't know this file. Move it first."
            )));
        }
        // A test may have changed files. They would stop the way back, or mix with the changes from before.
        if self
            .status()?
            .files
            .iter()
            .any(|f| f.staged.is_some() || f.unstaged.is_some_and(|k| k != crate::Kind::Untracked))
        {
            self.stash(Some(LEFT_OVER), false)?;
        }
        if gone && !to.is_empty() {
            self.git_write(["bisect", "reset", &to])?;
        } else {
            self.git_write(["bisect", "reset"])?;
        }
        self.bring_back(&kept)
    }

    fn bring_back(&self, kept: &Kept) -> Result<()> {
        let _ = fs::remove_file(self.bisect_file()?);
        let Some(oid) = &kept.stash else { return Ok(()) };
        // Somebody may have applied it by hand.
        let Ok(stash) = self.stash_selector(oid) else { return Ok(()) };
        self.git_write(["stash", "pop", "--index", &stash]).map(|_| ()).map_err(|err| GitError::Program {
            what: format!("The branch is back, but bringing your changes back from the stash “{STASH}”"),
            said: err.to_string(),
        })
    }
}

/// What the end of git's log says: the commit, or the skipped ones that it can be.
fn ending(log: &str, bad: &str) -> (Option<Named>, Vec<Named>) {
    let (mut found, mut maybe) = (None, vec![]);
    let (first, possible) = (format!("# first {bad} commit: ["), format!("# possible first {bad} commit: ["));
    let commit = |text: &str| text.split_once("] ").map(|(oid, subject)| (oid.to_owned(), subject.to_owned()));
    for line in log.lines() {
        if let Some(rest) = line.strip_prefix(&first) {
            found = commit(rest);
        } else if let Some(rest) = line.strip_prefix(&possible) {
            maybe.extend(commit(rest));
        } else if line.starts_with("git bisect ") {
            (found, maybe) = (None, vec![]);
        }
    }
    (found, maybe)
}

/// Reads `git rev-list --bisect-vars`.
fn count(vars: &str) -> Option<(usize, usize)> {
    let value = |name: &str| vars.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('=')?.trim().parse().ok());
    Some((value("bisect_all")?, value("bisect_steps")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_the_log_says_what_was_found() {
        let log = "# bad: [b] two\n# good: [a] one\ngit bisect start 'b' 'a'\n# first bad commit: [b] two] x\n";
        assert_eq!(ending(log, "bad").0, Some(("b".into(), "two] x".into())));
        assert_eq!(ending(log, "new"), (None, vec![]));
        let more = format!(
            "{log}git bisect skip c\n# only skipped commits left to test\n# possible first bad commit: [c] three\n"
        );
        assert_eq!(ending(&more, "bad"), (None, vec![("c".into(), "three".into())]));
    }

    #[test]
    fn the_count_is_read() {
        let vars = "bisect_rev='abc'\nbisect_nr=49\nbisect_good=49\nbisect_bad=49\nbisect_all=99\nbisect_steps=6\n";
        assert_eq!(count(vars), Some((99, 6)));
        assert_eq!(count(""), None);
    }
}
