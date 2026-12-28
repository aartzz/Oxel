use crate::check_out::whatever_the_hook_says;
use crate::patch::FileChange;
use crate::run::validate_name;
use crate::{GitError, Repo, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_UNDO_ENTRIES: usize = 50;
const MAX_SNAPSHOTS: usize = 20;
const SNAPSHOT_PREFIX: &str = "refs/oxel/snapshots/";

static SNAP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UndoEntry {
    pub what: String,
    pub branch: String,
    /// Empty for the first commit of a branch.
    pub old_oid: String,
    pub new_oid: String,
    pub time: i64,
    /// Other branches that moved along.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Moved>,
    /// `old_oid` with what was staged then as a commit on top, to stage it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with_staged: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Moved {
    pub branch: String,
    pub old_oid: String,
    pub new_oid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub id: String,
    pub oid: String,
    pub time: i64,
    pub message: String,
    /// It also has versions of files that were staged and then changed again, for `restore_staged`.
    pub staged: bool,
}

impl UndoEntry {
    /// Undoing it only moves the branch: the files and what is staged stay.
    pub fn keeps_changes(&self) -> bool {
        matches!(self.what.as_str(), "commit" | "amend" | "fixup")
    }

    /// Whether it changed the past: commits before the last one.
    pub fn rewrote(&self) -> bool {
        crate::rewrite::WHAT.contains(&self.what.as_str())
    }

    pub(crate) fn now(what: &str, branch: &str, old: &str, new: &str) -> Self {
        let (what, branch) = (what.to_owned(), branch.to_owned());
        Self {
            what,
            branch,
            old_oid: old.to_owned(),
            new_oid: new.to_owned(),
            time: now_secs(),
            also: Vec::new(),
            with_staged: None,
        }
    }
}

impl Repo {
    pub(crate) fn oxel_dir(&self) -> Result<PathBuf> {
        let dir = self.git_dir().join("oxel");
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    fn undo_file(&self) -> Result<PathBuf> {
        Ok(self.oxel_dir()?.join("undo.json"))
    }

    pub(crate) fn current_branch_oid(&self) -> Option<(String, String)> {
        let head = self.head().ok()?;
        Some((head.branch?, head.oid?))
    }

    /// Where a commit will go. The commit is empty on a branch that has none yet.
    pub(crate) fn branch_to_commit_on(&self) -> Option<(String, String)> {
        let head = self.head().ok()?;
        Some((head.branch?, head.oid.unwrap_or_default()))
    }

    /// Records a commit. One that ended a merge counts as a merge: without its second parent, the staged changes
    /// would become an ordinary commit.
    pub(crate) fn record_commit(&self, amend: bool, before: Option<(String, String)>) {
        let merged =
            !amend && self.git_read_raw(["rev-parse", "-q", "--verify", "HEAD^2"]).is_ok_and(|o| o.status.success());
        self.record_branch_move(
            if amend {
                "amend"
            } else if merged {
                "merge"
            } else {
                "commit"
            },
            before,
        );
    }

    /// Records a branch move if HEAD stayed on the same branch and its OID changed.
    pub(crate) fn record_branch_move(&self, what: &str, before: Option<(String, String)>) {
        self.record_rebase(what, before, Vec::new());
    }

    /// The branches that git moves along with a rebase, if the user has set it so: all of them, before it starts.
    pub(crate) fn may_move_along(&self) -> Result<Vec<(String, String)>> {
        let on = self.git_read_raw(["config", "--type=bool", "rebase.updateRefs"])?.stdout_string();
        if on.trim() != "true" {
            return Ok(Vec::new());
        }
        let all = self.git_read(["for-each-ref", "--format=%(objectname) %(refname:lstrip=2)", "refs/heads/"])?;
        let all = all.stdout_string();
        Ok(all.lines().filter_map(|l| l.split_once(' ')).map(|(oid, name)| (name.into(), oid.into())).collect())
    }

    /// Records a rebase, and those of `others`, with their commits before, that it moved along.
    pub(crate) fn record_rebase(&self, what: &str, before: Option<(String, String)>, others: Vec<(String, String)>) {
        let Some((branch, old_oid)) = before else {
            return;
        };
        let Some((after_branch, new_oid)) = self.current_branch_oid() else {
            return;
        };
        if after_branch != branch || new_oid == old_oid {
            return;
        }
        let Ok(mut entries) = self.undo_log() else {
            return;
        };
        let inside = |oid: &str, tip: &str| {
            self.git_read_raw(["merge-base", "--is-ancestor", oid, tip]).is_ok_and(|out| out.status.success())
        };
        let also = others.into_iter().filter(|(name, _)| *name != branch).filter_map(|(name, old)| {
            let new = self.local_branch_oid(&name).filter(|new| *new != old)?;
            // Somebody else may have moved one meanwhile.
            (inside(&old, &old_oid) && inside(&new, &new_oid)).then_some(Moved {
                branch: name,
                old_oid: old,
                new_oid: new,
            })
        });
        let also = also.collect();
        entries.push(UndoEntry { also, ..UndoEntry::now(what, &branch, &old_oid, &new_oid) });
        if entries.len() > MAX_UNDO_ENTRIES {
            let drain = entries.len() - MAX_UNDO_ENTRIES;
            entries.drain(0..drain);
        }
        let _ = self.save_undo_log(&entries);
    }

    fn save_undo_log(&self, entries: &[UndoEntry]) -> Result<()> {
        let path = self.undo_file()?;
        let data = serde_json::to_string_pretty(entries)
            .map_err(|e| GitError::Gix(format!("failed to serialize undo log: {e}")))?;
        crate::run::atomic_write(&path, data.as_bytes())?;
        Ok(())
    }

    /// Returns recorded branch-moving operations (oldest to newest, at most 50).
    pub fn undo_log(&self) -> Result<Vec<UndoEntry>> {
        let path = self.undo_file()?;
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(path)?;
        let entries: Vec<UndoEntry> =
            serde_json::from_str(&raw).map_err(|e| GitError::Gix(format!("corrupt undo.json: {e}")))?;
        Ok(entries)
    }

    /// Moves the branch back to `old_oid`, only if it still points at `new_oid`. After a commit or an amend the files
    /// and what is staged stay as they are. After anything else the files go back too, and what isn't committed stays.
    pub fn undo_last(&self) -> Result<UndoEntry> {
        let mut entries = self.undo_log()?;
        let Some(entry) = entries.last().cloned() else {
            return Err(GitError::UndoBlocked("no operations to undo".into()));
        };

        let current_oid = self
            .local_branch_oid(&entry.branch)
            .ok_or_else(|| GitError::UndoBlocked(format!("branch '{}' no longer exists", entry.branch)))?;
        if current_oid != entry.new_oid {
            return Err(GitError::UndoBlocked(format!(
                "branch '{}' has moved since '{}' (expected {}, found {})",
                entry.branch, entry.what, entry.new_oid, current_oid
            )));
        }

        let blocked = |err: GitError| match err {
            GitError::InvalidInput(why) => GitError::UndoBlocked(why),
            err => err,
        };
        for other in &entry.also {
            if self.local_branch_oid(&other.branch).as_deref() == Some(&other.new_oid) {
                self.not_elsewhere(&other.branch).map_err(blocked)?;
            }
        }
        let here = self.head()?.branch.as_deref() == Some(entry.branch.as_str());
        let ref_name = format!("refs/heads/{}", entry.branch);
        // Rewriting mostly ends with the same files. Then what is staged can stay so.
        let same = here && entry.rewrote() && self.tree_in(&entry.old_oid)? == self.tree_in(&entry.new_oid)?;
        if entry.keeps_changes() || same {
            if !here {
                return Err(GitError::UndoBlocked(format!(
                    "the {} is on {}, which isn't checked out. Switch to it first.",
                    entry.what, entry.branch
                )));
            }
            if self.operation()?.is_some() || !self.conflicts()?.is_empty() {
                return Err(GitError::UndoBlocked("finish or abort what is in progress first.".into()));
            }
            // The rewritten commits may have other files after a conflict.
            let mut now = &entry.new_oid;
            if let Some(staged) = &entry.with_staged {
                self.check_move(now, staged).map_err(blocked)?;
                self.keep_reset("before undoing", staged).map_err(blocked)?;
                now = staged;
            }
            // Moving only the branch is what `git reset --soft` does, but this also checks that it didn't move meanwhile.
            let why = format!("undo: {}", entry.what);
            if entry.old_oid.is_empty() {
                self.git_write(["update-ref", "-m", &why, "-d", &ref_name, now])?;
            } else {
                self.git_write(["update-ref", "-m", &why, &ref_name, &entry.old_oid, now])?;
            }
        } else if here {
            self.check_move(&entry.new_oid, &entry.old_oid).map_err(blocked)?;
            self.keep_reset("before undoing", &entry.old_oid).map_err(blocked)?;
        } else {
            self.not_elsewhere(&entry.branch).map_err(blocked)?;
            self.git_write(["update-ref", &ref_name, &entry.old_oid, &entry.new_oid])?;
        }

        // One that moved since then stays where it is now.
        for other in &entry.also {
            let name = format!("refs/heads/{}", other.branch);
            if self.not_elsewhere(&other.branch).is_ok() {
                self.git_write_raw(["update-ref", &name, &other.old_oid, &other.new_oid])?;
            }
        }
        entries.pop();
        self.save_undo_log(&entries)?;
        Ok(entry)
    }

    /// Puts a branch back on a commit where it was. A snapshot of the working copy comes first, and what isn't
    /// committed stays. `now` is where the user saw the branch: if it moved since, this refuses.
    pub fn go_back(&self, branch: &str, now: &str, to: &str) -> Result<()> {
        validate_name(branch, "branch")?;
        validate_name(to, "commit")?;
        let refuse = |why: String| Err(GitError::InvalidInput(why));
        if self.local_branch_oid(branch).as_deref() != Some(now) {
            return Err(GitError::Changed(branch.to_owned()));
        }
        if !self.git_read_raw(["cat-file", "-e", &format!("{to}^{{commit}}")])?.status.success() {
            return refuse("Git has cleaned up this commit, so nothing leads back to it.".into());
        }
        let here = self.head()?.branch.as_deref() == Some(branch);
        if !here {
            self.not_elsewhere(branch)?;
            let name = format!("refs/heads/{branch}");
            self.git_write(["update-ref", "-m", &format!("reset: moving to {to}"), &name, to, now])?;
            return self.add_undo("going back", branch, now, to);
        }
        self.check_move(now, to)?;
        self.keep_reset("before going back", to)?;
        self.add_undo("going back", branch, now, to)
    }

    /// Refuses if the branch is checked out in another working copy, whose files would no longer fit.
    fn not_elsewhere(&self, branch: &str) -> Result<()> {
        match self.worktrees()?.into_iter().find(|t| t.branch.as_deref() == Some(branch)) {
            Some(there) => Err(GitError::InvalidInput(format!(
                "{branch} is checked out in {}. Go back there.",
                there.path.display()
            ))),
            None => Ok(()),
        }
    }

    /// Refuses if moving the branch and the files from `now` to `to` would lose something.
    pub(crate) fn check_move(&self, now: &str, to: &str) -> Result<()> {
        let refuse = |why: String| Err(GitError::InvalidInput(why));
        if self.operation()?.is_some() {
            return refuse("Finish or abort what is in progress first.".into());
        }
        // Resetting drops what is staged. If the file on disk is the same, nothing is lost by that.
        if let Some(file) = self.status()?.files.iter().find(|f| f.staged.is_some() && f.unstaged.is_some()) {
            return refuse(format!("{} is staged and was changed again since. Commit or stash it first.", file.path));
        }
        self.none_in_the_way(self.in_the_way(now, to)?)
    }

    /// Moves the checked out branch and its files after a snapshot. What isn't committed stays, or git refuses.
    fn keep_reset(&self, reason: &str, to: &str) -> Result<()> {
        self.take_snapshot(reason)?;
        let args = ["-c", "submodule.recurse=false", "reset", "-q", "--keep", to, "--"];
        self.keep_staged(|| self.git_write(args).map(|_| ())).map_err(|err| match err {
            GitError::Command { stderr, .. } if stderr.contains("not uptodate") || stderr.contains("overwritten") => {
                GitError::InvalidInput(
                    "Files that you changed are different in that commit. Commit or stash them first.".into(),
                )
            }
            err => err,
        })
    }

    /// `git reset --keep` keeps the files that `run` doesn't touch, but not that they were staged. Stages them again.
    pub(crate) fn keep_staged(&self, run: impl FnOnce() -> Result<()>) -> Result<()> {
        // Without files that are only announced with `git add -N`: they would be staged as empty.
        let args = ["diff-index", "--cached", "--ita-invisible-in-index", "--raw", "-z", "--no-renames"];
        let args = args.into_iter().chain(["--no-abbrev", "HEAD", "--"]);
        let staged = self.git_read(args)?.stdout;
        run()?;
        let (mut gone, mut there) = (Vec::new(), Vec::new());
        let mut fields = staged.split(|b| *b == 0);
        while let (Some(about), Some(path)) = (fields.next(), fields.next()) {
            let about = String::from_utf8_lossy(about);
            let about: Vec<&str> = about.trim_start_matches(':').split(' ').collect();
            let &[_, mode, _, oid, kind] = &about[..] else { continue };
            let list = match kind {
                "U" => continue,
                "D" => &mut gone,
                _ => &mut there,
            };
            let mode = if kind == "D" { "0" } else { mode };
            list.extend(format!("{mode} {oid}\t").into_bytes());
            list.extend(path);
            list.push(0);
        }
        // First out, then in: a file may have become a folder.
        gone.extend(there);
        if !gone.is_empty() {
            self.git_write_env(["update-index", "-z", "--index-info"], &[], Some(&gone))?;
            self.git_write_raw(["update-index", "-q", "--refresh"])?;
        }
        Ok(())
    }

    /// The subjects of the commits that a branch loses when it moves, the newest first.
    pub fn leaves(&self, now: &str, to: &str) -> Result<Vec<String>> {
        validate_name(now, "commit")?;
        validate_name(to, "commit")?;
        let range = format!("{to}..{now}");
        let log = self.git_read(["log", "--no-show-signature", "--format=%s", &range, "--"])?.stdout_string();
        Ok(log.lines().map(str::to_owned).collect())
    }

    fn add_undo(&self, what: &str, branch: &str, old: &str, new: &str) -> Result<()> {
        self.push_undo(UndoEntry::now(what, branch, old, new))
    }

    pub(crate) fn push_undo(&self, entry: UndoEntry) -> Result<()> {
        let mut entries = self.undo_log()?;
        entries.push(entry);
        entries.drain(..entries.len().saturating_sub(MAX_UNDO_ENTRIES));
        self.save_undo_log(&entries)
    }

    /// Captures the working tree (including untracked files) into `refs/oxel/snapshots/<id>`
    /// without disturbing the real index or working tree. If a file was staged and then changed again, a second parent
    /// has the staged files.
    pub(crate) fn take_snapshot(&self, reason: &str) -> Result<String> {
        let id = format!("{}-{}", now_millis(), SNAP_COUNTER.fetch_add(1, Ordering::Relaxed));
        let staged = self.staged_tree()?;
        self.with_own_index(true, |env| {
            let commit = |tree: &str, parents: &[&str], msg: &str| -> Result<String> {
                let mut args =
                    vec!["-c", "user.name=Oxel Snapshot", "-c", "user.email=snapshot@oxel.local", "commit-tree", tree];
                args.extend(parents.iter().flat_map(|parent| ["-p", parent]));
                args.extend(["-m", msg]);
                Ok(self.git_write(args)?.stdout_string().trim().to_owned())
            };
            self.git_write_env(["add", "-A"], env, None)?;
            let tree = self.git_write_env(["write-tree"], env, None)?.stdout_string().trim().to_owned();

            let head = self.head().ok().and_then(|h| h.oid);
            let mut parents: Vec<&str> = head.as_deref().into_iter().collect();
            let kept;
            if let Some(head) = &head
                && !self.staged_apart(head, &staged, &tree)?.is_empty()
            {
                kept = commit(&staged, &[head], &format!("oxel staged: {reason}"))?;
                parents.push(&kept);
            }
            let snap_oid = commit(&tree, &parents, &format!("oxel snapshot: {reason}"))?;
            let ref_name = format!("{SNAPSHOT_PREFIX}{id}");
            self.git_write(["update-ref", &ref_name, &snap_oid])?;
            Ok(())
        })?;
        self.prune_snapshots();
        Ok(id)
    }

    /// What is staged. Files with a conflict are left out: they have no staged version, and git writes no tree with them.
    fn staged_tree(&self) -> Result<String> {
        let conflicts = self.unmerged()?;
        self.with_own_index(true, |env| {
            if !conflicts.is_empty() {
                let files = conflicts.join("\0") + "\0";
                self.git_write_env(["update-index", "--force-remove", "-z", "--stdin"], env, Some(files.as_bytes()))?;
            }
            Ok(self.git_write_env(["write-tree"], env, None)?.stdout_string().trim().to_owned())
        })
    }

    /// The files with conflicts.
    fn unmerged(&self) -> Result<Vec<String>> {
        let out = self.git_read(["ls-files", "-u", "-z", "--full-name", "--", ":/"])?.stdout_string();
        let mut files: Vec<String> =
            out.split('\0').filter_map(|entry| Some(entry.split_once('\t')?.1.to_owned())).collect();
        files.dedup();
        Ok(files)
    }

    /// The files whose staged version is neither the one of the commit nor the one on disk.
    fn staged_apart(&self, head: &str, staged: &str, disk: &str) -> Result<Vec<String>> {
        let changed = |filter: &str, from: &str, to: &str| -> Result<String> {
            let args = ["diff-tree", "-r", "-z", "--name-only", "--no-renames", filter, from, to, "--"];
            Ok(self.git_read(args)?.stdout_string())
        };
        // Without those whose deletion was staged, since there is no version to lose.
        let staged_files = changed("--diff-filter=AMT", head, staged)?;
        let changed_again = changed("--diff-filter=AMTD", staged, disk)?;
        let changed_again: std::collections::HashSet<&str> = changed_again.split('\0').collect();
        let both = staged_files.split('\0').filter(|file| !file.is_empty() && changed_again.contains(file));
        Ok(both.map(str::to_owned).collect())
    }

    /// Runs `f` with the environment for an index of its own, so that the real one stays as it is. It starts as a
    /// copy of the real one, or empty.
    pub(crate) fn with_own_index<T>(&self, copy: bool, f: impl FnOnce(&[(&str, OsString)]) -> Result<T>) -> Result<T> {
        let seq = SNAP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let own = self.oxel_dir()?.join(format!("snap-index-{}-{seq}", std::process::id()));
        let real = self.git_dir().join("index");
        if copy && real.exists() {
            fs::copy(&real, &own)?;
            // Git compares it with the files' times, to see changes within the second of the last `git add`.
            fs::File::options().write(true).open(&own)?.set_modified(fs::metadata(&real)?.modified()?)?;
        }
        // Git for Windows rejects the verbatim prefix from canonicalize when it creates the index lock.
        let res = f(&[("GIT_INDEX_FILE", OsString::from(dunce::simplified(&own)))]);
        let _ = fs::remove_file(&own);
        res
    }

    /// The tree of the files that git knows, as they are on disk now.
    pub(crate) fn tracked_files_tree(&self) -> Result<String> {
        self.with_own_index(true, |env| {
            self.git_write_env(["add", "-u"], env, None)?;
            Ok(self.git_write_env(["write-tree"], env, None)?.stdout_string().trim().to_owned())
        })
    }

    fn prune_snapshots(&self) {
        let Ok(mut snaps) = self.snapshots() else {
            return;
        };
        if snaps.len() <= MAX_SNAPSHOTS {
            return;
        }
        // `snapshots()` returns newest-first; remove everything past MAX_SNAPSHOTS.
        for old in snaps.drain(MAX_SNAPSHOTS..) {
            let ref_name = format!("{SNAPSHOT_PREFIX}{}", old.id);
            let _ = self.git_write(["update-ref", "-d", &ref_name]);
        }
    }

    /// Lists saved working-tree snapshots, newest first.
    pub fn snapshots(&self) -> Result<Vec<Snapshot>> {
        let repo = self.open_gix()?;
        let platform = repo.references().map_err(|e| GitError::Gix(e.to_string()))?;
        let mut snaps = Vec::new();
        if let Ok(iter) = platform.prefixed(SNAPSHOT_PREFIX) {
            for mut r in iter.flatten() {
                let full = r.name().as_bstr().to_string();
                let Some(id) = full.strip_prefix(SNAPSHOT_PREFIX) else {
                    continue;
                };
                let Ok(oid) = r.peel_to_id() else {
                    continue;
                };
                let oid = oid.detach();
                let (time, message, staged) = match repo.find_commit(oid) {
                    Ok(c) => {
                        let t = c.author().ok().map(|a| a.seconds()).unwrap_or(0);
                        let m = c
                            .message_raw()
                            .ok()
                            .map(|b| String::from_utf8_lossy(b.as_ref()).trim().to_owned())
                            .unwrap_or_default();
                        (t, m, c.parent_ids().count() == 2)
                    }
                    Err(_) => (0, String::new(), false),
                };
                snaps.push(Snapshot { id: id.to_owned(), oid: oid.to_string(), time, message, staged });
            }
        }
        snaps.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(snaps)
    }

    /// Restores working tree files from a previously saved snapshot without moving HEAD.
    pub fn restore_snapshot(&self, id: &str) -> Result<()> {
        let snap_oid = self.snapshot_oid(id)?;
        // The snapshot before it has no ignored files, so one of them would be gone.
        self.none_in_the_way(self.ignored_from_index(&snap_oid)?)?;
        self.none_in_the_way(self.ignored_on_disk(&snap_oid)?)?;
        // What is there now would be lost otherwise.
        self.take_snapshot("before restoring a snapshot")?;
        let source_arg = format!("--source={snap_oid}");
        self.write_files(&["--literal-pathspecs", "restore", &source_arg, "--worktree", "--", "."])?;
        Ok(())
    }

    /// Stages again what a snapshot has of files that were staged and then changed again. Files on disk stay.
    pub fn restore_staged(&self, id: &str) -> Result<()> {
        let snapshot = self.snapshot_oid(id)?;
        let Some((head, staged)) = self.snapshot_parents(&snapshot)? else {
            return Err(GitError::NotFound("a staged version in this snapshot".into()));
        };
        let files = self.staged_apart(&head, &staged, &snapshot)?;
        let conflicts = self.unmerged()?;
        if let Some(file) = files.iter().find(|file| conflicts.contains(file)) {
            return Err(GitError::InvalidInput(format!("Resolve the conflict in {file} first.")));
        }
        // What is staged now would be lost otherwise.
        self.take_snapshot("before staging a version from a snapshot")?;
        let source = format!("--source={staged}");
        let args = ["--literal-pathspecs", "restore", &source, "--staged", "--pathspec-from-file=-"];
        let files = files.join("\0");
        whatever_the_hook_says(|first| {
            let args = [first, &args, &["--pathspec-file-nul"]].concat();
            self.git_write_env(args, &[], Some(files.as_bytes())).map(drop)
        })
    }

    /// What a snapshot changed against the commit that was checked out.
    pub fn diff_snapshot(&self, oid: &str) -> Result<Vec<(FileChange, String)>> {
        match self.snapshot_parents(oid)? {
            Some((head, _)) => self.diff_range(&head, oid),
            None => self.diff_commit(oid),
        }
    }

    fn snapshot_oid(&self, id: &str) -> Result<String> {
        validate_name(id, "snapshot id")?;
        let repo = self.open_gix()?;
        let mut reference = repo
            .find_reference(&format!("{SNAPSHOT_PREFIX}{id}"))
            .map_err(|_| GitError::NotFound(format!("snapshot '{id}'")))?;
        Ok(reference.peel_to_id().map_err(|e| GitError::Gix(e.to_string()))?.detach().to_string())
    }

    /// The commit that was checked out and the one with the staged files, if the snapshot has that.
    fn snapshot_parents(&self, oid: &str) -> Result<Option<(String, String)>> {
        validate_name(oid, "commit oid")?;
        let args = ["show", "-s", "--no-show-signature", "--format=%P", oid, "--"];
        let parents = self.git_read(args)?.stdout_string();
        Ok(parents.trim().split_once(' ').map(|(head, staged)| (head.to_owned(), staged.to_owned())))
    }
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn now_millis() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}
