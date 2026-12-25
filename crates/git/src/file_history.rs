use crate::{BlameLine, Commit, GitError, Repo, Result, SearchEnd, Stop, find::check, history::parse_blame_porcelain};
use std::{
    io::Read,
    path::{Component, Path},
};

fn relative(path: &str) -> Result<String> {
    check(path)?;
    let path = Path::new(path);
    if path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(GitError::InvalidInput("Use a path in this repository.".into()));
    }
    Ok(path
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect::<std::path::PathBuf>()
        .to_string_lossy()
        .into_owned())
}

impl Repo {
    fn head_name(&self, path: &str) -> Result<String> {
        let missing = || GitError::InvalidInput("This file isn't committed yet.".into());
        if self.open_gix()?.head().map_err(|e| GitError::Gix(e.to_string()))?.is_unborn() {
            return Err(missing());
        }
        let diff = self.git_read(["--literal-pathspecs", "diff", "-z", "--name-status", "-M", "HEAD", "--"])?;
        let mut fields = diff.stdout.split(|&b| b == 0);
        while let (Some(status), Some(old)) = (fields.next(), fields.next()) {
            if matches!(status.first(), Some(b'R' | b'C'))
                && fields.next() == Some(path.as_bytes())
                && status.starts_with(b"R")
            {
                let old = std::str::from_utf8(old).map_err(|_| missing())?;
                check(old)?;
                return Ok(old.into());
            }
        }
        let tree = self.git_read(["--literal-pathspecs", "ls-tree", "-z", "HEAD", "--", path])?;
        if !tree.stdout.starts_with(b"100") && !tree.stdout.starts_with(b"120") {
            return Err(missing());
        }
        Ok(path.into())
    }

    pub fn file_history(
        &self,
        path: &str,
        lines: Option<(usize, usize)>,
        most: usize,
        stop: &Stop,
        found: &mut dyn FnMut(Commit),
    ) -> Result<SearchEnd> {
        if stop.is_asked() {
            return Ok(SearchEnd::Stopped);
        }
        let path = relative(path)?;
        let old = self.head_name(&path)?;
        let args = if let Some((a, b)) = lines {
            let diff = self.git_read([
                "--literal-pathspecs",
                "diff",
                "-U0",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "-M",
                "HEAD",
                "--",
                &old,
                &path,
            ])?;
            let hunks = diff.stdout_string().lines().filter_map(hunk).collect::<Vec<_>>();
            let missing = || GitError::InvalidInput("These lines aren't committed yet.".into());
            let mut mapped = (a..=b).filter_map(|n| in_head(&hunks, n));
            let first = mapped.next().ok_or_else(missing)?;
            let last = mapped.next_back().unwrap_or(first);
            vec!["-s".into(), "-L".into(), format!("{first},{last}:{old}"), "HEAD".into()]
        } else {
            vec!["--follow".into(), "HEAD".into(), "--".into(), old]
        };
        self.run_log(args, most, stop, found)
    }

    pub fn blame_here(&self, path: &str) -> Result<Vec<BlameLine>> {
        let path = relative(path)?;
        let known = self.git_read(["--literal-pathspecs", "ls-files", "-z", "--", &path])?;
        if known.stdout.is_empty() {
            return Err(GitError::InvalidInput("Git doesn't know this file yet.".into()));
        }
        let mut prefix = Vec::new();
        std::fs::File::open(self.path().join(&path))?.take(8000).read_to_end(&mut prefix)?;
        if prefix.contains(&0) {
            return Err(GitError::InvalidInput("This is a binary file.".into()));
        }
        if prefix.is_empty() {
            return Ok(Vec::new());
        }
        let out = self.git_read(["--literal-pathspecs", "blame", "--porcelain", "--", &path])?;
        Ok(parse_blame_porcelain(&out.stdout))
    }
}

// Both ranges start at the first changed line and exclude the end.
struct Hunk {
    old_end: usize,
    start: usize,
    end: usize,
}

fn hunk(header: &str) -> Option<Hunk> {
    fn span(s: &str) -> Option<(usize, usize)> {
        let (start, count) = s.split_once(',').unwrap_or((s, "1"));
        let count: usize = count.parse().ok()?;
        // An empty range names the line just before it.
        let start = start.parse::<usize>().ok()? + usize::from(count == 0);
        Some((start, start + count))
    }
    let mut parts = header.strip_prefix("@@ -")?.split_whitespace();
    let (_, old_end) = span(parts.next()?)?;
    let (start, end) = span(parts.next()?.strip_prefix('+')?)?;
    Some(Hunk { old_end, start, end })
}

fn in_head(hunks: &[Hunk], line: usize) -> Option<usize> {
    if line == 0 {
        return None;
    }
    let before = hunks.partition_point(|h| h.start <= line);
    let Some(h) = hunks[..before].last() else { return Some(line) };
    line.checked_sub(h.end).map(|offset| h.old_end + offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shifts() {
        let hunks = ["@@ -2 +2,2 @@", "@@ -6,2 +7 @@"].map(|s| hunk(s).unwrap());
        assert_eq!(
            [1, 2, 3, 4, 6, 7, 8].map(|n| in_head(&hunks, n)),
            [Some(1), None, None, Some(3), Some(5), None, Some(8)]
        );
        let insert = [hunk("@@ -5,0 +6,2 @@").unwrap()];
        assert_eq!([5, 6, 7, 8].map(|n| in_head(&insert, n)), [Some(5), None, None, Some(6)]);
        let delete = [hunk("@@ -5,2 +4,0 @@").unwrap()];
        assert_eq!([4, 5].map(|n| in_head(&delete, n)), [Some(4), Some(7)]);
    }
}
