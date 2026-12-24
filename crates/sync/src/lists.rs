//! A repository's lists of pull requests and issues.

use serde_json::json;

use crate::Want;

const PULLS: &str = include_str!("repo_pulls.graphql");
const ISSUES: &str = include_str!("repo_issues.graphql");
const CHECKS: &str = include_str!("pull_checks.graphql");

/// What to look for, in GitHub's search syntax with `repo:` and `is:pr` or `is:issue`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Search {
    pub text: String,
    /// The same for what is open and what is closed, for the two counts above the list.
    pub open: String,
    pub closed: String,
    /// The same for "Active", which only issues have. Empty where it isn't asked for.
    pub active: String,
}

/// 25 rows. `after` is the last page's end cursor, `None` for the first page.
/// The answer is a `github::lists::ListAnswer`.
pub fn page(repo: &str, pulls: bool, search: &Search, after: Option<&str>) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let Search { text, open, closed, active } = search;
    let first = after.is_none();
    let mut variables = json!({
        "owner": owner, "name": name, "text": text, "open": open, "closed": closed, "after": after, "first": first,
    });
    if !pulls && !active.is_empty() {
        variables["active"] = json!(active);
    }
    let (label, query) = if pulls { ("RepoPulls", PULLS) } else { ("RepoIssues", ISSUES) };
    Want::Graph { name: label.into(), query: query.into(), variables: variables.to_string() }
}

/// Checks, tasks and stacks of the pull requests on the same page, as `github::lists::ChecksAnswer`.
/// GitHub needs twice as long for them.
pub fn checks(search: &Search, after: Option<&str>) -> Want {
    let variables = json!({ "text": search.text, "after": after }).to_string();
    Want::Graph { name: "PullChecks".into(), query: CHECKS.into(), variables }
}

#[cfg(test)]
mod tests {
    use crate::wants::search;

    #[test]
    fn brackets_and_the_best_match_reach_github() {
        let path = |text: &str, sort: &str| search(text, sort, 2).key();
        let plain = path("is:pr crash (x", "created-asc");
        assert!(plain.ends_with("q=is%3Apr+crash+%28x&sort=created&order=asc&per_page=50&page=2"), "{plain}");
        assert!(!path("is:pr repo:a/b repo:c/d", "created").contains("advanced"));
        for text in ["is:pr (a OR b)", "a AND b", "is:pr -(a b)"] {
            assert!(path(text, "updated").contains("&advanced_search=true"), "{text}");
        }
        let best = path("a", "relevance");
        assert!(!best.contains("sort") && !best.contains("order"), "{best}");
    }
}
