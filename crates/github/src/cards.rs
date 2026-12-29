//! Hover card answers for people, repositories, threads, commits, teams, labels and milestones.

use serde::Deserialize;

use crate::{
    graph::{Actor, Nodes},
    models::{Label, null_default},
    profile::Total,
};

/// A person or an organization as shown on a hover card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PersonCard {
    pub login: String,
    pub name: String,
    pub avatar_url: String,
    pub bio: String,
    pub company: String,
    pub location: String,
    pub followers: u64,
    pub organization: bool,
    pub viewer_is_following: bool,
    pub viewer_can_follow: bool,
    pub is_viewer: bool,
    pub busy: bool,
    pub status: String,
    pub status_emoji: String,
    pub status_expires_at: Option<String>,
    pub why: Vec<String>,
}

impl PersonCard {
    /// Whether the status is still active at `now_unix`.
    pub fn status_active(&self, now_unix: i64) -> bool {
        let expired =
            self.status_expires_at.as_deref().and_then(crate::profile::parse_iso_unix).is_some_and(|at| at <= now_unix);
        !expired && (self.busy || !self.status.trim().is_empty() || !self.status_emoji.trim().is_empty())
    }
}

/// A repository as shown on a hover card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepoCard {
    pub name_with_owner: String,
    pub description: String,
    pub language: String,
    pub language_color: String,
    pub stars: u64,
    pub forks: u64,
    pub is_private: bool,
    pub is_archived: bool,
    pub is_fork: bool,
    pub viewer_has_starred: bool,
}

/// State of an issue or pull request shown on a hover card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThreadState {
    #[default]
    Open,
    Draft,
    Merged,
    Closed,
    /// An issue closed as not planned or as a duplicate.
    NotPlanned,
}

/// An issue or pull request as shown on a hover card.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ThreadCard {
    pub is_pull: bool,
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub state: ThreadState,
    pub author: String,
    pub author_avatar_url: String,
    pub created_at: String,
    pub excerpt: String,
    pub labels: Vec<Label>,
    pub comments: u64,
    pub base: String,
    pub head: String,
}

/// A commit as shown on a hover card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommitCard {
    pub repo: String,
    pub oid: String,
    pub headline: String,
    pub body: String,
    pub author_name: String,
    pub author_login: String,
    pub avatar_url: String,
    pub committed_at: String,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub checks: Option<String>,
    pub verified: bool,
}

/// A team as shown on a hover card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TeamCard {
    pub org: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub avatar_url: String,
    pub members: u64,
    pub repositories: u64,
    pub parent: String,
}

/// A label as shown on a hover card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LabelCard {
    pub repo: String,
    pub name: String,
    pub color: String,
    pub description: String,
    pub open_issues: u64,
    pub open_pulls: u64,
}

/// A milestone as shown on a hover card.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MilestoneCard {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub description: String,
    pub due_on: Option<String>,
    pub open: bool,
    pub open_issues: u64,
    pub closed_issues: u64,
    pub progress: f64,
}

/// Any hover card returned by GitHub.
#[derive(Debug, Clone, PartialEq)]
pub enum Card {
    Person(PersonCard),
    Repo(RepoCard),
    Thread(ThreadCard),
    Commit(CommitCard),
    Team(TeamCard),
    Label(LabelCard),
    Milestone(MilestoneCard),
}

/// The `data` of any hover card GraphQL query.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CardAnswer {
    repository_owner: Option<RawOwner>,
    repository: Option<RawRepository>,
    organization: Option<RawOrganization>,
}

impl CardAnswer {
    /// Extracts the hover card, or `None` when GitHub says there is no such thing.
    pub fn card(self) -> Option<Card> {
        if let Some(owner) = self.repository_owner {
            return Some(Card::Person(owner.into_card()));
        }
        if let Some(org) = self.organization {
            let team = org.team?;
            return Some(Card::Team(team.into_card(org.login)));
        }
        let repo = self.repository?;
        if let Some(thread) = repo.issue_or_pull_request {
            return Some(Card::Thread(thread.into_card(repo.name_with_owner)));
        }
        if let Some(commit) = repo.object {
            return commit.into_card(repo.name_with_owner).map(Card::Commit);
        }
        if let Some(label) = repo.label {
            return Some(Card::Label(label.into_card(repo.name_with_owner)));
        }
        if let Some(milestone) = repo.milestone {
            return Some(Card::Milestone(milestone.into_card(repo.name_with_owner)));
        }
        let stars = repo.stargazer_count?;
        let language = repo.primary_language.unwrap_or_default();
        Some(Card::Repo(RepoCard {
            name_with_owner: repo.name_with_owner,
            description: repo.description,
            language: language.name,
            language_color: language.color,
            stars,
            forks: repo.fork_count,
            is_private: repo.is_private,
            is_archived: repo.is_archived,
            is_fork: repo.is_fork,
            viewer_has_starred: repo.viewer_has_starred,
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawOwner {
    #[serde(rename = "__typename", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    login: String,
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    avatar_url: String,
    #[serde(deserialize_with = "null_default")]
    bio: String,
    #[serde(deserialize_with = "null_default")]
    description: String,
    #[serde(deserialize_with = "null_default")]
    company: String,
    #[serde(deserialize_with = "null_default")]
    location: String,
    #[serde(deserialize_with = "null_default")]
    followers: Total,
    #[serde(deserialize_with = "null_default")]
    viewer_is_following: bool,
    #[serde(deserialize_with = "null_default")]
    viewer_can_follow: bool,
    #[serde(deserialize_with = "null_default")]
    is_viewer: bool,
    status: Option<RawStatus>,
    hovercard: Option<RawHovercard>,
}

impl RawOwner {
    fn into_card(self) -> PersonCard {
        let organization = self.kind == "Organization";
        let bio = if organization { self.description } else { self.bio };
        let (busy, status, status_emoji, status_expires_at) = match self.status {
            Some(s) => (
                s.indicates_limited_availability,
                s.message,
                crate::profile::status_emoji(s.emoji.as_deref(), s.emoji_html.as_deref()),
                s.expires_at,
            ),
            None => (false, String::new(), String::new(), None),
        };
        let why = self
            .hovercard
            .map(|h| h.contexts.into_iter().map(|c| c.message).filter(|m| !m.is_empty()).collect())
            .unwrap_or_default();
        PersonCard {
            login: self.login,
            name: self.name,
            avatar_url: self.avatar_url,
            bio,
            company: self.company,
            location: self.location,
            followers: self.followers.total_count,
            organization,
            viewer_is_following: self.viewer_is_following,
            viewer_can_follow: self.viewer_can_follow,
            is_viewer: self.is_viewer,
            busy,
            status,
            status_emoji,
            status_expires_at,
            why,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawStatus {
    emoji: Option<String>,
    #[serde(rename = "emojiHTML")]
    emoji_html: Option<String>,
    #[serde(deserialize_with = "null_default")]
    message: String,
    #[serde(deserialize_with = "null_default")]
    indicates_limited_availability: bool,
    expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawHovercard {
    #[serde(deserialize_with = "null_default")]
    contexts: Vec<RawContext>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawContext {
    #[serde(deserialize_with = "null_default")]
    message: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawRepository {
    #[serde(deserialize_with = "null_default")]
    name_with_owner: String,
    #[serde(deserialize_with = "null_default")]
    description: String,
    primary_language: Option<RawLanguage>,
    stargazer_count: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    fork_count: u64,
    #[serde(deserialize_with = "null_default")]
    is_private: bool,
    #[serde(deserialize_with = "null_default")]
    is_archived: bool,
    #[serde(deserialize_with = "null_default")]
    is_fork: bool,
    #[serde(deserialize_with = "null_default")]
    viewer_has_starred: bool,
    issue_or_pull_request: Option<RawThread>,
    object: Option<RawCommit>,
    label: Option<RawLabel>,
    milestone: Option<RawMilestone>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
struct RawLanguage {
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    color: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawThread {
    #[serde(rename = "__typename", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    number: u64,
    #[serde(deserialize_with = "null_default")]
    title: String,
    #[serde(deserialize_with = "null_default")]
    state: String,
    state_reason: Option<String>,
    #[serde(deserialize_with = "null_default")]
    is_draft: bool,
    author: Option<Actor>,
    #[serde(deserialize_with = "null_default")]
    created_at: String,
    #[serde(deserialize_with = "null_default")]
    body_text: String,
    #[serde(deserialize_with = "null_default")]
    labels: Nodes<Label>,
    #[serde(deserialize_with = "null_default")]
    comments: Total,
    #[serde(deserialize_with = "null_default")]
    base_ref_name: String,
    #[serde(deserialize_with = "null_default")]
    head_ref_name: String,
}

impl RawThread {
    fn into_card(self, repo: String) -> ThreadCard {
        let is_pull = self.kind == "PullRequest";
        let state = match (self.state.as_str(), self.state_reason.as_deref()) {
            ("OPEN", _) if self.is_draft => ThreadState::Draft,
            ("OPEN", _) => ThreadState::Open,
            ("MERGED", _) => ThreadState::Merged,
            (_, Some("NOT_PLANNED" | "DUPLICATE")) => ThreadState::NotPlanned,
            _ => ThreadState::Closed,
        };
        let (author, author_avatar_url) = match self.author {
            Some(a) => (a.login, a.avatar_url),
            None => (String::new(), String::new()),
        };
        let (base, head) =
            if is_pull { (self.base_ref_name, self.head_ref_name) } else { (String::new(), String::new()) };
        ThreadCard {
            is_pull,
            repo,
            number: self.number,
            title: self.title,
            state,
            author,
            author_avatar_url,
            created_at: self.created_at,
            excerpt: fold_excerpt(&self.body_text, 200),
            labels: self.labels.nodes.into_iter().flatten().collect(),
            comments: self.comments.total_count,
            base,
            head,
        }
    }
}

/// Folds runs of whitespace into single spaces and cuts to at most `limit` characters on a character boundary.
fn fold_excerpt(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for word in text.split_whitespace() {
        if count > 0 {
            if count >= limit {
                break;
            }
            out.push(' ');
            count += 1;
        }
        for ch in word.chars() {
            if count >= limit {
                return out;
            }
            out.push(ch);
            count += 1;
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawCommit {
    #[serde(rename = "__typename", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    oid: String,
    #[serde(deserialize_with = "null_default")]
    message_headline: String,
    #[serde(deserialize_with = "null_default")]
    message_body: String,
    author: Option<RawGitActor>,
    #[serde(deserialize_with = "null_default")]
    committed_date: String,
    #[serde(deserialize_with = "null_default")]
    additions: u64,
    #[serde(deserialize_with = "null_default")]
    deletions: u64,
    #[serde(alias = "changedFiles", deserialize_with = "null_default")]
    changed_files_if_available: u64,
    status_check_rollup: Option<RawRollup>,
    signature: Option<RawSignature>,
}

impl RawCommit {
    fn into_card(self, repo: String) -> Option<CommitCard> {
        if self.oid.is_empty() || (!self.kind.is_empty() && self.kind != "Commit") {
            return None;
        }
        let (author_name, author_login, avatar_url) = match self.author {
            Some(a) => {
                let (login, user_avatar) = match a.user {
                    Some(u) => (u.login, u.avatar_url),
                    None => (String::new(), String::new()),
                };
                let avatar = if user_avatar.is_empty() { a.avatar_url } else { user_avatar };
                (a.name, login, avatar)
            }
            None => (String::new(), String::new(), String::new()),
        };
        let checks = self.status_check_rollup.map(|r| r.state).filter(|s| !s.is_empty());
        let verified = self.signature.is_some_and(|s| s.is_valid);
        Some(CommitCard {
            repo,
            oid: self.oid,
            headline: self.message_headline,
            body: self.message_body,
            author_name,
            author_login,
            avatar_url,
            committed_at: self.committed_date,
            additions: self.additions,
            deletions: self.deletions,
            changed_files: self.changed_files_if_available,
            checks,
            verified,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawGitActor {
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    avatar_url: String,
    user: Option<Actor>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
struct RawRollup {
    #[serde(deserialize_with = "null_default")]
    state: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawSignature {
    #[serde(deserialize_with = "null_default")]
    is_valid: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawOrganization {
    #[serde(deserialize_with = "null_default")]
    login: String,
    team: Option<RawTeam>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawTeam {
    #[serde(deserialize_with = "null_default")]
    slug: String,
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    description: String,
    #[serde(deserialize_with = "null_default")]
    avatar_url: String,
    #[serde(deserialize_with = "null_default")]
    members: Total,
    #[serde(deserialize_with = "null_default")]
    repositories: Total,
    parent_team: Option<RawParentTeam>,
}

impl RawTeam {
    fn into_card(self, org: String) -> TeamCard {
        let parent = self.parent_team.map(|p| if p.name.is_empty() { p.slug } else { p.name }).unwrap_or_default();
        TeamCard {
            org,
            slug: self.slug,
            name: self.name,
            description: self.description,
            avatar_url: self.avatar_url,
            members: self.members.total_count,
            repositories: self.repositories.total_count,
            parent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
struct RawParentTeam {
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    slug: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawLabel {
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    color: String,
    #[serde(deserialize_with = "null_default")]
    description: String,
    #[serde(deserialize_with = "null_default")]
    issues: Total,
    #[serde(deserialize_with = "null_default")]
    pull_requests: Total,
}

impl RawLabel {
    fn into_card(self, repo: String) -> LabelCard {
        LabelCard {
            repo,
            name: self.name,
            color: self.color,
            description: self.description,
            open_issues: self.issues.total_count,
            open_pulls: self.pull_requests.total_count,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawMilestone {
    #[serde(deserialize_with = "null_default")]
    number: u64,
    #[serde(deserialize_with = "null_default")]
    title: String,
    #[serde(deserialize_with = "null_default")]
    description: String,
    due_on: Option<String>,
    #[serde(deserialize_with = "null_default")]
    state: String,
    #[serde(deserialize_with = "null_default")]
    open_issues: Total,
    #[serde(deserialize_with = "null_default")]
    closed_issues: Total,
    #[serde(deserialize_with = "null_default")]
    progress_percentage: f64,
}

impl RawMilestone {
    fn into_card(self, repo: String) -> MilestoneCard {
        MilestoneCard {
            repo,
            number: self.number,
            title: self.title,
            description: self.description,
            due_on: self.due_on,
            open: self.state == "OPEN",
            open_issues: self.open_issues.total_count,
            closed_issues: self.closed_issues.total_count,
            progress: self.progress_percentage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Option<Card> {
        serde_json::from_str::<CardAnswer>(json).unwrap().card()
    }

    #[test]
    fn parses_person_and_organization_with_nulls() {
        let user = parse(
            r#"{
                "repositoryOwner": {
                    "__typename": "User",
                    "login": "ada",
                    "name": null,
                    "avatarUrl": "https://example.invalid/ada.png",
                    "bio": null,
                    "company": "@acme",
                    "location": null,
                    "isViewer": false,
                    "viewerIsFollowing": true,
                    "viewerCanFollow": true,
                    "followers": {"totalCount": 42},
                    "status": {"message": "In orbit", "indicatesLimitedAvailability": true},
                    "hovercard": {"contexts": [{"message": "Member of Acme"}, {"message": ""}]}
                }
            }"#,
        );
        assert_eq!(
            user,
            Some(Card::Person(PersonCard {
                login: "ada".into(),
                name: String::new(),
                avatar_url: "https://example.invalid/ada.png".into(),
                bio: String::new(),
                company: "@acme".into(),
                location: String::new(),
                followers: 42,
                organization: false,
                viewer_is_following: true,
                viewer_can_follow: true,
                is_viewer: false,
                busy: true,
                status: "In orbit".into(),
                status_emoji: String::new(),
                status_expires_at: None,
                why: vec!["Member of Acme".into()],
            }))
        );

        let with_emoji = parse(
            r#"{
                "repositoryOwner": {
                    "__typename": "User",
                    "login": "ada",
                    "status": {
                        "emoji": ":rocket:",
                        "emojiHTML": "<div><g-emoji>🚀</g-emoji></div>",
                        "message": "Focusing",
                        "indicatesLimitedAvailability": true
                    }
                }
            }"#,
        );
        match with_emoji {
            Some(Card::Person(p)) => {
                assert_eq!(p.status_emoji, "🚀");
                assert!(p.status_active(0));
            }
            other => panic!("unexpected card: {other:?}"),
        }

        let shortcode_only = parse(
            r#"{
                "repositoryOwner": {
                    "__typename": "User",
                    "login": "ada",
                    "status": {
                        "emoji": ":custom_img:",
                        "emojiHTML": "<div><img src=\"x.png\"></div>",
                        "indicatesLimitedAvailability": true
                    }
                }
            }"#,
        );
        match shortcode_only {
            Some(Card::Person(p)) => {
                assert!(p.status_emoji.is_empty(), "custom image emojis fall back to smiley icon");
                assert!(p.status_active(0));
            }
            other => panic!("unexpected card: {other:?}"),
        }

        let org = parse(
            r#"{
                "repositoryOwner": {
                    "__typename": "Organization",
                    "login": "acme",
                    "name": "Acme Propulsion",
                    "avatarUrl": "",
                    "description": "Engines that start.",
                    "location": null,
                    "viewerIsFollowing": false
                }
            }"#,
        );
        assert_eq!(
            org,
            Some(Card::Person(PersonCard {
                login: "acme".into(),
                name: "Acme Propulsion".into(),
                bio: "Engines that start.".into(),
                organization: true,
                ..Default::default()
            }))
        );

        assert_eq!(parse(r#"{"repositoryOwner": null}"#), None);
    }

    #[test]
    fn parses_repo_and_unknown_repo() {
        let repo = parse(
            r##"{
                "repository": {
                    "nameWithOwner": "acme/rocket",
                    "description": null,
                    "primaryLanguage": {"name": "Rust", "color": "#dea584"},
                    "stargazerCount": 521,
                    "forkCount": 32,
                    "isPrivate": false,
                    "isArchived": true,
                    "isFork": false,
                    "viewerHasStarred": true
                }
            }"##,
        );
        assert_eq!(
            repo,
            Some(Card::Repo(RepoCard {
                name_with_owner: "acme/rocket".into(),
                description: String::new(),
                language: "Rust".into(),
                language_color: "#dea584".into(),
                stars: 521,
                forks: 32,
                is_private: false,
                is_archived: true,
                is_fork: false,
                viewer_has_starred: true,
            }))
        );

        let no_lang =
            parse(r#"{"repository": {"nameWithOwner": "acme/empty", "primaryLanguage": null, "stargazerCount": 0}}"#);
        assert_eq!(no_lang, Some(Card::Repo(RepoCard { name_with_owner: "acme/empty".into(), ..Default::default() })));
        assert_eq!(parse(r#"{"repository": null}"#), None);
    }

    #[test]
    fn parses_threads_states_and_folds_excerpt() {
        let long_body = format!("  hello\n\t world  {}", "🚀".repeat(250));
        let pr = parse(
            &serde_json::json!({
                "repository": {
                    "nameWithOwner": "acme/rocket",
                    "issueOrPullRequest": {
                        "__typename": "PullRequest",
                        "number": 42,
                        "title": "Stream telemetry",
                        "state": "OPEN",
                        "isDraft": true,
                        "author": {"login": "mona-dev", "avatarUrl": "https://example.invalid/m.png"},
                        "createdAt": "2026-12-01T00:00:00Z",
                        "bodyText": long_body,
                        "labels": {"nodes": [null, {"name": "bug", "color": "d73a4a"}]},
                        "comments": {"totalCount": 3},
                        "baseRefName": "main",
                        "headRefName": "feat/telemetry"
                    }
                }
            })
            .to_string(),
        );
        let Some(Card::Thread(pr)) = pr else { panic!("expected thread card") };
        assert!(pr.is_pull);
        assert_eq!(pr.state, ThreadState::Draft);
        assert_eq!(pr.excerpt.chars().count(), 200);
        assert!(pr.excerpt.starts_with("hello world 🚀"));
        assert_eq!(pr.labels.len(), 1);
        assert_eq!((pr.base.as_str(), pr.head.as_str()), ("main", "feat/telemetry"));

        let not_planned = parse(
            r#"{
                "repository": {
                    "nameWithOwner": "acme/rocket",
                    "issueOrPullRequest": {
                        "__typename": "Issue",
                        "number": 3,
                        "title": "Old",
                        "state": "CLOSED",
                        "stateReason": "NOT_PLANNED",
                        "author": null,
                        "bodyText": null
                    }
                }
            }"#,
        );
        let Some(Card::Thread(issue)) = not_planned else { panic!("expected issue card") };
        assert!(!issue.is_pull);
        assert_eq!(issue.state, ThreadState::NotPlanned);
        assert_eq!((issue.author.as_str(), issue.base.as_str(), issue.head.as_str()), ("", "", ""));

        // Missing thread in an existing repository must not fall back to RepoCard.
        assert_eq!(parse(r#"{"repository": {"nameWithOwner": "acme/rocket", "issueOrPullRequest": null}}"#), None);
    }

    #[test]
    fn parses_commit_team_label_milestone_and_unknowns() {
        let commit = parse(
            r#"{
                "repository": {
                    "nameWithOwner": "acme/rocket",
                    "object": {
                        "__typename": "Commit",
                        "oid": "a1b2c3d",
                        "messageHeadline": "Fix guard",
                        "messageBody": null,
                        "committedDate": "2026-12-20T00:00:00Z",
                        "additions": 6,
                        "deletions": 3,
                        "changedFilesIfAvailable": 2,
                        "author": {"name": "Mona Dev", "avatarUrl": "https://example.invalid/a.png", "user": null},
                        "statusCheckRollup": {"state": "SUCCESS"},
                        "signature": {"isValid": true}
                    }
                }
            }"#,
        );
        assert_eq!(
            commit,
            Some(Card::Commit(CommitCard {
                repo: "acme/rocket".into(),
                oid: "a1b2c3d".into(),
                headline: "Fix guard".into(),
                body: String::new(),
                author_name: "Mona Dev".into(),
                author_login: String::new(),
                avatar_url: "https://example.invalid/a.png".into(),
                committed_at: "2026-12-20T00:00:00Z".into(),
                additions: 6,
                deletions: 3,
                changed_files: 2,
                checks: Some("SUCCESS".into()),
                verified: true,
            }))
        );
        assert_eq!(
            parse(r#"{"repository": {"nameWithOwner": "acme/rocket", "object": {"__typename": "Blob"}}}"#),
            None
        );

        let team = parse(
            r#"{
                "organization": {
                    "login": "acme",
                    "team": {
                        "slug": "flight-software",
                        "name": "Flight Software",
                        "description": null,
                        "avatarUrl": null,
                        "members": {"totalCount": 5},
                        "repositories": {"totalCount": 2},
                        "parentTeam": {"name": "Propulsion", "slug": "propulsion"}
                    }
                }
            }"#,
        );
        assert_eq!(
            team,
            Some(Card::Team(TeamCard {
                org: "acme".into(),
                slug: "flight-software".into(),
                name: "Flight Software".into(),
                description: String::new(),
                avatar_url: String::new(),
                members: 5,
                repositories: 2,
                parent: "Propulsion".into(),
            }))
        );
        assert_eq!(parse(r#"{"organization": {"login": "acme", "team": null}}"#), None);

        let label = parse(
            r#"{
                "repository": {
                    "nameWithOwner": "acme/rocket",
                    "label": {
                        "name": "bug",
                        "color": "d73a4a",
                        "description": null,
                        "issues": {"totalCount": 4},
                        "pullRequests": {"totalCount": 1}
                    }
                }
            }"#,
        );
        assert_eq!(
            label,
            Some(Card::Label(LabelCard {
                repo: "acme/rocket".into(),
                name: "bug".into(),
                color: "d73a4a".into(),
                description: String::new(),
                open_issues: 4,
                open_pulls: 1,
            }))
        );
        assert_eq!(parse(r#"{"repository": {"nameWithOwner": "acme/rocket", "label": null}}"#), None);

        let milestone = parse(
            r#"{
                "repository": {
                    "nameWithOwner": "acme/rocket",
                    "milestone": {
                        "number": 5,
                        "title": "v2.5",
                        "description": null,
                        "dueOn": null,
                        "state": "OPEN",
                        "openIssues": {"totalCount": 4},
                        "closedIssues": {"totalCount": 11},
                        "progressPercentage": 73.33
                    }
                }
            }"#,
        );
        assert_eq!(
            milestone,
            Some(Card::Milestone(MilestoneCard {
                repo: "acme/rocket".into(),
                number: 5,
                title: "v2.5".into(),
                description: String::new(),
                due_on: None,
                open: true,
                open_issues: 4,
                closed_issues: 11,
                progress: 73.33,
            }))
        );
        assert_eq!(parse(r#"{"repository": {"nameWithOwner": "acme/rocket", "milestone": null}}"#), None);
    }
}
