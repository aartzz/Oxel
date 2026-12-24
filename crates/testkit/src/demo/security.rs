//! Demo security alerts, code quality findings and advisories for `acme/rocket`.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use super::{DemoState, code::SHA_HEAD, data, pct_decode_lossy};

const SHA_FEAT: &str = "d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5";

const DEPENDABOT_REASONS: &[&str] = &["fix_started", "inaccurate", "no_bandwidth", "not_used", "tolerable_risk"];
const CODE_REASONS: &[&str] = &["false positive", "won't fix", "used in tests"];
const SECRET_RESOLUTIONS: &[&str] = &["false_positive", "wont_fix", "revoked", "used_in_tests"];
const ADVISORY_STATES: &[&str] = &["published", "closed", "draft", "triage"];
const BYPASS_REASONS: &[&str] = &["false_positive", "used_in_tests", "will_fix_later"];

#[derive(Clone)]
struct RepoSwitches {
    vulnerability_alerts: bool,
    automated_security_fixes: bool,
    automated_security_fixes_paused: bool,
    private_vulnerability_reporting: bool,
    secret_scanning: bool,
    secret_scanning_push_protection: bool,
    secret_scanning_validity_checks: bool,
    secret_scanning_non_provider_patterns: bool,
    code_security: bool,
    code_scanning_default_setup: String,
    code_scanning_languages: Vec<String>,
    code_quality: bool,
    code_quality_languages: Vec<String>,
}

impl RepoSwitches {
    fn defaults_for(repo: &str) -> Self {
        if repo == "acme/website" {
            return Self {
                vulnerability_alerts: false,
                automated_security_fixes: false,
                automated_security_fixes_paused: false,
                private_vulnerability_reporting: false,
                secret_scanning: false,
                secret_scanning_push_protection: false,
                secret_scanning_validity_checks: false,
                secret_scanning_non_provider_patterns: false,
                code_security: false,
                code_scanning_default_setup: "not-configured".into(),
                code_scanning_languages: Vec::new(),
                code_quality: false,
                code_quality_languages: Vec::new(),
            };
        }
        let rocket = repo == "acme/rocket";
        Self {
            vulnerability_alerts: true,
            automated_security_fixes: true,
            automated_security_fixes_paused: false,
            private_vulnerability_reporting: true,
            secret_scanning: true,
            secret_scanning_push_protection: true,
            secret_scanning_validity_checks: rocket,
            secret_scanning_non_provider_patterns: rocket,
            code_security: true,
            code_scanning_default_setup: if rocket { "configured".into() } else { "not-configured".into() },
            code_scanning_languages: if rocket { vec!["rust".into(), "python".into()] } else { Vec::new() },
            code_quality: true,
            code_quality_languages: if rocket { vec!["rust".into(), "python".into()] } else { Vec::new() },
        }
    }

    fn to_json(&self) -> Value {
        let s = |on: bool| json!({ "status": if on { "enabled" } else { "disabled" } });
        json!({
            "secret_scanning": s(self.secret_scanning),
            "secret_scanning_push_protection": s(self.secret_scanning_push_protection),
            "secret_scanning_validity_checks": s(self.secret_scanning_validity_checks),
            "secret_scanning_non_provider_patterns": s(self.secret_scanning_non_provider_patterns),
            "dependabot_security_updates": s(self.automated_security_fixes),
            "code_security": s(self.code_security),
        })
    }
}

pub struct DemoSecurity {
    dependabot: Vec<Value>,
    code: Vec<Value>,
    secrets: Vec<Value>,
    quality: Vec<Value>,
    /// Repository security advisories keyed by `owner/name`.
    repo_advisories: HashMap<String, Vec<Value>>,
    /// Comments on repository advisories keyed by `(owner/name, ghsa_id)`.
    advisory_comments: HashMap<(String, String), Vec<Value>>,
    /// Tracks advisories where a CVE ID has been requested.
    cve_requested: HashSet<(String, String)>,
    /// Per-repository security feature switches.
    switches: HashMap<String, RepoSwitches>,
    /// Recorded push-protection bypass requests.
    push_bypasses: Vec<Value>,
    global_advisories: Vec<Value>,
    /// Tracks requested autofixes by `(repo, alert_number) -> started_at`.
    autofixes: HashMap<(String, u64), String>,
    next_ghsa: u64,
}

/// Adds a default `SECURITY.md` to `acme/rocket` when not already present.
pub fn add_files(files: &mut BTreeMap<String, String>) {
    files.entry("SECURITY.md".into()).or_insert_with(|| {
        "# Security\n\nReport vulnerabilities privately to security@acme.example instead of opening an issue.\n".into()
    });
}

pub fn build_security() -> DemoSecurity {
    let mona = data::user(1, "mona-dev", "Mona Dev", "User");
    let ada = data::user(3, "ada", "Ada Lin", "User");
    let priya = data::user(5, "priya-ops", "Priya Ops", "User");

    let dependabot = vec![
        json!({
            "number": 1,
            "state": "open",
            "dependency": {
                "package": { "ecosystem": "npm", "name": "lodash" },
                "manifest_path": "package-lock.json",
                "scope": "runtime",
                "relationship": "direct",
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
                    "cvss_v4": { "vector_string": "CVSS:4.0/AV:N/AC:L/AT:N/PR:H/UI:N/VC:H/VI:H/VA:H/SC:N/SI:N/SA:N", "score": 8.7 },
                },
                "epss": { "percentage": 0.8742, "percentile": 0.9912 },
                "cwes": [{ "cwe_id": "CWE-77", "name": "Improper Neutralization of Special Elements" }],
                "references": [{ "url": "https://nvd.nist.gov/vuln/detail/CVE-2021-23337" }],
            },
            "security_vulnerability": {
                "vulnerable_version_range": "< 4.17.21",
                "first_patched_version": { "identifier": "4.17.21" },
                "severity": "critical",
            },
            "created_at": data::days_ago(10),
            "updated_at": data::days_ago(2),
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "fixed_at": null,
            "assignees": [mona],
            "html_url": "https://github.com/acme/rocket/security/dependabot/1",
        }),
        json!({
            "number": 2,
            "state": "open",
            "dependency": {
                "package": { "ecosystem": "cargo", "name": "tokio" },
                "manifest_path": "Cargo.lock",
                "scope": "runtime",
                "relationship": "direct",
            },
            "security_advisory": {
                "ghsa_id": "GHSA-2222-tokio-high",
                "cve_id": "CVE-2025-11021",
                "summary": "Unbounded channel growth in tokio runtime",
                "description": "High-rate telemetry producers can exhaust memory when backpressure is bypassed.",
                "severity": "high",
                "cvss": { "vector_string": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H", "score": 7.5 },
                "cvss_severities": {
                    "cvss_v3": { "vector_string": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H", "score": 7.5 },
                    "cvss_v4": null,
                },
                "epss": { "percentage": 0.142, "percentile": 0.885 },
                "cwes": [{ "cwe_id": "CWE-400", "name": "Uncontrolled Resource Consumption" }],
                "references": [{ "url": "https://github.com/advisories/GHSA-2222-tokio-high" }],
            },
            "security_vulnerability": {
                "vulnerable_version_range": "< 1.38.1",
                "first_patched_version": { "identifier": "1.38.1" },
                "severity": "high",
            },
            "created_at": data::days_ago(7),
            "updated_at": data::days_ago(1),
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "fixed_at": null,
            "assignees": [ada],
            "html_url": "https://github.com/acme/rocket/security/dependabot/2",
        }),
        json!({
            "number": 3,
            "state": "open",
            "dependency": {
                "package": { "ecosystem": "cargo", "name": "serde_yaml" },
                "manifest_path": "Cargo.lock",
                "scope": "development",
                "relationship": "transitive",
            },
            "security_advisory": {
                "ghsa_id": "GHSA-3333-yaml-med",
                "cve_id": null,
                "summary": "Stack overflow on deeply nested YAML anchors",
                "description": "Untrusted YAML documents with deeply nested aliases can abort the parser.",
                "severity": "medium",
                "cvss": { "vector_string": "CVSS:3.1/AV:L/AC:L/PR:N/UI:R/S:U/C:N/I:N/A:H", "score": 5.5 },
                "cvss_severities": { "cvss_v3": null, "cvss_v4": null },
                "epss": { "percentage": 0.023, "percentile": 0.51 },
                "cwes": [{ "cwe_id": "CWE-674", "name": "Uncontrolled Recursion" }],
                "references": [{ "url": "https://github.com/advisories/GHSA-3333-yaml-med" }],
            },
            "security_vulnerability": {
                "vulnerable_version_range": "<= 0.9.34",
                "first_patched_version": null,
                "severity": "medium",
            },
            "created_at": data::days_ago(5),
            "updated_at": data::days_ago(3),
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "fixed_at": null,
            "assignees": [],
            "html_url": "https://github.com/acme/rocket/security/dependabot/3",
        }),
        json!({
            "number": 4,
            "state": "dismissed",
            "dependency": {
                "package": { "ecosystem": "npm", "name": "postcss" },
                "manifest_path": "package-lock.json",
                "scope": "development",
                "relationship": "transitive",
            },
            "security_advisory": {
                "ghsa_id": "GHSA-4444-css-low",
                "cve_id": "CVE-2023-44270",
                "summary": "Line return parsing error in PostCSS",
                "description": "External CSS with carriage returns can be misparsed.",
                "severity": "low",
                "cvss": { "vector_string": "CVSS:3.1/AV:N/AC:H/PR:N/UI:N/S:U/C:N/I:L/A:N", "score": 3.7 },
                "cvss_severities": { "cvss_v3": null, "cvss_v4": null },
                "epss": null,
                "cwes": [{ "cwe_id": "CWE-74", "name": "Improper Neutralization of Special Elements" }],
                "references": [{ "url": "https://github.com/advisories/GHSA-4444-css-low" }],
            },
            "security_vulnerability": {
                "vulnerable_version_range": "< 8.4.31",
                "first_patched_version": { "identifier": "8.4.31" },
                "severity": "low",
            },
            "created_at": data::days_ago(14),
            "updated_at": data::days_ago(4),
            "dismissed_at": data::days_ago(4),
            "dismissed_by": ada,
            "dismissed_reason": "tolerable_risk",
            "dismissed_comment": "Only runs during local documentation builds.",
            "fixed_at": null,
            "assignees": [],
            "html_url": "https://github.com/acme/rocket/security/dependabot/4",
        }),
    ];

    let code = vec![
        json!({
            "number": 1,
            "state": "open",
            "created_at": data::days_ago(6),
            "updated_at": data::days_ago(1),
            "fixed_at": null,
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "rule": {
                "id": "rust/unbounded-derivative",
                "name": "rust/unbounded-derivative",
                "description": "Unbounded derivative gain on small dt",
                "full_description": "Dividing by a sub-millisecond dt without clamping can saturate actuator output.",
                "severity": "error",
                "security_severity_level": "high",
                "tags": ["security", "external/cwe/cwe-369"],
                "help": "## Overview\n\nClamp `dt` to a positive minimum floor before computing `(error - self.last_error) / dt`.\n\n```rust\nlet dt = dt.max(1e-4);\n```",
            },
            "tool": { "name": "CodeQL", "version": "2.19.1" },
            "most_recent_instance": {
                "ref": "refs/heads/main",
                "state": "open",
                "commit_sha": SHA_HEAD,
                "message": { "text": "Derivative term divides by unvalidated dt." },
                "location": {
                    "path": "src/guidance/pid.rs",
                    "start_line": 17,
                    "end_line": 17,
                    "start_column": 33,
                    "end_column": 62,
                },
                "classifications": ["source"],
            },
            "assignees": [mona],
            "html_url": "https://github.com/acme/rocket/security/code-scanning/1",
        }),
        json!({
            "number": 2,
            "state": "open",
            "created_at": data::days_ago(5),
            "updated_at": data::days_ago(2),
            "fixed_at": null,
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "rule": {
                "id": "rust/nan-propagation",
                "name": "rust/nan-propagation",
                "description": "NaN pressure input bypasses clamp",
                "full_description": "Floating-point clamp propagates NaN if the pressure sensor drops out.",
                "severity": "warning",
                "security_severity_level": "medium",
                "tags": ["security", "correctness"],
                "help": "## Recommendation\n\nCheck `pressure.is_finite()` at the start of `Engine::step`.",
            },
            "tool": { "name": "CodeQL", "version": "2.19.1" },
            "most_recent_instance": {
                "ref": "refs/heads/main",
                "state": "open",
                "commit_sha": SHA_HEAD,
                "message": { "text": "NaN in pressure flows into throttle calculation." },
                "location": {
                    "path": "src/engine.rs",
                    "start_line": 32,
                    "end_line": 32,
                    "start_column": 5,
                    "end_column": 56,
                },
                "classifications": [],
            },
            "assignees": [ada],
            "html_url": "https://github.com/acme/rocket/security/code-scanning/2",
        }),
        json!({
            "number": 3,
            "state": "open",
            "created_at": data::days_ago(4),
            "updated_at": data::days_ago(3),
            "fixed_at": null,
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "rule": {
                "id": "py/unbounded-stdin-read",
                "name": "py/unbounded-stdin-read",
                "description": "Unbounded JSON load from stdin",
                "full_description": "Reading an arbitrary stream into memory without size limits can exhaust RAM.",
                "severity": "warning",
                "security_severity_level": null,
                "tags": ["maintainability"],
                "help": "## Recommendation\n\nLimit input payload size before calling `json.load`.",
            },
            "tool": { "name": "CodeQL", "version": "2.19.1" },
            "most_recent_instance": {
                "ref": "refs/heads/main",
                "state": "open",
                "commit_sha": SHA_HEAD,
                "message": { "text": "json.load reads all of sys.stdin without a bound." },
                "location": {
                    "path": "scripts/analyze_flight.py",
                    "start_line": 12,
                    "end_line": 12,
                    "start_column": 12,
                    "end_column": 32,
                },
                "classifications": [],
            },
            "assignees": [],
            "html_url": "https://github.com/acme/rocket/security/code-scanning/3",
        }),
        json!({
            "number": 4,
            "state": "fixed",
            "created_at": data::days_ago(12),
            "updated_at": data::days_ago(2),
            "fixed_at": data::days_ago(2),
            "dismissed_at": null,
            "dismissed_by": null,
            "dismissed_reason": null,
            "dismissed_comment": null,
            "rule": {
                "id": "rust/zero-variance-div",
                "name": "rust/zero-variance-div",
                "description": "Potential division by zero in Kalman gain",
                "full_description": "Zero variance and zero noise yields NaN in Kalman1D::update.",
                "severity": "note",
                "security_severity_level": "low",
                "tags": ["correctness"],
                "help": "## Recommendation\n\nEnsure `self.variance + noise > 0.0` before dividing.",
            },
            "tool": { "name": "CodeQL", "version": "2.19.1" },
            "most_recent_instance": {
                "ref": "refs/heads/main",
                "state": "fixed",
                "commit_sha": SHA_HEAD,
                "message": { "text": "Kalman gain denominator can reach zero." },
                "location": {
                    "path": "src/guidance/kalman.rs",
                    "start_line": 8,
                    "end_line": 8,
                    "start_column": 9,
                    "end_column": 61,
                },
                "classifications": [],
            },
            "assignees": [],
            "html_url": "https://github.com/acme/rocket/security/code-scanning/4",
        }),
    ];

    let secrets = vec![
        json!({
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
            "created_at": data::days_ago(3),
            "updated_at": data::days_ago(1),
            "assigned_to": mona,
            "html_url": "https://github.com/acme/rocket/security/secret-scanning/1",
        }),
        json!({
            "number": 2,
            "state": "open",
            "resolution": null,
            "resolution_comment": null,
            "resolved_at": null,
            "resolved_by": null,
            "secret_type": "aws_access_key_id",
            "secret_type_display_name": "AWS Access Key ID",
            "secret": "AKIAIOSFODNN7EXAMPLE",
            "validity": "inactive",
            "publicly_leaked": true,
            "push_protection_bypassed": true,
            "created_at": data::days_ago(6),
            "updated_at": data::days_ago(2),
            "assigned_to": priya,
            "html_url": "https://github.com/acme/rocket/security/secret-scanning/2",
        }),
        json!({
            "number": 3,
            "state": "open",
            "resolution": null,
            "resolution_comment": null,
            "resolved_at": null,
            "resolved_by": null,
            "secret_type": "stripe_live_secret_key",
            "secret_type_display_name": "Stripe Live Secret Key",
            "secret": "sk_live_demo_00000000000000",
            "validity": "unknown",
            "publicly_leaked": false,
            "push_protection_bypassed": false,
            "created_at": data::days_ago(8),
            "updated_at": data::days_ago(5),
            "assigned_to": null,
            "html_url": "https://github.com/acme/rocket/security/secret-scanning/3",
        }),
        json!({
            "number": 4,
            "state": "resolved",
            "resolution": "revoked",
            "resolution_comment": "Rotated webhook token in ops.",
            "resolved_at": data::days_ago(3),
            "resolved_by": priya,
            "secret_type": "slack_incoming_webhook_url",
            "secret_type_display_name": "Slack Incoming Webhook URL",
            "secret": "https://hooks.slack.example/services/T00/B00/XXX",
            "validity": "inactive",
            "publicly_leaked": false,
            "push_protection_bypassed": false,
            "created_at": data::days_ago(11),
            "updated_at": data::days_ago(3),
            "assigned_to": priya,
            "html_url": "https://github.com/acme/rocket/security/secret-scanning/4",
        }),
    ];

    let quality = vec![
        json!({
            "number": 1,
            "state": "open",
            "rule": {
                "id": "rust/missing-default",
                "name": "Missing Default impl",
                "description": "Types with a parameterless `new()` should also implement `Default`.",
            },
            "severity": "warning",
            "location": { "path": "src/telemetry/ring.rs", "start_line": 6 },
            "message": "`Ring::new` has no matching `Default` implementation.",
        }),
        json!({
            "number": 2,
            "state": "open",
            "rule": {
                "id": "rust/magic-number",
                "name": "Unnamed smoothing constant",
                "description": "Extract numeric literals used in control equations to named constants.",
            },
            "severity": "low",
            "location": { "path": "src/engine.rs", "start_line": 37 },
            "message": "Extract smoothing weights `0.25` and `0.75` into a named constant.",
        }),
        json!({
            "number": 3,
            "state": "open",
            "rule": {
                "id": "rust/unbounded-integral",
                "name": "Integral windup",
                "description": "PID integral accumulator should be clamped to avoid windup.",
            },
            "severity": "medium",
            "location": { "path": "src/guidance/pid.rs", "start_line": 16 },
            "message": "`self.integral` grows without bound while actuator is saturated.",
        }),
        json!({
            "number": 4,
            "state": "fixed",
            "rule": {
                "id": "py/broad-input",
                "name": "Unchecked dictionary key",
                "description": "Use `.get()` with a fallback when reading telemetry samples.",
            },
            "severity": "low",
            "location": { "path": "scripts/analyze_flight.py", "start_line": 8 },
            "message": "Key `accel_g` is accessed directly without checking membership.",
        }),
    ];

    let rocket_advisories = vec![
        json!({
            "ghsa_id": "GHSA-r001-draft-0001",
            "cve_id": null,
            "summary": "Unauthenticated telemetry replay on staging rig",
            "description": "Draft notes while confirming whether production builds accept unsigned frames.",
            "severity": "high",
            "state": "draft",
            "author": mona,
            "publisher": null,
            "published_at": null,
            "updated_at": data::hours_ago(4),
            "created_at": data::days_ago(1),
            "cvss": { "vector_string": null, "score": null },
            "cwe_ids": ["CWE-294"],
            "cwes": [{ "cwe_id": "CWE-294", "name": "Authentication Bypass by Capture-replay" }],
            "vulnerabilities": [{
                "package": { "ecosystem": "rust", "name": "acme-rocket" },
                "vulnerable_version_range": "<= 1.4.0",
                "patched_versions": null,
                "first_patched_version": null,
            }],
            "credits": [{ "login": "mona-dev", "type": "remediation_developer" }],
            "collaborating_users": [ada],
            "collaborating_teams": [],
            "private_fork": null,
            "submission": null,
            "html_url": "https://github.com/acme/rocket/security/advisories/GHSA-r001-draft-0001",
        }),
        json!({
            "ghsa_id": "GHSA-r002-triag-0002",
            "cve_id": null,
            "summary": "Malformed packet header triggers panic in decoder",
            "description": "Externally reported crash on zero-length telemetry payload.",
            "severity": "medium",
            "state": "triage",
            "author": ada,
            "publisher": null,
            "published_at": null,
            "updated_at": data::days_ago(2),
            "created_at": data::days_ago(3),
            "cvss": { "vector_string": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:L", "score": 5.3 },
            "cwe_ids": ["CWE-20"],
            "cwes": [{ "cwe_id": "CWE-20", "name": "Improper Input Validation" }],
            "vulnerabilities": [{
                "package": { "ecosystem": "rust", "name": "acme-rocket" },
                "vulnerable_version_range": "< 1.5.0",
                "patched_versions": null,
                "first_patched_version": null,
            }],
            "credits": [{ "login": "ada", "type": "reporter" }],
            "collaborating_users": [],
            "collaborating_teams": [],
            "private_fork": null,
            "submission": { "accepted": false },
            "html_url": "https://github.com/acme/rocket/security/advisories/GHSA-r002-triag-0002",
        }),
        json!({
            "ghsa_id": "GHSA-r003-publi-0003",
            "cve_id": "CVE-2026-1401",
            "summary": "Zero dt division in PID controller",
            "description": "Replay streams with duplicate timestamps caused NaN gimbal commands prior to v1.4.0.",
            "severity": "critical",
            "state": "published",
            "author": mona,
            "publisher": mona,
            "published_at": data::days_ago(5),
            "updated_at": data::days_ago(5),
            "created_at": data::days_ago(9),
            "cvss": { "vector_string": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:H/A:H", "score": 9.1 },
            "cwe_ids": ["CWE-369"],
            "cwes": [{ "cwe_id": "CWE-369", "name": "Divide By Zero" }],
            "vulnerabilities": [{
                "package": { "ecosystem": "rust", "name": "acme-rocket" },
                "vulnerable_version_range": "< 1.4.0",
                "patched_versions": "1.4.0",
                "first_patched_version": "1.4.0",
            }],
            "credits": [{ "login": "mona-dev", "type": "analyst" }],
            "collaborating_users": [],
            "collaborating_teams": [],
            "private_fork": null,
            "submission": null,
            "html_url": "https://github.com/acme/rocket/security/advisories/GHSA-r003-publi-0003",
        }),
        json!({
            "ghsa_id": "GHSA-r004-close-0004",
            "cve_id": null,
            "summary": "Debug log exposes local build path",
            "description": "Closed as non-security informational output in developer builds.",
            "severity": "low",
            "state": "closed",
            "author": priya,
            "publisher": null,
            "published_at": null,
            "updated_at": data::days_ago(12),
            "created_at": data::days_ago(15),
            "cvss": { "vector_string": null, "score": null },
            "cwe_ids": [],
            "cwes": [],
            "vulnerabilities": [],
            "credits": [],
            "collaborating_users": [],
            "collaborating_teams": [],
            "private_fork": null,
            "submission": null,
            "html_url": "https://github.com/acme/rocket/security/advisories/GHSA-r004-close-0004",
        }),
    ];

    let repo_advisories = HashMap::from([("acme/rocket".to_string(), rocket_advisories)]);

    let advisory_comments = HashMap::from([(
        ("acme/rocket".to_string(), "GHSA-r001-draft-0001".to_string()),
        vec![
            json!({
                "id": 9101,
                "body": "Confirmed staging accepts unsigned frames when `TELEMETRY_STRICT` is unset.",
                "user": mona,
                "created_at": data::hours_ago(20),
                "updated_at": data::hours_ago(20),
                "html_url": "https://github.com/acme/rocket/security/advisories/GHSA-r001-draft-0001#advisory-comment-9101",
            }),
            json!({
                "id": 9102,
                "body": "Production builds enforce HMAC verification; preparing a patch to make it mandatory everywhere.",
                "user": ada,
                "created_at": data::hours_ago(6),
                "updated_at": data::hours_ago(6),
                "html_url": "https://github.com/acme/rocket/security/advisories/GHSA-r001-draft-0001#advisory-comment-9102",
            }),
        ],
    )]);

    let global_advisories = build_global_advisories(&mona, &ada, &priya);

    DemoSecurity {
        dependabot,
        code,
        secrets,
        quality,
        repo_advisories,
        advisory_comments,
        cve_requested: HashSet::new(),
        switches: HashMap::new(),
        push_bypasses: Vec::new(),
        global_advisories,
        autofixes: HashMap::new(),
        next_ghsa: 100,
    }
}

struct GlobalAdvSpec<'a> {
    ghsa: &'a str,
    cve: Option<&'a str>,
    kind: &'a str,
    summary: &'a str,
    severity: &'a str,
    score: f64,
    ecosystem: &'a str,
    package: &'a str,
    range: &'a str,
    patched: Option<&'a str>,
    cwe: (&'a str, &'a str),
    epss: Option<(f64, f64)>,
    source: Option<&'a str>,
    days: u64,
}

fn build_global_advisories(mona: &Value, ada: &Value, priya: &Value) -> Vec<Value> {
    let specs = [
        GlobalAdvSpec {
            ghsa: "GHSA-35jh-r3h4-6jhm",
            cve: Some("CVE-2021-23337"),
            kind: "reviewed",
            summary: "Command Injection in lodash",
            severity: "critical",
            score: 9.1,
            ecosystem: "npm",
            package: "lodash",
            range: "< 4.17.21",
            patched: Some("4.17.21"),
            cwe: ("CWE-77", "Command Injection"),
            epss: Some((0.8742, 0.9912)),
            source: Some("https://github.com/lodash/lodash"),
            days: 2,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g002-tokio-high",
            cve: Some("CVE-2025-11021"),
            kind: "reviewed",
            summary: "Unbounded channel growth in tokio",
            severity: "high",
            score: 7.5,
            ecosystem: "rust",
            package: "tokio",
            range: "< 1.38.1",
            patched: Some("1.38.1"),
            cwe: ("CWE-400", "Uncontrolled Resource Consumption"),
            epss: Some((0.142, 0.885)),
            source: Some("https://github.com/tokio-rs/tokio"),
            days: 4,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g003-hyper-high",
            cve: Some("CVE-2025-22104"),
            kind: "reviewed",
            summary: "HTTP/2 header frame flood in hyper",
            severity: "high",
            score: 7.8,
            ecosystem: "rust",
            package: "hyper",
            range: "< 1.4.2",
            patched: Some("1.4.2"),
            cwe: ("CWE-770", "Allocation of Resources Without Limits"),
            epss: Some((0.231, 0.912)),
            source: Some("https://github.com/hyperium/hyper"),
            days: 6,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g004-urllib-med",
            cve: Some("CVE-2025-30112"),
            kind: "reviewed",
            summary: "Proxy-Authorization header leak across redirects in urllib3",
            severity: "medium",
            score: 5.9,
            ecosystem: "pip",
            package: "urllib3",
            range: "< 2.2.3",
            patched: Some("2.2.3"),
            cwe: ("CWE-200", "Exposure of Sensitive Information"),
            epss: Some((0.064, 0.72)),
            source: Some("https://github.com/urllib3/urllib3"),
            days: 9,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g005-golang-crit",
            cve: Some("CVE-2025-40991"),
            kind: "reviewed",
            summary: "TLS handshake memory exhaustion in crypto/tls",
            severity: "critical",
            score: 9.4,
            ecosystem: "go",
            package: "stdlib",
            range: "< 1.23.4",
            patched: Some("1.23.4"),
            cwe: ("CWE-789", "Memory Allocation with Excessive Size Value"),
            epss: Some((0.415, 0.964)),
            source: Some("https://github.com/golang/go"),
            days: 12,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g006-postcss-low",
            cve: Some("CVE-2023-44270"),
            kind: "reviewed",
            summary: "Line return parsing error in PostCSS",
            severity: "low",
            score: 3.7,
            ecosystem: "npm",
            package: "postcss",
            range: "< 8.4.31",
            patched: Some("8.4.31"),
            cwe: ("CWE-74", "Improper Neutralization of Special Elements"),
            epss: Some((0.012, 0.34)),
            source: Some("https://github.com/postcss/postcss"),
            days: 18,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g007-npm-qparse",
            cve: Some("CVE-2026-1007"),
            kind: "reviewed",
            summary: "Prototype pollution in quick-parse-qs",
            severity: "high",
            score: 8.1,
            ecosystem: "npm",
            package: "quick-parse-qs",
            range: "< 2.3.1",
            patched: Some("2.3.1"),
            cwe: ("CWE-1321", "Prototype Pollution"),
            epss: Some((0.185, 0.89)),
            source: Some("https://github.com/example/quick-parse-qs"),
            days: 20,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g008-npm-templ",
            cve: Some("CVE-2026-1008"),
            kind: "reviewed",
            summary: "Cross-site scripting in nano-templater",
            severity: "medium",
            score: 6.1,
            ecosystem: "npm",
            package: "nano-templater",
            range: "< 1.9.4",
            patched: Some("1.9.4"),
            cwe: ("CWE-79", "Cross-site Scripting"),
            epss: Some((0.052, 0.67)),
            source: Some("https://github.com/example/nano-templater"),
            days: 22,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g009-npm-malw",
            cve: None,
            kind: "malware",
            summary: "Malicious postinstall credential exfiltrator in color-chalk-helper",
            severity: "critical",
            score: 9.8,
            ecosystem: "npm",
            package: "color-chalk-helper",
            range: ">= 0",
            patched: None,
            cwe: ("CWE-506", "Embedded Malicious Code"),
            epss: None,
            source: None,
            days: 24,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g010-npm-zipper",
            cve: Some("CVE-2026-1010"),
            kind: "unreviewed",
            summary: "Zip slip path traversal in fast-archive-js",
            severity: "high",
            score: 7.9,
            ecosystem: "npm",
            package: "fast-archive-js",
            range: "< 0.8.2",
            patched: Some("0.8.2"),
            cwe: ("CWE-22", "Path Traversal"),
            epss: Some((0.091, 0.78)),
            source: Some("https://github.com/example/fast-archive-js"),
            days: 26,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g011-pip-yaml",
            cve: Some("CVE-2026-1011"),
            kind: "reviewed",
            summary: "Arbitrary code execution via unsafe loader in pycfg-loader",
            severity: "critical",
            score: 9.6,
            ecosystem: "pip",
            package: "pycfg-loader",
            range: "< 3.1.0",
            patched: Some("3.1.0"),
            cwe: ("CWE-502", "Deserialization of Untrusted Data"),
            epss: Some((0.612, 0.98)),
            source: Some("https://github.com/example/pycfg-loader"),
            days: 28,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g012-pip-auth",
            cve: Some("CVE-2026-1012"),
            kind: "reviewed",
            summary: "JWT signature bypass on empty key in flask-guard-jwt",
            severity: "high",
            score: 8.6,
            ecosystem: "pip",
            package: "flask-guard-jwt",
            range: "< 1.4.5",
            patched: Some("1.4.5"),
            cwe: ("CWE-347", "Improper Verification of Cryptographic Signature"),
            epss: Some((0.311, 0.94)),
            source: Some("https://github.com/example/flask-guard-jwt"),
            days: 30,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g013-pip-malw",
            cve: None,
            kind: "malware",
            summary: "Typosquatting package steals SSH keys in reqeusts-async",
            severity: "critical",
            score: 9.8,
            ecosystem: "pip",
            package: "reqeusts-async",
            range: ">= 0",
            patched: None,
            cwe: ("CWE-506", "Embedded Malicious Code"),
            epss: None,
            source: None,
            days: 32,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g014-pip-csv",
            cve: Some("CVE-2026-1014"),
            kind: "unreviewed",
            summary: "Formula injection in tabular-export-py",
            severity: "low",
            score: 3.5,
            ecosystem: "pip",
            package: "tabular-export-py",
            range: "< 0.6.1",
            patched: Some("0.6.1"),
            cwe: ("CWE-1236", "Improper Neutralization of Formula Elements"),
            epss: Some((0.008, 0.21)),
            source: Some("https://github.com/example/tabular-export-py"),
            days: 34,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g015-rust-buf",
            cve: Some("CVE-2026-1015"),
            kind: "reviewed",
            summary: "Out-of-bounds read in unsafe ring buffer of fast-ringbuf",
            severity: "critical",
            score: 9.1,
            ecosystem: "rust",
            package: "fast-ringbuf",
            range: "< 0.4.3",
            patched: Some("0.4.3"),
            cwe: ("CWE-125", "Out-of-bounds Read"),
            epss: Some((0.204, 0.90)),
            source: Some("https://github.com/example/fast-ringbuf"),
            days: 36,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g016-rust-toml",
            cve: Some("CVE-2026-1016"),
            kind: "reviewed",
            summary: "Stack exhaustion on deeply nested inline tables in mini-toml",
            severity: "medium",
            score: 5.5,
            ecosystem: "rust",
            package: "mini-toml",
            range: "< 0.9.2",
            patched: Some("0.9.2"),
            cwe: ("CWE-674", "Uncontrolled Recursion"),
            epss: Some((0.031, 0.56)),
            source: Some("https://github.com/example/mini-toml"),
            days: 38,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g017-rust-uri",
            cve: Some("CVE-2026-1017"),
            kind: "unreviewed",
            summary: "CRLF injection in redirect header builder of tiny-http-kit",
            severity: "low",
            score: 3.9,
            ecosystem: "rust",
            package: "tiny-http-kit",
            range: "< 1.1.2",
            patched: Some("1.1.2"),
            cwe: ("CWE-93", "CRLF Injection"),
            epss: Some((0.015, 0.39)),
            source: Some("https://github.com/example/tiny-http-kit"),
            days: 40,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g018-go-jwt",
            cve: Some("CVE-2026-1018"),
            kind: "reviewed",
            summary: "Timing side-channel in HMAC verification of go-token-kit",
            severity: "medium",
            score: 5.9,
            ecosystem: "go",
            package: "github.com/example/go-token-kit",
            range: "< 1.7.0",
            patched: Some("1.7.0"),
            cwe: ("CWE-208", "Observable Timing Discrepancy"),
            epss: Some((0.044, 0.63)),
            source: Some("https://github.com/example/go-token-kit"),
            days: 42,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g019-go-proxy",
            cve: Some("CVE-2026-1019"),
            kind: "reviewed",
            summary: "Request smuggling via duplicate Content-Length in edge-proxy-go",
            severity: "high",
            score: 8.2,
            ecosystem: "go",
            package: "github.com/example/edge-proxy-go",
            range: "< 2.0.4",
            patched: Some("2.0.4"),
            cwe: ("CWE-444", "HTTP Request Smuggling"),
            epss: Some((0.276, 0.93)),
            source: Some("https://github.com/example/edge-proxy-go"),
            days: 44,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g020-go-tar",
            cve: Some("CVE-2026-1020"),
            kind: "unreviewed",
            summary: "Symlink escape during archive extraction in go-pack-util",
            severity: "high",
            score: 7.4,
            ecosystem: "go",
            package: "github.com/example/go-pack-util",
            range: "< 0.5.3",
            patched: Some("0.5.3"),
            cwe: ("CWE-59", "Improper Link Resolution"),
            epss: Some((0.088, 0.77)),
            source: Some("https://github.com/example/go-pack-util"),
            days: 46,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g021-mvn-xml",
            cve: Some("CVE-2026-1021"),
            kind: "reviewed",
            summary: "XML external entity injection in com.example:soap-bridge",
            severity: "critical",
            score: 9.3,
            ecosystem: "maven",
            package: "com.example:soap-bridge",
            range: "< 4.2.1",
            patched: Some("4.2.1"),
            cwe: ("CWE-611", "XML External Entity Reference"),
            epss: Some((0.521, 0.97)),
            source: Some("https://github.com/example/soap-bridge"),
            days: 48,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g022-mvn-sql",
            cve: Some("CVE-2026-1022"),
            kind: "reviewed",
            summary: "SQL injection in dynamic sort clause of org.acme:query-dsl",
            severity: "high",
            score: 8.8,
            ecosystem: "maven",
            package: "org.acme:query-dsl",
            range: "< 2.8.0",
            patched: Some("2.8.0"),
            cwe: ("CWE-89", "SQL Injection"),
            epss: Some((0.389, 0.95)),
            source: Some("https://github.com/example/query-dsl"),
            days: 50,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g023-mvn-log",
            cve: Some("CVE-2026-1023"),
            kind: "reviewed",
            summary: "Log forging via unescaped newlines in io.sample:audit-log",
            severity: "low",
            score: 3.1,
            ecosystem: "maven",
            package: "io.sample:audit-log",
            range: "< 1.2.4",
            patched: Some("1.2.4"),
            cwe: ("CWE-117", "Improper Output Neutralization for Logs"),
            epss: Some((0.009, 0.25)),
            source: Some("https://github.com/example/audit-log"),
            days: 52,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g024-rb-rack",
            cve: Some("CVE-2026-1024"),
            kind: "reviewed",
            summary: "ReDoS in multipart boundary parser of rack-stream-upload",
            severity: "high",
            score: 7.5,
            ecosystem: "rubygems",
            package: "rack-stream-upload",
            range: "< 3.0.2",
            patched: Some("3.0.2"),
            cwe: ("CWE-1333", "Inefficient Regular Expression Complexity"),
            epss: Some((0.156, 0.87)),
            source: Some("https://github.com/example/rack-stream-upload"),
            days: 54,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g025-rb-ssrf",
            cve: Some("CVE-2026-1025"),
            kind: "reviewed",
            summary: "Server-side request forgery in webhook-fetcher-rb",
            severity: "medium",
            score: 6.5,
            ecosystem: "rubygems",
            package: "webhook-fetcher-rb",
            range: "< 1.6.3",
            patched: Some("1.6.3"),
            cwe: ("CWE-918", "Server-Side Request Forgery"),
            epss: Some((0.073, 0.74)),
            source: Some("https://github.com/example/webhook-fetcher-rb"),
            days: 56,
        },
        GlobalAdvSpec {
            ghsa: "GHSA-g026-rb-malw",
            cve: None,
            kind: "malware",
            summary: "Backdoored gem exfiltrates bundler credentials in active-support-ext",
            severity: "critical",
            score: 9.8,
            ecosystem: "rubygems",
            package: "active-support-ext",
            range: ">= 0",
            patched: None,
            cwe: ("CWE-506", "Embedded Malicious Code"),
            epss: None,
            source: None,
            days: 58,
        },
    ];
    let users = [mona, ada, priya];
    specs.iter().enumerate().map(|(i, spec)| global_adv(spec, users[i % users.len()])).collect()
}

fn global_adv(spec: &GlobalAdvSpec<'_>, credit_user: &Value) -> Value {
    let at = data::days_ago(spec.days);
    let mut identifiers = vec![json!({ "type": "GHSA", "value": spec.ghsa })];
    let mut references = vec![format!("https://github.com/advisories/{}", spec.ghsa)];
    if let Some(cve) = spec.cve {
        identifiers.push(json!({ "type": "CVE", "value": cve }));
        references.push(format!("https://nvd.nist.gov/vuln/detail/{cve}"));
    }
    if let Some(src) = spec.source {
        references.push(src.to_string());
    }
    let epss = spec.epss.map(|(percentage, percentile)| json!({ "percentage": percentage, "percentile": percentile }));
    json!({
        "ghsa_id": spec.ghsa,
        "cve_id": spec.cve,
        "type": spec.kind,
        "summary": spec.summary,
        "description": format!("{}. Upgrade `{}` to a patched release.", spec.summary, spec.package),
        "severity": spec.severity,
        "state": "published",
        "author": null,
        "publisher": null,
        "published_at": at,
        "updated_at": at,
        "created_at": data::days_ago(spec.days + 2),
        "identifiers": identifiers,
        "references": references,
        "cvss": { "vector_string": null, "score": spec.score },
        "cwes": [{ "cwe_id": spec.cwe.0, "name": spec.cwe.1 }],
        "epss": epss,
        "source_code_location": spec.source,
        "credits": [{ "user": credit_user, "type": "reporter" }],
        "vulnerabilities": [{
            "package": { "ecosystem": spec.ecosystem, "name": spec.package },
            "vulnerable_version_range": spec.range,
            "patched_versions": spec.patched,
            "first_patched_version": spec.patched,
        }],
        "html_url": format!("https://github.com/advisories/{}", spec.ghsa),
    })
}

fn param(query: &str, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    query.split('&').find_map(|p| p.strip_prefix(&prefix)).map(pct_decode_lossy).filter(|v| !v.is_empty())
}

fn csv_param(query: &str, name: &str) -> Vec<String> {
    param(query, name)
        .map(|v| v.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
}

fn matches_csv(wanted: &[String], value: &str) -> bool {
    wanted.is_empty() || wanted.iter().any(|w| w.eq_ignore_ascii_case(value))
}

fn sev_rank(s: &str) -> u8 {
    match s.to_ascii_lowercase().as_str() {
        "critical" => 4,
        "high" => 3,
        "medium" | "moderate" | "error" => 2,
        "low" | "warning" => 1,
        _ => 0,
    }
}

fn sort_and_page(mut items: Vec<Value>, query: &str, key_fn: impl Fn(&Value, &str) -> String) -> Vec<Value> {
    let sort = param(query, "sort").unwrap_or_else(|| "created".into());
    let asc = param(query, "direction").is_some_and(|d| d.eq_ignore_ascii_case("asc"));
    items.sort_by(|a, b| {
        let ord = key_fn(a, &sort).cmp(&key_fn(b, &sort));
        if asc { ord } else { ord.reverse() }
    });
    let per_page = param(query, "per_page").and_then(|n| n.parse::<usize>().ok()).unwrap_or(30).max(1);
    let page = param(query, "page").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).max(1);
    items.into_iter().skip((page - 1) * per_page).take(per_page).collect()
}

fn resolve_user(st: &DemoState, login: &str) -> Value {
    if let Some(u) = st.users.values().find(|u| u["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(login))) {
        return u.clone();
    }
    for list in st.people.values() {
        if let Some(u) = list.iter().find(|u| u["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(login))) {
            return u.clone();
        }
    }
    data::user(900, login, login, "User")
}

fn hide_secret(query: &str) -> bool {
    param(query, "hide_secret").is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

fn format_secret(mut alert: Value, hide: bool) -> Value {
    if hide && let Some(obj) = alert.as_object_mut() {
        obj.remove("secret");
    }
    alert
}

fn strip_rule_help(mut alert: Value) -> Value {
    if let Some(rule) = alert.get_mut("rule").and_then(Value::as_object_mut) {
        rule.remove("help");
    }
    alert
}

fn code_level(alert: &Value) -> &str {
    alert["rule"]["security_severity_level"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| alert["rule"]["severity"].as_str())
        .unwrap_or("")
}

/// Checks whether the repository exists and grants push access (required for security alerts).
fn check_alert_access(st: &DemoState, repo: &str) -> Result<(), (u16, Value)> {
    let Some(info) = st.repos.get(repo) else {
        return Err((404, json!({ "message": "Not Found" })));
    };
    if info["permissions"]["push"].as_bool() != Some(true) {
        return Err((403, json!({ "message": "You are not authorized to perform this operation." })));
    }
    Ok(())
}

/// Checks whether the repository exists and grants admin access (required for security switches).
fn check_admin_access(st: &DemoState, repo: &str) -> Result<(), (u16, Value)> {
    let Some(info) = st.repos.get(repo) else {
        return Err((404, json!({ "message": "Not Found" })));
    };
    if info["permissions"]["admin"].as_bool() != Some(true) {
        return Err((403, json!({ "message": "Must have admin rights to Repository." })));
    }
    Ok(())
}

fn switches_for(sec: &DemoSecurity, repo: &str) -> RepoSwitches {
    sec.switches.get(repo).cloned().unwrap_or_else(|| RepoSwitches::defaults_for(repo))
}

fn switches_mut<'a>(sec: &'a mut DemoSecurity, repo: &str) -> &'a mut RepoSwitches {
    sec.switches.entry(repo.into()).or_insert_with(|| RepoSwitches::defaults_for(repo))
}

/// Answers `GET /repos/{owner}/{name}`, adding `security_and_analysis` for admins.
pub fn get_repo(st: &DemoState, repo: &str) -> Option<(u16, Value)> {
    let mut info = st.repos.get(repo)?.clone();
    if info["permissions"]["admin"].as_bool() == Some(true) {
        info["security_and_analysis"] = switches_for(&st.security, repo).to_json();
    }
    Some((200, info))
}

pub fn handle(
    st: &mut DemoState,
    (method, segs, query, body): (&str, &[&str], &str, &str),
    user: &Value,
) -> Option<(u16, Value)> {
    match (method, segs) {
        ("GET", ["advisories"]) => return Some(list_global_advisories(&st.security, query)),
        ("GET", ["advisories", ghsa]) => {
            return match st.security.global_advisories.iter().find(|a| a["ghsa_id"] == *ghsa) {
                Some(a) => Some((200, a.clone())),
                None => Some((404, json!({ "message": "Not Found" }))),
            };
        }
        _ => {}
    }

    let ["repos", owner, name, rest @ ..] = segs else { return None };
    let repo = format!("{owner}/{name}");
    match (method, rest) {
        ("PATCH", []) => patch_repo_security(st, &repo, body),

        ("GET", ["vulnerability-alerts"]) => Some(get_vuln_alerts(st, &repo)),
        ("PUT", ["vulnerability-alerts"]) => Some(set_vuln_alerts(st, &repo, true)),
        ("DELETE", ["vulnerability-alerts"]) => Some(set_vuln_alerts(st, &repo, false)),

        ("GET", ["automated-security-fixes"]) => Some(get_auto_fixes(st, &repo)),
        ("PUT", ["automated-security-fixes"]) => Some(set_auto_fixes(st, &repo, true)),
        ("DELETE", ["automated-security-fixes"]) => Some(set_auto_fixes(st, &repo, false)),

        ("GET", ["private-vulnerability-reporting"]) => Some(get_private_reporting(st, &repo)),
        ("PUT", ["private-vulnerability-reporting"]) => Some(set_private_reporting(st, &repo, true)),
        ("DELETE", ["private-vulnerability-reporting"]) => Some(set_private_reporting(st, &repo, false)),

        ("GET", ["dependabot", "alerts"]) => Some(list_dependabot(st, &repo, query)),
        ("GET", ["dependabot", "alerts", num]) => Some(get_dependabot(st, &repo, num.parse().ok()?)),
        ("PATCH", ["dependabot", "alerts", num]) => Some(patch_dependabot(st, &repo, num.parse().ok()?, body, user)),

        ("GET", ["code-scanning", "alerts"]) => Some(list_code(st, &repo, query)),
        ("GET", ["code-scanning", "alerts", num]) => Some(get_code(st, &repo, num.parse().ok()?)),
        ("PATCH", ["code-scanning", "alerts", num]) => Some(patch_code(st, &repo, num.parse().ok()?, body, user)),
        ("GET", ["code-scanning", "alerts", num, "instances"]) => Some(code_instances(st, &repo, num.parse().ok()?)),
        ("GET", ["code-scanning", "analyses"]) => Some(code_analyses(st, &repo)),
        ("GET", ["code-scanning", "default-setup"]) => Some(code_default_setup(st, &repo)),
        ("PATCH", ["code-scanning", "default-setup"]) => Some(patch_code_default_setup(st, &repo, body)),
        ("GET", ["code-scanning", "alerts", num, "autofix"]) => Some(get_autofix(st, &repo, num.parse().ok()?)),
        ("POST", ["code-scanning", "alerts", num, "autofix"]) => Some(post_autofix(st, &repo, num.parse().ok()?)),
        ("POST", ["code-scanning", "alerts", num, "autofix", "commits"]) => {
            Some(post_autofix_commit(st, &repo, num.parse().ok()?, body))
        }

        ("GET", ["secret-scanning", "alerts"]) => Some(list_secrets(st, &repo, query)),
        ("GET", ["secret-scanning", "alerts", num]) => Some(get_secret(st, &repo, num.parse().ok()?, query)),
        ("PATCH", ["secret-scanning", "alerts", num]) => {
            Some(patch_secret(st, &repo, num.parse().ok()?, query, body, user))
        }
        ("GET", ["secret-scanning", "alerts", num, "locations"]) => {
            Some(secret_locations(st, &repo, num.parse().ok()?))
        }
        ("POST", ["secret-scanning", "push-protection-bypasses"]) => Some(post_push_bypass(st, &repo, body)),

        ("GET", ["code-quality", "findings"]) => Some(list_quality(st, &repo, query)),
        ("GET", ["code-quality", "setup"]) => Some(quality_setup(st, &repo)),
        ("PATCH", ["code-quality", "setup"]) => Some(patch_quality_setup(st, &repo, body)),

        ("GET", ["security-advisories"]) => Some(list_repo_advisories(st, &repo, query)),
        ("POST", ["security-advisories"]) => Some(create_repo_advisory(st, &repo, body, user, false)),
        ("POST", ["security-advisories", "reports"]) => Some(create_repo_advisory(st, &repo, body, user, true)),
        ("GET", ["security-advisories", ghsa]) => Some(get_repo_advisory(st, &repo, ghsa)),
        ("PATCH", ["security-advisories", ghsa]) => Some(patch_repo_advisory(st, &repo, ghsa, body, user)),
        ("POST", ["security-advisories", ghsa, "cve"]) => Some(request_advisory_cve(st, &repo, ghsa)),
        ("POST", ["security-advisories", ghsa, "forks"]) => Some(create_advisory_fork(st, owner, name, ghsa)),
        ("GET", ["security-advisories", ghsa, "comments"]) => Some(list_advisory_comments(st, &repo, ghsa)),
        ("POST", ["security-advisories", ghsa, "comments"]) => Some(post_advisory_comment(st, &repo, ghsa, body, user)),
        _ => None,
    }
}

fn list_dependabot(st: &DemoState, repo: &str, query: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).vulnerability_alerts {
        return (403, json!({ "message": "Dependabot alerts are disabled for this repository." }));
    }
    if repo != "acme/rocket" {
        return (200, json!([]));
    }
    let states = csv_param(query, "state");
    let severities = csv_param(query, "severity");
    let ecosystems = csv_param(query, "ecosystem");
    let packages = csv_param(query, "package");

    let filtered: Vec<Value> = st
        .security
        .dependabot
        .iter()
        .filter(|a| matches_csv(&states, a["state"].as_str().unwrap_or("")))
        .filter(|a| matches_csv(&severities, a["security_advisory"]["severity"].as_str().unwrap_or("")))
        .filter(|a| matches_csv(&ecosystems, a["dependency"]["package"]["ecosystem"].as_str().unwrap_or("")))
        .filter(|a| matches_csv(&packages, a["dependency"]["package"]["name"].as_str().unwrap_or("")))
        .cloned()
        .collect();

    let paged = sort_and_page(filtered, query, |a, sort| match sort {
        "updated" => a["updated_at"].as_str().unwrap_or("").into(),
        "epss_percentage" => format!("{:010.6}", a["security_advisory"]["epss"]["percentage"].as_f64().unwrap_or(0.0)),
        "severity" => format!("{}", sev_rank(a["security_advisory"]["severity"].as_str().unwrap_or(""))),
        _ => a["created_at"].as_str().unwrap_or("").into(),
    });
    (200, Value::Array(paged))
}

fn get_dependabot(st: &DemoState, repo: &str, num: u64) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).vulnerability_alerts {
        return (403, json!({ "message": "Dependabot alerts are disabled for this repository." }));
    }
    if repo != "acme/rocket" {
        return (404, json!({ "message": "Not Found" }));
    }
    match st.security.dependabot.iter().find(|a| a["number"].as_u64() == Some(num)) {
        Some(a) => (200, a.clone()),
        None => (404, json!({ "message": "Not Found" })),
    }
}

fn patch_dependabot(st: &mut DemoState, repo: &str, num: u64, body: &str, user: &Value) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).vulnerability_alerts {
        return (403, json!({ "message": "Dependabot alerts are disabled for this repository." }));
    }
    if repo != "acme/rocket" {
        return (404, json!({ "message": "Not Found" }));
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    if payload["state"].as_str() == Some("dismissed") {
        let reason = payload["dismissed_reason"].as_str().unwrap_or("");
        if !DEPENDABOT_REASONS.contains(&reason) {
            return (422, json!({ "message": "Invalid dismissed_reason for Dependabot alert." }));
        }
    }
    let resolved_assignees: Option<Vec<Value>> = payload["assignees"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(|l| resolve_user(st, l)).collect());
    let Some(alert) = st.security.dependabot.iter_mut().find(|a| a["number"].as_u64() == Some(num)) else {
        return (404, json!({ "message": "Not Found" }));
    };
    let now = data::now_iso();
    if let Some(state) = payload["state"].as_str() {
        alert["state"] = json!(state);
        if state == "dismissed" {
            alert["dismissed_reason"] = payload["dismissed_reason"].clone();
            alert["dismissed_comment"] = payload.get("dismissed_comment").cloned().unwrap_or(Value::Null);
            alert["dismissed_at"] = json!(now);
            alert["dismissed_by"] = user.clone();
        } else if state == "open" {
            alert["dismissed_reason"] = Value::Null;
            alert["dismissed_comment"] = Value::Null;
            alert["dismissed_at"] = Value::Null;
            alert["dismissed_by"] = Value::Null;
        }
    }
    if let Some(assignees) = resolved_assignees {
        alert["assignees"] = Value::Array(assignees);
    }
    alert["updated_at"] = json!(now);
    (200, alert.clone())
}

fn list_code(st: &DemoState, repo: &str, query: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).code_security {
        return (404, json!({ "message": "no analysis found" }));
    }
    if repo != "acme/rocket" {
        return (200, json!([]));
    }
    let states = csv_param(query, "state");
    let severities = csv_param(query, "severity");
    let filtered: Vec<Value> = st
        .security
        .code
        .iter()
        .filter(|a| {
            let state = a["state"].as_str().unwrap_or("");
            matches_csv(&states, state) || (state != "open" && states.iter().any(|s| s == "closed"))
        })
        .filter(|a| matches_csv(&severities, code_level(a)))
        .cloned()
        .map(strip_rule_help)
        .collect();
    let paged = sort_and_page(filtered, query, |a, sort| match sort {
        "updated" => a["updated_at"].as_str().unwrap_or("").into(),
        "severity" => format!("{}", sev_rank(code_level(a))),
        _ => a["created_at"].as_str().unwrap_or("").into(),
    });
    (200, Value::Array(paged))
}

fn get_code(st: &DemoState, repo: &str, num: u64) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).code_security {
        return (404, json!({ "message": "no analysis found" }));
    }
    if repo != "acme/rocket" {
        return (404, json!({ "message": "Not Found" }));
    }
    match st.security.code.iter().find(|a| a["number"].as_u64() == Some(num)) {
        Some(a) => (200, a.clone()),
        None => (404, json!({ "message": "Not Found" })),
    }
}

fn patch_code(st: &mut DemoState, repo: &str, num: u64, body: &str, user: &Value) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).code_security {
        return (404, json!({ "message": "no analysis found" }));
    }
    if repo != "acme/rocket" {
        return (404, json!({ "message": "Not Found" }));
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    if payload["state"].as_str() == Some("dismissed") {
        let reason = payload["dismissed_reason"].as_str().unwrap_or("");
        if !CODE_REASONS.contains(&reason) {
            return (422, json!({ "message": "Invalid dismissed_reason for code scanning alert." }));
        }
    }
    let resolved_assignees: Option<Vec<Value>> = payload["assignees"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(|l| resolve_user(st, l)).collect());
    let Some(alert) = st.security.code.iter_mut().find(|a| a["number"].as_u64() == Some(num)) else {
        return (404, json!({ "message": "Not Found" }));
    };
    let now = data::now_iso();
    if let Some(state) = payload["state"].as_str() {
        alert["state"] = json!(state);
        if state == "dismissed" {
            alert["dismissed_reason"] = payload["dismissed_reason"].clone();
            alert["dismissed_comment"] = payload.get("dismissed_comment").cloned().unwrap_or(Value::Null);
            alert["dismissed_at"] = json!(now);
            alert["dismissed_by"] = user.clone();
        } else if state == "open" {
            alert["dismissed_reason"] = Value::Null;
            alert["dismissed_comment"] = Value::Null;
            alert["dismissed_at"] = Value::Null;
            alert["dismissed_by"] = Value::Null;
        }
    }
    if let Some(assignees) = resolved_assignees {
        alert["assignees"] = Value::Array(assignees);
    }
    alert["updated_at"] = json!(now);
    (200, alert.clone())
}

fn code_instances(st: &DemoState, repo: &str, num: u64) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).code_security {
        return (404, json!({ "message": "no analysis found" }));
    }
    if repo != "acme/rocket" {
        return (404, json!({ "message": "Not Found" }));
    }
    let Some(alert) = st.security.code.iter().find(|a| a["number"].as_u64() == Some(num)) else {
        return (404, json!({ "message": "Not Found" }));
    };
    let main_inst = alert["most_recent_instance"].clone();
    let mut feat_inst = main_inst.clone();
    feat_inst["ref"] = json!("refs/heads/feat/gimbal-v2");
    feat_inst["commit_sha"] = json!(SHA_FEAT);
    (200, Value::Array(vec![main_inst, feat_inst]))
}

fn code_analyses(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).code_security {
        return (404, json!({ "message": "no analysis found" }));
    }
    if repo != "acme/rocket" {
        return (200, json!([]));
    }
    (
        200,
        json!([{
            "id": 7001,
            "ref": "refs/heads/main",
            "commit_sha": SHA_HEAD,
            "analysis_key": ".github/workflows/ci.yml:codeql",
            "environment": "{\"language\":\"rust\"}",
            "category": "/language:rust",
            "error": "",
            "created_at": data::hours_ago(2),
            "results_count": 4,
            "rules_count": 48,
            "tool": { "name": "CodeQL", "version": "2.19.1" },
        }]),
    )
}

fn code_default_setup(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    let sw = switches_for(&st.security, repo);
    (
        200,
        json!({
            "state": sw.code_scanning_default_setup,
            "languages": sw.code_scanning_languages,
            "query_suite": "default",
            "updated_at": data::days_ago(10),
        }),
    )
}

/// Updates code scanning default setup for an admin.
fn patch_code_default_setup(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin_access(st, repo) {
        return e;
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let Some(state) = payload["state"].as_str().filter(|s| *s == "configured" || *s == "not-configured") else {
        return (422, json!({ "message": "Invalid state for code scanning default setup." }));
    };
    let languages = payload["languages"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
    let run_id = st.next_id();
    let sw = switches_mut(&mut st.security, repo);
    sw.code_scanning_default_setup = state.into();
    sw.code_security = state == "configured";
    if let Some(langs) = languages {
        sw.code_scanning_languages = langs;
    }
    if state == "configured" {
        (
            202,
            json!({ "run_id": run_id, "run_url": format!("https://api.github.com/repos/{repo}/actions/runs/{run_id}") }),
        )
    } else {
        (200, json!({}))
    }
}

fn get_autofix(st: &DemoState, repo: &str, num: u64) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).code_security {
        return (404, json!({ "message": "no analysis found" }));
    }
    match st.security.autofixes.get(&(repo.into(), num)) {
        Some(started_at) => (
            200,
            json!({
                "status": "success",
                "description": "Clamp `dt` to a positive floor before dividing.",
                "started_at": started_at,
            }),
        ),
        None => (404, json!({ "message": "Not Found" })),
    }
}

fn post_autofix(st: &mut DemoState, repo: &str, num: u64) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).code_security {
        return (404, json!({ "message": "no analysis found" }));
    }
    if repo != "acme/rocket" || !st.security.code.iter().any(|a| a["number"].as_u64() == Some(num)) {
        return (404, json!({ "message": "Not Found" }));
    }
    let started_at = data::now_iso();
    st.security.autofixes.insert((repo.into(), num), started_at.clone());
    (202, json!({ "status": "pending", "started_at": started_at }))
}

fn post_autofix_commit(st: &DemoState, repo: &str, num: u64, body: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).code_security {
        return (404, json!({ "message": "no analysis found" }));
    }
    if repo != "acme/rocket" || !st.security.code.iter().any(|a| a["number"].as_u64() == Some(num)) {
        return (404, json!({ "message": "Not Found" }));
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let target_ref =
        payload["target_ref"].as_str().map(str::to_string).unwrap_or_else(|| format!("refs/heads/autofix/{num}"));
    (201, json!({ "target_ref": target_ref, "sha": SHA_FEAT }))
}

fn list_secrets(st: &DemoState, repo: &str, query: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).secret_scanning {
        return (404, json!({ "message": "Secret scanning is disabled on this repository." }));
    }
    if repo != "acme/rocket" {
        return (200, json!([]));
    }
    let states = csv_param(query, "state");
    let hide = hide_secret(query);
    let filtered: Vec<Value> = st
        .security
        .secrets
        .iter()
        .filter(|a| matches_csv(&states, a["state"].as_str().unwrap_or("")))
        .cloned()
        .map(|a| format_secret(a, hide))
        .collect();
    let paged = sort_and_page(filtered, query, |a, sort| match sort {
        "updated" => a["updated_at"].as_str().unwrap_or("").into(),
        _ => a["created_at"].as_str().unwrap_or("").into(),
    });
    (200, Value::Array(paged))
}

fn get_secret(st: &DemoState, repo: &str, num: u64, query: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).secret_scanning {
        return (404, json!({ "message": "Secret scanning is disabled on this repository." }));
    }
    if repo != "acme/rocket" {
        return (404, json!({ "message": "Not Found" }));
    }
    match st.security.secrets.iter().find(|a| a["number"].as_u64() == Some(num)) {
        Some(a) => (200, format_secret(a.clone(), hide_secret(query))),
        None => (404, json!({ "message": "Not Found" })),
    }
}

fn patch_secret(st: &mut DemoState, repo: &str, num: u64, query: &str, body: &str, user: &Value) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).secret_scanning {
        return (404, json!({ "message": "Secret scanning is disabled on this repository." }));
    }
    if repo != "acme/rocket" {
        return (404, json!({ "message": "Not Found" }));
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    if payload["state"].as_str() == Some("resolved") {
        let resolution = payload["resolution"].as_str().unwrap_or("");
        if !SECRET_RESOLUTIONS.contains(&resolution) {
            return (422, json!({ "message": "Invalid resolution for secret scanning alert." }));
        }
    }
    let assigned_to = payload.get("assignee").map(|v| match v.as_str() {
        Some(login) => resolve_user(st, login),
        None => Value::Null,
    });
    let Some(alert) = st.security.secrets.iter_mut().find(|a| a["number"].as_u64() == Some(num)) else {
        return (404, json!({ "message": "Not Found" }));
    };
    let now = data::now_iso();
    if let Some(state) = payload["state"].as_str() {
        alert["state"] = json!(state);
        if state == "resolved" {
            alert["resolution"] = payload["resolution"].clone();
            alert["resolution_comment"] = payload.get("resolution_comment").cloned().unwrap_or(Value::Null);
            alert["resolved_at"] = json!(now);
            alert["resolved_by"] = user.clone();
        } else if state == "open" {
            alert["resolution"] = Value::Null;
            alert["resolution_comment"] = Value::Null;
            alert["resolved_at"] = Value::Null;
            alert["resolved_by"] = Value::Null;
        }
    }
    if let Some(assignee) = assigned_to {
        alert["assigned_to"] = assignee;
    }
    alert["updated_at"] = json!(now);
    (200, format_secret(alert.clone(), hide_secret(query)))
}

fn secret_locations(st: &DemoState, repo: &str, num: u64) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if !switches_for(&st.security, repo).secret_scanning {
        return (404, json!({ "message": "Secret scanning is disabled on this repository." }));
    }
    if repo != "acme/rocket" || !st.security.secrets.iter().any(|a| a["number"].as_u64() == Some(num)) {
        return (404, json!({ "message": "Not Found" }));
    }
    (
        200,
        json!([
            {
                "type": "commit",
                "details": {
                    "path": "config/launch_profile.json",
                    "start_line": 4,
                    "end_line": 4,
                    "start_column": 1,
                    "end_column": 42,
                    "blob_sha": "9988776655443322110099887766554433221100",
                    "commit_sha": SHA_HEAD,
                    "blob_url": format!("https://api.github.com/repos/acme/rocket/git/blobs/{SHA_HEAD}"),
                    "commit_url": format!("https://api.github.com/repos/acme/rocket/commits/{SHA_HEAD}"),
                },
            },
            {
                "type": "issue_body",
                "details": {
                    "issue_body_url": "https://api.github.com/repos/acme/rocket/issues/38",
                },
            },
        ]),
    )
}

fn list_quality(st: &DemoState, repo: &str, query: &str) -> (u16, Value) {
    if !st.repos.contains_key(repo) || !switches_for(&st.security, repo).code_quality {
        return (404, json!({ "message": "Not Found" }));
    }
    if repo != "acme/rocket" {
        return (200, json!([]));
    }
    let states = csv_param(query, "state");
    let severities = csv_param(query, "severity");
    let filtered: Vec<Value> = st
        .security
        .quality
        .iter()
        .filter(|f| matches_csv(&states, f["state"].as_str().unwrap_or("")))
        .filter(|f| matches_csv(&severities, f["severity"].as_str().unwrap_or("")))
        .cloned()
        .collect();
    let paged = sort_and_page(filtered, query, |f, sort| match sort {
        "severity" => format!("{}", sev_rank(f["severity"].as_str().unwrap_or(""))),
        _ => format!("{:06}", f["number"].as_u64().unwrap_or(0)),
    });
    (200, Value::Array(paged))
}

fn quality_setup(st: &DemoState, repo: &str) -> (u16, Value) {
    if !st.repos.contains_key(repo) {
        return (404, json!({ "message": "Not Found" }));
    }
    let sw = switches_for(&st.security, repo);
    let state = if sw.code_quality { "enabled" } else { "disabled" };
    (200, json!({ "state": state, "enabled": sw.code_quality, "languages": sw.code_quality_languages }))
}

/// Updates code quality setup for an admin.
fn patch_quality_setup(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin_access(st, repo) {
        return e;
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let enabled = match payload["state"].as_str() {
        Some("enabled" | "configured") => true,
        Some("disabled" | "not-configured") => false,
        _ => return (422, json!({ "message": "Invalid state for code quality setup." })),
    };
    let languages = payload["languages"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
    let sw = switches_mut(&mut st.security, repo);
    sw.code_quality = enabled;
    if let Some(langs) = languages {
        sw.code_quality_languages = langs;
    }
    let state = if sw.code_quality { "enabled" } else { "disabled" };
    (200, json!({ "state": state, "enabled": sw.code_quality, "languages": sw.code_quality_languages }))
}

/// Handles `PATCH /repos/{o}/{r}` only when the body contains `security_and_analysis`.
fn patch_repo_security(st: &mut DemoState, repo: &str, body: &str) -> Option<(u16, Value)> {
    let payload: Value = serde_json::from_str(body).ok()?;
    let saa = payload.get("security_and_analysis")?;
    if let Err(e) = check_admin_access(st, repo) {
        return Some(e);
    }
    let Some(obj) = saa.as_object() else {
        return Some((422, json!({ "message": "security_and_analysis must be an object." })));
    };
    let mut next = switches_for(&st.security, repo);
    let parse_status = |key: &str| -> Result<Option<bool>, (u16, Value)> {
        let Some(v) = obj.get(key) else { return Ok(None) };
        match v["status"].as_str() {
            Some("enabled") => Ok(Some(true)),
            Some("disabled") => Ok(Some(false)),
            _ => Err((422, json!({ "message": format!("Invalid status for {key}.") }))),
        }
    };
    let ss = match parse_status("secret_scanning") {
        Ok(v) => v,
        Err(e) => return Some(e),
    };
    let pp = match parse_status("secret_scanning_push_protection") {
        Ok(v) => v,
        Err(e) => return Some(e),
    };
    let vc = match parse_status("secret_scanning_validity_checks") {
        Ok(v) => v,
        Err(e) => return Some(e),
    };
    let np = match parse_status("secret_scanning_non_provider_patterns") {
        Ok(v) => v,
        Err(e) => return Some(e),
    };
    let dep = match parse_status("dependabot_security_updates") {
        Ok(v) => v,
        Err(e) => return Some(e),
    };
    let cs = match parse_status("code_security") {
        Ok(v) => v,
        Err(e) => return Some(e),
    };
    if let Some(v) = ss {
        next.secret_scanning = v;
        if !v && pp.is_none() {
            next.secret_scanning_push_protection = false;
        }
    }
    if let Some(v) = pp {
        next.secret_scanning_push_protection = v;
    }
    if next.secret_scanning_push_protection && !next.secret_scanning {
        return Some((
            422,
            json!({ "message": "Secret scanning push protection cannot be enabled when secret scanning is disabled." }),
        ));
    }
    if let Some(v) = vc {
        next.secret_scanning_validity_checks = v;
    }
    if let Some(v) = np {
        next.secret_scanning_non_provider_patterns = v;
    }
    if let Some(v) = dep {
        next.automated_security_fixes = v;
    }
    if let Some(v) = cs {
        next.code_security = v;
    }
    st.security.switches.insert(repo.into(), next);
    get_repo(st, repo)
}

fn get_vuln_alerts(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin_access(st, repo) {
        return e;
    }
    if switches_for(&st.security, repo).vulnerability_alerts {
        (204, json!({}))
    } else {
        (404, json!({ "message": "Vulnerability alerts are disabled for this repository." }))
    }
}

fn set_vuln_alerts(st: &mut DemoState, repo: &str, on: bool) -> (u16, Value) {
    if let Err(e) = check_admin_access(st, repo) {
        return e;
    }
    let sw = switches_mut(&mut st.security, repo);
    sw.vulnerability_alerts = on;
    if !on {
        sw.automated_security_fixes = false;
    }
    (204, json!({}))
}

fn get_auto_fixes(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin_access(st, repo) {
        return e;
    }
    let sw = switches_for(&st.security, repo);
    (200, json!({ "enabled": sw.automated_security_fixes, "paused": sw.automated_security_fixes_paused }))
}

fn set_auto_fixes(st: &mut DemoState, repo: &str, on: bool) -> (u16, Value) {
    if let Err(e) = check_admin_access(st, repo) {
        return e;
    }
    if on && !switches_for(&st.security, repo).vulnerability_alerts {
        return (422, json!({ "message": "Vulnerability alerts must be enabled to enable automated security fixes." }));
    }
    switches_mut(&mut st.security, repo).automated_security_fixes = on;
    (204, json!({}))
}

fn get_private_reporting(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin_access(st, repo) {
        return e;
    }
    let sw = switches_for(&st.security, repo);
    (200, json!({ "enabled": sw.private_vulnerability_reporting }))
}

fn set_private_reporting(st: &mut DemoState, repo: &str, on: bool) -> (u16, Value) {
    if let Err(e) = check_admin_access(st, repo) {
        return e;
    }
    switches_mut(&mut st.security, repo).private_vulnerability_reporting = on;
    (204, json!({}))
}

/// Records a secret-scanning push-protection bypass when placeholder and reason are valid.
fn post_push_bypass(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let reason = payload["reason"].as_str().unwrap_or("");
    if !BYPASS_REASONS.contains(&reason) {
        return (422, json!({ "message": "Invalid reason for push protection bypass." }));
    }
    let placeholder_id = payload["placeholder_id"].as_str().unwrap_or("");
    if !placeholder_id.starts_with('2') {
        return (404, json!({ "message": "Not Found" }));
    }
    let reply = json!({
        "reason": reason,
        "expire_at": data::now_iso(),
        "token_type": "github_personal_access_token",
    });
    st.security.push_bypasses.push(json!({ "repo": repo, "placeholder_id": placeholder_id, "bypass": reply }));
    (200, reply)
}

fn cwes_from_ids(ids: &[String]) -> Value {
    Value::Array(ids.iter().map(|id| json!({ "cwe_id": id, "name": "" })).collect())
}

fn list_repo_advisories(st: &DemoState, repo: &str, query: &str) -> (u16, Value) {
    if !st.repos.contains_key(repo) {
        return (404, json!({ "message": "Not Found" }));
    }
    let Some(list) = st.security.repo_advisories.get(repo) else {
        return (200, json!([]));
    };
    let states = csv_param(query, "state");
    let severities = csv_param(query, "severity");
    let filtered: Vec<Value> = list
        .iter()
        .filter(|a| matches_csv(&states, a["state"].as_str().unwrap_or("")))
        .filter(|a| matches_csv(&severities, a["severity"].as_str().unwrap_or("")))
        .cloned()
        .collect();
    let paged = sort_and_page(filtered, query, |a, sort| match sort {
        "updated" => a["updated_at"].as_str().unwrap_or("").into(),
        "published" => a["published_at"].as_str().unwrap_or("").into(),
        "severity" => format!("{}", sev_rank(a["severity"].as_str().unwrap_or(""))),
        _ => a["created_at"].as_str().unwrap_or("").into(),
    });
    (200, Value::Array(paged))
}

fn get_repo_advisory(st: &DemoState, repo: &str, ghsa: &str) -> (u16, Value) {
    if !st.repos.contains_key(repo) {
        return (404, json!({ "message": "Not Found" }));
    }
    match st.security.repo_advisories.get(repo).and_then(|list| list.iter().find(|a| a["ghsa_id"] == ghsa)) {
        Some(a) => (200, a.clone()),
        None => (404, json!({ "message": "Not Found" })),
    }
}

/// Creates a draft repository advisory or a private vulnerability report (`is_report = true`).
fn create_repo_advisory(st: &mut DemoState, repo: &str, body: &str, user: &Value, is_report: bool) -> (u16, Value) {
    if is_report {
        if !st.repos.contains_key(repo) {
            return (404, json!({ "message": "Not Found" }));
        }
        if !switches_for(&st.security, repo).private_vulnerability_reporting {
            return (403, json!({ "message": "Private vulnerability reporting is disabled for this repository." }));
        }
    } else if let Err(e) = check_alert_access(st, repo) {
        return e;
    }

    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let summary = payload["summary"].as_str().unwrap_or("").trim();
    let description = payload["description"].as_str().unwrap_or("").trim();
    let Some(vulns) = payload["vulnerabilities"].as_array() else {
        return (422, json!({ "message": "vulnerabilities must be an array." }));
    };
    if summary.is_empty() || description.is_empty() {
        return (422, json!({ "message": "summary and description are required." }));
    }
    let severity = payload["severity"].as_str().filter(|s| !s.is_empty());
    let cvss_vec = payload["cvss_vector_string"].as_str().filter(|s| !s.is_empty());
    if severity.is_some() && cvss_vec.is_some() {
        return (422, json!({ "message": "Cannot specify both severity and cvss_vector_string." }));
    }

    let cwe_ids: Vec<String> = payload["cwe_ids"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let collaborating_users: Vec<Value> = payload["collaborating_users"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(|l| resolve_user(st, l)).collect())
        .unwrap_or_default();
    let collaborating_teams = payload.get("collaborating_teams").and_then(Value::as_array).cloned().unwrap_or_default();
    let credits = payload.get("credits").and_then(Value::as_array).cloned().unwrap_or_default();

    st.security.next_ghsa += 1;
    let n = st.security.next_ghsa;
    let ghsa = format!("GHSA-r{n:03}-demo-{n:04}");
    let now = data::now_iso();
    let cvss_score = cvss_vec.map(|_| 7.5);
    let adv = json!({
        "ghsa_id": ghsa,
        "cve_id": payload.get("cve_id").and_then(Value::as_str),
        "summary": summary,
        "description": description,
        "severity": severity,
        "state": if is_report { "triage" } else { "draft" },
        "author": user,
        "publisher": null,
        "published_at": null,
        "updated_at": now,
        "created_at": now,
        "cvss": { "vector_string": cvss_vec, "score": cvss_score },
        "cwe_ids": cwe_ids,
        "cwes": cwes_from_ids(&cwe_ids),
        "vulnerabilities": vulns,
        "credits": credits,
        "collaborating_users": collaborating_users,
        "collaborating_teams": collaborating_teams,
        "private_fork": null,
        "submission": if is_report { json!({ "accepted": false }) } else { Value::Null },
        "html_url": format!("https://github.com/{repo}/security/advisories/{ghsa}"),
    });
    st.security.repo_advisories.entry(repo.into()).or_default().push(adv.clone());
    (201, adv)
}

/// Updates an existing repository security advisory.
fn patch_repo_advisory(st: &mut DemoState, repo: &str, ghsa: &str, body: &str, user: &Value) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let severity = payload["severity"].as_str().filter(|s| !s.is_empty());
    let cvss_vec = payload["cvss_vector_string"].as_str().filter(|s| !s.is_empty());
    if severity.is_some() && cvss_vec.is_some() {
        return (422, json!({ "message": "Cannot specify both severity and cvss_vector_string." }));
    }
    if let Some(state) = payload["state"].as_str()
        && !ADVISORY_STATES.contains(&state)
    {
        return (422, json!({ "message": "Invalid state for repository advisory." }));
    }
    let collab_users: Option<Vec<Value>> = payload["collaborating_users"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(|l| resolve_user(st, l)).collect());

    let Some(adv) =
        st.security.repo_advisories.get_mut(repo).and_then(|list| list.iter_mut().find(|a| a["ghsa_id"] == ghsa))
    else {
        return (404, json!({ "message": "Not Found" }));
    };

    if payload["state"].as_str() == Some("published") {
        let empty = payload
            .get("vulnerabilities")
            .and_then(Value::as_array)
            .or_else(|| adv["vulnerabilities"].as_array())
            .is_none_or(Vec::is_empty);
        if empty {
            return (422, json!({ "message": "Cannot publish an advisory without at least one vulnerability." }));
        }
    }

    for field in ["summary", "description", "cve_id", "vulnerabilities", "credits", "collaborating_teams"] {
        if let Some(val) = payload.get(field) {
            adv[field] = val.clone();
        }
    }
    if payload.get("severity").is_some() {
        adv["severity"] = payload["severity"].clone();
    }
    if let Some(vec_str) = payload.get("cvss_vector_string") {
        let score = vec_str.as_str().filter(|s| !s.is_empty()).map(|_| 7.5);
        adv["cvss"] = json!({ "vector_string": vec_str, "score": score });
    }
    if let Some(arr) = payload["cwe_ids"].as_array() {
        let ids: Vec<String> = arr.iter().filter_map(Value::as_str).map(str::to_string).collect();
        adv["cwe_ids"] = json!(ids);
        adv["cwes"] = cwes_from_ids(&ids);
    }
    if let Some(users) = collab_users {
        adv["collaborating_users"] = Value::Array(users);
    }
    let now = data::now_iso();
    if let Some(state) = payload["state"].as_str() {
        adv["state"] = json!(state);
        if state == "published" {
            if adv["published_at"].is_null() {
                adv["published_at"] = json!(now);
            }
            adv["publisher"] = user.clone();
        }
    }
    adv["updated_at"] = json!(now);
    (200, adv.clone())
}

/// Requests a CVE identifier for a repository advisory.
fn request_advisory_cve(st: &mut DemoState, repo: &str, ghsa: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    let Some(adv) = st.security.repo_advisories.get(repo).and_then(|list| list.iter().find(|a| a["ghsa_id"] == ghsa))
    else {
        return (404, json!({ "message": "Not Found" }));
    };
    if adv["cve_id"].as_str().is_some_and(|s| !s.is_empty()) {
        return (422, json!({ "message": "Advisory already has a CVE ID." }));
    }
    st.security.cve_requested.insert((repo.into(), ghsa.into()));
    (202, json!({}))
}

/// Creates a temporary private fork attached to a repository advisory.
fn create_advisory_fork(st: &mut DemoState, owner: &str, name: &str, ghsa: &str) -> (u16, Value) {
    let repo = format!("{owner}/{name}");
    if let Err(e) = check_alert_access(st, &repo) {
        return e;
    }
    let exists = st.security.repo_advisories.get(&repo).is_some_and(|list| list.iter().any(|a| a["ghsa_id"] == ghsa));
    if !exists {
        return (404, json!({ "message": "Not Found" }));
    }
    let id = st.next_id();
    let slug = ghsa.to_ascii_lowercase();
    let fork_name = format!("{name}-ghsa-{slug}");
    let full_name = format!("{owner}/{fork_name}");
    let fork = json!({
        "id": id,
        "name": fork_name,
        "full_name": full_name,
        "private": true,
        "html_url": format!("https://github.com/{full_name}"),
        "default_branch": "main",
    });
    if let Some(adv) =
        st.security.repo_advisories.get_mut(&repo).and_then(|list| list.iter_mut().find(|a| a["ghsa_id"] == ghsa))
    {
        adv["private_fork"] = fork.clone();
        adv["updated_at"] = json!(data::now_iso());
    }
    (202, fork)
}

fn list_advisory_comments(st: &DemoState, repo: &str, ghsa: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    let exists = st.security.repo_advisories.get(repo).is_some_and(|list| list.iter().any(|a| a["ghsa_id"] == ghsa));
    if !exists {
        return (404, json!({ "message": "Not Found" }));
    }
    let comments = st.security.advisory_comments.get(&(repo.into(), ghsa.into())).cloned().unwrap_or_default();
    (200, Value::Array(comments))
}

fn post_advisory_comment(st: &mut DemoState, repo: &str, ghsa: &str, body: &str, user: &Value) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    let exists = st.security.repo_advisories.get(repo).is_some_and(|list| list.iter().any(|a| a["ghsa_id"] == ghsa));
    if !exists {
        return (404, json!({ "message": "Not Found" }));
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let text = payload["body"].as_str().unwrap_or("").trim();
    if text.is_empty() {
        return (422, json!({ "message": "Comment body is required." }));
    }
    let id = st.next_id();
    let now = data::now_iso();
    let comment = json!({
        "id": id,
        "body": text,
        "user": user,
        "created_at": now,
        "updated_at": now,
        "html_url": format!("https://github.com/{repo}/security/advisories/{ghsa}#advisory-comment-{id}"),
    });
    st.security.advisory_comments.entry((repo.into(), ghsa.into())).or_default().push(comment.clone());
    (201, comment)
}

fn list_global_advisories(sec: &DemoSecurity, query: &str) -> (u16, Value) {
    let ecosystems = csv_param(query, "ecosystem");
    let severities = csv_param(query, "severity");
    let affects = csv_param(query, "affects");
    let packages = csv_param(query, "package");
    let ghsa_ids = csv_param(query, "ghsa_id");
    let cve_ids = csv_param(query, "cve_id");
    let types = csv_param(query, "type");
    let filtered: Vec<Value> = sec
        .global_advisories
        .iter()
        .filter(|a| matches_csv(&severities, a["severity"].as_str().unwrap_or("")))
        .filter(|a| matches_csv(&ghsa_ids, a["ghsa_id"].as_str().unwrap_or("")))
        .filter(|a| cve_ids.is_empty() || a["cve_id"].as_str().is_some_and(|c| matches_csv(&cve_ids, c)))
        .filter(|a| matches_csv(&types, a["type"].as_str().unwrap_or("")))
        .filter(|a| {
            ecosystems.is_empty()
                || a["vulnerabilities"].as_array().is_some_and(|vs| {
                    vs.iter().any(|v| matches_csv(&ecosystems, v["package"]["ecosystem"].as_str().unwrap_or("")))
                })
        })
        .filter(|a| {
            (affects.is_empty() && packages.is_empty())
                || a["vulnerabilities"].as_array().is_some_and(|vs| {
                    vs.iter().any(|v| {
                        let name = v["package"]["name"].as_str().unwrap_or("");
                        (!affects.is_empty() && matches_csv(&affects, name))
                            || (!packages.is_empty() && matches_csv(&packages, name))
                    })
                })
        })
        .cloned()
        .collect();
    let paged = sort_and_page(filtered, query, |a, sort| match sort {
        "updated" => a["updated_at"].as_str().unwrap_or("").into(),
        "severity" => format!("{}", sev_rank(a["severity"].as_str().unwrap_or(""))),
        _ => a["published_at"].as_str().unwrap_or("").into(),
    });
    (200, Value::Array(paged))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::start_on;

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into()
    }

    fn get(a: &ureq::Agent, url: &str) -> (u16, Value) {
        let mut r = a.get(url).header("Authorization", "Bearer demo-1").call().unwrap();
        (r.status().as_u16(), serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap())
    }

    fn patch(a: &ureq::Agent, url: &str, body: Value) -> (u16, Value) {
        let mut r = a.patch(url).header("Authorization", "Bearer demo-1").send(body.to_string()).unwrap();
        (r.status().as_u16(), serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap())
    }

    fn post(a: &ureq::Agent, url: &str, body: Value) -> (u16, Value) {
        let mut r = a.post(url).header("Authorization", "Bearer demo-1").send(body.to_string()).unwrap();
        let text = r.body_mut().read_to_string().unwrap();
        (r.status().as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn put(a: &ureq::Agent, url: &str, body: Value) -> (u16, Value) {
        let mut r = a.put(url).header("Authorization", "Bearer demo-1").send(body.to_string()).unwrap();
        let text = r.body_mut().read_to_string().unwrap();
        (r.status().as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn delete(a: &ureq::Agent, url: &str) -> (u16, Value) {
        let mut r = a.delete(url).header("Authorization", "Bearer demo-1").call().unwrap();
        let text = r.body_mut().read_to_string().unwrap();
        (r.status().as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn get_opt(a: &ureq::Agent, url: &str) -> (u16, Value) {
        let mut r = a.get(url).header("Authorization", "Bearer demo-1").call().unwrap();
        let text = r.body_mut().read_to_string().unwrap();
        (r.status().as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    #[test]
    fn switched_off_and_no_rights_and_empty_repo() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // No push permission: linus-k/orbit.
        for kind in ["dependabot/alerts", "code-scanning/alerts", "secret-scanning/alerts"] {
            let (s, err) = get(&a, &format!("{base}/repos/linus-k/orbit/{kind}"));
            assert_eq!(s, 403);
            assert_eq!(err["message"], "You are not authorized to perform this operation.");
        }

        // Everything switched off on acme/website.
        let (s, err) = get(&a, &format!("{base}/repos/acme/website/dependabot/alerts"));
        assert_eq!((s, err["message"].as_str()), (403, Some("Dependabot alerts are disabled for this repository.")));
        let (s, err) = get(&a, &format!("{base}/repos/acme/website/code-scanning/alerts"));
        assert_eq!((s, err["message"].as_str()), (404, Some("no analysis found")));
        let (s, err) = get(&a, &format!("{base}/repos/acme/website/secret-scanning/alerts"));
        assert_eq!((s, err["message"].as_str()), (404, Some("Secret scanning is disabled on this repository.")));
        let (s, _) = get(&a, &format!("{base}/repos/acme/website/code-quality/findings"));
        assert_eq!(s, 404);

        // Other known repo with push: empty lists.
        for kind in ["dependabot/alerts", "code-scanning/alerts", "secret-scanning/alerts", "code-quality/findings"] {
            let (s, list) = get(&a, &format!("{base}/repos/moonbase/api/{kind}"));
            assert_eq!((s, list.as_array().unwrap().len()), (200, 0));
        }
    }

    #[test]
    fn patch_alerts_good_and_bad_reasons() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // Dependabot: bad reason -> 422, good reason -> 200, reopen clears fields.
        let (s, _) = patch(
            &a,
            &format!("{base}/repos/acme/rocket/dependabot/alerts/1"),
            json!({ "state": "dismissed", "dismissed_reason": "bogus" }),
        );
        assert_eq!(s, 422);
        let (s, updated) = patch(
            &a,
            &format!("{base}/repos/acme/rocket/dependabot/alerts/1"),
            json!({ "state": "dismissed", "dismissed_reason": "fix_started", "assignees": ["ada"] }),
        );
        assert_eq!(
            (s, updated["state"].as_str(), updated["dismissed_reason"].as_str()),
            (200, Some("dismissed"), Some("fix_started"))
        );
        assert_eq!(updated["assignees"][0]["login"], "ada");
        let (s, reopened) =
            patch(&a, &format!("{base}/repos/acme/rocket/dependabot/alerts/1"), json!({ "state": "open" }));
        assert_eq!((s, reopened["state"].as_str()), (200, Some("open")));
        assert!(reopened["dismissed_reason"].is_null());

        // Code scanning: bad reason -> 422, good reason -> 200.
        let (s, _) = patch(
            &a,
            &format!("{base}/repos/acme/rocket/code-scanning/alerts/1"),
            json!({ "state": "dismissed", "dismissed_reason": "tolerable_risk" }),
        );
        assert_eq!(s, 422);
        let (s, updated) = patch(
            &a,
            &format!("{base}/repos/acme/rocket/code-scanning/alerts/1"),
            json!({ "state": "dismissed", "dismissed_reason": "won't fix", "assignees": ["priya-ops"] }),
        );
        assert_eq!((s, updated["dismissed_reason"].as_str()), (200, Some("won't fix")));
        assert_eq!(updated["assignees"][0]["login"], "priya-ops");

        // Secret scanning: bad resolution -> 422, good resolution -> 200, reopen clears it.
        let (s, _) = patch(
            &a,
            &format!("{base}/repos/acme/rocket/secret-scanning/alerts/1"),
            json!({ "state": "resolved", "resolution": "nope" }),
        );
        assert_eq!(s, 422);
        let (s, updated) = patch(
            &a,
            &format!("{base}/repos/acme/rocket/secret-scanning/alerts/1"),
            json!({ "state": "resolved", "resolution": "revoked", "assignee": "ada" }),
        );
        assert_eq!(
            (s, updated["resolution"].as_str(), updated["assigned_to"]["login"].as_str()),
            (200, Some("revoked"), Some("ada"))
        );
        let (s, reopened) =
            patch(&a, &format!("{base}/repos/acme/rocket/secret-scanning/alerts/1"), json!({ "state": "open" }));
        assert_eq!((s, reopened["state"].as_str()), (200, Some("open")));
        assert!(reopened["resolution"].is_null());
    }

    #[test]
    fn hide_secret_and_autofix_order_and_filters() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // Secret presence vs hide_secret=true.
        let (s, shown) = get(&a, &format!("{base}/repos/acme/rocket/secret-scanning/alerts/1"));
        assert_eq!((s, shown["secret"].as_str()), (200, Some("demo-secret-DO-NOT-STORE-7731")));
        let (s, hidden) = get(&a, &format!("{base}/repos/acme/rocket/secret-scanning/alerts/1?hide_secret=true"));
        assert_eq!(s, 200);
        assert!(hidden.get("secret").is_none());
        let (_, hidden_list) = get(&a, &format!("{base}/repos/acme/rocket/secret-scanning/alerts?hide_secret=true"));
        assert!(hidden_list.as_array().unwrap().iter().all(|v| v.get("secret").is_none()));

        // Code scanning list omits rule.help, single alert includes it.
        let (_, list) = get(&a, &format!("{base}/repos/acme/rocket/code-scanning/alerts"));
        assert!(list.as_array().unwrap().iter().all(|v| v["rule"].get("help").is_none()));
        let (_, one) = get(&a, &format!("{base}/repos/acme/rocket/code-scanning/alerts/1"));
        assert!(one["rule"]["help"].as_str().unwrap().contains("## Overview"));

        // Autofix order: GET before POST -> 404, POST -> 202, GET -> 200 success, commit -> 201.
        let (s, _) = get(&a, &format!("{base}/repos/acme/rocket/code-scanning/alerts/1/autofix"));
        assert_eq!(s, 404);
        let (s, pending) = post(&a, &format!("{base}/repos/acme/rocket/code-scanning/alerts/1/autofix"), json!({}));
        assert_eq!((s, pending["status"].as_str()), (202, Some("pending")));
        let (s, done) = get(&a, &format!("{base}/repos/acme/rocket/code-scanning/alerts/1/autofix"));
        assert_eq!((s, done["status"].as_str()), (200, Some("success")));
        assert!(done["description"].as_str().is_some());
        let (s, commit) = post(
            &a,
            &format!("{base}/repos/acme/rocket/code-scanning/alerts/1/autofix/commits"),
            json!({ "target_ref": "refs/heads/autofix/pid" }),
        );
        assert_eq!((s, commit["target_ref"].as_str()), (201, Some("refs/heads/autofix/pid")));
        assert!(commit["sha"].as_str().is_some());

        // Filters and global advisories.
        let (_, npm_crit) =
            get(&a, &format!("{base}/repos/acme/rocket/dependabot/alerts?ecosystem=npm&severity=critical,high"));
        assert_eq!(npm_crit.as_array().unwrap().len(), 1);
        assert_eq!(npm_crit[0]["dependency"]["package"]["name"], "lodash");

        let (s, global) = get(&a, &format!("{base}/advisories?ecosystem=rust&severity=high"));
        assert_eq!((s, global.as_array().unwrap().len()), (200, 2));
        let (s, by_pkg) = get(&a, &format!("{base}/advisories?affects=lodash"));
        assert_eq!((s, by_pkg.as_array().unwrap().len()), (200, 1));
        let (s, adv) = get(&a, &format!("{base}/advisories/GHSA-35jh-r3h4-6jhm"));
        assert_eq!((s, adv["cve_id"].as_str()), (200, Some("CVE-2021-23337")));
    }

    #[test]
    fn repo_advisories_lifecycle_and_reports() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // Seeded advisories cover all four states and include the extra fields.
        let (s, list) = get(&a, &format!("{base}/repos/acme/rocket/security-advisories"));
        assert_eq!(s, 200);
        let states: HashSet<&str> = list.as_array().unwrap().iter().filter_map(|v| v["state"].as_str()).collect();
        for expected in ["published", "draft", "triage", "closed"] {
            assert!(states.contains(expected), "missing state {expected}");
        }
        assert!(list[0].get("credits").is_some());
        assert!(list[0].get("collaborating_users").is_some());
        assert!(list[0].get("private_fork").is_some());
        assert!(list[0].get("submission").is_some());

        // Both severity and cvss_vector_string -> 422.
        let (s, _) = post(
            &a,
            &format!("{base}/repos/acme/rocket/security-advisories"),
            json!({
                "summary": "Bad advisory",
                "description": "Has both severity and vector.",
                "vulnerabilities": [],
                "severity": "high",
                "cvss_vector_string": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:N/A:N",
            }),
        );
        assert_eq!(s, 422);

        // Create draft with empty vulnerabilities -> 201.
        let (s, created) = post(
            &a,
            &format!("{base}/repos/acme/rocket/security-advisories"),
            json!({
                "summary": "Buffer overrun in thruster logger",
                "description": "Oversized log line wraps internal cursor.",
                "vulnerabilities": [],
                "severity": "high",
                "cwe_ids": ["CWE-120"],
                "collaborating_users": ["ada"],
                "credits": [{ "login": "mona-dev", "type": "analyst" }],
            }),
        );
        assert_eq!((s, created["state"].as_str()), (201, Some("draft")));
        assert_eq!(created["author"]["login"], "mona-dev");
        assert!(created["private_fork"].is_null());
        assert!(created["submission"].is_null());
        let ghsa = created["ghsa_id"].as_str().unwrap().to_string();

        // Publish without vulnerabilities -> 422; add vulnerability and publish -> 200.
        let (s, _) =
            patch(&a, &format!("{base}/repos/acme/rocket/security-advisories/{ghsa}"), json!({ "state": "published" }));
        assert_eq!(s, 422);
        let (s, pub_adv) = patch(
            &a,
            &format!("{base}/repos/acme/rocket/security-advisories/{ghsa}"),
            json!({
                "state": "published",
                "vulnerabilities": [{
                    "package": { "ecosystem": "rust", "name": "acme-rocket" },
                    "vulnerable_version_range": "< 1.6.0",
                    "patched_versions": "1.6.0",
                }],
            }),
        );
        assert_eq!((s, pub_adv["state"].as_str()), (200, Some("published")));
        assert!(pub_adv["published_at"].is_string());
        assert_eq!(pub_adv["publisher"]["login"], "mona-dev");

        // CVE request: 202 when missing, 422 when already assigned.
        let (s, _) = post(&a, &format!("{base}/repos/acme/rocket/security-advisories/{ghsa}/cve"), json!({}));
        assert_eq!(s, 202);
        let (s, _) =
            post(&a, &format!("{base}/repos/acme/rocket/security-advisories/GHSA-r003-publi-0003/cve"), json!({}));
        assert_eq!(s, 422);

        // Temporary private fork: 202 and persisted on GET.
        let (s, fork) = post(&a, &format!("{base}/repos/acme/rocket/security-advisories/{ghsa}/forks"), json!({}));
        assert_eq!(s, 202);
        let (_, fetched) = get(&a, &format!("{base}/repos/acme/rocket/security-advisories/{ghsa}"));
        assert_eq!(fetched["private_fork"]["full_name"], fork["full_name"]);

        // Comments on draft: starts with 2, POST adds a 3rd.
        let (s, comments) =
            get(&a, &format!("{base}/repos/acme/rocket/security-advisories/GHSA-r001-draft-0001/comments"));
        assert_eq!((s, comments.as_array().unwrap().len()), (200, 2));
        let (s, added) = post(
            &a,
            &format!("{base}/repos/acme/rocket/security-advisories/GHSA-r001-draft-0001/comments"),
            json!({ "body": "Verified patch on staging." }),
        );
        assert_eq!((s, added["body"].as_str()), (201, Some("Verified patch on staging.")));
        let (_, comments_after) =
            get(&a, &format!("{base}/repos/acme/rocket/security-advisories/GHSA-r001-draft-0001/comments"));
        assert_eq!(comments_after.as_array().unwrap().len(), 3);

        // Private vulnerability report without push rights (linus-k/orbit): allowed when enabled, 403 when disabled.
        let (s, _) = post(
            &a,
            &format!("{base}/repos/linus-k/orbit/security-advisories"),
            json!({ "summary": "Nope", "description": "No push", "vulnerabilities": [] }),
        );
        assert_eq!(s, 403);
        let (s, report) = post(
            &a,
            &format!("{base}/repos/linus-k/orbit/security-advisories/reports"),
            json!({ "summary": "Orbit crash", "description": "Null frame panics", "vulnerabilities": [] }),
        );
        assert_eq!((s, report["state"].as_str()), (201, Some("triage")));
        assert_eq!(report["submission"]["accepted"], false);
        let (s, orbit_list) = get(&a, &format!("{base}/repos/linus-k/orbit/security-advisories"));
        assert_eq!((s, orbit_list.as_array().unwrap().len()), (200, 1));

        let (s, _) = post(
            &a,
            &format!("{base}/repos/acme/website/security-advisories/reports"),
            json!({ "summary": "Blocked", "description": "Reporting off", "vulnerabilities": [] }),
        );
        assert_eq!(s, 403);
    }

    #[test]
    fn security_switches_and_alert_gating() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // Non-admin (acme/rocket): no security_and_analysis, switch endpoints -> 403.
        let (s, rocket) = get(&a, &format!("{base}/repos/acme/rocket"));
        assert_eq!(s, 200);
        assert!(rocket.get("security_and_analysis").is_none());
        let (s, err) = patch(
            &a,
            &format!("{base}/repos/acme/rocket"),
            json!({ "security_and_analysis": { "secret_scanning": { "status": "disabled" } } }),
        );
        assert_eq!((s, err["message"].as_str()), (403, Some("Must have admin rights to Repository.")));
        let (s, _) = get_opt(&a, &format!("{base}/repos/acme/rocket/vulnerability-alerts"));
        assert_eq!(s, 403);

        // Non-admin PATCH /repos/acme/rocket is refused with 403; admin mona-dev/website succeeds.
        let (s, err) = patch(&a, &format!("{base}/repos/acme/rocket"), json!({ "description": "Updated rocket desc" }));
        assert_eq!((s, err["message"].as_str()), (403, Some("Must have admin rights to Repository.")));
        let (s, updated) =
            patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "description": "Updated site desc" }));
        assert_eq!((s, updated["description"].as_str()), (200, Some("Updated site desc")));

        // Admin (mona-dev/website): GET includes security_and_analysis.
        let (s, site) = get(&a, &format!("{base}/repos/mona-dev/website"));
        assert_eq!(s, 200);
        assert_eq!(site["security_and_analysis"]["secret_scanning"]["status"], "enabled");

        // Disable secret_scanning -> alerts 404 disabled; enabling push protection alone -> 422.
        let (s, patched) = patch(
            &a,
            &format!("{base}/repos/mona-dev/website"),
            json!({ "security_and_analysis": { "secret_scanning": { "status": "disabled" } } }),
        );
        assert_eq!(s, 200);
        assert_eq!(patched["security_and_analysis"]["secret_scanning"]["status"], "disabled");
        let (s, _) = get(&a, &format!("{base}/repos/mona-dev/website/secret-scanning/alerts"));
        assert_eq!(s, 404);
        let (s, _) = patch(
            &a,
            &format!("{base}/repos/mona-dev/website"),
            json!({ "security_and_analysis": { "secret_scanning_push_protection": { "status": "enabled" } } }),
        );
        assert_eq!(s, 422);

        // Vulnerability alerts and automated security fixes.
        assert_eq!(delete(&a, &format!("{base}/repos/mona-dev/website/vulnerability-alerts")).0, 204);
        assert_eq!(get_opt(&a, &format!("{base}/repos/mona-dev/website/vulnerability-alerts")).0, 404);
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/website/dependabot/alerts")).0, 403);
        assert_eq!(put(&a, &format!("{base}/repos/mona-dev/website/automated-security-fixes"), json!({})).0, 422);
        assert_eq!(put(&a, &format!("{base}/repos/mona-dev/website/vulnerability-alerts"), json!({})).0, 204);
        assert_eq!(get_opt(&a, &format!("{base}/repos/mona-dev/website/vulnerability-alerts")).0, 204);
        assert_eq!(put(&a, &format!("{base}/repos/mona-dev/website/automated-security-fixes"), json!({})).0, 204);
        let (s, fixes) = get(&a, &format!("{base}/repos/mona-dev/website/automated-security-fixes"));
        assert_eq!((s, fixes["enabled"].as_bool(), fixes["paused"].as_bool()), (200, Some(true), Some(false)));
        assert_eq!(delete(&a, &format!("{base}/repos/mona-dev/website/automated-security-fixes")).0, 204);

        // Private vulnerability reporting toggle.
        assert_eq!(delete(&a, &format!("{base}/repos/mona-dev/website/private-vulnerability-reporting")).0, 204);
        let (s, pvr) = get(&a, &format!("{base}/repos/mona-dev/website/private-vulnerability-reporting"));
        assert_eq!((s, pvr["enabled"].as_bool()), (200, Some(false)));
        assert_eq!(
            put(&a, &format!("{base}/repos/mona-dev/website/private-vulnerability-reporting"), json!({})).0,
            204
        );

        // Code scanning default setup & code quality setup gate their alert lists.
        let (s, _) = patch(
            &a,
            &format!("{base}/repos/mona-dev/website/code-scanning/default-setup"),
            json!({ "state": "not-configured" }),
        );
        assert_eq!(s, 200);
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/website/code-scanning/alerts")).0, 404);
        let (s, _) = patch(
            &a,
            &format!("{base}/repos/mona-dev/website/code-scanning/default-setup"),
            json!({ "state": "configured", "languages": ["rust"] }),
        );
        assert_eq!(s, 202);
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/website/code-scanning/alerts")).0, 200);

        let (s, _) =
            patch(&a, &format!("{base}/repos/mona-dev/website/code-quality/setup"), json!({ "state": "disabled" }));
        assert_eq!(s, 200);
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/website/code-quality/findings")).0, 404);
        let (s, _) =
            patch(&a, &format!("{base}/repos/mona-dev/website/code-quality/setup"), json!({ "state": "enabled" }));
        assert_eq!(s, 200);
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/website/code-quality/findings")).0, 200);
    }

    #[test]
    fn push_protection_bypasses() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        let (s, _) = post(
            &a,
            &format!("{base}/repos/acme/rocket/secret-scanning/push-protection-bypasses"),
            json!({ "reason": "bogus", "placeholder_id": "2abc123" }),
        );
        assert_eq!(s, 422);

        let (s, _) = post(
            &a,
            &format!("{base}/repos/acme/rocket/secret-scanning/push-protection-bypasses"),
            json!({ "reason": "false_positive", "placeholder_id": "9unknown" }),
        );
        assert_eq!(s, 404);

        let (s, _) = post(
            &a,
            &format!("{base}/repos/linus-k/orbit/secret-scanning/push-protection-bypasses"),
            json!({ "reason": "false_positive", "placeholder_id": "2abc123" }),
        );
        assert_eq!(s, 403);

        let (s, bypass) = post(
            &a,
            &format!("{base}/repos/acme/rocket/secret-scanning/push-protection-bypasses"),
            json!({ "reason": "used_in_tests", "placeholder_id": "2abc123" }),
        );
        assert_eq!((s, bypass["reason"].as_str()), (200, Some("used_in_tests")));
        assert!(bypass["expire_at"].is_string());
        assert!(bypass["token_type"].is_string());
    }

    #[test]
    fn global_advisories_catalog_and_filters() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        let (s, all) = get(&a, &format!("{base}/advisories?per_page=100"));
        let list = all.as_array().unwrap();
        assert_eq!(s, 200);
        assert!(list.len() >= 25, "expected at least 25 global advisories, got {}", list.len());

        let ecosystems: HashSet<&str> =
            list.iter().filter_map(|v| v["vulnerabilities"][0]["package"]["ecosystem"].as_str()).collect();
        for eco in ["npm", "pip", "rust", "go", "maven", "rubygems"] {
            assert!(ecosystems.contains(eco), "missing ecosystem {eco}");
        }
        for adv in list {
            assert!(!adv["identifiers"].as_array().unwrap().is_empty());
            assert!(!adv["references"].as_array().unwrap().is_empty());
            assert!(!adv["cwes"].as_array().unwrap().is_empty());
            assert!(adv["credits"][0]["user"]["login"].is_string());
            assert!(adv["credits"][0]["type"].is_string());
        }

        let (s, by_ghsa) = get(&a, &format!("{base}/advisories?ghsa_id=GHSA-g021-mvn-xml"));
        assert_eq!((s, by_ghsa.as_array().unwrap().len()), (200, 1));
        let (s, by_cve) = get(&a, &format!("{base}/advisories?cve_id=CVE-2026-1024"));
        assert_eq!((s, by_cve.as_array().unwrap().len()), (200, 1));
        let (s, malware) = get(&a, &format!("{base}/advisories?type=malware"));
        assert_eq!(s, 200);
        assert!(malware.as_array().unwrap().len() >= 2);
        let (s, unreviewed) = get(&a, &format!("{base}/advisories?type=unreviewed"));
        assert_eq!(s, 200);
        assert!(unreviewed.as_array().unwrap().len() >= 2);
    }
}
