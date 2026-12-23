//! Models for Copilot's cloud agent: tasks and their sessions. The API is in preview, so every
//! field may be missing, and a state may be one that nobody has heard of.

use serde::Deserialize;

use crate::models::null_default;

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Tasks {
    #[serde(deserialize_with = "null_default")]
    pub tasks: Vec<Task>,
}

/// Something GitHub only tells the number of.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Numbered {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Task {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    pub url: Option<String>,
    pub html_url: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub session_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub artifacts: Vec<Artifact>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    pub updated_at: Option<String>,
    pub custom_agent: Option<CustomAgent>,
    /// Only in the answer about one task.
    #[serde(deserialize_with = "null_default")]
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct CustomAgent {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
}

/// What a task made: a pull request, or a branch without one.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Artifact {
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub data: ArtifactData,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ArtifactData {
    pub id: Option<u64>,
    /// The node ID, which leads to the pull request's number.
    pub global_id: Option<String>,
    pub head_ref: Option<String>,
    pub base_ref: Option<String>,
}

/// One go at a task. Each further request makes another.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Session {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    pub completed_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub prompt: String,
    pub head_ref: Option<String>,
    pub base_ref: Option<String>,
    pub model: Option<String>,
    pub usage: Option<Usage>,
    pub error: Option<SessionError>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Usage {
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct SessionError {
    pub message: Option<String>,
}

/// Whether more will happen without anyone doing something.
pub fn is_busy(state: &str) -> bool {
    matches!(state, "queued" | "in_progress")
}

impl Task {
    pub fn is_busy(&self) -> bool {
        is_busy(&self.state)
    }

    /// The repository, which is only in the addresses.
    pub fn repo(&self) -> Option<String> {
        let page = self.html_url.as_deref().and_then(|url| url.strip_prefix("https://github.com/"));
        let api = self.url.as_deref().and_then(|url| Some(url.split_once("/agents/repos/")?.1));
        let mut parts = page.or(api)?.split('/');
        match (parts.next()?, parts.next()?) {
            ("", _) | (_, "") | ("copilot", _) => None,
            (owner, name) => Some(format!("{owner}/{name}")),
        }
    }

    /// The node ID of its pull request.
    pub fn pull(&self) -> Option<&str> {
        self.artifacts.iter().filter(|a| a.kind == "pull").find_map(|a| a.data.global_id.as_deref())
    }

    /// The branch it works on.
    pub fn branch(&self) -> Option<&str> {
        let made = self.artifacts.iter().find_map(|a| a.data.head_ref.as_deref());
        made.or_else(|| self.sessions.iter().rev().find_map(|s| s.head_ref.as_deref())).filter(|b| !b.is_empty())
    }

    pub fn title(&self) -> &str {
        let first = || self.sessions.iter().flat_map(|s| s.prompt.lines()).find(|line| !line.trim().is_empty());
        if self.name.trim().is_empty() { first().unwrap_or("Untitled task") } else { &self.name }
    }

    pub fn changed_at(&self) -> &str {
        self.updated_at.as_deref().unwrap_or(&self.created_at)
    }
}

/// The pull requests of a list of tasks.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TaskPulls {
    #[serde(deserialize_with = "null_default")]
    pub nodes: Vec<Option<TaskPull>>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskPull {
    pub id: String,
    pub number: u64,
    pub title: String,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    pub is_draft: bool,
    #[serde(deserialize_with = "null_default")]
    pub repository: crate::graph::RepoName,
}

/// Copilot watching a pull request. GitHub calls it agent merge, but it never merges.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct AgentMerge {
    /// `fix_ci` and `resolve_merge_conflicts`.
    #[serde(deserialize_with = "null_default")]
    pub allowed_actions: Vec<String>,
    /// Who turned it on. Only they can change what it may do.
    pub user: Option<Numbered>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_github_documents_and_less() {
        let task: Task = serde_json::from_str(
            r#"{"id":"a1","url":"https://api.github.com/agents/repos/octocat/hello-world/tasks/a1",
                "html_url":"https://github.com/octocat/hello-world/copilot/tasks/a1","name":"Fix the login button",
                "creator":{"id":1},"creator_type":"user","repository":{"id":1296269},"state":"completed","session_count":1,
                "artifacts":[{"provider":"github","type":"pull","data":{"id":42,"global_id":"PR_x"}}],"archived_at":null,
                "created_at":"2025-01-01T00:00:00Z","updated_at":"2025-01-01T01:00:00Z","sessions":[{"id":"s1",
                "state":"completed","created_at":"2025-01-01T00:00:00Z","prompt":"Fix it","head_ref":"copilot/fix-1",
                "usage":{"type":"premium_requests","amount":1.5}}]}"#,
        )
        .unwrap();
        assert_eq!(task.repo().as_deref(), Some("octocat/hello-world"));
        assert_eq!((task.pull(), task.branch(), task.is_busy()), (Some("PR_x"), Some("copilot/fix-1"), false));

        let bare: Task = serde_json::from_str(
            r#"{"id":"b2","state":"dreaming","artifacts":null,"name":null,"html_url":"https://github.com/copilot/tasks/b2",
                "sessions":[{"prompt":"\nDo it\nwell"}]}"#,
        )
        .unwrap();
        assert_eq!((bare.repo(), bare.pull(), bare.branch(), bare.title()), (None, None, None, "Do it"));
    }
}
