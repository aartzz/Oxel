//! Events from `GET /users/{login}/received_events` and repository cards for the Home feed.

use std::collections::HashMap;

use serde::Deserialize;

use crate::{
    models::null_default,
    profile::{Language, or_default},
};

/// The ten event kinds shown in the Home activity feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Watch,
    Fork,
    CreateRepo,
    Release,
    Public,
    PullRequest,
    Issues,
    Member,
    Discussion,
    Push,
}

/// One event from GitHub's received events feed. Every field may be missing or null.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Event {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "or_default")]
    pub actor: EventActor,
    #[serde(deserialize_with = "or_default")]
    pub repo: EventRepo,
    pub org: Option<EventActor>,
    #[serde(deserialize_with = "null_default")]
    pub public: bool,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "or_default")]
    pub payload: Payload,
}

impl Event {
    /// Returns the supported kind, or `None` for unknown types and branch/tag creates.
    pub fn event_kind(&self) -> Option<EventKind> {
        match self.kind.as_str() {
            "WatchEvent" => Some(EventKind::Watch),
            "ForkEvent" => Some(EventKind::Fork),
            "CreateEvent" => (self.payload.ref_type.as_deref() == Some("repository")).then_some(EventKind::CreateRepo),
            "ReleaseEvent" => Some(EventKind::Release),
            "PublicEvent" => Some(EventKind::Public),
            "PullRequestEvent" => Some(EventKind::PullRequest),
            "IssuesEvent" => Some(EventKind::Issues),
            "MemberEvent" => Some(EventKind::Member),
            "DiscussionEvent" => Some(EventKind::Discussion),
            "PushEvent" => Some(EventKind::Push),
            _ => None,
        }
    }

    pub fn is_bot(&self) -> bool {
        self.actor.login.to_ascii_lowercase().ends_with("[bot]")
    }

    /// Branch name for a `PushEvent`, stripping `refs/heads/`.
    pub fn branch(&self) -> Option<&str> {
        let raw = self.payload.r#ref.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        Some(raw.strip_prefix("refs/heads/").unwrap_or(raw))
    }

    /// Pull request number from either `payload.pull_request.number` or `payload.number`.
    pub fn pr_number(&self) -> Option<u64> {
        self.payload
            .pull_request
            .as_ref()
            .map(|p| p.number)
            .filter(|&n| n > 0)
            .or_else(|| self.payload.number.filter(|&n| n > 0))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct EventActor {
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct EventRepo {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

/// Only the few payload fields each event kind needs. GitHub frequently omits titles and push commits.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Payload {
    pub action: Option<String>,
    pub ref_type: Option<String>,
    #[serde(rename = "ref")]
    pub r#ref: Option<String>,
    pub head: Option<String>,
    pub before: Option<String>,
    pub push_id: Option<u64>,
    pub number: Option<u64>,
    pub forkee: Option<EventForkee>,
    pub release: Option<EventRelease>,
    pub pull_request: Option<EventPull>,
    pub issue: Option<EventIssue>,
    pub member: Option<EventActor>,
    pub discussion: Option<EventDiscussion>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct EventForkee {
    #[serde(deserialize_with = "null_default")]
    pub full_name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct EventRelease {
    #[serde(deserialize_with = "null_default")]
    pub tag_name: String,
    pub name: Option<String>,
}

impl EventRelease {
    pub fn label(&self) -> Option<&str> {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| (!self.tag_name.is_empty()).then_some(self.tag_name.as_str()))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct EventPull {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    pub title: Option<String>,
    pub merged: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct EventIssue {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct EventDiscussion {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    pub title: Option<String>,
}

/// Repository card fetched in one batched GraphQL query for the Home feed.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FeedRepo {
    #[serde(deserialize_with = "or_default")]
    pub name_with_owner: String,
    pub description: Option<String>,
    pub primary_language: Option<Language>,
    #[serde(deserialize_with = "or_default")]
    pub stargazer_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub viewer_has_starred: bool,
    #[serde(deserialize_with = "or_default")]
    pub is_private: bool,
    #[serde(deserialize_with = "or_default")]
    pub is_archived: bool,
    #[serde(deserialize_with = "or_default")]
    pub is_fork: bool,
}

/// Batched GraphQL `FeedRepos` answer keyed by alias (`r0`, `r1`, …).
pub type FeedReposAnswer = HashMap<String, Option<FeedRepo>>;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn missing_null_and_unknown_event_fields_default_cleanly() {
        let events: Vec<Event> = serde_json::from_value(json!([
            {
                "id": "1",
                "type": "PushEvent",
                "actor": {"login": "ada", "avatar_url": null},
                "repo": {"name": "acme/rocket"},
                "created_at": "2026-12-26T10:00:00Z",
                "payload": {"ref": "refs/heads/main", "head": "abc", "before": "def", "push_id": 99}
            },
            {
                "id": "2",
                "type": "PullRequestEvent",
                "actor": {"login": "mona-dev"},
                "repo": {"name": "acme/rocket"},
                "payload": {"action": "opened", "number": 42, "pull_request": {"number": 42, "title": null}}
            },
            {
                "id": "3",
                "type": "UnknownFutureEvent",
                "actor": null,
                "repo": null,
                "payload": null
            },
            {
                "id": "4",
                "type": "CreateEvent",
                "payload": {"ref_type": "branch", "ref": "feat"}
            }
        ]))
        .unwrap();

        assert_eq!(events[0].event_kind(), Some(EventKind::Push));
        assert_eq!(events[0].branch(), Some("main"));
        assert_eq!(events[1].event_kind(), Some(EventKind::PullRequest));
        assert_eq!(events[1].pr_number(), Some(42));
        assert_eq!(events[2].event_kind(), None);
        assert_eq!(events[3].event_kind(), None);
    }
}
