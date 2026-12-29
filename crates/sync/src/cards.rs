//! API wants for hover cards: one GraphQL query per subject.

use serde_json::{Value, json};

use crate::Want;

/// What a hover card is about.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    /// A person or an organization.
    Person { login: String },
    /// A repository (`owner/name`).
    Repo { repo: String },
    /// An issue or pull request in a repository.
    Thread { repo: String, number: u64 },
    /// A commit in a repository, by SHA or revision expression.
    Commit { repo: String, rev: String },
    /// A team in an organization.
    Team { org: String, slug: String },
    /// A label in a repository.
    Label { repo: String, name: String },
    /// A milestone in a repository.
    Milestone { repo: String, number: u64 },
}

const PERSON: &str = "\
query CardPerson($login: String!) {
  repositoryOwner(login: $login) {
    __typename
    login
    avatarUrl
    ... on User {
      name bio company location isViewer viewerIsFollowing viewerCanFollow
      followers { totalCount }
      status { emoji emojiHTML message indicatesLimitedAvailability expiresAt }
      hovercard { contexts { message } }
    }
    ... on Organization {
      name description location viewerIsFollowing
    }
  }
}";

const REPO: &str = "\
query CardRepo($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    nameWithOwner description primaryLanguage { name color }
    stargazerCount forkCount isPrivate isArchived isFork viewerHasStarred
  }
}";

const THREAD: &str = "\
query CardThread($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    nameWithOwner
    issueOrPullRequest(number: $number) {
      __typename
      ... on Issue {
        number title state stateReason author { login avatarUrl }
        createdAt bodyText labels(first: 10) { nodes { name color } }
        comments { totalCount }
      }
      ... on PullRequest {
        number title state isDraft author { login avatarUrl }
        createdAt bodyText labels(first: 10) { nodes { name color } }
        comments { totalCount } baseRefName headRefName
      }
    }
  }
}";

const COMMIT: &str = "\
query CardCommit($owner: String!, $name: String!, $rev: String!) {
  repository(owner: $owner, name: $name) {
    nameWithOwner
    object(expression: $rev) {
      __typename
      ... on Commit {
        oid messageHeadline messageBody committedDate
        additions deletions changedFilesIfAvailable
        author { name avatarUrl user { login avatarUrl } }
        statusCheckRollup { state }
        signature { isValid }
      }
    }
  }
}";

const TEAM: &str = "\
query CardTeam($org: String!, $slug: String!) {
  organization(login: $org) {
    login
    team(slug: $slug) {
      slug name description avatarUrl
      members { totalCount }
      repositories { totalCount }
      parentTeam { name slug }
    }
  }
}";

const LABEL: &str = "\
query CardLabel($owner: String!, $name: String!, $label: String!) {
  repository(owner: $owner, name: $name) {
    nameWithOwner
    label(name: $label) {
      name color description
      issues(states: [OPEN]) { totalCount }
      pullRequests(states: [OPEN]) { totalCount }
    }
  }
}";

const MILESTONE: &str = "\
query CardMilestone($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    nameWithOwner
    milestone(number: $number) {
      number title description dueOn state progressPercentage
      openIssues: issues(states: [OPEN]) { totalCount }
      closedIssues: issues(states: [CLOSED]) { totalCount }
    }
  }
}";

fn graph(name: &str, query: &str, variables: &Value) -> Want {
    Want::Graph { name: name.into(), query: query.into(), variables: variables.to_string() }
}

fn split_repo(repo: &str) -> (String, String) {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    (owner.to_lowercase(), name.to_lowercase())
}

/// The single GraphQL request for a hover card of `subject`.
pub fn card(subject: &Subject) -> Want {
    match subject {
        Subject::Person { login } => graph("CardPerson", PERSON, &json!({ "login": login.to_lowercase() })),
        Subject::Repo { repo } => {
            let (owner, name) = split_repo(repo);
            graph("CardRepo", REPO, &json!({ "owner": owner, "name": name }))
        }
        Subject::Thread { repo, number } => {
            let (owner, name) = split_repo(repo);
            graph("CardThread", THREAD, &json!({ "owner": owner, "name": name, "number": number }))
        }
        Subject::Commit { repo, rev } => {
            let (owner, name) = split_repo(repo);
            graph("CardCommit", COMMIT, &json!({ "owner": owner, "name": name, "rev": rev }))
        }
        Subject::Team { org, slug } => {
            graph("CardTeam", TEAM, &json!({ "org": org.to_lowercase(), "slug": slug.to_lowercase() }))
        }
        Subject::Label { repo, name } => {
            let (owner, repo_name) = split_repo(repo);
            graph("CardLabel", LABEL, &json!({ "owner": owner, "name": repo_name, "label": name.to_lowercase() }))
        }
        Subject::Milestone { repo, number } => {
            let (owner, name) = split_repo(repo);
            graph("CardMilestone", MILESTONE, &json!({ "owner": owner, "name": name, "number": number }))
        }
    }
}

#[cfg(test)]
mod tests {
    use github::{
        Client,
        auth::Tokens,
        cards::{Card, CardAnswer, ThreadState},
        http::Direct,
        session::Session,
        vault::{MemoryVault, Vault},
    };
    use std::sync::Arc;

    use super::*;

    fn client(url: &str) -> Client {
        let vault = Arc::new(MemoryVault::default());
        vault
            .save(1, &Tokens { access: "demo-1".into(), refresh: None, expires_at: None, scopes: String::new() })
            .unwrap();
        let auth = github::auth::AuthClient::new(url);
        let session = Arc::new(Session::new(1, auth, vault, std::env::temp_dir()));
        Client::over(Arc::new(Direct::new(session, url)))
    }

    fn fetch(client: &Client, subject: &Subject) -> Option<Card> {
        let Want::Graph { query, variables, .. } = card(subject) else { panic!("expected Want::Graph") };
        let vars: Value = serde_json::from_str(&variables).unwrap();
        let (data, _) = client.graphql_partial(&query, vars).unwrap();
        serde_json::from_value::<CardAnswer>(data).unwrap().card()
    }

    #[test]
    fn different_case_maps_to_one_key() {
        assert_eq!(
            card(&Subject::Person { login: "Ada".into() }).key(),
            card(&Subject::Person { login: "ada".into() }).key()
        );
        assert_eq!(
            card(&Subject::Repo { repo: "Acme/Rocket".into() }).key(),
            card(&Subject::Repo { repo: "acme/rocket".into() }).key()
        );
        assert_eq!(
            card(&Subject::Thread { repo: "ACME/ROCKET".into(), number: 42 }).key(),
            card(&Subject::Thread { repo: "acme/rocket".into(), number: 42 }).key()
        );
        assert_eq!(
            card(&Subject::Commit { repo: "Acme/Rocket".into(), rev: "HEAD".into() }).key(),
            card(&Subject::Commit { repo: "acme/rocket".into(), rev: "HEAD".into() }).key()
        );
        assert_eq!(
            card(&Subject::Team { org: "Acme".into(), slug: "Flight-Software".into() }).key(),
            card(&Subject::Team { org: "acme".into(), slug: "flight-software".into() }).key()
        );
        assert_eq!(
            card(&Subject::Label { repo: "Acme/Rocket".into(), name: "Good First Issue".into() }).key(),
            card(&Subject::Label { repo: "acme/rocket".into(), name: "good first issue".into() }).key()
        );
        assert_eq!(
            card(&Subject::Milestone { repo: "Acme/Rocket".into(), number: 5 }).key(),
            card(&Subject::Milestone { repo: "acme/rocket".into(), number: 5 }).key()
        );
    }

    #[test]
    fn demo_answers_all_seven_subjects_and_updates_after_star_and_follow() {
        let gh = testkit::demo::start_on(0);
        let api = client(&gh.url());

        let Some(Card::Person(ada)) = fetch(&api, &Subject::Person { login: "Ada".into() }) else {
            panic!("expected person")
        };
        assert_eq!(ada.login, "ada");
        assert!(!ada.organization);
        assert!(!ada.viewer_is_following);
        assert!(ada.viewer_can_follow);
        assert!(ada.busy);
        assert!(!ada.why.is_empty());

        let Some(Card::Person(acme)) = fetch(&api, &Subject::Person { login: "ACME".into() }) else {
            panic!("expected org")
        };
        assert!(acme.organization);
        assert_eq!(acme.login, "acme");

        let Some(Card::Repo(repo)) = fetch(&api, &Subject::Repo { repo: "Acme/Rocket".into() }) else {
            panic!("expected repo")
        };
        assert_eq!(repo.name_with_owner, "acme/rocket");
        assert_eq!(repo.language, "Rust");
        assert!(repo.viewer_has_starred);

        let Some(Card::Thread(pr)) = fetch(&api, &Subject::Thread { repo: "acme/rocket".into(), number: 40 }) else {
            panic!("expected pull request")
        };
        assert!(pr.is_pull);
        assert_eq!(pr.state, ThreadState::Merged);
        assert_eq!(pr.base, "main");

        let Some(Card::Commit(commit)) =
            fetch(&api, &Subject::Commit { repo: "acme/rocket".into(), rev: "a1b2c3d".into() })
        else {
            panic!("expected commit")
        };
        assert!(commit.oid.starts_with("a1b2c3d"));
        assert!(commit.verified);

        let Some(Card::Team(team)) = fetch(&api, &Subject::Team { org: "acme".into(), slug: "propulsion".into() })
        else {
            panic!("expected team")
        };
        assert_eq!(team.name, "Propulsion");

        let Some(Card::Label(label)) = fetch(&api, &Subject::Label { repo: "acme/rocket".into(), name: "Bug".into() })
        else {
            panic!("expected label")
        };
        assert_eq!(label.name, "bug");

        let Some(Card::Milestone(milestone)) =
            fetch(&api, &Subject::Milestone { repo: "acme/rocket".into(), number: 5 })
        else {
            panic!("expected milestone")
        };
        assert_eq!(milestone.title, "v2.5");
        assert!(milestone.open);

        // Unknown subjects return None.
        assert_eq!(fetch(&api, &Subject::Person { login: "nobody-here".into() }), None);
        assert_eq!(fetch(&api, &Subject::Repo { repo: "acme/missing".into() }), None);
        assert_eq!(fetch(&api, &Subject::Thread { repo: "acme/rocket".into(), number: 9999 }), None);
        assert_eq!(fetch(&api, &Subject::Commit { repo: "acme/rocket".into(), rev: "deadbeef000".into() }), None);
        assert_eq!(fetch(&api, &Subject::Team { org: "acme".into(), slug: "missing".into() }), None);
        assert_eq!(fetch(&api, &Subject::Label { repo: "acme/rocket".into(), name: "missing".into() }), None);
        assert_eq!(fetch(&api, &Subject::Milestone { repo: "acme/rocket".into(), number: 9999 }), None);

        // Follow and Star show up in subsequent hover cards.
        api.write(github::Method::PUT, "/user/following/ada", None).unwrap();
        let Some(Card::Person(ada_after)) = fetch(&api, &Subject::Person { login: "ada".into() }) else {
            panic!("expected person")
        };
        assert!(ada_after.viewer_is_following);
        assert_eq!(ada_after.followers, ada.followers + 1);

        api.write(github::Method::DELETE, "/user/starred/acme/rocket", None).unwrap();
        let Some(Card::Repo(unstarred)) = fetch(&api, &Subject::Repo { repo: "acme/rocket".into() }) else {
            panic!("expected repo")
        };
        assert!(!unstarred.viewer_has_starred);
        assert_eq!(unstarred.stars + 1, repo.stars);

        api.write(github::Method::PUT, "/user/starred/acme/rocket", None).unwrap();
        let Some(Card::Repo(restarred)) = fetch(&api, &Subject::Repo { repo: "acme/rocket".into() }) else {
            panic!("expected repo")
        };
        assert!(restarred.viewer_has_starred);
        assert_eq!(restarred.stars, repo.stars);
    }
}
