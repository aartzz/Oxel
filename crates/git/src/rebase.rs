use crate::check_out::whatever_the_hook_says;
use crate::history::split_commit_message;
use crate::names::plain;
use crate::run::validate_name;
use crate::status::Operation;
use crate::{GitError, Repo, Result};
use gix::ObjectId;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

/// Lines of a message that start with `#` stay after a conflict. Not where git melts messages together, because it
/// writes such lines of its own then.
const KEEP_MESSAGES: [&str; 2] = ["-c", "commit.cleanup=scissors"];

static REBASE_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebaseAction {
    Pick,
    /// A new first line. The rest of the message stays.
    Reword(String),
    Squash,
    Fixup,
    Drop,
    /// Changes the commit that the step before made. `None` leaves a part as it is.
    Amend(Amend),
    /// This commit is gone, because another step took its changes. Branches on it stand here.
    Gone,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Amend {
    pub message: Option<String>,
    /// As in `Mona <mona@example.com>`.
    pub author: Option<String>,
    pub date: Option<String>,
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
    /// `name` is a commit, or a branch by its full name, such as `refs/heads/topic`.
    pub fn merge(&self, name: &str, no_ff: bool) -> Result<()> {
        let (name, words) = (&self.exact(name)?, plain(name));
        self.can_merge(name)?;
        let before = self.current_branch_oid();
        let mut args = vec!["merge", "--no-edit"];
        if no_ff {
            args.push("--no-ff");
        }
        // Git would write the full name into the message.
        let kind = if name.starts_with("refs/heads/") { "branch" } else { "remote-tracking branch" };
        let message = match name.starts_with("refs/") {
            true => {
                let line = format!("{}\t\t{kind} '{words}' of .\n", self.commit_named(name)?);
                self.git_write_env(["fmt-merge-msg"], &[], Some(line.as_bytes()))?.stdout_string()
            }
            false => String::new(),
        };
        if !message.is_empty() {
            args.extend(["-m", message.trim_end()]);
        }
        args.push(name);
        self.git_write(args)?;
        self.record_branch_move(&format!("merge {words}"), before);
        Ok(())
    }

    /// `onto` is a commit, or a branch by its full name.
    pub fn rebase(&self, onto: &str) -> Result<()> {
        let (onto, words) = (&self.exact(onto)?, plain(onto));
        self.can_rebase(Some(onto))?;
        let (before, others) = (self.current_branch_oid(), self.may_move_along()?);
        self.git_write(["rebase", onto])?;
        self.record_rebase(&format!("rebase onto {words}"), before, others);
        Ok(())
    }

    pub fn cherry_pick(&self, oids: &[&str]) -> Result<()> {
        if oids.is_empty() {
            return Ok(());
        }
        for &oid in oids {
            validate_name(oid, "commit oid")?;
        }
        self.can_apply(oids, false)?;
        let before = self.current_branch_oid();
        let mut args = vec!["cherry-pick"];
        args.extend_from_slice(oids);
        self.git_write(args)?;
        self.record_branch_move("cherry-pick", before);
        Ok(())
    }

    pub fn revert(&self, oid: &str) -> Result<()> {
        validate_name(oid, "commit oid")?;
        self.can_apply(&[oid], true)?;
        let before = self.current_branch_oid();
        self.git_write(["revert", "--no-edit", oid])?;
        self.record_branch_move("revert", before);
        Ok(())
    }

    pub fn continue_operation(&self) -> Result<()> {
        let before = self.current_branch_oid();
        let operation = self.operation()?;
        if let Some(operation) = &operation {
            self.can_go_on(operation, false)?;
        }
        match operation {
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
        let operation = self.operation()?;
        if let Some(operation) = &operation {
            self.can_go_on(operation, true)?;
            // A half resolved conflict would be lost. Patches take their own.
            if !matches!(operation, Operation::Patches { .. } | Operation::Bisect) {
                self.take_snapshot("before skipping")?;
            }
        }
        match operation {
            Some(Operation::Rebase { .. }) => {
                if self.rewrite_under_way().is_some_and(|note| matches!(note.what.as_str(), "squash" | "move files")) {
                    let why = "Skipping would lose these changes. Resolve the conflict, or abort.";
                    return Err(GitError::InvalidInput(why.into()));
                }
                self.forget_amends()?;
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

    /// Takes out the steps that would change the commit being skipped. They would change the one before it instead.
    fn forget_amends(&self) -> Result<()> {
        let path = self.git_dir().join("rebase-merge/git-rebase-todo");
        let Ok(todo) = fs::read_to_string(&path) else { return Ok(()) };
        let mut rest = todo.as_str();
        while rest.starts_with("exec git commit --amend") {
            rest = rest.split_once('\n').map_or("", |(_, rest)| rest);
        }
        if rest.len() != todo.len() {
            fs::write(&path, rest)?;
        }
        Ok(())
    }

    /// Goes on with a rebase. The branch only moves with the last step.
    fn rebase_step(&self, flag: &str) -> Result<()> {
        let branch =
            self.of_the_rebase("head-name").and_then(|name| name.strip_prefix("refs/heads/").map(str::to_owned));
        let before = branch.zip(self.of_the_rebase("orig-head"));
        // Git's own list of the branches that move along: name, before, after.
        let others = self.of_the_rebase("update-refs").unwrap_or_default();
        let others: Vec<&str> = others.lines().collect();
        let others = others.as_chunks::<3>().0.iter().filter_map(|c| Some((c[0].strip_prefix("refs/heads/")?, c[1])));
        let others = others.map(|(name, old)| (name.to_owned(), old.to_owned())).collect();
        let note = self.rewrite_under_way();
        let melting = ["message-squash", "message-fixup", "current-fixups"];
        let melting = melting.iter().any(|file| self.git_dir().join("rebase-merge").join(file).exists());
        let keep = KEEP_MESSAGES.into_iter().filter(|_| !melting);
        let result = self.git_write(["-c", "core.commentChar=#"].into_iter().chain(keep).chain(["rebase", flag]));
        self.clean_rebase_files();
        result?;
        if let Some(note) = note.filter(|_| matches!(self.operation(), Ok(None))) {
            return self.rewrite_done(note);
        }
        self.record_rebase("rebase", before, others);
        Ok(())
    }

    /// Removes the files written for a rebase, once git doesn't need them any more.
    pub(crate) fn clean_rebase_files(&self) {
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
        let operation = self.operation()?;
        if operation == Some(Operation::Bisect) {
            return self.bisect_end();
        }
        if let Some(operation) = &operation {
            self.can_abort(operation)?;
            self.take_snapshot("before aborting")?;
        }
        match operation {
            Some(Operation::Merge) => {
                self.git_write(["merge", "--abort"])?;
            }
            Some(Operation::Rebase { .. }) => {
                let note = self.rewrite_under_way();
                self.git_write(["rebase", "--abort"])?;
                self.clean_rebase_files();
                if let Some(note) = note {
                    self.rewrite_given_up(&note)?;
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
            // Each step is a line that git reads, and one line more could be a command.
            if step.oid.contains(|c: char| c.is_whitespace() || c.is_control()) {
                return Err(GitError::InvalidInput("A commit's name can't have spaces or line breaks.".into()));
            }
        }
        if self.operation()?.is_some() {
            return Err(GitError::InvalidInput("Finish or abort what is under way first.".into()));
        }
        // The commits are checked out one after the other, and git replaces ignored files without a word.
        self.can_rebase(onto)?;

        let oxel_dir = self.oxel_dir()?;
        if oxel_dir.to_string_lossy().contains(['\n', '\r']) {
            return Err(GitError::InvalidInput("The clone's folder has a line break in its name.".into()));
        }
        let seq = REBASE_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let todo_path = oxel_dir.join(format!("rebase-todo-{pid}-{seq}"));

        let mut todo = String::new();
        for (idx, step) in steps.iter().enumerate() {
            // Behind what is melted into the commit.
            if idx > 0 && !is_melted(step) {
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
                RebaseAction::Gone => {}
                RebaseAction::Amend(amend) => {
                    // Everything here is one line that a shell reads.
                    let mut line = "exec git commit --amend --allow-empty --quiet".to_owned();
                    for (flag, value) in [("--author", &amend.author), ("--date", &amend.date)] {
                        let Some(value) = value else { continue };
                        if value.contains(char::is_control) {
                            return Err(GitError::InvalidInput("A name or a date can't have line breaks.".into()));
                        }
                        line.push_str(&format!(" {flag}={}", shell_single_quote(value)));
                    }
                    if let Some(message) = &amend.message {
                        let path = oxel_dir.join(format!("reword-{pid}-{seq}-{idx}.txt"));
                        fs::write(&path, message)?;
                        let path = shell_single_quote(&path.to_string_lossy());
                        line.push_str(&format!(" --cleanup=whitespace -F {path}"));
                    } else {
                        // The hooks check messages and contents, and both stay.
                        line.push_str(" --cleanup=verbatim --no-edit --no-verify");
                    }
                    todo.push_str(&format!("{line}\n"));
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
        // The steps may leave commits out or put others in their place.
        let mut args = vec!["-c", "rebase.missingCommitsCheck=ignore"];
        // Otherwise a letter from the user's settings can turn steps into comments.
        args.extend(["-c", "core.commentChar=#"]);
        if !steps.iter().any(|step| step.action == RebaseAction::Squash) {
            args.extend(KEEP_MESSAGES);
        }
        args.extend(["rebase", "-i"]);
        if along.is_some() {
            // Without the last one, going on after a hook said no would leave out what it refused.
            args.extend(["--update-refs", "--autostash", "--empty=keep", "--reschedule-failed-exec"]);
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
            let args = ["--literal-pathspecs", "checkout", flag, "--", path];
            whatever_the_hook_says(|first| self.git_settle(&[first, &args].concat()))?;
            self.git_settle(&["--literal-pathspecs", "add", "--", path])
        } else {
            self.git_settle(&["--literal-pathspecs", "rm", "-q", "-f", "--", path])
        }
    }

    /// Resets HEAD to `oid`. Takes a snapshot first when `mode` is `ResetMode::Hard`.
    pub fn reset(&self, oid: &str, mode: ResetMode) -> Result<()> {
        validate_name(oid, "target oid")?;
        if mode == ResetMode::Hard {
            self.can_reset(oid)?;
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

/// Whether a step only changes the commit that the one before it made.
fn is_melted(step: &RebaseStep) -> bool {
    matches!(step.action, RebaseAction::Squash | RebaseAction::Fixup | RebaseAction::Amend(_))
}

/// The lines that move branches to the commit that the last of these steps made.
fn move_along(done: &[RebaseStep], along: &[(String, String)]) -> String {
    let Some(last) = done.iter().rev().find(|s| !is_melted(s)) else { return String::new() };
    let here = along.iter().filter(|(_, oid)| *oid == last.oid);
    here.map(|(name, _)| format!("update-ref refs/heads/{name}\n")).collect()
}

fn shell_single_quote(s: &str) -> String {
    let escaped = s.replace('\'', "'\\''");
    format!("'{escaped}'")
}
