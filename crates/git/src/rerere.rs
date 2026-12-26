//! Git's memory of how conflicts were solved (`rerere`), for this clone only.
//!
//! `rerere.autoupdate` stays off for a memory that Oxel switched on: a solution that git fills in is to be looked at,
//! so its file stays marked as conflicted.

use crate::{GitError, Repo, Result};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

/// Of a file with a remembered conflict.
const MOST_READ: usize = 1 << 20;
/// Lines around what differs, and at most.
const AROUND: usize = 3;
const MOST_LINES: usize = 200;

/// A conflict that git has seen. Git doesn't note in which file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    pub id: String,
    /// When it was solved, or seen if it wasn't.
    pub time: i64,
    /// The place in the file with the conflict in it, and as it was solved. `None` if it was given up.
    pub conflict: String,
    pub solution: Option<String>,
}

impl Repo {
    /// Whether git remembers solutions here, wherever that is set.
    pub fn remembers_conflicts(&self) -> Result<bool> {
        let set = self.git_read_raw(["config", "--type=bool", "--get", "rerere.enabled"])?;
        match set.stdout_string().trim() {
            "true" => Ok(true),
            "false" => Ok(false),
            // Unset, git goes by its folder.
            _ => Ok(self.memory()?.is_dir()),
        }
    }

    /// Only for this clone. A conflict that is open right now is remembered too.
    pub fn remember_conflicts(&self, on: bool) -> Result<()> {
        if on {
            let auto = self.git_read_raw(["config", "--type=bool", "--get", "rerere.autoupdate"])?;
            if auto.stdout_string().trim() == "true" {
                self.git_write(["config", "--local", "rerere.autoupdate", "false"])?;
                let still = self.git_read_raw(["config", "--type=bool", "--get", "rerere.autoupdate"])?;
                if still.stdout_string().trim() == "true" {
                    let why = "This worktree has rerere.autoupdate on, which takes solutions without asking. \
                               Switch that off first";
                    return Err(GitError::InvalidInput(why.into()));
                }
            }
        }
        // Not unset to switch it off, because the folder alone switches it on.
        self.git_write(["config", "--local", "rerere.enabled", if on { "true" } else { "false" }])?;
        if on && !self.conflicts()?.is_empty() {
            self.git_write(["rerere"])?;
        }
        Ok(())
    }

    /// Newest first.
    pub fn remembered_conflicts(&self) -> Result<Vec<Remembered>> {
        let Ok(entries) = fs::read_dir(self.memory()?) else { return Ok(vec![]) };
        let mut all = Vec::new();
        for entry in entries.flatten() {
            let Some(id) = entry.file_name().to_str().filter(|id| is_id(id)).map(str::to_owned) else { continue };
            let read = |name: &str| {
                let bytes = fs::read(entry.path().join(name)).ok()?;
                Some(String::from_utf8_lossy(&bytes[..bytes.len().min(MOST_READ)]).into_owned())
            };
            let Some(conflict) = read("preimage") else { continue };
            let solution = read("postimage");
            let dated = entry.path().join(if solution.is_some() { "postimage" } else { "preimage" });
            let time = fs::metadata(dated).and_then(|m| m.modified()).ok();
            let time = time.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
            let (conflict, solution) = place(&conflict, solution.as_deref());
            all.push(Remembered { id, time, conflict, solution });
        }
        all.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id.cmp(&b.id)));
        Ok(all)
    }

    /// Forgets these for good. Refuses while one belongs to a conflict that is open, because git still writes there.
    pub fn forget_conflicts(&self, ids: &[String]) -> Result<()> {
        if let Some(odd) = ids.iter().find(|id| !is_id(id)) {
            return Err(GitError::InvalidInput(format!("not a remembered conflict: {odd}")));
        }
        let open = fs::read(self.git_dir().join("MERGE_RR")).unwrap_or_default();
        let open = String::from_utf8_lossy(&open).into_owned();
        // `ID TAB PATH NUL`, the ID with a number behind it if there are several.
        let open: HashSet<&str> = open.split('\0').filter_map(|e| e.split(['\t', '.']).next()).collect();
        if ids.iter().any(|id| open.contains(id.as_str())) {
            return Err(GitError::InvalidInput("Finish or abort the conflict that is open first".into()));
        }
        let memory = self.memory()?;
        for id in ids {
            let path = memory.join(id);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => fs::remove_dir_all(&path)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// Conflicted files that git filled in from memory and that nobody has marked as resolved yet.
    pub fn solved_from_memory(&self) -> Result<Vec<String>> {
        // Without this file, git didn't look into its memory for this conflict.
        if !self.git_dir().join("MERGE_RR").is_file() || !self.remembers_conflicts()? {
            return Ok(vec![]);
        }
        let conflicts = self.conflicts()?;
        if conflicts.is_empty() {
            return Ok(vec![]);
        }
        let left = self.git_read(["rerere", "remaining"])?.stdout_string();
        let left: HashSet<&str> = left.lines().collect();
        Ok(conflicts
            .into_iter()
            .filter(|c| c.ours.is_some() && c.theirs.is_some() && !left.contains(c.path.as_str()))
            .map(|c| c.path)
            .filter(|path| {
                fs::read(self.path().join(path))
                    .is_ok_and(|text| !text.split(|b| *b == b'\n').any(|line| line.starts_with(b"<<<<<<<")))
            })
            .collect())
    }

    /// What such a file has now, compared with our side of the conflict: the lines of a diff.
    pub fn filled_in(&self, path: &str) -> Result<String> {
        let file = format!(":(top,literal){path}");
        let args = ["diff", "--no-color", "--no-ext-diff", "--no-textconv", "--text", "--ours", "--", &file];
        let diff = self.git_read(args)?.stdout_string();
        Ok(diff.find("\n@@").map(|at| diff[at + 1..].to_owned()).unwrap_or_default())
    }

    /// Marks a file that git filled in as resolved, as it is on disk.
    pub fn accept_solution(&self, path: &str) -> Result<()> {
        if !self.solved_from_memory()?.iter().any(|p| p == path) {
            return Err(GitError::NotFound(format!("a remembered solution in {path}")));
        }
        self.git_write(["add", "--", &format!(":(top,literal){path}")])?;
        Ok(())
    }

    /// Forgets the solution that git filled into this file, and puts the conflict back. Keeps a snapshot, since the
    /// file may have been edited after that.
    pub fn forget_solution(&self, path: &str) -> Result<()> {
        if !self.solved_from_memory()?.iter().any(|p| p == path) {
            return Err(GitError::NotFound(format!("a remembered solution in {path}")));
        }
        let file = format!(":(top,literal){path}");
        self.take_snapshot("before forgetting a solution")?;
        self.git_write(["rerere", "forget", "--", &file])?;
        self.git_write(["checkout", "--conflict=merge", "--", &file])?;
        Ok(())
    }

    fn memory(&self) -> Result<PathBuf> {
        Ok(self.common_dir()?.join("rr-cache"))
    }
}

/// Only the lines that matter, with a few around them.
fn place(conflict: &str, solution: Option<&str>) -> (String, Option<String>) {
    let before: Vec<&str> = conflict.lines().collect();
    let first = before.iter().position(|l| l.starts_with("<<<<<<<")).unwrap_or(0);
    let last = before.iter().rposition(|l| l.starts_with(">>>>>>>")).map_or(before.len(), |i| i + 1);
    let part = |lines: &[&str], from: usize, to: usize| {
        let (from, to) = (from.saturating_sub(AROUND), (to + AROUND).min(lines.len()));
        let mut text: String = lines[from..to].iter().take(MOST_LINES).flat_map(|l| [l, "\n"]).collect();
        if to - from > MOST_LINES {
            text.push_str("…\n");
        }
        text
    };
    let solution = solution.map(|solution| {
        let after: Vec<&str> = solution.lines().collect();
        // What is behind the last conflict is the same in both, unless more was changed.
        let to = after.len().saturating_sub(before.len() - last).max(first.min(after.len()));
        part(&after, first.min(after.len()), to)
    });
    (part(&before, first, last), solution)
}

fn is_id(name: &str) -> bool {
    matches!(name.len(), 40 | 64) && name.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_place_of_the_conflict_shows() {
        let around = |middle: &str| {
            let lines = |from: usize| (from..from + 50).map(|i| format!("{i}\n")).collect::<String>();
            format!("{}{middle}{}", lines(0), lines(100))
        };
        let conflict = around("<<<<<<<\na\n=======\nb\n>>>>>>>\n");
        let (shown, solved) = place(&conflict, Some(&around("ab\n")));
        assert_eq!(shown, "47\n48\n49\n<<<<<<<\na\n=======\nb\n>>>>>>>\n100\n101\n102\n");
        assert_eq!(solved.unwrap(), "47\n48\n49\nab\n100\n101\n102\n");
        let (_, solved) = place(&conflict, Some(&around("")));
        assert_eq!(solved.unwrap(), "47\n48\n49\n100\n101\n102\n");
        assert_eq!(place(&conflict, Some("")).1.unwrap(), "");
        assert_eq!(place("", None), (String::new(), None));
        let long = "x\n".repeat(1000);
        assert_eq!(place(&around(&long), None).0.lines().count(), MOST_LINES + 1);
    }
}
