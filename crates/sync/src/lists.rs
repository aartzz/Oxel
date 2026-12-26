//! A repository's lists of pull requests and issues.

use serde_json::json;

use crate::Want;

const PULLS: &str = include_str!("repo_pulls.graphql");
const ISSUES: &str = include_str!("repo_issues.graphql");
const CHECKS: &str = include_str!("pull_checks.graphql");
const DETAILS: &str = include_str!("pull_details.graphql");
const HYBRID_FROM: &str = "list: search(type: ISSUE_ADVANCED, query: $text, first: 25, after: $after) {";
const HYBRID_TO: &str = "list: search(type: ISSUE_HYBRID, query: $text, first: 25, after: $after) {\n    issueSearchType lexicalFallbackReason";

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

/// What counts as active: an issue whose status in a project is planned or started.
pub const ACTIVE: &str = "(category:planned OR category:started)";

impl Search {
    /// The search that a repository's list opens with, for issues that are `open` or `closed`.
    pub fn usual(repo: &str, pulls: bool, state: &str) -> Self {
        let kind = if pulls { "is:pr" } else { "is:issue" };
        let about = |rest: &str| format!("repo:{repo} {kind} {rest}");
        Self {
            text: about(&format!("state:{state} sort:created-desc")),
            open: about("state:open"),
            closed: about("state:closed"),
            active: if pulls { String::new() } else { about(ACTIVE) },
        }
    }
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

/// Like `page` for issues, using hybrid search for the list while counts stay `ISSUE_ADVANCED`.
pub fn similar(repo: &str, search: &Search, after: Option<&str>) -> Want {
    let Want::Graph { query, variables, .. } = page(repo, false, search, after) else { unreachable!() };
    let query = query.replacen(HYBRID_FROM, HYBRID_TO, 1);
    Want::Graph { name: "RepoIssuesSimilar".into(), query, variables }
}

/// Checks, tasks and stacks of the pull requests on the same page, as `github::lists::ChecksAnswer`.
/// GitHub needs twice as long for them.
pub fn checks(search: &Search, after: Option<&str>) -> Want {
    let variables = json!({ "text": search.text, "after": after }).to_string();
    Want::Graph { name: "PullChecks".into(), query: CHECKS.into(), variables }
}

/// Review, size and checks of up to 25 pull requests by GraphQL node id, as `github::lists::DetailsAnswer`.
pub fn details(ids: &[String]) -> Want {
    debug_assert!(ids.len() <= 25);
    let variables = json!({ "ids": ids }).to_string();
    Want::Graph { name: "PullDetails".into(), query: DETAILS.into(), variables }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wants::{search, search_similar};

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

    #[test]
    fn similar_replaces_only_the_list_search_once() {
        assert_eq!(ISSUES.matches(HYBRID_FROM).count(), 1);
        let s = Search {
            text: "repo:moonbase/api is:issue crash".into(),
            open: "repo:moonbase/api is:issue is:open".into(),
            closed: "repo:moonbase/api is:issue is:closed".into(),
            active: String::new(),
        };
        let Want::Graph { name, query, variables } = similar("moonbase/api", &s, None) else { panic!() };
        assert_eq!(name, "RepoIssuesSimilar");
        assert_eq!(query.matches("ISSUE_HYBRID").count(), 1);
        assert_eq!(query.matches("issueSearchType lexicalFallbackReason").count(), 1);
        assert_eq!(query.matches("ISSUE_ADVANCED").count(), 3);
        let Want::Graph { query: plain, variables: plain_vars, .. } = page("moonbase/api", false, &s, None) else {
            panic!()
        };
        assert_eq!(variables, plain_vars);
        assert!(!plain.contains("ISSUE_HYBRID"));
        assert!(plain.contains("updatedAt") && plain.contains("assignees(first: 10)") && plain.contains("dueOn"));
    }

    #[test]
    fn details_and_search_similar_queries() {
        let ids = vec!["PR_1".into(), "PR_2".into()];
        let Want::Graph { name, query, variables } = details(&ids) else { panic!() };
        assert_eq!(name, "PullDetails");
        assert!(query.contains("nodes(ids: $ids)") && query.contains("reviewDecision") && query.contains("additions"));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&variables).unwrap(), json!({ "ids": ids }));

        let path = search_similar("is:issue crash (x)", 3).key();
        assert_eq!(path, "/search/issues?q=is%3Aissue+crash+%28x%29&per_page=50&page=3&search_type=hybrid");
        assert!(!path.contains("sort") && !path.contains("order") && !path.contains("advanced_search"));
    }
}
