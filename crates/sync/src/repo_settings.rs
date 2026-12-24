//! Settings of a repository. Each change goes out by itself, as on github.com.

use std::collections::BTreeMap;

use github::{ApiError, Client, Method, access::PullCap};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Want, code, editing, patch::Pages, profile, rulesets, security, security::AlertKind};

/// People with a role of their own. `editing::collaborators` also has those who got in through a team.
pub fn people(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/collaborators?affiliation=direct&per_page=100"))
}

pub fn invitations(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/invitations?per_page=100"))
}

pub fn interaction_limit(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/interaction-limits"))
}

pub fn pull_cap(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/interaction-limits/pulls/creation-cap"))
}

/// GitHub answers "not found" while it's off.
pub fn immutable_releases(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/immutable-releases"))
}

/// A field of a repository, named as GitHub names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    DefaultBranch,
    IsTemplate,
    HasIssues,
    HasProjects,
    HasWiki,
    HasPullRequests,
    PullRequestCreationPolicy,
    AllowMergeCommit,
    AllowSquashMerge,
    AllowRebaseMerge,
    AllowAutoMerge,
    AllowUpdateBranch,
    DeleteBranchOnMerge,
    AllowForking,
    WebCommitSignoffRequired,
    SquashMergeCommitTitle,
    SquashMergeCommitMessage,
    MergeCommitTitle,
    MergeCommitMessage,
}

/// What GitHub watches over in a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guard {
    PrivateReports,
    DependabotAlerts,
    DependabotFixes,
    CodeScanning,
    Secrets,
    PushProtection,
    Quality,
}

impl Guard {
    pub const ALL: [Self; 7] = [
        Self::PrivateReports,
        Self::DependabotAlerts,
        Self::DependabotFixes,
        Self::CodeScanning,
        Self::Secrets,
        Self::PushProtection,
        Self::Quality,
    ];

    /// Its name in `security_and_analysis`, for those that are there.
    fn field(self) -> Option<&'static str> {
        match self {
            Self::Secrets => Some("secret_scanning"),
            Self::PushProtection => Some("secret_scanning_push_protection"),
            _ => None,
        }
    }

    /// The answer that says whether it's on.
    pub fn want(self, repo: &str) -> Want {
        let part = match self {
            Self::PrivateReports => "private-vulnerability-reporting",
            Self::DependabotAlerts => "vulnerability-alerts",
            Self::DependabotFixes => "automated-security-fixes",
            Self::CodeScanning => "code-scanning/default-setup",
            Self::Quality => "code-quality/setup",
            Self::Secrets | Self::PushProtection => return code::repository(repo),
        };
        Want::One(format!("/repos/{repo}/{part}"))
    }

    /// Whether it's on, by the answer to `want`. `None` if the answer doesn't say so.
    pub fn is_on(self, answer: &Value) -> Option<bool> {
        match self {
            Self::DependabotAlerts => answer.as_bool(),
            Self::PrivateReports | Self::DependabotFixes => answer["enabled"].as_bool(),
            Self::CodeScanning | Self::Quality => answer["state"].as_str().map(|state| state == "configured"),
            Self::Secrets | Self::PushProtection => {
                answer["security_and_analysis"][self.field()?]["status"].as_str().map(|status| status == "enabled")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingChange {
    Guard {
        guard: Guard,
        on: bool,
    },
    /// Several at once, because GitHub takes a commit's title and message only together.
    Fields(BTreeMap<Field, Value>),
    /// REST can't change this one. `id` is the repository's node id.
    Discussions {
        id: String,
        on: bool,
    },
    ImmutableReleases {
        on: bool,
    },
    /// Invites somebody, changes their role, or without one takes it away.
    Person {
        login: String,
        role: Option<String>,
    },
    Team {
        slug: String,
        role: Option<String>,
    },
    /// The same for an invitation that nobody answered yet.
    Invitation {
        id: u64,
        role: Option<String>,
    },
    /// Who may comment, open and react, and for how long: GitHub's names. `None` lifts it.
    Limit(Option<(String, String)>),
    PullCap {
        on: bool,
        most: u64,
        drafts: bool,
    },
    /// Makes a ruleset, or puts `body` in the place of `before`.
    Ruleset {
        before: Option<Value>,
        body: Value,
    },
    DropRuleset {
        id: u64,
    },
    /// A field of an older branch protection rule. Without one the rule is deleted.
    Protection {
        id: String,
        field: Option<(String, Value)>,
    },
}

const DISCUSSIONS: &str = "mutation($id: ID!, $on: Boolean!) { updateRepository(input: { repositoryId: $id, \
                           hasDiscussionsEnabled: $on }) { repository { id hasDiscussionsEnabled } } }";

/// What a role is called when it's sent. GitHub answers with other names than it takes.
fn sent_role(role: &str) -> &str {
    match role {
        "read" => "pull",
        "write" => "push",
        other => other,
    }
}

/// Changes or drops the one entry of a list that `is` finds.
fn edit_entry(doc: &mut Value, role: Option<&str>, key: &str, is: impl Fn(&Value) -> bool) {
    let Some(list) = doc.as_array_mut() else { return };
    match role {
        Some(role) => list.iter_mut().filter(|e| is(e)).for_each(|e| e[key] = json!(role)),
        None => list.retain(|e| !is(e)),
    }
}

fn is_called(entry: &Value, key: &str, name: &str) -> bool {
    entry[key].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

impl SettingChange {
    pub fn field(field: Field, value: impl Into<Value>) -> Self {
        Self::Fields([(field, value.into())].into())
    }

    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str) -> store::Result<()> {
        match self {
            Self::Guard { guard, on } => pages.patch(&guard.want(repo), |doc| match guard {
                Guard::DependabotAlerts => *doc = json!(on),
                Guard::PrivateReports | Guard::DependabotFixes => doc["enabled"] = json!(on),
                Guard::CodeScanning | Guard::Quality => doc["state"] = json!(setup(*on)),
                Guard::Secrets | Guard::PushProtection => {
                    if let Some(field) = guard.field()
                        && doc["security_and_analysis"].is_object()
                    {
                        doc["security_and_analysis"][field] = json!({ "status": status(*on) });
                    }
                }
            }),
            Self::Fields(fields) => pages.patch(&code::repository(repo), |doc| {
                if let (Some(doc), Value::Object(new)) = (doc.as_object_mut(), json!(fields)) {
                    doc.extend(new);
                }
            }),
            Self::Discussions { on, .. } => pages.patch(&code::repository(repo), |doc| {
                if doc.is_object() {
                    doc["has_discussions"] = json!(on);
                }
            }),
            Self::ImmutableReleases { on } => pages.patch(&immutable_releases(repo), |doc| {
                if doc.is_object() {
                    doc["enabled"] = json!(on);
                }
            }),
            Self::Person { login, role } => pages.patch(&people(repo), |doc| {
                edit_entry(doc, role.as_deref(), "role_name", |e| is_called(e, "login", login));
            }),
            Self::Team { slug, role } => pages.patch(&editing::teams(repo), |doc| {
                edit_entry(doc, role.as_deref().map(sent_role), "permission", |e| is_called(e, "slug", slug));
            }),
            Self::Invitation { id, role } => pages.patch(&invitations(repo), |doc| {
                edit_entry(doc, role.as_deref(), "permissions", |e| e["id"].as_u64() == Some(*id));
            }),
            // GitHub works out when a limit ends.
            Self::Limit(limit) => pages.patch(&interaction_limit(repo), |doc| {
                *doc = limit.as_ref().map_or_else(|| json!({}), |(who, _)| json!({ "limit": who }));
            }),
            Self::PullCap { on, most, drafts } => pages.patch(&pull_cap(repo), |doc| {
                *doc = json!(PullCap { enabled: *on, max_open_pull_requests: *most, include_drafts: *drafts });
            }),
            // Rules count when GitHub has them, not before.
            Self::Ruleset { .. } | Self::DropRuleset { .. } | Self::Protection { .. } => Ok(()),
        }
    }

    pub(crate) fn send(&self, client: &Client, repo: &str) -> Result<(), ApiError> {
        let on_off = |on: bool| if on { Method::PUT } else { Method::DELETE };
        let (method, path, body) = match self {
            Self::Guard { guard, on } => {
                let path = guard.want(repo).key();
                match guard {
                    Guard::CodeScanning | Guard::Quality => (Method::PATCH, path, Some(json!({ "state": setup(*on) }))),
                    Guard::Secrets | Guard::PushProtection => {
                        let mut switches = json!({});
                        switches[guard.field().unwrap_or_default()] = json!({ "status": status(*on) });
                        (Method::PATCH, path, Some(json!({ "security_and_analysis": switches })))
                    }
                    _ => (on_off(*on), path, None),
                }
            }
            Self::Fields(fields) => (Method::PATCH, format!("/repos/{repo}"), Some(json!(fields))),
            Self::Discussions { id, on } => {
                return client.graphql::<Value>(DISCUSSIONS, json!({ "id": id, "on": on })).map(drop);
            }
            Self::ImmutableReleases { on } => (on_off(*on), immutable_releases(repo).key(), None),
            Self::Person { login, role } => {
                let path = format!("/repos/{repo}/collaborators/{login}");
                let body = role.as_deref().map(|role| json!({ "permission": sent_role(role) }));
                (on_off(role.is_some()), path, body)
            }
            Self::Team { slug, role } => {
                let org = repo.split('/').next().unwrap_or_default();
                let body = role.as_deref().map(|role| json!({ "permission": sent_role(role) }));
                (on_off(role.is_some()), format!("/orgs/{org}/teams/{slug}/repos/{repo}"), body)
            }
            Self::Invitation { id, role } => {
                let body = role.as_deref().map(|role| json!({ "permissions": role }));
                let method = if role.is_some() { Method::PATCH } else { Method::DELETE };
                (method, format!("/repos/{repo}/invitations/{id}"), body)
            }
            Self::Limit(limit) => {
                let body = limit.as_ref().map(|(who, long)| json!({ "limit": who, "expiry": long }));
                (on_off(limit.is_some()), interaction_limit(repo).key(), body)
            }
            Self::PullCap { on, most, drafts } => {
                let body = json!({ "enabled": on, "max_open_pull_requests": most, "include_drafts": drafts });
                (Method::PATCH, pull_cap(repo).key(), Some(body))
            }
            Self::Ruleset { before, body } => return rulesets::save(client, repo, before.as_ref(), body),
            Self::DropRuleset { id } => (Method::DELETE, rulesets::ruleset(repo, *id).key(), None),
            Self::Protection { id, field } => {
                return rulesets::save_old(client, id, field.as_ref().map(|(name, value)| (name.as_str(), value)));
            }
        };
        client.write(method, &path, body.as_ref()).map(drop)
    }

    /// One switch can turn another off, and the lists of alerts come and go with them.
    pub(crate) fn touches(&self, repo: &str) -> Vec<Want> {
        match self {
            Self::Guard { guard, .. } => {
                let mut all = vec![guard.want(repo)];
                match guard {
                    Guard::DependabotAlerts => all.extend([
                        Guard::DependabotFixes.want(repo),
                        security::alerts(repo, AlertKind::Dependabot, true),
                    ]),
                    Guard::CodeScanning => all.push(security::alerts(repo, AlertKind::Code, true)),
                    Guard::Secrets => all.push(security::alerts(repo, AlertKind::Secret, true)),
                    Guard::Quality => all.push(security::quality(repo)),
                    _ => {}
                }
                all
            }
            // The tabs of the repository come and go with its features.
            Self::Fields(_) | Self::Discussions { .. } => vec![code::repository(repo), profile::repo_head(repo)],
            Self::ImmutableReleases { .. } => vec![immutable_releases(repo)],
            Self::Person { .. } => vec![people(repo), invitations(repo)],
            Self::Team { .. } => vec![editing::teams(repo)],
            Self::Invitation { .. } => vec![invitations(repo)],
            Self::Limit(_) => vec![interaction_limit(repo)],
            Self::PullCap { .. } => vec![pull_cap(repo)],
            Self::Ruleset { before, .. } => {
                let id = before.as_ref().and_then(|b| b["id"].as_u64());
                let own = id.map(|id| [rulesets::ruleset(repo, id), rulesets::versions(repo, id)]);
                own.into_iter().flatten().chain([rulesets::rulesets(repo)]).collect()
            }
            Self::DropRuleset { .. } => vec![rulesets::rulesets(repo)],
            Self::Protection { .. } => vec![rulesets::protections(repo)],
        }
    }

    /// Whether both set the same thing, so that the later one makes a refused earlier one pointless.
    pub fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Guard { guard: a, .. }, Self::Guard { guard: b, .. }) => a == b,
            (Self::Fields(a), Self::Fields(b)) => b.keys().all(|field| a.contains_key(field)),
            (Self::Person { login: a, .. }, Self::Person { login: b, .. }) => a.eq_ignore_ascii_case(b),
            (Self::Team { slug: a, .. }, Self::Team { slug: b, .. }) => a == b,
            (Self::Invitation { id: a, .. }, Self::Invitation { id: b, .. }) => a == b,
            (Self::Ruleset { before: a, body: x }, Self::Ruleset { before: b, body: y }) => match (a, b) {
                (Some(a), Some(b)) => a["id"] == b["id"],
                (None, None) => x["name"] == y["name"],
                _ => false,
            },
            (Self::DropRuleset { id: a }, Self::DropRuleset { id: b }) => a == b,
            (Self::Protection { id: a, field: x }, Self::Protection { id: b, field: y }) => {
                a == b && x.as_ref().map(|f| &f.0) == y.as_ref().map(|f| &f.0)
            }
            _ => std::mem::discriminant(self) == std::mem::discriminant(old),
        }
    }
}

fn setup(on: bool) -> &'static str {
    if on { "configured" } else { "not-configured" }
}

fn status(on: bool) -> &'static str {
    if on { "enabled" } else { "disabled" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_answer_says_whether_its_guard_is_on() {
        let repo = json!({ "security_and_analysis": { "secret_scanning": { "status": "enabled" },
            "secret_scanning_push_protection": { "status": "disabled" } } });
        assert_eq!(Guard::Secrets.is_on(&repo), Some(true));
        assert_eq!(Guard::PushProtection.is_on(&repo), Some(false));
        assert_eq!(Guard::Secrets.is_on(&json!({})), None);
        assert_eq!(Guard::DependabotAlerts.is_on(&json!(false)), Some(false));
        assert_eq!(Guard::CodeScanning.is_on(&json!({ "state": "configured" })), Some(true));
        assert_eq!(Guard::PrivateReports.is_on(&json!({ "enabled": true })), Some(true));
    }

    #[test]
    fn a_field_is_saved_and_sent_under_githubs_name() {
        let change = SettingChange::field(Field::HasWiki, false);
        assert_eq!(json!(change), json!({ "fields": { "has_wiki": false } }));
        assert_eq!(serde_json::from_value::<SettingChange>(json!(change)).unwrap(), change);
    }

    #[test]
    fn only_the_same_setting_replaces_a_refused_change() {
        let wiki = |on: bool| SettingChange::field(Field::HasWiki, on);
        let issues = SettingChange::field(Field::HasIssues, true);
        assert!(wiki(true).replaces(&wiki(false)) && !wiki(true).replaces(&issues));
        let person = |login: &str| SettingChange::Person { login: login.into(), role: None };
        assert!(person("Mona").replaces(&person("mona")) && !person("mona").replaces(&person("ada")));
        assert!(!person("mona").replaces(&wiki(true)));
    }
}
