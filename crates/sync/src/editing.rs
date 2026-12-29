//! API wants for creating and editing issues and pull requests.

use crate::Want;

const TEMPLATES: &str = include_str!("templates.graphql");

pub fn labels(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/labels?per_page=100"))
}

pub fn milestones(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/milestones?state=open&per_page=100"))
}

pub fn assignees(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/assignees?per_page=100"))
}

/// People who can be asked to review a pull request.
pub fn collaborators(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/collaborators?per_page=100"))
}

/// Teams that can be asked to review a pull request.
pub fn teams(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/teams?per_page=100"))
}

/// Organization issue types. A 404 is saved as an empty list.
pub fn issue_types(org: &str) -> Want {
    Want::One(format!("/orgs/{org}/issue-types"))
}

/// Issue and pull request templates, plus viewer permissions for the repository.
pub fn templates(repo: &str) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let variables = serde_json::json!({ "owner": owner, "name": name }).to_string();
    Want::Graph { name: "RepoTemplates".into(), query: TEMPLATES.into(), variables }
}

/// The files in `.github/ISSUE_TEMPLATE`, which is where GitHub keeps YAML issue forms.
/// The GraphQL `issueTemplates` field only lists Markdown templates.
pub fn issue_template_files(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/contents/.github/ISSUE_TEMPLATE"))
}

/// The raw text of one file under `.github/ISSUE_TEMPLATE`.
pub fn issue_template_file(repo: &str, name: &str) -> Want {
    crate::code::blob_raw(repo, "", &format!(".github/ISSUE_TEMPLATE/{name}"))
}

pub fn sub_issues(repo: &str, number: u64) -> Want {
    Want::rest(format!("/repos/{repo}/issues/{number}/sub_issues?per_page=100"))
}

/// The parent issue of a sub-issue. A 404 is saved as `null`.
pub fn parent_issue(repo: &str, number: u64) -> Want {
    Want::One(format!("/repos/{repo}/issues/{number}/parent"))
}

pub fn branch_comparison(repo: &str, base: &str, head: &str) -> Want {
    Want::One(format!("/repos/{repo}/compare/{}...{}", crate::code::encode_path(base), crate::code::encode_path(head)))
}

pub fn branches(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/branches?per_page=100"))
}
