//! API wants for searching repositories, people, commits, topics and discussions.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Want, wants::encode};

/// How many results each page asks GitHub for.
pub const PER_PAGE: u64 = 30;
/// GitHub's Search API stops at 1,000 results.
pub const MAX_RESULTS: u64 = 1_000;

/// Whether a 1-indexed REST search page stays within GitHub's 1,000-result cap.
pub fn has_rest_page(page: u64) -> bool {
    page > 0 && page.saturating_mul(PER_PAGE) <= MAX_RESULTS
}

/// Time window for "New and popular" (Trending).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Since {
    #[default]
    Daily,
    Weekly,
    Monthly,
}

impl Since {
    pub const ALL: [Self; 3] = [Self::Daily, Self::Weekly, Self::Monthly];

    /// As github.com's `since=` parameter writes it.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.to_ascii_lowercase().as_str() {
            "daily" => Some(Self::Daily),
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            _ => None,
        }
    }

    /// A repository created today rarely has stars yet, so each window looks further back.
    pub fn days(self) -> i64 {
        match self {
            Self::Daily => 7,
            Self::Weekly => 30,
            Self::Monthly => 90,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Daily => "Last 7 days",
            Self::Weekly => "Last 30 days",
            Self::Monthly => "Last 90 days",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Self::Daily => "Repositories created in the last 7 days, by stars. GitHub's own trending list has no API.",
            Self::Weekly => {
                "Repositories created in the last 30 days, by stars. GitHub's own trending list has no API."
            }
            Self::Monthly => {
                "Repositories created in the last 90 days, by stars. GitHub's own trending list has no API."
            }
        }
    }
}

/// What a general GitHub search looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Repositories,
    People,
    Commits,
    Topics,
    Discussions,
}

impl Kind {
    /// As github.com's `type=` parameter writes it.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Repositories => "repositories",
            Self::People => "users",
            Self::Commits => "commits",
            Self::Topics => "topics",
            Self::Discussions => "discussions",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "repositories" => Some(Self::Repositories),
            "users" => Some(Self::People),
            "commits" => Some(Self::Commits),
            "topics" => Some(Self::Topics),
            "discussions" => Some(Self::Discussions),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Repositories => "Repositories",
            Self::People => "Users",
            Self::Commits => "Commits",
            Self::Topics => "Topics",
            Self::Discussions => "Discussions",
        }
    }
}

const REPOSITORIES: &str = "\
query FindRepositories($query: String!, $after: String) {
  search(type: REPOSITORY, query: $query, first: 30, after: $after) {
    repositoryCount
    pageInfo { hasNextPage endCursor }
    nodes {
      ... on Repository {
        nameWithOwner description isPrivate isArchived isFork isTemplate parent { nameWithOwner }
        stargazerCount forkCount viewerHasStarred primaryLanguage { name color }
        pushedAt updatedAt licenseInfo { name spdxId }
        repositoryTopics(first: 8) { nodes { topic { name } } }
      }
    }
  }
}";

const PEOPLE: &str = "\
query FindPeople($query: String!, $after: String) {
  search(type: USER, query: $query, first: 30, after: $after) {
    userCount
    pageInfo { hasNextPage endCursor }
    nodes {
      __typename
      ... on User {
        login name avatarUrl bio location isViewer viewerIsFollowing
      }
      ... on Organization {
        login name avatarUrl description location
      }
    }
  }
}";

const DISCUSSIONS: &str = "\
query FindDiscussions($query: String!, $after: String) {
  search(type: DISCUSSION, query: $query, first: 30, after: $after) {
    discussionCount
    pageInfo { hasNextPage endCursor }
    nodes {
      ... on Discussion {
        number title createdAt updatedAt isAnswered
        author { login avatarUrl }
        repository { nameWithOwner }
        category { name emojiHTML }
        comments { totalCount }
      }
    }
  }
}";

const COUNTS: &str = "\
query FindCounts($query: String!, $issues: String!, $pulls: String!) {
  repositories: search(type: REPOSITORY, query: $query, first: 1) { repositoryCount }
  users: search(type: USER, query: $query, first: 1) { userCount }
  discussions: search(type: DISCUSSION, query: $query, first: 1) { discussionCount }
  issues: search(type: ISSUE_ADVANCED, query: $issues, first: 1) { issueCount }
  pulls: search(type: ISSUE_ADVANCED, query: $pulls, first: 1) { issueCount }
}";

const TOPIC_INFO: &str = "\
query TopicInfo($name: String!) {
  topic(name: $name) {
    name
    relatedTopics(first: 10) { name stargazerCount }
    stargazerCount
    viewerHasStarred
  }
}";

/// Repositories matching `query` (including any `sort:...` word), 30 at a time.
pub fn repositories(query: &str, after: Option<&str>) -> Want {
    graph("FindRepositories", REPOSITORIES, json!({ "query": query, "after": after }))
}

/// People and organizations matching `query` (including any `sort:...` word), 30 at a time.
pub fn people(query: &str, after: Option<&str>) -> Want {
    graph("FindPeople", PEOPLE, json!({ "query": query, "after": after }))
}

/// Discussions matching `query`, 30 at a time.
pub fn discussions(query: &str, after: Option<&str>) -> Want {
    graph("FindDiscussions", DISCUSSIONS, json!({ "query": query, "after": after }))
}

/// Commits matching `query`, 30 at a time. Any `sort:author-date-desc` etc. word becomes REST parameters.
pub fn commits(query: &str, page: u64) -> Want {
    let (clean, sort, order) = split_commit_sort(query);
    let q = encode(&clean);
    let order = match (sort, order) {
        (Some(sort), Some(order)) => format!("&sort={sort}&order={order}"),
        _ => String::new(),
    };
    Want::One(format!("/search/commits?q={q}{order}&per_page={PER_PAGE}&page={page}"))
}

/// Topics matching `query`, 30 at a time.
pub fn topics(query: &str, page: u64) -> Want {
    let clean = strip_sort(query);
    Want::One(format!("/search/topics?q={}&per_page={PER_PAGE}&page={page}", encode(&clean)))
}

/// Featured topics for the Explore page.
pub fn featured_topics() -> Want {
    topics("is:featured", 1)
}

/// GraphQL details and related topics for one topic name.
pub fn topic(name: &str) -> Want {
    graph("TopicInfo", TOPIC_INFO, json!({ "name": name.to_ascii_lowercase() }))
}

/// Repository search query for "New and popular", using day granularity so answers stay cached all day.
pub fn trending_query(created_after: &str, language: Option<&str>) -> String {
    match language.map(str::trim).filter(|s| !s.is_empty()) {
        Some(lang) => {
            let term = if lang.contains(char::is_whitespace) {
                format!("language:\"{lang}\"")
            } else {
                format!("language:{lang}")
            };
            format!("created:>{created_after} {term} sort:stars-desc")
        }
        None => format!("created:>{created_after} sort:stars-desc"),
    }
}

/// Counts for repositories, people, discussions, issues and pull requests in one GraphQL request.
pub fn counts(query: &str) -> Want {
    let clean = strip_sort(query);
    let base: Vec<&str> = clean
        .split_whitespace()
        .filter(|w| !w.eq_ignore_ascii_case("is:issue") && !w.eq_ignore_ascii_case("is:pr"))
        .collect();
    let base = base.join(" ");
    let issues = if base.is_empty() { "is:issue".into() } else { format!("is:issue {base}") };
    let pulls = if base.is_empty() { "is:pr".into() } else { format!("is:pr {base}") };
    graph("FindCounts", COUNTS, json!({ "query": clean, "issues": issues, "pulls": pulls }))
}

fn graph(name: &str, query: &str, variables: serde_json::Value) -> Want {
    Want::Graph { name: name.into(), query: query.into(), variables: variables.to_string() }
}

/// Removes `sort:...` tokens so counts and topic searches stay independent of sort order.
pub fn strip_sort(query: &str) -> String {
    query
        .split_whitespace()
        .filter(|word| !word.to_ascii_lowercase().starts_with("sort:"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_commit_sort(query: &str) -> (String, Option<&'static str>, Option<&'static str>) {
    let mut kept = Vec::new();
    let mut sort = None;
    let mut order = None;
    for word in query.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("sort:") {
            match value {
                "author-date" | "author-date-desc" => (sort, order) = (Some("author-date"), Some("desc")),
                "author-date-asc" => (sort, order) = (Some("author-date"), Some("asc")),
                "committer-date" | "committer-date-desc" => (sort, order) = (Some("committer-date"), Some("desc")),
                "committer-date-asc" => (sort, order) = (Some("committer-date"), Some("asc")),
                _ => {}
            }
        } else {
            kept.push(word);
        }
    }
    (kept.join(" "), sort, order)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_page_limit_stops_before_exceeding_thousand() {
        assert!(!has_rest_page(0));
        assert!(has_rest_page(1));
        assert!(has_rest_page(33));
        assert!(!has_rest_page(34));
        assert!(!has_rest_page(u64::MAX));
    }

    #[test]
    fn commit_sort_moves_into_rest_parameters() {
        assert_eq!(
            commits("rocket sort:author-date-asc", 2).key(),
            "/search/commits?q=rocket&sort=author-date&order=asc&per_page=30&page=2"
        );
        assert_eq!(
            commits("rocket sort:committer-date-desc", 1).key(),
            "/search/commits?q=rocket&sort=committer-date&order=desc&per_page=30&page=1"
        );
        assert_eq!(commits("rocket", 1).key(), "/search/commits?q=rocket&per_page=30&page=1");
    }

    #[test]
    fn counts_strips_sort_and_adds_issue_and_pr_qualifiers() {
        let Want::Graph { name, query, variables } = counts("rocket sort:stars-desc") else { panic!() };
        assert_eq!(name, "FindCounts");
        assert!(query.contains("ISSUE_ADVANCED"));
        let vars: serde_json::Value = serde_json::from_str(&variables).unwrap();
        assert_eq!(vars["query"], "rocket");
        assert_eq!(vars["issues"], "is:issue rocket");
        assert_eq!(vars["pulls"], "is:pr rocket");
    }
}
