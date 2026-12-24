//! Serde models for repository webhooks, deliveries, deploy keys, runners, and Actions permissions.

use std::fmt;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::models::null_default;

fn default_true() -> bool {
    true
}

fn null_true<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<bool>::deserialize(deserializer)?.unwrap_or(true))
}

/// Deserializes a string, integer, or `null` into a `String` (GitHub sometimes sends `insecure_ssl` as `0`/`1`).
fn string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    struct StringOrNumber;

    impl<'de> Visitor<'de> for StringOrNumber {
        type Value = String;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string, number, or null")
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.to_owned())
        }

        fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(v)
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }

        fn visit_some<D2: Deserializer<'de>>(self, deserializer: D2) -> Result<Self::Value, D2::Error> {
            deserializer.deserialize_any(self)
        }
    }

    deserializer.deserialize_option(StringOrNumber)
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Hook {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub active: bool,
    #[serde(deserialize_with = "null_default")]
    pub events: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub config: HookConfig,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    pub last_response: Option<LastResponse>,
}

impl Hook {
    /// Whether the webhook has a secret configured (GitHub redacts it to `"********"`).
    pub fn has_secret(&self) -> bool {
        self.config.secret.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// Whether TLS certificate verification is enabled (`insecure_ssl != "1"`).
    pub fn checks_tls(&self) -> bool {
        self.config.insecure_ssl != "1"
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HookConfig {
    #[serde(deserialize_with = "null_default")]
    pub url: String,
    /// `"json"` or `"form"`.
    #[serde(deserialize_with = "null_default")]
    pub content_type: String,
    /// `"0"` (verify TLS) or `"1"` (skip TLS check); GitHub sometimes sends a number.
    #[serde(deserialize_with = "string_or_number")]
    pub insecure_ssl: String,
    /// Redacted indicator only (`"********"` when set).
    pub secret: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LastResponse {
    pub code: Option<u64>,
    pub status: Option<String>,
    pub message: Option<String>,
}

/// Summary row from `GET /repos/{owner}/{repo}/hooks/{id}/deliveries`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Delivery {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub guid: String,
    #[serde(deserialize_with = "null_default")]
    pub delivered_at: String,
    #[serde(deserialize_with = "null_default")]
    pub redelivery: bool,
    #[serde(deserialize_with = "null_default")]
    pub duration: f64,
    #[serde(deserialize_with = "null_default")]
    pub status: String,
    #[serde(deserialize_with = "null_default")]
    pub status_code: u64,
    #[serde(deserialize_with = "null_default")]
    pub event: String,
    pub action: Option<String>,
}

impl Delivery {
    /// Whether the delivery received a 2xx HTTP status code.
    pub fn ok(&self) -> bool {
        (200..=299).contains(&self.status_code)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeployKey {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub key: String,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    /// Defaults to `true` when missing or `null`.
    #[serde(default = "default_true", deserialize_with = "null_true")]
    pub read_only: bool,
    #[serde(deserialize_with = "null_default")]
    pub verified: bool,
    pub added_by: Option<String>,
    pub last_used: Option<String>,
    pub enabled: Option<bool>,
}

impl Default for DeployKey {
    fn default() -> Self {
        Self {
            id: 0,
            key: String::new(),
            title: String::new(),
            created_at: String::new(),
            read_only: true,
            verified: false,
            added_by: None,
            last_used: None,
            enabled: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Runner {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub os: String,
    /// `"online"` or `"offline"`.
    #[serde(deserialize_with = "null_default")]
    pub status: String,
    #[serde(deserialize_with = "null_default")]
    pub busy: bool,
    #[serde(deserialize_with = "null_default")]
    pub ephemeral: bool,
    #[serde(deserialize_with = "null_default")]
    pub labels: Vec<RunnerLabel>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunnerLabel {
    pub id: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// `"read-only"` or `"custom"`.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionsPermissions {
    #[serde(deserialize_with = "null_default")]
    pub enabled: bool,
    /// `"all"`, `"local_only"`, or `"selected"`.
    pub allowed_actions: Option<String>,
    pub sha_pinning_required: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectedActions {
    #[serde(deserialize_with = "null_default")]
    pub github_owned_allowed: bool,
    #[serde(deserialize_with = "null_default")]
    pub verified_allowed: bool,
    #[serde(deserialize_with = "null_default")]
    pub patterns_allowed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkflowPermissions {
    /// `"read"` or `"write"`.
    #[serde(deserialize_with = "null_default")]
    pub default_workflow_permissions: String,
    #[serde(deserialize_with = "null_default")]
    pub can_approve_pull_request_reviews: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionsAccess {
    /// `"none"`, `"user"`, or `"organization"`.
    #[serde(deserialize_with = "null_default")]
    pub access_level: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Retention {
    #[serde(deserialize_with = "null_default")]
    pub days: u64,
    pub maximum_allowed_days: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ForkApproval {
    /// `"first_time_contributors_new_to_github"`, `"first_time_contributors"`, or `"all_external_contributors"`.
    #[serde(deserialize_with = "null_default")]
    pub approval_policy: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_hook_with_numeric_and_string_insecure_ssl() {
        let h1: Hook = serde_json::from_str(
            r#"{
                "id": 801,
                "name": "web",
                "active": true,
                "events": ["push", "release"],
                "config": {
                    "url": "https://hooks.example.com/deploy",
                    "content_type": "json",
                    "insecure_ssl": 0,
                    "secret": "********"
                },
                "created_at": "2026-12-01T10:00:00Z",
                "updated_at": "2026-12-10T10:00:00Z",
                "last_response": { "code": 200, "status": "active", "message": "OK" }
            }"#,
        )
        .unwrap();
        assert_eq!(h1.config.insecure_ssl, "0");
        assert!(h1.has_secret());
        assert!(h1.checks_tls());
        assert_eq!(h1.last_response.as_ref().and_then(|r| r.code), Some(200));

        let h2: Hook = serde_json::from_str(
            r#"{
                "id": 802,
                "config": { "url": "https://staging.example.com/hook", "insecure_ssl": 1, "secret": null }
            }"#,
        )
        .unwrap();
        assert_eq!(h2.config.insecure_ssl, "1");
        assert!(!h2.has_secret());
        assert!(!h2.checks_tls());
    }

    #[test]
    fn delivery_ok_checks_2xx() {
        let good: Delivery = serde_json::from_str(r#"{"id": 1, "status_code": 202, "duration": 0.42}"#).unwrap();
        let bad: Delivery = serde_json::from_str(r#"{"id": 2, "status_code": 500, "action": null}"#).unwrap();
        assert!(good.ok());
        assert!(!bad.ok());
    }

    #[test]
    fn deploy_key_defaults_read_only_to_true() {
        let missing: DeployKey = serde_json::from_str(r#"{"id": 1, "title": "CI"}"#).unwrap();
        let nulled: DeployKey = serde_json::from_str(r#"{"id": 2, "read_only": null}"#).unwrap();
        let writable: DeployKey = serde_json::from_str(r#"{"id": 3, "read_only": false}"#).unwrap();
        assert!(missing.read_only);
        assert!(nulled.read_only);
        assert!(!writable.read_only);
        assert!(DeployKey::default().read_only);
    }

    #[test]
    fn runner_and_permissions_deserialize() {
        let runner: Runner = serde_json::from_str(
            r#"{
                "id": 1003,
                "name": "web-gpu-03",
                "os": "linux",
                "status": "offline",
                "busy": false,
                "ephemeral": true,
                "labels": [
                    { "id": 1, "name": "self-hosted", "type": "read-only" },
                    { "id": null, "name": "gpu", "type": "custom" }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(runner.labels.len(), 2);
        assert_eq!(runner.labels[0].kind, "read-only");
        assert_eq!(runner.labels[1].id, None);
        assert_eq!(runner.labels[1].kind, "custom");

        let perms: ActionsPermissions =
            serde_json::from_str(r#"{"enabled": true, "allowed_actions": "selected", "sha_pinning_required": false}"#)
                .unwrap();
        assert!(perms.enabled);
        assert_eq!(perms.allowed_actions.as_deref(), Some("selected"));

        let sel: SelectedActions = serde_json::from_str(
            r#"{"github_owned_allowed": true, "verified_allowed": false, "patterns_allowed": ["acme/*"]}"#,
        )
        .unwrap();
        assert_eq!(sel.patterns_allowed, vec!["acme/*"]);

        let wf: WorkflowPermissions = serde_json::from_str(
            r#"{"default_workflow_permissions": "read", "can_approve_pull_request_reviews": false}"#,
        )
        .unwrap();
        assert_eq!(wf.default_workflow_permissions, "read");

        let acc: ActionsAccess = serde_json::from_str(r#"{"access_level": "organization"}"#).unwrap();
        assert_eq!(acc.access_level, "organization");

        let ret: Retention = serde_json::from_str(r#"{"days": 30, "maximum_allowed_days": 90}"#).unwrap();
        assert_eq!(ret.days, 30);

        let fork: ForkApproval =
            serde_json::from_str(r#"{"approval_policy": "first_time_contributors_new_to_github"}"#).unwrap();
        assert_eq!(fork.approval_policy, "first_time_contributors_new_to_github");
    }
}
