use crate::run::validate_name;
use crate::status::{Kind, parse_kind};
use crate::{GitError, Repo, Result};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub old_path: Option<String>,
    pub kind: Kind,
}

impl Repo {
    /// Unified diff for a single file. Untracked files are returned as an all-added patch. With the
    /// old path of a renamed file, only what changed in it shows.
    pub fn diff_file(&self, path: &str, old_path: Option<&str>, staged: bool) -> Result<String> {
        if path.is_empty() {
            return Err(GitError::InvalidInput("path cannot be empty".into()));
        }
        if staged {
            let mut args = vec!["--literal-pathspecs", "diff", "--no-ext-diff", "--no-color", "--cached", "-M", "--"];
            args.extend(old_path);
            args.push(path);
            return Ok(self.git_read(args)?.stdout_string());
        }

        let tracked =
            self.git_read_raw(["--literal-pathspecs", "ls-files", "--error-unmatch", "--", path])?.status.success();
        if !tracked {
            return self.diff_untracked(path);
        }

        let out = self.git_read(["--literal-pathspecs", "diff", "--no-ext-diff", "--no-color", "--", path])?;
        Ok(out.stdout_string())
    }

    fn diff_untracked(&self, path: &str) -> Result<String> {
        let full = self.path().join(path);
        if !full.exists() {
            return Err(GitError::NotFound(path.to_owned()));
        }
        let out = self.git_read_raw([
            "--literal-pathspecs",
            "diff",
            "--no-ext-diff",
            "--no-color",
            "--no-index",
            "--",
            "/dev/null",
            path,
        ])?;
        // `git diff --no-index` exits with 1 when files differ.
        if out.status.code() == Some(0) || out.status.code() == Some(1) {
            Ok(out.stdout_string())
        } else {
            Err(GitError::Command { what: "diff".into(), stderr: out.stderr_string() })
        }
    }

    /// Per-file changes and patches introduced by a single commit.
    pub fn diff_commit(&self, oid: &str) -> Result<Vec<(FileChange, String)>> {
        validate_name(oid, "commit oid")?;
        let status_out =
            self.git_read(["diff-tree", "--root", "--no-commit-id", "-r", "--name-status", "-z", "-M", oid])?;
        let changes = parse_name_status_z(&status_out.stdout);
        let patch_out = self.git_read([
            "diff-tree",
            "--root",
            "--no-commit-id",
            "-r",
            "-p",
            "--no-ext-diff",
            "--no-color",
            "-M",
            oid,
        ])?;
        Ok(pair_changes_with_patches(changes, &patch_out.stdout_string()))
    }

    /// Per-file changes and patches between two revisions.
    pub fn diff_range(&self, from: &str, to: &str) -> Result<Vec<(FileChange, String)>> {
        validate_name(from, "from revision")?;
        validate_name(to, "to revision")?;
        let status_out = self.git_read(["diff", "--name-status", "-z", "-M", from, to])?;
        let changes = parse_name_status_z(&status_out.stdout);
        let patch_out = self.git_read(["diff", "--no-ext-diff", "--no-color", "-M", from, to])?;
        Ok(pair_changes_with_patches(changes, &patch_out.stdout_string()))
    }

    pub fn stage(&self, paths: &[&str]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut args: Vec<&str> = vec!["--literal-pathspecs", "add", "--"];
        args.extend_from_slice(paths);
        self.git_write(args)?;
        Ok(())
    }

    pub fn stage_all(&self) -> Result<()> {
        self.git_write(["add", "-A"])?;
        Ok(())
    }

    pub fn unstage(&self, paths: &[&str]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        if self.has_head_commit() {
            let mut args: Vec<&str> = vec!["--literal-pathspecs", "reset", "-q", "HEAD", "--"];
            args.extend_from_slice(paths);
            self.git_write(args)?;
        } else {
            let mut args: Vec<&str> = vec!["--literal-pathspecs", "rm", "--cached", "-q", "-r", "--"];
            args.extend_from_slice(paths);
            self.git_write(args)?;
        }
        Ok(())
    }

    pub fn unstage_all(&self) -> Result<()> {
        if self.has_head_commit() {
            self.git_write(["reset", "-q", "HEAD"])?;
        } else {
            let _ = self.git_write(["rm", "--cached", "-q", "-r", "--", "."]);
        }
        Ok(())
    }

    /// Discards unstaged changes for `paths`, saving a snapshot first.
    pub fn discard(&self, paths: &[&str]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        self.take_snapshot("before discarding files")?;

        let mut tracked = Vec::new();
        let mut untracked = Vec::new();
        for &path in paths {
            let is_tracked =
                self.git_read_raw(["--literal-pathspecs", "ls-files", "--error-unmatch", "--", path])?.status.success();
            if is_tracked {
                tracked.push(path);
            } else {
                untracked.push(path);
            }
        }

        if !tracked.is_empty() {
            let mut args: Vec<&str> = vec!["--literal-pathspecs", "checkout", "--"];
            args.extend_from_slice(&tracked);
            self.git_write(args)?;
        }
        for path in untracked {
            let full = self.path().join(path);
            remove_path(&full)?;
        }
        Ok(())
    }

    /// Stages (or unstages when `reverse` is true) selected 0-based line indices from `patch`.
    pub fn stage_lines(&self, path: &str, patch: &str, rows: &[usize], reverse: bool) -> Result<()> {
        let partial = build_partial_patch(path, patch, rows, reverse)?;
        let Some(partial) = partial else {
            return Ok(());
        };
        let mut args: Vec<&str> = vec!["apply", "--cached", "--recount", "--unidiff-zero"];
        if reverse {
            args.push("--reverse");
        }
        self.git_write_env(args, &[], Some(partial.as_bytes()))?;
        Ok(())
    }

    /// Discards selected 0-based line indices from an unstaged `patch`, saving a snapshot first.
    pub fn discard_lines(&self, path: &str, patch: &str, rows: &[usize]) -> Result<()> {
        let partial = build_partial_patch(path, patch, rows, true)?;
        let Some(partial) = partial else {
            return Ok(());
        };
        self.take_snapshot("before discarding lines")?;
        self.git_write_env(["apply", "--reverse", "--recount", "--unidiff-zero"], &[], Some(partial.as_bytes()))?;
        Ok(())
    }

    pub(crate) fn has_head_commit(&self) -> bool {
        self.open_gix().ok().and_then(|r| r.head_id().ok().map(|id| id.detach())).is_some()
    }
}

pub(crate) fn remove_path(path: &Path) -> Result<()> {
    if !path.exists() && path.symlink_metadata().is_err() {
        return Ok(());
    }
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub(crate) fn parse_name_status_z(bytes: &[u8]) -> Vec<FileChange> {
    let mut out = Vec::new();
    let mut parts = bytes.split(|&b| b == 0).filter(|p| !p.is_empty());
    while let Some(status_bytes) = parts.next() {
        let status_str = String::from_utf8_lossy(status_bytes);
        let first = status_str.chars().next().unwrap_or('M');
        let kind = parse_kind(first).unwrap_or(Kind::Modified);
        if first == 'R' || first == 'C' {
            let Some(old) = parts.next() else { break };
            let Some(new) = parts.next() else { break };
            out.push(FileChange {
                path: String::from_utf8_lossy(new).into_owned(),
                old_path: Some(String::from_utf8_lossy(old).into_owned()),
                kind,
            });
        } else {
            let Some(path) = parts.next() else { break };
            out.push(FileChange { path: String::from_utf8_lossy(path).into_owned(), old_path: None, kind });
        }
    }
    out
}

fn pair_changes_with_patches(changes: Vec<FileChange>, full_patch: &str) -> Vec<(FileChange, String)> {
    let chunks = split_diff_chunks(full_patch);
    changes
        .into_iter()
        .enumerate()
        .map(|(i, change)| {
            let patch = chunks.get(i).cloned().unwrap_or_default();
            (change, patch)
        })
        .collect()
}

fn split_diff_chunks(full_patch: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in full_patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

#[derive(Debug)]
struct HunkLine<'a> {
    row: usize,
    text: &'a str,
    no_newline: bool,
}

#[derive(Debug)]
struct Hunk<'a> {
    header_row: usize,
    old_start: usize,
    new_start: usize,
    lines: Vec<HunkLine<'a>>,
}

/// Builds a valid unified diff containing only the selected 0-based `rows` from `patch`.
pub(crate) fn build_partial_patch(path: &str, patch: &str, rows: &[usize], reverse: bool) -> Result<Option<String>> {
    if rows.is_empty() {
        return Ok(None);
    }
    let selected: HashSet<usize> = rows.iter().copied().collect();
    let raw_lines: Vec<&str> = patch.lines().collect();

    let mut header_lines: Vec<&str> = Vec::new();
    let mut hunks: Vec<Hunk<'_>> = Vec::new();
    let mut idx = 0;

    while idx < raw_lines.len() && !raw_lines[idx].starts_with("@@ ") {
        header_lines.push(raw_lines[idx]);
        idx += 1;
    }

    while idx < raw_lines.len() {
        let line = raw_lines[idx];
        if let Some((old_start, new_start)) = parse_hunk_header(line) {
            let header_row = idx;
            idx += 1;
            let mut lines: Vec<HunkLine<'_>> = Vec::new();
            while idx < raw_lines.len() && !raw_lines[idx].starts_with("@@ ") {
                let text = raw_lines[idx];
                if text.starts_with("\\ ") {
                    if let Some(last) = lines.last_mut() {
                        last.no_newline = true;
                    }
                } else {
                    lines.push(HunkLine { row: idx, text, no_newline: false });
                }
                idx += 1;
            }
            hunks.push(Hunk { header_row, old_start, new_start, lines });
        } else {
            idx += 1;
        }
    }

    let is_new_file = header_lines.iter().any(|l| l.starts_with("--- /dev/null"));
    let mut out = String::new();
    let mut any_hunk = false;

    for hunk in &hunks {
        let select_all_in_hunk = selected.contains(&hunk.header_row);
        let has_selected = select_all_in_hunk
            || hunk
                .lines
                .iter()
                .any(|l| (l.text.starts_with('+') || l.text.starts_with('-')) && selected.contains(&l.row));
        if !has_selected {
            continue;
        }

        let mut body = Vec::new();
        let mut old_count = 0usize;
        let mut new_count = 0usize;

        for hl in &hunk.lines {
            let is_sel = select_all_in_hunk || selected.contains(&hl.row);
            if let Some(rest) = hl.text.strip_prefix('+') {
                if is_sel {
                    body.push((format!("+{rest}"), hl.no_newline));
                    new_count += 1;
                } else if reverse {
                    body.push((format!(" {rest}"), hl.no_newline));
                    old_count += 1;
                    new_count += 1;
                }
            } else if let Some(rest) = hl.text.strip_prefix('-') {
                if is_sel {
                    body.push((format!("-{rest}"), hl.no_newline));
                    old_count += 1;
                } else if !reverse {
                    body.push((format!(" {rest}"), hl.no_newline));
                    old_count += 1;
                    new_count += 1;
                }
            } else if hl.text.starts_with(' ') {
                body.push((hl.text.to_owned(), hl.no_newline));
                old_count += 1;
                new_count += 1;
            }
        }

        if !any_hunk {
            write_patch_header(&mut out, &header_lines, path);
            any_hunk = true;
        }

        let old_start = if is_new_file && !reverse { 0 } else { hunk.old_start };
        let new_start = if is_new_file && !reverse { 1 } else { hunk.new_start };
        out.push_str(&format!("@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"));
        for (line_text, no_nl) in body {
            out.push_str(&line_text);
            out.push('\n');
            if no_nl {
                out.push_str("\\ No newline at end of file\n");
            }
        }
    }

    if any_hunk { Ok(Some(out)) } else { Ok(None) }
}

fn write_patch_header(out: &mut String, header_lines: &[&str], path: &str) {
    let has_from = header_lines.iter().any(|l| l.starts_with("--- "));
    let has_to = header_lines.iter().any(|l| l.starts_with("+++ "));
    let renamed = header_lines.iter().any(|l| l.starts_with("rename to "));
    if let Some(new) = header_lines.iter().find_map(|l| l.strip_prefix("+++ ")).filter(|_| renamed) {
        // Lines of a renamed file: the index already has the new name, and it should stay.
        let old = new.replacen("b/", "a/", 1);
        out.push_str(&format!("diff --git {old} {new}\n--- {old}\n+++ {new}\n"));
    } else if has_from && has_to {
        for &l in header_lines {
            // Skip `new file mode` / `deleted file mode` if we might only partially apply,
            // except keep `---` and `+++` and `diff --git`.
            if l.starts_with("diff --git ") || l.starts_with("--- ") || l.starts_with("+++ ") {
                out.push_str(l);
                out.push('\n');
            }
        }
    } else {
        out.push_str(&format!("diff --git a/{path} b/{path}\n"));
        out.push_str(&format!("--- a/{path}\n"));
        out.push_str(&format!("+++ b/{path}\n"));
    }
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old_part, after_old) = rest.split_once(" +")?;
    let (new_part, _) = after_old.split_once(" @@")?;
    let old_start = old_part.split(',').next()?.parse().ok()?;
    let new_start = new_part.split(',').next()?.parse().ok()?;
    Some((old_start, new_start))
}
