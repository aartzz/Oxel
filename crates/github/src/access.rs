//! Serde models for repository access, interaction limits, and release settings.

use serde::{Deserialize, Serialize};

use crate::models::{User, null_default};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Collaborator {
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub role_name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoInvitation {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    pub invitee: Option<User>,
    pub inviter: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub permissions: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub expired: bool,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamAccess {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub slug: String,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub permission: String,
    pub access_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InteractionLimit {
    pub limit: Option<String>,
    pub origin: Option<String>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PullCap {
    #[serde(deserialize_with = "null_default")]
    pub enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub max_open_pull_requests: u64,
    #[serde(deserialize_with = "null_default")]
    pub include_drafts: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ImmutableReleases {
    #[serde(deserialize_with = "null_default")]
    pub enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub enforced_by_owner: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_access_and_settings_models() {
        let collab: Collaborator = serde_json::from_str(
            r#"{
                "login": "mona-dev",
                "id": 1,
                "avatar_url": "https://example.invalid/a.png",
                "type": "User",
                "role_name": "admin"
            }"#,
        )
        .unwrap();
        assert_eq!(collab.login, "mona-dev");
        assert_eq!(collab.id, 1);
        assert_eq!(collab.kind, "User");
        assert_eq!(collab.role_name, "admin");

        let inv: RepoInvitation = serde_json::from_str(
            r#"{
                "id": 9001,
                "invitee": { "id": 5, "login": "priya-ops", "type": "User" },
                "inviter": { "id": 1, "login": "mona-dev", "type": "User" },
                "permissions": "read",
                "created_at": "2026-12-19T00:00:00Z",
                "expired": false,
                "html_url": "https://github.com/acme/rocket/invitations"
            }"#,
        )
        .unwrap();
        assert_eq!(inv.id, 9001);
        assert_eq!(inv.invitee.as_ref().unwrap().login, "priya-ops");
        assert_eq!(inv.inviter.as_ref().unwrap().login, "mona-dev");
        assert_eq!(inv.permissions, "read");
        assert!(!inv.expired);

        let team: TeamAccess = serde_json::from_str(
            r#"{
                "id": 503,
                "name": "Design",
                "slug": "design",
                "description": null,
                "permission": "pull",
                "access_source": "direct"
            }"#,
        )
        .unwrap();
        assert_eq!(team.slug, "design");
        assert_eq!(team.description, None);
        assert_eq!(team.permission, "pull");
        assert_eq!(team.access_source.as_deref(), Some("direct"));

        // GitHub returns `{}` when no interaction limit is active.
        let empty_limit: InteractionLimit = serde_json::from_str("{}").unwrap();
        assert_eq!(empty_limit, InteractionLimit::default());

        let active_limit: InteractionLimit = serde_json::from_str(
            r#"{
                "limit": "existing_users",
                "origin": "repository",
                "expires_at": "2026-12-25T07:00:00Z"
            }"#,
        )
        .unwrap();
        assert_eq!(active_limit.limit.as_deref(), Some("existing_users"));
        assert_eq!(active_limit.origin.as_deref(), Some("repository"));

        let cap: PullCap =
            serde_json::from_str(r#"{ "enabled": true, "max_open_pull_requests": 25, "include_drafts": true }"#)
                .unwrap();
        assert!(cap.enabled);
        assert_eq!(cap.max_open_pull_requests, 25);
        assert!(cap.include_drafts);

        let imm: ImmutableReleases =
            serde_json::from_str(r#"{ "enabled": true, "enforced_by_owner": false }"#).unwrap();
        assert!(imm.enabled);
        assert!(!imm.enforced_by_owner);
    }
}
