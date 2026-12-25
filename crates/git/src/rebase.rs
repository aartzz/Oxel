use crate::history::split_commit_message;
use crate::run::validate_name;
use crate::status::Operation;
use crate::{GitError, Repo, Result};
use gix::ObjectId;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

static REBASE_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebaseAction {
    Pick,
    /// A new first line. The rest of the message stays.
    Reword(String),
    Squash,
    Fixup,
    Drop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebaseStep {
    pub action: RebaseAction,
    pub oid: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub path: String,
    pub base: Option<Vec<u8>>,
    pub ours: Option<Vec<u8>>,
    pub theirs: Option<Vec<u8>>,
}

/// One side of a conflict. In a rebase, "ours" is the branch being rebased onto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Ours,
    Theirs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

impl Repo {
    pub fn merge(&self, name: &str, no_ff: bool) -> Result<()> {
        validate_name(name, "branch or revision")?;
        let before = self.current_branch_oid();
        let mut args = vec!["merge", "--no-edit"];
        if no_ff {
            args.push("--no-ff");
        }
        args.push(name);
        self.git_write(args)?;
        self.record_branch_move(&format!("merge {name}"), before);
        Ok(())
    }

    pub fn rebase(&self, onto: &str) -> Result<()> {
        validate_name(onto, "onto revision")?;
        let before = self.current_branch_oid();
        self.git_write(["rebase", onto])?;
        self.record_branch_move(&format!("rebase onto {onto}"), before);
        Ok(())
    }

    pub fn cherry_pick(&self, oids: &[&str]) -> Result<()> {
        if oids.is_empty() {
            return Ok(());
        }
        for &oid in oids {
            validate_name(oid, "commit oid")?;
        }
        let before = self.current_branch_oid();
        let mut args = vec!["cherry-pick"];
        args.extend_from_slice(oids);
        self.git_write(args)?;
        self.record_branch_move("cherry-pick", before);
        Ok(())
    }

    pub fn revert(&self, oid: &str) -> Result<()> {
        validate_name(oid, "commit oid")?;
        let before = self.current_branch_oid();
        self.git_write(["revert", "--no-edit", oid])?;
        self.record_branch_move("revert", before);
        Ok(())
    }

    pub fn continue_operation(&self) -> Result<()> {
        let before = self.current_branch_oid();
        match self.operation()? {
            Some(Operation::Merge) => {
                // Without an editor, git would keep its own "# Conflicts" lines.
                self.git_write(["commit", "--no-edit", "--cleanup=strip"])?;
                self.record_branch_move("merge", before);
            }
            Some(Operation::Rebase { .. }) => {
                self.rebase_step("--continue")?;
            }
            Some(Operation::Patches { .. }) => self.am_step("--continue")?,
            Some(Operation::CherryPick) => {
                self.git_write(["cherry-pick", "--continue"])?;
                self.record_branch_move("cherry-pick", before);
            }
            Some(Operation::Revert) => {
                self.git_write(["revert", "--continue"])?;
                self.record_branch_move("revert", before);
            }
            Some(Operation::Bisect) => {
                return Err(GitError::InvalidInput("cannot continue a bisect; use abort_operation".into()));
            }
            None => {
                return Err(GitError::InvalidInput("no git operation in progress".into()));
            }
        }
        Ok(())
    }

    pub fn skip_operation(&self) -> Result<()> {
        match self.operation()? {
            Some(Operation::Rebase { .. }) => {
                self.rebase_step("--skip")?;
            }
            Some(Operation::Patches { .. }) => self.am_step("--skip")?,
            Some(Operation::CherryPick) => {
                self.git_write(["cherry-pick", "--skip"])?;
            }
            Some(Operation::Revert) => {
                self.git_write(["revert", "--skip"])?;
            }
            _ => {
                return Err(GitError::InvalidInput("current operation cannot be skipped".into()));
            }
        }
        Ok(())
    }

    /// Goes on with a rebase. The branch only moves with the last step.
    fn rebase_step(&self, flag: &str) -> Result<()> {
        let read = |name: &str| {
            let text = ["rebase-merge", "rebase-apply"]
                .iter()
                .find_map(|dir| fs::read_to_string(self.git_dir().join(dir).join(name)).ok())?;
            Some(text.trim().to_owned())
        };
        let branch = read("head-name").and_then(|name| name.strip_prefix("refs/heads/").map(str::to_owned));
        let before = branch.zip(read("orig-head"));
        let fixup = self.fixup_under_way();
        let result = self.git_write(["rebase", flag]);
        self.clean_rebase_files();
        result?;
        if let Some(fixup) = fixup.filter(|_| matches!(self.operation(), Ok(None))) {
            return self.fixup_done(fixup);
        }
        self.record_branch_move("rebase", before);
        Ok(())
    }

    /// Removes the files written for a rebase, once git doesn't need them any more.
    fn clean_rebase_files(&self) {
        if matches!(self.operation(), Ok(Some(Operation::Rebase { .. })) | Err(_)) {
            return;
        }
        let Ok(entries) = self.oxel_dir().and_then(|dir| Ok(fs::read_dir(dir)?)) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("rebase-todo-") || name.starts_with("reword-") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Gives up the operation under way. Keeps a snapshot, since resolved conflicts are lost.
    pub fn abort_operation(&self) -> Result<()> {
        if self.operation()? == Some(Operation::Bisect) {
            return self.bisect_end();
        }
        if self.operation()?.is_some() {
            self.take_snapshot("before aborting")?;
        }
        match self.operation()? {
            Some(Operation::Merge) => {
                self.git_write(["merge", "--abort"])?;
            }
            Some(Operation::Rebase { .. }) => {
                let fixup = self.fixup_under_way();
                self.git_write(["rebase", "--abort"])?;
                self.clean_rebase_files();
                if let Some(fixup) = fixup {
                    self.fixup_given_up(&fixup)?;
                }
            }
            Some(Operation::Patches { .. }) => self.am_abort()?,
            Some(Operation::CherryPick) => {
                self.git_write(["cherry-pick", "--abort"])?;
            }
            Some(Operation::Revert) => {
                self.git_write(["revert", "--abort"])?;
            }
            Some(Operation::Bisect) | None => {
                return Err(GitError::InvalidInput("no git operation in progress".into()));
            }
        }
        Ok(())
    }

    /// Lists commits from `onto..HEAD` in oldest-first order, ready for `run_rebase`.
    pub fn rebase_plan(&self, onto: &str) -> Result<Vec<RebaseStep>> {
        validate_name(onto, "onto revision")?;
        let repo = self.open_gix()?;
        let head_id = repo.head_id().map_err(|e| GitError::NotFound(format!("HEAD: {e}")))?.detach();
        let onto_id = repo.rev_parse_single(onto).map_err(|e| GitError::NotFound(format!("{onto}: {e}")))?.detach();

        let walk = repo.rev_walk([head_id]).with_hidden([onto_id]).all().map_err(|e| GitError::Gix(e.to_string()))?;

        let mut steps = Vec::new();
        for info in walk {
            let info = info.map_err(|e| GitError::Gix(e.to_string()))?;
            let commit = repo.find_commit(info.id).map_err(|e| GitError::Gix(e.to_string()))?;
            let raw = commit.message_raw().map_err(|e| GitError::Gix(e.to_string()))?;
            let (subject, body) = split_commit_message(&String::from_utf8_lossy(raw.as_ref()));
            steps.push(RebaseStep { action: RebaseAction::Pick, oid: info.id.to_string(), subject, body });
        }
        steps.reverse();
        Ok(steps)
    }

    /// Executes an interactive rebase plan by writing the todo list to a file and passing `cp <file>`
    /// as `GIT_SEQUENCE_EDITOR`.
    pub fn run_rebase(&self, onto: &str, steps: &[RebaseStep]) -> Result<()> {
        let before = self.current_branch_oid();
        self.rebase_with(Some(onto), steps, None)?;
        self.record_branch_move(&format!("interactive rebase onto {onto}"), before);
        Ok(())
    }

    /// Without `onto` it starts with the first commit of all. With `along`, these branches move with their commits, and
    /// changes that aren't committed are put aside meanwhile.
    pub(crate) fn rebase_with(
        &self,
        onto: Option<&str>,
        steps: &[RebaseStep],
        along: Option<&[(String, String)]>,
    ) -> Result<()> {
        if let Some(onto) = onto {
            validate_name(onto, "onto revision")?;
        }
        for step in steps {
            validate_name(&step.oid, "step oid")?;
        }
        if self.operation()?.is_some() {
            return Err(GitError::InvalidInput("Finish or abort what is under way first.".into()));
        }
        // The commits are checked out one after the other, and git replaces ignored files without a word.
        let mut replaced = match onto {
            Some(onto) => self.in_the_way("HEAD", onto)?,
            None => Vec::new(),
        };
        replaced.extend(self.in_the_way_of(&onto.map_or("HEAD".into(), |onto| format!("{onto}..HEAD")))?);
        if let Some(first) = replaced.first() {
            return Err(GitError::InvalidInput(format!(
                "{first} would be overwritten, and git doesn't know this file. Move it first."
            )));
        }

        let oxel_dir = self.oxel_dir()?;
        let seq = REBASE_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let todo_path = oxel_dir.join(format!("rebase-todo-{pid}-{seq}"));

        let mut todo = String::new();
        for (idx, step) in steps.iter().enumerate() {
            // Behind what is melted into the commit.
            if idx > 0 && !matches!(step.action, RebaseAction::Squash | RebaseAction::Fixup) {
                todo.push_str(&move_along(&steps[..idx], along.unwrap_or_default()));
            }
            match &step.action {
                RebaseAction::Pick => {
                    todo.push_str(&format!("pick {}\n", step.oid));
                }
                RebaseAction::Squash => {
                    todo.push_str(&format!("squash {}\n", step.oid));
                }
                RebaseAction::Fixup => {
                    todo.push_str(&format!("fixup {}\n", step.oid));
                }
                RebaseAction::Drop => {
                    todo.push_str(&format!("drop {}\n", step.oid));
                }
                RebaseAction::Reword(msg) => {
                    let msg_path = oxel_dir.join(format!("reword-{pid}-{seq}-{idx}.txt"));
                    fs::write(&msg_path, format!("{msg}\n\n{}", step.body))?;
                    let escaped = shell_single_quote(&msg_path.to_string_lossy());
                    todo.push_str(&format!("pick {}\n", step.oid));
                    todo.push_str(&format!("exec git commit --amend -F {escaped}\n"));
                }
            }
        }
        todo.push_str(&move_along(steps, along.unwrap_or_default()));
        fs::write(&todo_path, todo)?;

        let seq_editor = format!("cp {}", shell_single_quote(&todo_path.to_string_lossy()));
        let mut args = vec!["rebase", "-i"];
        if along.is_some() {
            args.extend(["--update-refs", "--autostash"]);
        }
        args.push(onto.unwrap_or("--root"));
        let res = self.git_write_env(args, &[("GIT_SEQUENCE_EDITOR", OsString::from(seq_editor))], None);

        // After a conflict, git still needs the new messages.
        self.clean_rebase_files();
        res.map(|_| ())
    }

    /// Returns unmerged files with their base (stage 1), ours (stage 2), and theirs (stage 3) blobs.
    pub fn conflicts(&self) -> Result<Vec<Conflict>> {
        let out = self.git_read(["ls-files", "-u", "-z"])?;
        let repo = self.open_gix()?;

        let mut map: BTreeMap<String, Conflict> = BTreeMap::new();
        for record in out.stdout.split(|&b| b == 0) {
            if record.is_empty() {
                continue;
            }
            let text = String::from_utf8_lossy(record);
            let Some((meta, path)) = text.split_once('\t') else {
                continue;
            };
            let mut fields = meta.split_whitespace();
            let _mode = fields.next();
            let Some(oid_hex) = fields.next() else { continue };
            let Some(stage_str) = fields.next() else { continue };
            let Ok(stage) = stage_str.parse::<u8>() else { continue };
            let Ok(oid) = ObjectId::from_hex(oid_hex.as_bytes()) else {
                continue;
            };
            let blob = self.read_blob(&repo, oid).ok();
            let entry = map.entry(path.to_owned()).or_insert_with(|| Conflict {
                path: path.to_owned(),
                base: None,
                ours: None,
                theirs: None,
            });
            match stage {
                1 => entry.base = blob,
                2 => entry.ours = blob,
                3 => entry.theirs = blob,
                _ => {}
            }
        }
        Ok(map.into_values().collect())
    }

    /// Writes resolved content to `path` and stages it.
    pub fn resolve(&self, path: &str, content: &[u8]) -> Result<()> {
        if path.is_empty() {
            return Err(GitError::InvalidInput("path cannot be empty".into()));
        }
        let full = self.path().join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&full, content)?;
        self.git_settle(&["--literal-pathspecs", "add", "--", path])
    }

    /// Settles a conflicted file with one side as it is, which may mean deleting the file.
    pub fn take_side(&self, path: &str, side: Side) -> Result<()> {
        let conflicts = self.conflicts()?;
        let conflict = conflicts.iter().find(|c| c.path == path);
        let conflict = conflict.ok_or_else(|| GitError::NotFound(format!("a conflict in {path}")))?;
        let (exists, flag) = match side {
            Side::Ours => (conflict.ours.is_some(), "--ours"),
            Side::Theirs => (conflict.theirs.is_some(), "--theirs"),
        };
        if exists {
            self.git_settle(&["--literal-pathspecs", "checkout", flag, "--", path])?;
            self.git_settle(&["--literal-pathspecs", "add", "--", path])
        } else {
            self.git_settle(&["--literal-pathspecs", "rm", "-q", "-f", "--", path])
        }
    }

    /// Resets HEAD to `oid`. Takes a snapshot first when `mode` is `ResetMode::Hard`.
    pub fn reset(&self, oid: &str, mode: ResetMode) -> Result<()> {
        validate_name(oid, "target oid")?;
        if mode == ResetMode::Hard {
            self.take_snapshot("before a hard reset")?;
        }
        let before = self.current_branch_oid();
        let flag = match mode {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        };
        self.git_write(["reset", flag, oid])?;
        self.record_branch_move(&format!("reset {flag} {oid}"), before);
        Ok(())
    }
}

/// The lines that move branches to the commit that the last of these steps made.
fn move_along(done: &[RebaseStep], along: &[(String, String)]) -> String {
    let melted = |s: &&RebaseStep| matches!(s.action, RebaseAction::Squash | RebaseAction::Fixup);
    let Some(last) = done.iter().rev().find(|s| !melted(s)) else { return String::new() };
    let here = along.iter().filter(|(_, oid)| *oid == last.oid);
    here.map(|(name, _)| format!("update-ref refs/heads/{name}\n")).collect()
}

fn shell_single_quote(s: &str) -> String {
    let escaped = s.replace('\'', "'\\''");
    format!("'{escaped}'")
}
