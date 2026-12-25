use crate::{GitError, Repo, Result};
use gix::ObjectId;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub branch: Option<String>,
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    Merge,
    Rebase {
        done: usize,
        total: usize,
    },
    /// `git am`: patches become commits.
    Patches {
        done: usize,
        total: usize,
    },
    CherryPick,
    Revert,
    Bisect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    Renamed,
    TypeChanged,
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStatus {
    pub path: String,
    pub old_path: Option<String>,
    pub staged: Option<Kind>,
    pub unstaged: Option<Kind>,
    pub conflicted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub head: Head,
    pub files: Vec<FileStatus>,
}

impl Repo {
    /// Current HEAD state, including upstream tracking and ahead/behind counts via `gix`.
    pub fn head(&self) -> Result<Head> {
        let repo = self.open_gix()?;
        let head = repo.head().map_err(|e| GitError::Gix(e.to_string()))?;
        let branch = head.referent_name().map(|n| n.shorten().to_string());
        let oid_obj = head.id().map(|id| id.detach());
        let oid = oid_obj.map(|id| id.to_string());

        let (upstream, ahead, behind) = match (&branch, oid_obj) {
            (Some(branch_name), Some(local_id)) => {
                if let Some((up_name, up_id)) = resolve_upstream(&repo, branch_name) {
                    let (a, b) = ahead_behind(&repo, local_id, up_id);
                    (Some(up_name), a, b)
                } else {
                    (None, 0, 0)
                }
            }
            (Some(branch_name), None) => (upstream_name_only(&repo, branch_name), 0, 0),
            _ => (None, 0, 0),
        };

        Ok(Head { branch, oid, upstream, ahead, behind })
    }

    /// Detects an in-progress git operation (merge, rebase, cherry-pick, revert, bisect).
    pub fn operation(&self) -> Result<Option<Operation>> {
        let dir = self.git_dir();
        if dir.join("rebase-merge").is_dir() {
            let done = read_usize(&dir.join("rebase-merge/msgnum")).unwrap_or(0);
            let total = read_usize(&dir.join("rebase-merge/end")).unwrap_or(0);
            return Ok(Some(Operation::Rebase { done, total }));
        }
        if dir.join("rebase-apply").is_dir() {
            let done = read_usize(&dir.join("rebase-apply/next")).unwrap_or(0);
            let total = read_usize(&dir.join("rebase-apply/last")).unwrap_or(0);
            if self.patches_under_way() {
                return Ok(Some(Operation::Patches { done, total }));
            }
            return Ok(Some(Operation::Rebase { done, total }));
        }
        if dir.join("MERGE_HEAD").exists() {
            return Ok(Some(Operation::Merge));
        }
        if dir.join("CHERRY_PICK_HEAD").exists() {
            return Ok(Some(Operation::CherryPick));
        }
        if dir.join("REVERT_HEAD").exists() {
            return Ok(Some(Operation::Revert));
        }
        if dir.join("BISECT_LOG").exists() {
            return Ok(Some(Operation::Bisect));
        }
        Ok(None)
    }

    /// Working tree and index status from `git status --porcelain=v2 -z --branch --untracked-files=all`.
    pub fn status(&self) -> Result<Status> {
        let out = self.git_read([
            "--literal-pathspecs",
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ])?;
        let head = self.head()?;
        let files = parse_porcelain_v2_z(&out.stdout);
        Ok(Status { head, files })
    }
}

pub(crate) fn upstream_name_only(repo: &gix::Repository, branch: &str) -> Option<String> {
    let config = repo.config_snapshot();
    let remote = config.string(&format!("branch.{branch}.remote"))?.to_string();
    let merge = config.string(&format!("branch.{branch}.merge"))?.to_string();
    let short_merge = merge.strip_prefix("refs/heads/").unwrap_or(&merge);
    if remote == "." { Some(short_merge.to_owned()) } else { Some(format!("{remote}/{short_merge}")) }
}

pub(crate) fn resolve_upstream(repo: &gix::Repository, branch: &str) -> Option<(String, ObjectId)> {
    let config = repo.config_snapshot();
    let remote = config.string(&format!("branch.{branch}.remote"))?.to_string();
    let merge = config.string(&format!("branch.{branch}.merge"))?.to_string();
    let short_merge = merge.strip_prefix("refs/heads/").unwrap_or(&merge);
    let (display, ref_name) = if remote == "." {
        (short_merge.to_owned(), format!("refs/heads/{short_merge}"))
    } else {
        (format!("{remote}/{short_merge}"), format!("refs/remotes/{remote}/{short_merge}"))
    };
    let mut reference = repo.find_reference(&ref_name).ok()?;
    let id = reference.peel_to_id().ok()?.detach();
    Some((display, id))
}

pub(crate) fn ahead_behind(repo: &gix::Repository, local: ObjectId, upstream: ObjectId) -> (usize, usize) {
    if local == upstream {
        return (0, 0);
    }
    let merge_base = repo.merge_base(local, upstream).ok().flatten().map(|id| id.detach());
    let ahead = count_commits(repo, local, merge_base, Some(upstream));
    let behind = count_commits(repo, upstream, merge_base, Some(local));
    (ahead, behind)
}

fn count_commits(repo: &gix::Repository, tip: ObjectId, base: Option<ObjectId>, other: Option<ObjectId>) -> usize {
    let mut hidden = Vec::new();
    if let Some(b) = base {
        hidden.push(b);
    }
    if let Some(o) = other {
        hidden.push(o);
    }
    let Ok(walk) = repo.rev_walk([tip]).with_hidden(hidden).all() else {
        return 0;
    };
    let mut seen = HashSet::new();
    for info in walk.flatten() {
        seen.insert(info.id);
    }
    seen.len()
}

fn read_usize(path: &Path) -> Option<usize> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn parse_porcelain_v2_z(bytes: &[u8]) -> Vec<FileStatus> {
    let mut files = Vec::new();
    let mut parts = bytes.split(|&b| b == 0).peekable();

    while let Some(record) = parts.next() {
        if record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record);
        if text.starts_with("# ") || text.starts_with("! ") {
            continue;
        }
        if let Some(path) = text.strip_prefix("? ") {
            files.push(FileStatus {
                path: path.to_owned(),
                old_path: None,
                staged: None,
                unstaged: Some(Kind::Untracked),
                conflicted: false,
            });
            continue;
        }
        if let Some(rest) = text.strip_prefix("1 ") {
            if let Some((xy, path)) = parse_ordinary(rest) {
                let mut chars = xy.chars();
                let staged = chars.next().and_then(parse_kind);
                let unstaged = chars.next().and_then(parse_kind);
                files.push(FileStatus { path: path.to_owned(), old_path: None, staged, unstaged, conflicted: false });
            }
            continue;
        }
        if let Some(rest) = text.strip_prefix("2 ") {
            let orig_path = parts.next().map(|b| String::from_utf8_lossy(b).into_owned());
            if let Some((xy, path)) = parse_renamed(rest) {
                let mut chars = xy.chars();
                let staged = chars.next().and_then(parse_kind);
                let unstaged = chars.next().and_then(parse_kind);
                files.push(FileStatus {
                    path: path.to_owned(),
                    old_path: orig_path,
                    staged,
                    unstaged,
                    conflicted: false,
                });
            }
            continue;
        }
        if let Some(rest) = text.strip_prefix("u ")
            && let Some(path) = parse_unmerged(rest)
        {
            files.push(FileStatus {
                path: path.to_owned(),
                old_path: None,
                staged: None,
                unstaged: None,
                conflicted: true,
            });
        }
    }
    files
}

fn parse_ordinary(rest: &str) -> Option<(&str, &str)> {
    // Format: XY sub mH mI mW hH hI <path>
    let (xy, after_xy) = rest.split_once(' ')?;
    let path = skip_fields(after_xy, 6)?;
    Some((xy, path))
}

fn parse_renamed(rest: &str) -> Option<(&str, &str)> {
    // Format: XY sub mH mI mW hH hI Xscore <path>
    let (xy, after_xy) = rest.split_once(' ')?;
    let path = skip_fields(after_xy, 7)?;
    Some((xy, path))
}

fn parse_unmerged(rest: &str) -> Option<&str> {
    // Format: XY sub m1 m2 m3 mW h1 h2 h3 <path>
    skip_fields(rest, 9)
}

fn skip_fields(mut s: &str, count: usize) -> Option<&str> {
    for _ in 0..count {
        let (_, next) = s.split_once(' ')?;
        s = next;
    }
    Some(s)
}

pub(crate) fn parse_kind(c: char) -> Option<Kind> {
    match c {
        'A' | 'C' => Some(Kind::Added),
        'M' => Some(Kind::Modified),
        'D' => Some(Kind::Deleted),
        'R' => Some(Kind::Renamed),
        'T' => Some(Kind::TypeChanged),
        '?' => Some(Kind::Untracked),
        _ => None,
    }
}
