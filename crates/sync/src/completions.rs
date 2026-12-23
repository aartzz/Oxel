//! API wants for comment-field completions: threads (issues, pull requests, discussions) and teams.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::Want;

// Number lookups via `repository { issueOrPullRequest discussion }` are left out because
// `github::Client::graphql` fails the whole query on non-list partial errors such as a missing number.
const FIND_THREADS: &str = "\
query FindThreads($q: String!) {
  issues: search(query: $q, type: ISSUE, first: 8) {
    nodes {
      __typename
      ... on Issue { number title state }
      ... on PullRequest { number title state }
    }
  }
  discussions: search(query: $q, type: DISCUSSION, first: 5) {
    nodes {
      ... on Discussion { number title }
    }
  }
}";

/// Kind of thread returned by [`threads`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundKind {
    Issue,
    Pull,
    Discussion,
}

/// One issue, pull request, or discussion hit for `#` completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub number: u64,
    pub title: String,
    pub kind: FoundKind,
}

/// Searches issues, pull requests, and discussions in `repo` matching `words`.
pub fn threads(repo: &str, words: &str) -> Want {
    let words = words.trim();
    let q = if words.is_empty() { format!("repo:{repo}") } else { format!("repo:{repo} {words}") };
    let variables = json!({ "q": q }).to_string();
    Want::Graph { name: "FindThreads".into(), query: FIND_THREADS.into(), variables }
}

/// Reads issues, pull requests, and discussions from the answer to [`threads`], without doubles.
pub fn found(answer: &Value) -> Vec<Found> {
    let mut seen = HashSet::new();
    let mut out = vec![];
    for node in answer["issues"]["nodes"].as_array().into_iter().flatten() {
        let kind = match node["__typename"].as_str() {
            Some("Issue") => FoundKind::Issue,
            Some("PullRequest") => FoundKind::Pull,
            _ => continue,
        };
        let (Some(number), Some(title)) = (node["number"].as_u64(), node["title"].as_str()) else { continue };
        if seen.insert(number) {
            out.push(Found { number, title: title.into(), kind });
        }
    }
    for node in answer["discussions"]["nodes"].as_array().into_iter().flatten() {
        let (Some(number), Some(title)) = (node["number"].as_u64(), node["title"].as_str()) else { continue };
        if seen.insert(number) {
            out.push(Found { number, title: title.into(), kind: FoundKind::Discussion });
        }
    }
    out
}

/// An organization team that can be `@org/slug`-mentioned.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Team {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// Teams of an organization, for `@owner/team` completions.
pub fn teams(org: &str) -> Want {
    Want::rest(format!("/orgs/{org}/teams?per_page=100"))
}
