//! Security alerts, code quality findings and advisories from GitHub's REST API (2022-11-28+).

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::models::{User, null_default};

/// Ranks a severity or code-scanning level so mixed alert lists sort consistently.
pub fn severity_rank(severity: &str) -> u8 {
    match severity.to_ascii_lowercase().as_str() {
        "critical" => 4,
        "high" => 3,
        "medium" | "moderate" | "error" => 2,
        "low" | "warning" => 1,
        _ => 0,
    }
}

/// Package coordinates shared by Dependabot alerts and security advisories.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AlertPackage {
    #[serde(deserialize_with = "null_default")]
    pub ecosystem: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Cvss {
    pub vector_string: Option<String>,
    pub score: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CvssSeverities {
    pub cvss_v3: Option<Cvss>,
    pub cvss_v4: Option<Cvss>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Epss {
    #[serde(deserialize_with = "null_default")]
    pub percentage: f64,
    #[serde(deserialize_with = "null_default")]
    pub percentile: f64,
}

/// GitHub has returned `epss` as both a single object and a one-element array.
fn epss_opt<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Epss>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(Epss),
        Many(Vec<Epss>),
    }
    Ok(match Option::<OneOrMany>::deserialize(deserializer)? {
        None => None,
        Some(OneOrMany::One(e)) => Some(e),
        Some(OneOrMany::Many(mut v)) => v.drain(..).next(),
    })
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Cwe {
    #[serde(deserialize_with = "null_default")]
    pub cwe_id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AdvisoryReference {
    #[serde(deserialize_with = "null_default")]
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DependabotDependency {
    #[serde(deserialize_with = "null_default")]
    pub package: AlertPackage,
    #[serde(deserialize_with = "null_default")]
    pub manifest_path: String,
    /// `runtime` or `development`.
    pub scope: Option<String>,
    /// `direct`, `transitive`, or `unknown`.
    pub relationship: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SecurityAdvisory {
    #[serde(deserialize_with = "null_default")]
    pub ghsa_id: String,
    pub cve_id: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub summary: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    #[serde(deserialize_with = "null_default")]
    pub severity: String,
    #[serde(deserialize_with = "null_default")]
    pub cvss: Cvss,
    #[serde(deserialize_with = "null_default")]
    pub cvss_severities: CvssSeverities,
    #[serde(default, deserialize_with = "epss_opt")]
    pub epss: Option<Epss>,
    #[serde(deserialize_with = "null_default")]
    pub cwes: Vec<Cwe>,
    #[serde(deserialize_with = "null_default")]
    pub references: Vec<AdvisoryReference>,
}

impl SecurityAdvisory {
    /// How bad it is from 0 to 10, by the newest version of CVSS that has a score. An advisory
    /// without one can say 0, which isn't "harmless".
    pub fn score(&self) -> Option<f64> {
        let CvssSeverities { cvss_v4, cvss_v3 } = &self.cvss_severities;
        let scores = [cvss_v4.as_ref(), cvss_v3.as_ref(), Some(&self.cvss)];
        scores.into_iter().flatten().filter_map(|cvss| cvss.score).find(|score| *score > 0.)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PatchedVersion {
    #[serde(deserialize_with = "null_default")]
    pub identifier: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SecurityVulnerability {
    #[serde(deserialize_with = "null_default")]
    pub vulnerable_version_range: String,
    pub first_patched_version: Option<PatchedVersion>,
    #[serde(deserialize_with = "null_default")]
    pub severity: String,
}

/// A vulnerable dependency reported by Dependabot.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DependabotAlert {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    /// `open`, `dismissed`, `fixed`, or `auto_dismissed`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub dependency: DependabotDependency,
    #[serde(deserialize_with = "null_default")]
    pub security_advisory: SecurityAdvisory,
    #[serde(deserialize_with = "null_default")]
    pub security_vulnerability: SecurityVulnerability,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    pub dismissed_at: Option<String>,
    pub dismissed_by: Option<User>,
    pub dismissed_reason: Option<String>,
    pub dismissed_comment: Option<String>,
    pub fixed_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub assignees: Vec<User>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CodeRule {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    #[serde(deserialize_with = "null_default")]
    pub full_description: String,
    #[serde(deserialize_with = "null_default")]
    pub severity: String,
    pub security_severity_level: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub tags: Vec<String>,
    /// Markdown guidance; GitHub only populates this on single-alert responses.
    pub help: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CodeTool {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CodeMessage {
    #[serde(deserialize_with = "null_default")]
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CodeLocation {
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    #[serde(deserialize_with = "null_default")]
    pub start_line: u64,
    #[serde(deserialize_with = "null_default")]
    pub end_line: u64,
    #[serde(deserialize_with = "null_default")]
    pub start_column: u64,
    #[serde(deserialize_with = "null_default")]
    pub end_column: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CodeInstance {
    /// Raw git ref as returned by GitHub (e.g. `refs/heads/main`).
    #[serde(rename = "ref", deserialize_with = "null_default")]
    pub branch: String,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub commit_sha: String,
    #[serde(deserialize_with = "null_default")]
    pub message: CodeMessage,
    #[serde(deserialize_with = "null_default")]
    pub location: CodeLocation,
    #[serde(deserialize_with = "null_default")]
    pub classifications: Vec<String>,
}

/// A static-analysis finding from code scanning.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CodeAlert {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    /// `open`, `dismissed`, or `fixed`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    pub fixed_at: Option<String>,
    pub dismissed_at: Option<String>,
    pub dismissed_by: Option<User>,
    pub dismissed_reason: Option<String>,
    pub dismissed_comment: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub rule: CodeRule,
    #[serde(deserialize_with = "null_default")]
    pub tool: CodeTool,
    #[serde(deserialize_with = "null_default")]
    pub most_recent_instance: CodeInstance,
    #[serde(deserialize_with = "null_default")]
    pub assignees: Vec<User>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
}

impl CodeAlert {
    /// Prefers the security severity level when present, falling back to the rule severity.
    pub fn level(&self) -> &str {
        self.rule.security_severity_level.as_deref().filter(|s| !s.is_empty()).unwrap_or(&self.rule.severity)
    }
}

/// A secret-scanning alert.
///
/// The raw `secret` field is deliberately omitted: secret values must never be kept in memory or on disk.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SecretAlert {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    /// `open` or `resolved`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub resolution: Option<String>,
    pub resolution_comment: Option<String>,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub secret_type: String,
    #[serde(deserialize_with = "null_default")]
    pub secret_type_display_name: String,
    /// `active`, `inactive`, or `unknown`.
    #[serde(deserialize_with = "null_default")]
    pub validity: String,
    pub publicly_leaked: Option<bool>,
    pub push_protection_bypassed: Option<bool>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    pub assigned_to: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
}

/// One place where a secret was found; `details` varies by `kind`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SecretLocation {
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    pub details: Value,
}

impl SecretLocation {
    pub fn path(&self) -> Option<&str> {
        self.details.get("path").and_then(Value::as_str).filter(|s| !s.is_empty())
    }

    pub fn line(&self) -> Option<u64> {
        self.details.get("start_line").or_else(|| self.details.get("line")).and_then(Value::as_u64)
    }

    pub fn commit(&self) -> Option<&str> {
        self.details.get("commit_sha").and_then(Value::as_str).filter(|s| !s.is_empty())
    }

    pub fn url(&self) -> Option<&str> {
        const KEYS: &[&str] = &[
            "html_url",
            "issue_url",
            "issue_body_url",
            "issue_comment_url",
            "pull_request_url",
            "pull_request_body_url",
            "pull_request_comment_url",
            "pull_request_review_url",
            "pull_request_review_comment_url",
            "discussion_body_url",
            "discussion_comment_url",
            "blob_url",
            "commit_url",
        ];
        KEYS.iter().find_map(|k| self.details.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct QualityRule {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct QualityLocation {
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    #[serde(deserialize_with = "null_default")]
    pub start_line: u64,
}

/// Accepts either a plain string or `{ "text": "..." }` so quality findings stay tolerant of API changes.
fn string_or_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Text {
        Plain(String),
        Obj {
            #[serde(default, deserialize_with = "null_default")]
            text: String,
        },
    }
    Ok(match Option::<Text>::deserialize(deserializer)? {
        None => String::new(),
        Some(Text::Plain(s)) => s,
        Some(Text::Obj { text }) => text,
    })
}

/// A code-quality finding; deserialized tolerantly as the endpoint evolves.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct QualityFinding {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub rule: QualityRule,
    #[serde(deserialize_with = "null_default")]
    pub severity: String,
    #[serde(deserialize_with = "null_default")]
    pub location: QualityLocation,
    #[serde(deserialize_with = "string_or_text")]
    pub message: String,
}

/// Accepts `"1.2.3"` or `{ "identifier": "1.2.3" }` across global and repository advisory responses.
fn opt_version<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Version {
        Plain(String),
        Obj { identifier: Option<String> },
    }
    Ok(match Option::<Version>::deserialize(deserializer)? {
        None => None,
        Some(Version::Plain(s)) => Some(s),
        Some(Version::Obj { identifier }) => identifier,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AdvisoryVulnerability {
    #[serde(deserialize_with = "null_default")]
    pub package: AlertPackage,
    #[serde(deserialize_with = "null_default")]
    pub vulnerable_version_range: String,
    pub patched_versions: Option<String>,
    #[serde(default, deserialize_with = "opt_version")]
    pub first_patched_version: Option<String>,
}

/// A repository or global security advisory.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Advisory {
    #[serde(deserialize_with = "null_default")]
    pub ghsa_id: String,
    pub cve_id: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub summary: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    pub severity: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub author: Option<User>,
    pub publisher: Option<User>,
    pub published_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub cvss: Cvss,
    #[serde(deserialize_with = "null_default")]
    pub cwes: Vec<Cwe>,
    #[serde(deserialize_with = "null_default")]
    pub vulnerabilities: Vec<AdvisoryVulnerability>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(deserialize_with = "null_default")]
    pub credits: Vec<AdvisoryCredit>,
    #[serde(deserialize_with = "null_default")]
    pub collaborating_users: Vec<User>,
    pub private_fork: Option<AdvisoryFork>,
    pub submission: Option<AdvisorySubmission>,
    #[serde(deserialize_with = "null_default")]
    pub references: Vec<String>,
    pub source_code_location: Option<String>,
    #[serde(default, deserialize_with = "epss_opt")]
    pub epss: Option<Epss>,
}

/// Credit entry on an advisory; accepts both global (`user`) and repository (`login`) shapes.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AdvisoryCredit {
    pub user: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
}

impl AdvisoryCredit {
    /// Returns the credited login from either shape.
    pub fn credit_login(&self) -> &str {
        if !self.login.is_empty() { &self.login } else { self.user.as_ref().map(|u| u.login.as_str()).unwrap_or("") }
    }
}

/// Small repository reference for a temporary private fork attached to an advisory.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AdvisoryFork {
    #[serde(deserialize_with = "null_default")]
    pub full_name: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
}

/// Private vulnerability report submission state.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AdvisorySubmission {
    #[serde(deserialize_with = "null_default")]
    pub accepted: bool,
}

/// A comment on a repository security advisory.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AdvisoryComment {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub body: String,
    pub user: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
}

/// Status wrapper for one `security_and_analysis` toggle.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitchStatus {
    #[serde(deserialize_with = "null_default")]
    pub status: String,
}

impl SwitchStatus {
    /// Returns true when the switch status is `"enabled"`.
    pub fn on(&self) -> bool {
        self.status == "enabled"
    }
}

/// Repository `security_and_analysis` switches returned to admins.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecuritySwitches {
    pub secret_scanning: Option<SwitchStatus>,
    pub secret_scanning_push_protection: Option<SwitchStatus>,
    pub secret_scanning_validity_checks: Option<SwitchStatus>,
    pub secret_scanning_non_provider_patterns: Option<SwitchStatus>,
    pub dependabot_security_updates: Option<SwitchStatus>,
    pub code_security: Option<SwitchStatus>,
}

impl SecuritySwitches {
    /// Returns true when the given optional switch is present and `"enabled"`.
    pub fn on(switch: &Option<SwitchStatus>) -> bool {
        switch.as_ref().is_some_and(SwitchStatus::on)
    }
}

/// State of Dependabot automated security fixes for a repository.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct FixesState {
    #[serde(deserialize_with = "null_default")]
    pub enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub paused: bool,
}

/// Simple `{ "enabled": bool }` toggle response.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Enabled {
    #[serde(deserialize_with = "null_default")]
    pub enabled: bool,
}

/// Code scanning default setup or code quality setup state.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ScanSetup {
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub languages: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependabot_alert_roundtrip_and_epss_shapes() {
        let raw = r#"{
            "number": 1,
            "state": "open",
            "dependency": {
                "package": { "ecosystem": "npm", "name": "lodash" },
                "manifest_path": "package-lock.json",
                "scope": "runtime",
                "relationship": "direct"
            },
            "security_advisory": {
                "ghsa_id": "GHSA-35jh-r3h4-6jhm",
                "cve_id": "CVE-2021-23337",
                "summary": "Command Injection in lodash",
                "description": "lodash versions prior to 4.17.21 are vulnerable to Command Injection via template.",
                "severity": "critical",
                "cvss": { "vector_string": "CVSS:3.1/AV:N/AC:L/PR:H/UI:N/S:U/C:H/I:H/A:H", "score": 9.1 },
                "cvss_severities": {
                    "cvss_v3": { "vector_string": "CVSS:3.1/AV:N/AC:L/PR:H/UI:N/S:U/C:H/I:H/A:H", "score": 9.1 },
                    "cvss_v4": { "vector_string": "CVSS:4.0/AV:N/AC:L/AT:N/PR:H/UI:N/VC:H/VI:H/VA:H/SC:N/SI:N/SA:N", "score": 8.7 }
                },
                "epss": [{ "percentage": 0.8742, "percentile": 0.9912 }],
                "cwes": [{ "cwe_id": "CWE-77", "name": "Improper Neutralization of Special Elements" }],
                "references": [{ "url": "https://nvd.nist.gov/vuln/detail/CVE-2021-23337" }]
            },
            "security_vulnerability": {
                "vulnerable_version_range": "< 4.17.21",
                "first_patched_version": { "identifier": "4.17.21" },
                "severity": "critical"
            },
            "created_at": "2026-01-05T10:00:00Z",
            "updated_at": "2026-01-06T12:00:00Z",
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "fixed_at": null,
            "assignees": [{ "id": 1, "login": "mona-dev", "avatar_url": "", "html_url": "", "type": "User" }],
            "html_url": "https://github.com/acme/rocket/security/dependabot/1"
        }"#;

        let alert: DependabotAlert = serde_json::from_str(raw).unwrap();
        assert_eq!(alert.number, 1);
        assert_eq!(alert.dependency.package.name, "lodash");
        assert_eq!(alert.dependency.scope.as_deref(), Some("runtime"));
        assert_eq!(alert.dependency.relationship.as_deref(), Some("direct"));
        assert_eq!(alert.security_advisory.epss, Some(Epss { percentage: 0.8742, percentile: 0.9912 }));
        assert_eq!(alert.security_advisory.cvss_severities.cvss_v4.as_ref().unwrap().score, Some(8.7));
        assert_eq!(alert.security_vulnerability.first_patched_version.as_ref().unwrap().identifier, "4.17.21");
        assert_eq!(alert.assignees.len(), 1);

        let obj_epss = raw.replace(
            r#"[{ "percentage": 0.8742, "percentile": 0.9912 }]"#,
            r#"{ "percentage": 0.8742, "percentile": 0.9912 }"#,
        );
        let alert2: DependabotAlert = serde_json::from_str(&obj_epss).unwrap();
        assert_eq!(alert2.security_advisory.epss, alert.security_advisory.epss);
    }

    #[test]
    fn code_alert_level_and_instance() {
        let raw = r###"{
            "number": 2,
            "state": "open",
            "created_at": "2026-01-07T09:00:00Z",
            "fixed_at": null,
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "rule": {
                "id": "rust/unbounded-derivative",
                "name": "rust/unbounded-derivative",
                "description": "Unbounded derivative gain",
                "full_description": "Division by near-zero dt can spike control output.",
                "severity": "error",
                "security_severity_level": "high",
                "tags": ["security", "external/cwe/cwe-369"],
                "help": "## Recommendation\n\nGuard `dt` before dividing."
            },
            "tool": { "name": "CodeQL", "version": "2.19.1" },
            "most_recent_instance": {
                "ref": "refs/heads/main",
                "state": "open",
                "commit_sha": "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2",
                "message": { "text": "Derivative term divides by dt without floor." },
                "location": {
                    "path": "src/guidance/pid.rs",
                    "start_line": 17,
                    "end_line": 17,
                    "start_column": 33,
                    "end_column": 62
                },
                "classifications": ["source"]
            },
            "assignees": [],
            "html_url": "https://github.com/acme/rocket/security/code-scanning/2"
        }"###;

        let mut alert: CodeAlert = serde_json::from_str(raw).unwrap();
        assert_eq!(alert.level(), "high");
        assert_eq!(alert.most_recent_instance.branch, "refs/heads/main");
        assert_eq!(alert.most_recent_instance.location.path, "src/guidance/pid.rs");
        assert!(alert.rule.help.as_deref().unwrap().contains("Guard `dt`"));

        alert.rule.security_severity_level = None;
        assert_eq!(alert.level(), "error");
    }

    #[test]
    fn secret_alert_drops_secret_and_location_accessors() {
        let raw = r#"{
            "number": 1,
            "state": "open",
            "resolution": null,
            "resolution_comment": null,
            "resolved_at": null,
            "resolved_by": null,
            "secret_type": "github_personal_access_token",
            "secret_type_display_name": "GitHub Personal Access Token",
            "secret": "demo-secret-DO-NOT-STORE-7731",
            "validity": "active",
            "publicly_leaked": false,
            "push_protection_bypassed": false,
            "created_at": "2026-01-08T11:00:00Z",
            "assigned_to": { "id": 3, "login": "ada", "avatar_url": "", "html_url": "", "type": "User" },
            "html_url": "https://github.com/acme/rocket/security/secret-scanning/1"
        }"#;
        let alert: SecretAlert = serde_json::from_str(raw).unwrap();
        assert_eq!(alert.number, 1);
        assert_eq!(alert.validity, "active");
        assert_eq!(alert.assigned_to.as_ref().unwrap().login, "ada");
        assert!(!format!("{alert:?}").contains("DO-NOT-STORE"));

        let commit_loc: SecretLocation = serde_json::from_str(
            r#"{
                "type": "commit",
                "details": {
                    "path": "config/launch_profile.json",
                    "start_line": 4,
                    "commit_sha": "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2",
                    "blob_url": "https://api.github.com/repos/acme/rocket/git/blobs/123"
                }
            }"#,
        )
        .unwrap();
        assert_eq!(commit_loc.path(), Some("config/launch_profile.json"));
        assert_eq!(commit_loc.line(), Some(4));
        assert_eq!(commit_loc.commit(), Some("a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2"));
        assert_eq!(commit_loc.url(), Some("https://api.github.com/repos/acme/rocket/git/blobs/123"));

        let issue_loc: SecretLocation = serde_json::from_str(
            r#"{
                "type": "issue_body",
                "details": {
                    "issue_body_url": "https://api.github.com/repos/acme/rocket/issues/38"
                }
            }"#,
        )
        .unwrap();
        assert_eq!(issue_loc.path(), None);
        assert_eq!(issue_loc.url(), Some("https://api.github.com/repos/acme/rocket/issues/38"));
    }

    #[test]
    fn quality_finding_and_advisory_and_ranks() {
        let finding: QualityFinding = serde_json::from_str(
            r#"{
                "number": 3,
                "state": "open",
                "rule": { "id": "rust/cyclomatic", "name": "High complexity", "description": "Simplify loop." },
                "severity": "warning",
                "location": { "path": "src/engine.rs", "start_line": 31 },
                "message": "Function step has too many branches."
            }"#,
        )
        .unwrap();
        assert_eq!(finding.number, 3);
        assert_eq!(finding.location.path, "src/engine.rs");
        assert_eq!(finding.message, "Function step has too many branches.");

        let adv: Advisory = serde_json::from_str(
            r#"{
                "ghsa_id": "GHSA-aaaa-bbbb-cccc",
                "cve_id": "CVE-2026-0001",
                "summary": "Integer overflow in telemetry frame parser",
                "description": "Crafted frames can wrap the sequence counter.",
                "severity": "high",
                "state": "published",
                "author": { "id": 1, "login": "mona-dev", "avatar_url": "", "html_url": "", "type": "User" },
                "publisher": { "id": 1, "login": "mona-dev", "avatar_url": "", "html_url": "", "type": "User" },
                "published_at": "2026-01-10T08:00:00Z",
                "updated_at": "2026-01-10T08:00:00Z",
                "created_at": "2026-01-09T08:00:00Z",
                "cvss": { "vector_string": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:H/A:H", "score": 8.2 },
                "cwes": [{ "cwe_id": "CWE-190", "name": "Integer Overflow" }],
                "vulnerabilities": [{
                    "package": { "ecosystem": "rust", "name": "acme-rocket" },
                    "vulnerable_version_range": "< 1.4.0",
                    "patched_versions": "1.4.0",
                    "first_patched_version": "1.4.0"
                }],
                "html_url": "https://github.com/acme/rocket/security/advisories/GHSA-aaaa-bbbb-cccc"
            }"#,
        )
        .unwrap();
        assert_eq!(adv.ghsa_id, "GHSA-aaaa-bbbb-cccc");
        assert_eq!(adv.vulnerabilities[0].first_patched_version.as_deref(), Some("1.4.0"));

        assert_eq!(severity_rank("critical"), 4);
        assert_eq!(severity_rank("high"), 3);
        assert_eq!(severity_rank("medium"), 2);
        assert_eq!(severity_rank("moderate"), 2);
        assert_eq!(severity_rank("error"), 2);
        assert_eq!(severity_rank("low"), 1);
        assert_eq!(severity_rank("warning"), 1);
        assert_eq!(severity_rank("note"), 0);
    }
}
