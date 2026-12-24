//! Events a repository webhook can subscribe to: `(api_name, label, description)`.
//!
//! Checked against GitHub's "Webhook events and payloads" on 24 December 2026. Events that only apps or organizations get
//! (`merge_group`, `workflow_dispatch`, `team`) aren't here, nor those of the classic projects that GitHub took away.

pub(super) const EVENTS: &[(&str, &str, &str)] = &[
    ("create", "Branch or tag creation", "A Git branch or tag is created."),
    ("delete", "Branch or tag deletion", "A Git branch or tag is deleted."),
    (
        "branch_protection_configuration",
        "Branch protection configurations",
        "Branch protection is turned on or off for a repository.",
    ),
    ("branch_protection_rule", "Branch protection rules", "A branch protection rule is created, edited, or deleted."),
    ("check_run", "Check runs", "A check run is created, requested, asked for again, or completed."),
    ("check_suite", "Check suites", "A check suite is completed, requested, or asked for again."),
    ("code_scanning_alert", "Code scanning alerts", "A code scanning alert is created, fixed, reopened, or dismissed."),
    ("code_scanning_analysis", "Code scanning analyses", "GitHub finished reading an uploaded code scanning result."),
    ("member", "Collaborators", "A collaborator is added or removed, or their permissions change."),
    ("commit_comment", "Commit comments", "A commit comment is created."),
    ("custom_property_values", "Custom property values", "The repository's custom properties get other values."),
    ("dependabot_alert", "Dependabot alerts", "A Dependabot alert is created, dismissed, fixed, or reopened."),
    ("deploy_key", "Deploy keys", "A deploy key is created or deleted."),
    ("deployment_status", "Deployment statuses", "A deployment status is updated."),
    ("deployment", "Deployments", "A repository is deployed."),
    ("discussion_comment", "Discussion comments", "A comment on a discussion is created, edited, or deleted."),
    ("discussion", "Discussions", "A discussion is created, edited, deleted, pinned, locked, or answered."),
    ("fork", "Forks", "A user forks a repository."),
    ("issue_comment", "Issue comments", "An issue or pull request comment is created, edited, or deleted."),
    ("issue_dependencies", "Issue dependencies", "A blocking or blocked relationship between issues changes."),
    ("issue_relates_to", "Issue relations", "A \"relates to\" link between issues is added or removed."),
    ("issues", "Issues", "An issue is opened, edited, closed, reopened, assigned, or labeled."),
    ("label", "Labels", "A label is created, edited, or deleted."),
    ("meta", "Meta", "The webhook itself is deleted."),
    ("milestone", "Milestones", "A milestone is created, closed, opened, edited, or deleted."),
    ("package", "Packages", "A GitHub Package is published or updated."),
    ("page_build", "Page builds", "A build of the GitHub Pages site ends, well or not."),
    (
        "pull_request_review_comment",
        "Pull request review comments",
        "A comment on a pull request diff is created, edited, or deleted.",
    ),
    (
        "pull_request_review_thread",
        "Pull request review threads",
        "A pull request review thread is resolved or unresolved.",
    ),
    ("pull_request_review", "Pull request reviews", "A pull request review is submitted, edited, or dismissed."),
    ("pull_request", "Pull requests", "A pull request is opened, closed, reopened, edited, or gets new commits."),
    ("push", "Pushes", "Commits are pushed to a branch or tag."),
    ("registry_package", "Registry packages", "The older form of the packages event."),
    ("release", "Releases", "A release is published, created, edited, deleted, or prereleased."),
    ("repository", "Repositories", "A repository is created, deleted, archived, renamed, or edited."),
    (
        "repository_advisory",
        "Repository advisories",
        "A repository security advisory is reported, published, or updated.",
    ),
    ("repository_import", "Repository imports", "A repository import succeeds, fails, or is cancelled."),
    ("repository_ruleset", "Repository rulesets", "A repository ruleset is created, edited, or deleted."),
    (
        "repository_vulnerability_alert",
        "Repository vulnerability alerts",
        "The older form of Dependabot alerts. GitHub is closing it down.",
    ),
    (
        "secret_scanning_alert_location",
        "Secret scanning alert locations",
        "A new location is found for a secret scanning alert.",
    ),
    (
        "secret_scanning_alert",
        "Secret scanning alerts",
        "A secret scanning alert is created, resolved, reopened, or validated.",
    ),
    (
        "secret_scanning_custom_pattern",
        "Secret scanning custom patterns",
        "A trial run of custom secret scanning patterns finishes.",
    ),
    ("secret_scanning_scan", "Secret scanning scans", "A secret scanning scan finishes."),
    ("security_and_analysis", "Security and analysis", "Code security and analysis features are enabled or disabled."),
    ("star", "Stars", "A repository is starred or unstarred."),
    ("status", "Statuses", "The status of a Git commit changes."),
    ("sub_issues", "Sub-issues", "A sub-issue or a parent issue is added or removed."),
    ("team_add", "Team adds", "A repository is added to a team."),
    ("public", "Visibility changes", "A private repository is made public."),
    ("watch", "Watches", "Someone starts watching the repository."),
    ("gollum", "Wiki", "A wiki page is created or updated."),
    ("workflow_job", "Workflow jobs", "A GitHub Actions workflow job is queued, started, or completed."),
    ("workflow_run", "Workflow runs", "A GitHub Actions workflow run is requested, started, or completed."),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::EVENTS;

    #[test]
    fn events_are_unique_sorted_and_non_empty() {
        let mut names = HashSet::new();
        for &(name, label, description) in EVENTS {
            assert!(!name.is_empty(), "event name is empty");
            assert!(!label.is_empty(), "event label is empty for {name}");
            assert!(!description.is_empty(), "event description is empty for {name}");
            assert!(names.insert(name), "duplicate event name: {name}");
        }
        for pair in EVENTS.windows(2) {
            assert!(pair[0].1 < pair[1].1, "labels are not sorted: {:?} should come before {:?}", pair[1].1, pair[0].1,);
        }
    }
}
