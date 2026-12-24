//! What happened to a repository's branches, and where it was deployed.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Want, wants::encode};

/// Which entries of the activity page show. Empty text means all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivityFilter {
    /// Without `refs/heads/`.
    pub branch: String,
    pub actor: String,
    /// One of `KINDS`.
    pub kind: String,
    /// One of `PERIODS`.
    pub period: String,
}

/// What GitHub calls the kinds, and what the page calls them.
pub const KINDS: [(&str, &str); 6] = [
    ("push", "Direct pushes"),
    ("pr_merge", "Pull request merges"),
    ("merge_queue_merge", "Merge queue merges"),
    ("force_push", "Force pushes"),
    ("branch_creation", "Branch creations"),
    ("branch_deletion", "Branch deletions"),
];

pub const PERIODS: [(&str, &str); 5] = [
    ("day", "Past day"),
    ("week", "Past week"),
    ("month", "Past month"),
    ("quarter", "Past quarter"),
    ("year", "Past year"),
];

/// How many entries the first answer has.
pub const FIRST: usize = 100;

impl ActivityFilter {
    /// As github.com and its API write it, without the `?`.
    pub fn query(&self) -> String {
        let parts = [
            ("ref", &self.branch),
            ("actor", &self.actor),
            ("activity_type", &self.kind),
            ("time_period", &self.period),
        ];
        let parts = parts.iter().filter(|(_, value)| !value.is_empty());
        parts.map(|(name, value)| format!("{name}={}", encode(value))).collect::<Vec<_>>().join("&")
    }
}

/// The newest 100 entries, or with `whole` everything GitHub tells, up to 3,000. The pages can't be asked for one
/// by one: only the answer before says where the next one starts.
pub fn activity(repo: &str, filter: &ActivityFilter, whole: bool) -> Want {
    let query = filter.query();
    let and = if query.is_empty() { "" } else { "&" };
    let url = format!("/repos/{repo}/activity?per_page={FIRST}{and}{query}");
    // The direction is what GitHub does anyway. It keeps the two answers apart.
    if whole { Want::Rest(format!("{url}&direction=desc")) } else { Want::One(url) }
}

const DEPLOYMENT: &str = "\
fragment D on Deployment {
  databaseId createdAt environment state description commitOid
  ref { name } commit { messageHeadline } creator { login avatarUrl }
  latestStatus { state environmentUrl logUrl description createdAt }
}";

const DEPLOYMENTS: &str = "\
query Deployments($owner: String!, $name: String!, $environments: [String!], $after: String) {
  repository(owner: $owner, name: $name) {
    environments(first: 50) { totalCount nodes { name latestCompletedDeployment { ...D } } }
    deployments(first: 30, after: $after, environments: $environments, orderBy: { field: CREATED_AT, direction: DESC }) {
      totalCount pageInfo { hasNextPage endCursor } nodes { ...D }
    }
  }
}
";

/// The environments with what is there now, and the history, of one environment if it's named. `after` is the
/// `end_cursor` of the page before.
pub fn deployments(repo: &str, environment: Option<&str>, after: Option<&str>) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let variables = json!({
        "owner": owner, "name": name, "environments": environment.map(|e| [e]), "after": after,
    });
    Want::Graph {
        name: "Deployments".into(),
        query: format!("{DEPLOYMENTS}{DEPLOYMENT}"),
        variables: variables.to_string(),
    }
}

const PULL_DEPLOYMENTS: &str = "\
query PullDeployments($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      commits(last: 30) { nodes { commit { deployments(last: 5) { nodes { ...D } } } } }
    }
  }
}
";

/// Where the commits of a pull request were deployed.
pub fn pull_deployments(repo: &str, number: u64) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    Want::Graph {
        name: "PullDeployments".into(),
        query: format!("{PULL_DEPLOYMENTS}{DEPLOYMENT}"),
        variables: json!({ "owner": owner, "name": name, "number": number }).to_string(),
    }
}
