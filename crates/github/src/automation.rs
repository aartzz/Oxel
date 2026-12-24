//! Serde models for repository secrets, variables, environments, and deployment branch policies.

use serde::{Deserialize, Serialize};

use crate::models::null_default;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretInfo {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Variable {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub value: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicKey {
    #[serde(deserialize_with = "null_default")]
    pub key_id: String,
    #[serde(deserialize_with = "null_default")]
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Environment {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    pub can_admins_bypass: Option<bool>,
    #[serde(deserialize_with = "null_default")]
    pub protection_rules: Vec<ProtectionRule>,
    pub deployment_branch_policy: Option<BranchPolicy>,
}

impl Environment {
    /// Wait time in minutes from the `wait_timer` protection rule, or 0 if unset.
    pub fn wait(&self) -> u64 {
        self.protection_rules.iter().find(|r| r.kind == "wait_timer").and_then(|r| r.wait_timer).unwrap_or(0)
    }

    /// Required reviewers from the `required_reviewers` protection rule.
    pub fn reviewers(&self) -> &[Reviewer] {
        self.protection_rules.iter().find(|r| r.kind == "required_reviewers").map_or(&[], |r| r.reviewers.as_slice())
    }

    /// Whether the `required_reviewers` rule blocks self-review.
    pub fn prevents_self_review(&self) -> bool {
        self.protection_rules.iter().find(|r| r.kind == "required_reviewers").is_some_and(|r| r.prevent_self_review)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchPolicy {
    #[serde(deserialize_with = "null_default")]
    pub protected_branches: bool,
    #[serde(deserialize_with = "null_default")]
    pub custom_branch_policies: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtectionRule {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    pub wait_timer: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub prevent_self_review: bool,
    #[serde(deserialize_with = "null_default")]
    pub reviewers: Vec<Reviewer>,
    pub app: Option<RuleApp>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleApp {
    #[serde(deserialize_with = "null_default")]
    pub slug: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reviewer {
    /// `"User"` or `"Team"`.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub reviewer: Who,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Who {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub slug: String,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
}

impl Who {
    /// Display label: login, else name, else slug.
    pub fn label(&self) -> &str {
        if !self.login.is_empty() {
            &self.login
        } else if !self.name.is_empty() {
            &self.name
        } else {
            &self.slug
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeployPattern {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// `"branch"` or `"tag"`.
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_documented_environment_with_rules_and_nulls() {
        let env: Environment = serde_json::from_str(
            r#"{
                "id": 56780428,
                "name": "staging",
                "html_url": null,
                "created_at": "2026-12-01T10:00:00Z",
                "updated_at": "2026-12-15T12:30:00Z",
                "can_admins_bypass": null,
                "protection_rules": [
                    {
                        "id": 3515,
                        "type": "wait_timer",
                        "wait_timer": 30,
                        "reviewers": null,
                        "app": null
                    },
                    {
                        "id": 3755,
                        "type": "required_reviewers",
                        "prevent_self_review": true,
                        "wait_timer": null,
                        "reviewers": [
                            {
                                "type": "User",
                                "reviewer": {
                                    "id": 1,
                                    "login": "octocat",
                                    "name": null,
                                    "slug": null,
                                    "avatar_url": "https://example.invalid/octocat.png"
                                }
                            },
                            {
                                "type": "Team",
                                "reviewer": {
                                    "id": 503,
                                    "login": null,
                                    "name": "Justice League",
                                    "slug": "justice-league",
                                    "avatar_url": null
                                }
                            }
                        ]
                    },
                    {
                        "id": 3756,
                        "type": "branch_policy"
                    }
                ],
                "deployment_branch_policy": {
                    "protected_branches": false,
                    "custom_branch_policies": true
                }
            }"#,
        )
        .unwrap();

        assert_eq!(env.id, 56780428);
        assert_eq!(env.name, "staging");
        assert_eq!(env.html_url, "");
        assert_eq!(env.can_admins_bypass, None);
        assert_eq!(env.wait(), 30);
        assert!(env.prevents_self_review());
        assert_eq!(env.reviewers().len(), 2);
        assert_eq!(env.reviewers()[0].kind, "User");
        assert_eq!(env.reviewers()[0].reviewer.label(), "octocat");
        assert_eq!(env.reviewers()[1].kind, "Team");
        assert_eq!(env.reviewers()[1].reviewer.label(), "Justice League");
        assert_eq!(Who { slug: "ops-team".into(), ..Who::default() }.label(), "ops-team");
        assert_eq!(
            env.deployment_branch_policy,
            Some(BranchPolicy { protected_branches: false, custom_branch_policies: true })
        );
        assert_eq!(env.protection_rules.len(), 3);
        assert_eq!(env.protection_rules[2].kind, "branch_policy");
    }
}
