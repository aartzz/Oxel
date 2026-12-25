//! Making patches from commits or working-copy changes.

use crate::run::validate_name;
use crate::{GitError, Repo, Result};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_COMMITS_UP: usize = 200;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Overrides user git config so format-patch output is always standard and self-contained.
const FORMAT_PATCH_BASE: &[&str] = &[
    "-c",
    "format.headers=",
    "-c",
    "format.to=",
    "-c",
    "format.cc=",
    "-c",
    "format.attach=false",
    "-c",
    "format.signOff=false",
    "-c",
    "format.thread=false",
    "-c",
    "format.coverLetter=false",
    "-c",
    "format.subjectPrefix=PATCH",
    "-c",
    "format.suffix=.patch",
    "-c",
    "format.noprefix=false",
    "-c",
    "format.numbered=auto",
    "-c",
    "format.notes=false",
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "-c",
    "diff.external=",
    "-c",
    "diff.relative=false",
    "-c",
    "color.ui=false",
    "format-patch",
    "-1",
    "--binary",
    "--full-index",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--no-signoff",
    "--no-thread",
    "--no-attach",
    "--no-cover-letter",
    "--no-to",
    "--no-cc",
    "--no-add-header",
    "--subject-prefix=PATCH",
    "--suffix=.patch",
    "--no-notes",
];

const DIFF_CHANGES_ARGS: &[&str] = &[
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "-c",
    "diff.external=",
    "-c",
    "diff.relative=false",
    "-c",
    "color.ui=false",
    "diff",
    "--cached",
    "--binary",
    "--full-index",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--color=never",
];

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Repo {
    /// Formats one or more commits (oldest first, as given) as email patches suitable for `git am`.
    pub fn patch_of_commits(&self, oids: &[&str]) -> Result<Vec<u8>> {
        let full_oids = self.validate_patch_commits(oids)?;
        let mut out = Vec::new();
        for oid in &full_oids {
            let mut args: Vec<OsString> = FORMAT_PATCH_BASE.iter().map(OsString::from).collect();
            args.push("--stdout".into());
            args.push(oid.into());
            let patch = self.git_read(args)?.stdout;
            if !out.is_empty() && !out.ends_with(b"\n") {
                out.push(b'\n');
            }
            out.extend_from_slice(&patch);
        }
        Ok(out)
    }

    /// Returns `oid` and every non-merge commit after it up to `HEAD`, oldest first.
    pub fn commits_up_from(&self, oid: &str) -> Result<Vec<String>> {
        let (full, is_merge) = self.inspect_commit(oid)?;
        let anc = self.git_read_raw(["merge-base", "--is-ancestor", &full, "HEAD"])?;
        if !anc.status.success() {
            return Err(GitError::InvalidInput("This commit is not an ancestor of HEAD.".into()));
        }
        let range = format!("{full}..HEAD");
        let max = format!("--max-count={}", MAX_COMMITS_UP + 1);
        let after = self.git_read(["rev-list", "--reverse", "--no-merges", &max, &range])?.stdout_string();
        let mut commits = Vec::new();
        if !is_merge {
            commits.push(full);
        }
        commits.extend(after.lines().filter(|l| !l.is_empty()).map(str::to_owned));
        if commits.len() > MAX_COMMITS_UP {
            return Err(GitError::InvalidInput(format!("More than {MAX_COMMITS_UP} commits up to HEAD.")));
        }
        Ok(commits)
    }

    /// Saves numbered patch files (`0001-subject.patch`, …) into `folder`.
    /// Refuses before writing anything if any target file already exists.
    pub fn save_patches(&self, oids: &[&str], folder: &Path) -> Result<Vec<PathBuf>> {
        let full_oids = self.validate_patch_commits(oids)?;
        if folder.exists() && !folder.is_dir() {
            return Err(GitError::InvalidInput("The chosen destination is not a folder.".into()));
        }

        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_root = self.oxel_dir()?.join(format!("make-patch-{}-{seq}", std::process::id()));
        fs::create_dir_all(&tmp_root)?;
        let _guard = TempDirGuard(tmp_root.clone());

        let mut staged: Vec<(PathBuf, OsString)> = Vec::with_capacity(full_oids.len());
        for (idx, oid) in full_oids.iter().enumerate() {
            let step_dir = tmp_root.join(idx.to_string());
            fs::create_dir_all(&step_dir)?;
            let mut args: Vec<OsString> = FORMAT_PATCH_BASE.iter().map(OsString::from).collect();
            args.push("--start-number".into());
            args.push((idx + 1).to_string().into());
            args.push("-o".into());
            args.push(step_dir.as_os_str().to_os_string());
            args.push(oid.into());
            self.git_read(args)?;

            let mut entries = fs::read_dir(&step_dir)?;
            let entry = entries.next().ok_or_else(|| GitError::Command {
                what: "format-patch".into(),
                stderr: format!("format-patch produced no file for {oid}"),
            })??;
            staged.push((entry.path(), entry.file_name()));
        }

        for (_, name) in &staged {
            let target = folder.join(name);
            if fs::symlink_metadata(&target).is_ok() {
                return Err(GitError::InvalidInput(format!("{} already exists.", name.to_string_lossy())));
            }
        }

        fs::create_dir_all(folder)?;
        let mut written = Vec::with_capacity(staged.len());
        for (src, name) in staged {
            let target = folder.join(&name);
            let bytes = fs::read(&src)?;
            let mut file = OpenOptions::new().write(true).create_new(true).open(&target).map_err(|err| {
                if err.kind() == std::io::ErrorKind::AlreadyExists {
                    GitError::InvalidInput(format!("{} already exists.", name.to_string_lossy()))
                } else {
                    GitError::Io(err)
                }
            })?;
            file.write_all(&bytes)?;
            written.push(target);
        }
        Ok(written)
    }

    /// Produces a unified binary patch of uncommitted changes against `HEAD` (or the empty tree before the first
    /// commit). When `only_staged` is false, includes untracked files without modifying the real index.
    pub fn patch_of_changes(&self, only_staged: bool) -> Result<Vec<u8>> {
        let patch = if only_staged {
            self.git_read(DIFF_CHANGES_ARGS)?.stdout
        } else {
            self.with_own_index(true, |env| {
                self.git_write_env(["add", "-A"], env, None)?;
                Ok(self.git_write_env(DIFF_CHANGES_ARGS, env, None)?.stdout)
            })?
        };
        if patch.is_empty() {
            return Err(GitError::InvalidInput("There are no changes.".into()));
        }
        Ok(patch)
    }

    fn validate_patch_commits(&self, oids: &[&str]) -> Result<Vec<String>> {
        if oids.is_empty() {
            return Err(GitError::InvalidInput("Choose at least one commit.".into()));
        }
        let mut out = Vec::with_capacity(oids.len());
        for oid in oids {
            let (full, is_merge) = self.inspect_commit(oid)?;
            if is_merge {
                return Err(GitError::InvalidInput("Merge commits cannot be turned into a patch.".into()));
            }
            out.push(full);
        }
        Ok(out)
    }

    fn inspect_commit(&self, oid: &str) -> Result<(String, bool)> {
        validate_name(oid, "commit")?;
        let out = self.git_read_raw(["rev-list", "--parents", "-n", "1", oid])?;
        if !out.status.success() {
            return Err(GitError::NotFound(oid.to_owned()));
        }
        let text = out.stdout_string();
        let line = text.lines().next().unwrap_or_default();
        let mut parts = line.split_whitespace();
        let Some(full) = parts.next() else {
            return Err(GitError::NotFound(oid.to_owned()));
        };
        let is_merge = parts.count() > 1;
        Ok((full.to_owned(), is_merge))
    }
}
