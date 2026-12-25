use crate::{GitError, Repo, Result, run::validate_name};
use std::fs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub oid: String,
    pub time: i64,
    pub came: String,
    pub left: Option<String>,
    pub subject: String,
    pub there: bool,
}

impl Repo {
    pub fn positions(&self, branch: &str, most: usize) -> Result<Vec<Position>> {
        let name = if branch.is_empty() {
            "HEAD".to_owned()
        } else {
            validate_name(branch, "branch")?;
            let name = format!("refs/heads/{branch}");
            if !self.git_read_raw(["check-ref-format", &name])?.status.success() {
                return Err(GitError::InvalidInput("Invalid branch name.".into()));
            }
            name
        };
        let path = self.git_read(["rev-parse", "--git-path", &format!("logs/{name}")])?.stdout_string();
        let bytes = match fs::read(self.path().join(path.trim_end_matches('\n'))) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.kind() == std::io::ErrorKind::IsADirectory => {
                return Ok(vec![]);
            }
            Err(e) => return Err(e.into()),
        };
        let repo = self.open_gix()?;
        if branch.is_empty() && repo.head().map_err(|e| GitError::Gix(e.to_string()))?.is_unborn() {
            return Ok(vec![]);
        }
        let mut left = None;
        Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .rev()
            .filter_map(|line| {
                let (info, reason) = line.split_once('\t').unwrap_or((line, ""));
                let mut fields = info.split_whitespace();
                let old = fields.next()?;
                let oid = fields.next()?;
                if old == oid {
                    return None;
                }
                let time = fields.nth_back(1)?.parse().ok()?;
                let id = oid.parse::<gix::ObjectId>().ok()?;
                let commit = repo.find_commit(id).ok();
                let subject = commit
                    .as_ref()
                    .and_then(|c| c.message_raw().ok())
                    .and_then(|msg| String::from_utf8_lossy(msg.as_ref()).lines().next().map(str::to_owned))
                    .unwrap_or_default();
                let came = move_words(reason);
                Some(Position {
                    oid: oid.into(),
                    time,
                    left: left.replace(came.clone()),
                    came,
                    subject,
                    there: commit.is_some(),
                })
            })
            .take(most)
            .collect())
    }
}

fn short(name: &str) -> &str {
    if matches!(name.len(), 40 | 64) && name.bytes().all(|b| b.is_ascii_hexdigit()) { &name[..7] } else { name }
}

pub fn move_words(reason: &str) -> String {
    let action = reason.split(':').next().unwrap_or_default();
    match action {
        "commit" => "the commit",
        "commit (initial)" => "the first commit",
        "commit (amend)" => "the amend",
        "commit (merge)" => "the merge",
        "commit (cherry-pick)" | "cherry-pick" => "the cherry-pick",
        "revert" => "the revert",
        "rebase (finish)" => "the rebase",
        "clone" => "the clone",
        "am" => "applying a patch",
        _ if action.starts_with("merge ") => return format!("the merge of {}", &action[6..]),
        _ if action.starts_with("pull") => "the pull",
        _ if action.starts_with("fetch") => "the fetch",
        _ if action.starts_with("rebase") => "a step of the rebase",
        _ if reason.is_empty() => "a change by another program",
        _ => {
            if let Some(to) =
                reason.strip_prefix("reset: moving to ").or_else(|| reason.strip_prefix("branch: Reset to "))
            {
                return format!("the reset to {}", short(to));
            }
            if let Some(from) = reason.strip_prefix("branch: Created from ") {
                return format!("the start from {}", short(from));
            }
            if let Some((from, to)) = reason.strip_prefix("checkout: moving from ").and_then(|s| s.split_once(" to ")) {
                return format!("the switch from {} to {}", short(from), short(to));
            }
            return format!("“{}”", reason.replace(['\r', '\n'], " ").chars().take(78).collect::<String>());
        }
    }
    .into()
}
