//! Answers for searching repositories, people, commits, topics and discussions.

use serde::Deserialize;

pub use crate::profile::{RepoTopic, TopicName};
use crate::{
    discussions::{Author as DiscussionAuthor, Category},
    graph::RepoName,
    models::{User, null_default},
    profile::{PageInfo, RepoCard, Total, or_default},
};

/// One page of a GraphQL `search` query (repositories, people or discussions).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", bound(deserialize = "T: Default + Deserialize<'de>"))]
pub struct GraphAnswer<T: Default> {
    pub search: GraphPage<T>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", bound(deserialize = "T: Default + Deserialize<'de>"))]
pub struct GraphPage<T: Default> {
    #[serde(deserialize_with = "or_default")]
    pub repository_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub user_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub discussion_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<T>>,
}

impl<T: Default> GraphPage<T> {
    /// The count that belongs to this search kind.
    pub fn total_count(&self) -> u64 {
        self.repository_count.max(self.user_count).max(self.discussion_count)
    }
}

/// Counts for the kinds that GraphQL can answer in one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CountsAnswer {
    pub repositories: RepoCount,
    pub users: UserCount,
    pub discussions: DiscussionCount,
    pub issues: IssueCount,
    pub pulls: IssueCount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoCount {
    #[serde(deserialize_with = "or_default")]
    pub repository_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UserCount {
    #[serde(deserialize_with = "or_default")]
    pub user_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiscussionCount {
    #[serde(deserialize_with = "or_default")]
    pub discussion_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IssueCount {
    #[serde(deserialize_with = "or_default")]
    pub issue_count: u64,
}

/// A repository row in search results.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoHit {
    #[serde(flatten)]
    pub card: RepoCard,
    #[serde(deserialize_with = "or_default")]
    pub viewer_has_starred: bool,
    pub updated_at: Option<String>,
}

impl RepoHit {
    pub fn topics(&self) -> Vec<&str> {
        self.card.topics()
    }

    pub fn last_changed(&self) -> Option<&str> {
        self.card.pushed_at.as_deref().or(self.updated_at.as_deref()).filter(|s| !s.is_empty())
    }
}

/// A person or organization in search results.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PersonHit {
    /// `User` or `Organization`.
    #[serde(rename = "__typename", deserialize_with = "or_default")]
    pub kind: String,
    #[serde(deserialize_with = "or_default")]
    pub login: String,
    pub name: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub avatar_url: String,
    pub bio: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub is_viewer: bool,
    #[serde(deserialize_with = "or_default")]
    pub viewer_is_following: bool,
}

impl PersonHit {
    pub fn is_org(&self) -> bool {
        self.kind == "Organization"
    }

    pub fn summary(&self) -> Option<&str> {
        self.bio.as_deref().or(self.description.as_deref()).map(str::trim).filter(|s| !s.is_empty())
    }
}

/// A discussion in search results.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiscussionHit {
    #[serde(deserialize_with = "or_default")]
    pub number: u64,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub created_at: String,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
    pub is_answered: Option<bool>,
    pub author: Option<DiscussionAuthor>,
    pub repository: RepoName,
    pub category: Category,
    #[serde(deserialize_with = "or_default")]
    pub comments: Total,
}

/// A commit from REST `/search/commits`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct CommitHit {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    pub commit: CommitInfo,
    pub author: Option<User>,
    pub repository: CommitRepo,
}

impl CommitHit {
    pub fn subject(&self) -> &str {
        self.commit.message.lines().next().unwrap_or_default().trim()
    }

    pub fn when(&self) -> &str {
        if !self.commit.author.date.is_empty() { &self.commit.author.date } else { &self.commit.committer.date }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct CommitInfo {
    #[serde(deserialize_with = "null_default")]
    pub message: String,
    pub author: CommitStamp,
    pub committer: CommitStamp,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct CommitStamp {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct CommitRepo {
    #[serde(deserialize_with = "null_default")]
    pub full_name: String,
    #[serde(deserialize_with = "null_default")]
    pub private: bool,
}

/// A topic from REST `/search/topics`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TopicHit {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub display_name: Option<String>,
    pub short_description: Option<String>,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub featured: bool,
    #[serde(deserialize_with = "null_default")]
    pub curated: bool,
}

impl TopicHit {
    pub fn title(&self) -> &str {
        self.display_name.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&self.name)
    }

    pub fn summary(&self) -> Option<&str> {
        self.short_description.as_deref().or(self.description.as_deref()).map(str::trim).filter(|s| !s.is_empty())
    }
}

/// A topic from GraphQL `topic(name:)`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TopicAnswer {
    pub topic: Option<TopicInfo>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TopicInfo {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub stargazer_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub viewer_has_starred: bool,
    #[serde(deserialize_with = "or_default")]
    pub related_topics: Vec<Option<RelatedTopic>>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RelatedTopic {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub stargazer_count: u64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::models::SearchPage;

    #[test]
    fn missing_and_null_fields_default_cleanly() {
        let repos: GraphAnswer<RepoHit> = serde_json::from_value(json!({
            "search": {
                "repositoryCount": 2,
                "pageInfo": {"hasNextPage": true, "endCursor": "c1"},
                "nodes": [
                    null,
                    {
                        "nameWithOwner": "acme/rocket",
                        "description": null,
                        "stargazerCount": 42,
                        "viewerHasStarred": true,
                        "primaryLanguage": {"name": "Rust", "color": "#dea584"},
                        "repositoryTopics": {"nodes": [{"topic": {"name": "rust"}}, null]}
                    }
                ]
            }
        }))
        .unwrap();
        assert_eq!(repos.search.total_count(), 2);
        let hit = repos.search.nodes[1].as_ref().unwrap();
        assert_eq!(hit.card.name_with_owner, "acme/rocket");
        assert!(hit.viewer_has_starred);
        assert_eq!(hit.topics(), ["rust"]);

        let commits: SearchPage<CommitHit> = serde_json::from_value(json!({
            "total_count": 1,
            "incomplete_results": true,
            "items": [{"sha": "abc12345", "commit": {"message": "Fix\n\nBody"}, "repository": {"full_name": "a/b"}}]
        }))
        .unwrap();
        assert!(commits.incomplete_results);
        assert_eq!(commits.items[0].subject(), "Fix");

        let counts: CountsAnswer = serde_json::from_value(json!({
            "repositories": {"repositoryCount": 5},
            "users": {"userCount": null},
            "discussions": {},
            "issues": {"issueCount": 3},
            "pulls": {"issueCount": 4}
        }))
        .unwrap();
        assert_eq!(
            (
                counts.repositories.repository_count,
                counts.users.user_count,
                counts.issues.issue_count,
                counts.pulls.issue_count
            ),
            (5, 0, 3, 4)
        );
    }
}
