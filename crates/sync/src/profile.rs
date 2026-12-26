//! API wants for profiles, repository headers and the home page.

use serde_json::{Value, json};

use crate::Want;

const PROFILE: &str = include_str!("profile.graphql");

const CARD: &str = "\
fragment Card on Repository {
  nameWithOwner description isPrivate isArchived isFork isTemplate parent { nameWithOwner }
  stargazerCount forkCount primaryLanguage { name color } pushedAt licenseInfo { name spdxId }
  repositoryTopics(first: 10) { nodes { topic { name } } }
}";

const REPO_HEAD: &str = "\
query RepoHead($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    nameWithOwner isPrivate isArchived isFork parent { nameWithOwner }
    isTemplate isEmpty defaultBranchRef { name }
    viewerHasStarred viewerSubscription stargazerCount forkCount watchers { totalCount }
    issues(states: [OPEN]) { totalCount }
    pullRequests(states: [OPEN]) { totalCount }
    discussions(states: [OPEN]) { totalCount }
    hasIssuesEnabled hasDiscussionsEnabled hasWikiEnabled hasProjectsEnabled
    branches: refs(refPrefix: \"refs/heads/\") { totalCount }
    tags: refs(refPrefix: \"refs/tags/\") { totalCount }
    releases { totalCount }
    owner { login avatarUrl }
  }
}";

const CALENDAR: &str = "\
query Calendar($login: String!, $from: DateTime, $to: DateTime) {
  user(login: $login) {
    contributionsCollection(from: $from, to: $to) {
      restrictedContributionsCount
      contributionCalendar {
        totalContributions
        weeks { contributionDays { date contributionCount contributionLevel weekday } }
      }
    }
  }
}";

const ACTIVITY: &str = "\
query Activity($login: String!, $from: DateTime!, $to: DateTime!) {
  user(login: $login) {
    contributionsCollection(from: $from, to: $to) {
      restrictedContributionsCount
      commitContributionsByRepository(maxRepositories: 25) { ...In contributions(first: 1) { totalCount } }
      issueContributionsByRepository(maxRepositories: 25) { ...Issues contributions(first: 1) { totalCount } }
      pullRequestContributionsByRepository(maxRepositories: 25) { ...Pulls contributions(first: 1) { totalCount } }
      pullRequestReviewContributionsByRepository(maxRepositories: 25) {
        ...Reviews contributions(first: 1) { totalCount }
      }
      repositoryContributions(first: 25) { totalCount nodes { occurredAt repository { ...Card } } }
    }
  }
}
fragment In on CommitContributionsByRepository { repository { nameWithOwner isPrivate } }
fragment Issues on IssueContributionsByRepository { repository { nameWithOwner isPrivate } }
fragment Pulls on PullRequestContributionsByRepository { repository { nameWithOwner isPrivate } }
fragment Reviews on PullRequestReviewContributionsByRepository { repository { nameWithOwner isPrivate } }
";

fn graph(name: &str, query: String, variables: &Value) -> Want {
    Want::Graph { name: name.into(), query, variables: variables.to_string() }
}

/// A person or an organization, with what they pinned.
pub fn profile(login: &str) -> Want {
    graph("Profile", format!("{PROFILE}{CARD}"), &json!({ "login": login }))
}

/// The squares of one year, or of the last twelve months.
pub fn calendar(login: &str, year: Option<i32>) -> Want {
    let variables = match year {
        Some(y) => {
            json!({ "login": login, "from": format!("{y}-01-01T00:00:00Z"), "to": format!("{y}-12-31T23:59:59Z") })
        }
        None => json!({ "login": login }),
    };
    graph("Calendar", CALENDAR.into(), &variables)
}

/// What someone did in one month, counted from 1.
pub fn activity(login: &str, year: i32, month: u32) -> Want {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let from = format!("{year}-{month:02}-01T00:00:00Z");
    let to = format!("{year}-{month:02}-{days}T23:59:59Z");
    graph("Activity", format!("{ACTIVITY}{CARD}"), &json!({ "login": login, "from": from, "to": to }))
}

/// A list on a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Repositories,
    Stars,
    Followers,
    Following,
    /// Of an organization, as far as they are public.
    Members,
}

impl List {
    pub fn is_people(self) -> bool {
        matches!(self, Self::Followers | Self::Following | Self::Members)
    }
}

/// Fifty rows of a list, after the row that `after` stands for.
pub fn list(login: &str, list: List, after: Option<&str>) -> Want {
    let (name, owner, field) = match list {
        List::Repositories => (
            "OwnedRepos",
            "repositoryOwner",
            "repositories(first: 50, after: $after, ownerAffiliations: [OWNER], \
             orderBy: { field: PUSHED_AT, direction: DESC })",
        ),
        List::Stars => (
            "StarredRepos",
            "user",
            "starredRepositories(first: 50, after: $after, orderBy: { field: STARRED_AT, direction: DESC })",
        ),
        List::Followers => ("Followers", "user", "followers(first: 50, after: $after)"),
        List::Following => ("Following", "user", "following(first: 50, after: $after)"),
        List::Members => ("Members", "organization", "membersWithRole(first: 50, after: $after)"),
    };
    let (rows, card) =
        if list.is_people() { ("login name avatarUrl bio company location", "") } else { ("...Card", CARD) };
    let query = format!(
        "query {name}($login: String!, $after: String) {{ {owner}(login: $login) {{ {field} {{ \
         totalCount pageInfo {{ hasNextPage endCursor }} nodes {{ {rows} }} }} }} }}\n{card}"
    );
    graph(name, query, &json!({ "login": login, "after": after }))
}

/// Stars, counts and what the user follows, for the bar above every page of a repository.
pub fn repo_head(repo: &str) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    graph("RepoHead", REPO_HEAD.into(), &json!({ "owner": owner, "name": name }))
}

/// Repositories the user works in, the latest first.
pub fn my_repos() -> Want {
    Want::One("/user/repos?sort=pushed&per_page=100".into())
}

/// The page an organization shows about itself.
pub fn org_readme(login: &str) -> Want {
    crate::code::blob_html(&format!("{login}/.github"), "", "profile/README.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_month_ends_on_its_last_day() {
        let to = |y, m| match activity("mona", y, m) {
            Want::Graph { variables, .. } => {
                serde_json::from_str::<Value>(&variables).unwrap()["to"].as_str().unwrap().to_string()
            }
            _ => unreachable!(),
        };
        assert_eq!(to(2026, 2), "2026-02-28T23:59:59Z");
        assert_eq!(to(2024, 2), "2024-02-29T23:59:59Z");
        assert_eq!(to(2026, 11), "2026-11-30T23:59:59Z");
    }

    #[test]
    fn pages_of_a_list_are_saved_apart() {
        let first = list("mona", List::Stars, None).key();
        assert_ne!(first, list("mona", List::Stars, Some("abc")).key());
        assert_ne!(first, list("mona", List::Repositories, None).key());
        assert_ne!(calendar("mona", None).key(), calendar("mona", Some(2025)).key());
    }
}
