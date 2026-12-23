//! A repository's lists of pull requests and issues.

use serde_json::json;

use crate::Want;

const PULLS: &str = include_str!("repo_pulls.graphql");
const ISSUES: &str = include_str!("repo_issues.graphql");
const CHECKS: &str = include_str!("pull_checks.graphql");

/// What to look for, in GitHub's search syntax with `repo:` and `is:pr` or `is:issue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub text: String,
    /// The same for what is open and what is closed, for the two counts above the list.
    pub open: String,
    pub closed: String,
}

/// 25 rows. `after` is the last page's end cursor, `None` for the first page.
/// The answer is a `github::lists::ListAnswer`.
pub fn page(repo: &str, pulls: bool, search: &Search, after: Option<&str>) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let Search { text, open, closed } = search;
    let first = after.is_none();
    let variables = json!({
        "owner": owner, "name": name, "text": text, "open": open, "closed": closed, "after": after, "first": first,
    });
    let (label, query) = if pulls { ("RepoPulls", PULLS) } else { ("RepoIssues", ISSUES) };
    Want::Graph { name: label.into(), query: query.into(), variables: variables.to_string() }
}

/// Checks, tasks and stacks of the pull requests on the same page, as `github::lists::ChecksAnswer`.
/// GitHub needs twice as long for them.
pub fn checks(search: &Search, after: Option<&str>) -> Want {
    let variables = json!({ "text": search.text, "after": after }).to_string();
    Want::Graph { name: "PullChecks".into(), query: CHECKS.into(), variables }
}
