//! Demo security alerts, code quality findings and advisories for `acme/rocket`.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use super::{DemoState, code::SHA_HEAD, data, pct_decode_lossy};

const SHA_FEAT: &str = "d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5";

const DEPENDABOT_REASONS: &[&str] = &["fix_started", "inaccurate", "no_bandwidth", "not_used", "tolerable_risk"];
const CODE_REASONS: &[&str] = &["false positive", "won't fix", "used in tests"];
const SECRET_RESOLUTIONS: &[&str] = &["false_positive", "wont_fix", "revoked", "used_in_tests"];

pub struct DemoSecurity {
    dependabot: Vec<Value>,
    code: Vec<Value>,
    secrets: Vec<Value>,
    quality: Vec<Value>,
    repo_advisories: Vec<Value>,
    global_advisories: Vec<Value>,
    /// Tracks requested autofixes by `(repo, alert_number) -> started_at`.
    autofixes: HashMap<(String, u64), String>,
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

    let repo_advisories = vec![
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
            "cwes": [{ "cwe_id": "CWE-294", "name": "Authentication Bypass by Capture-replay" }],
            "vulnerabilities": [{
                "package": { "ecosystem": "rust", "name": "acme-rocket" },
                "vulnerable_version_range": "<= 1.4.0",
                "patched_versions": null,
                "first_patched_version": null,
            }],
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
            "cwes": [{ "cwe_id": "CWE-20", "name": "Improper Input Validation" }],
            "vulnerabilities": [{
                "package": { "ecosystem": "rust", "name": "acme-rocket" },
                "vulnerable_version_range": "< 1.5.0",
                "patched_versions": null,
                "first_patched_version": null,
            }],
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
            "cwes": [{ "cwe_id": "CWE-369", "name": "Divide By Zero" }],
            "vulnerabilities": [{
                "package": { "ecosystem": "rust", "name": "acme-rocket" },
                "vulnerable_version_range": "< 1.4.0",
                "patched_versions": "1.4.0",
                "first_patched_version": "1.4.0",
            }],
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
            "cwes": [],
            "vulnerabilities": [],
            "html_url": "https://github.com/acme/rocket/security/advisories/GHSA-r004-close-0004",
        }),
    ];

    let global_advisories = vec![
        global_adv(
            "GHSA-35jh-r3h4-6jhm",
            Some("CVE-2021-23337"),
            "Command Injection in lodash",
            "critical",
            9.1,
            "npm",
            "lodash",
            "< 4.17.21",
            Some("4.17.21"),
            2,
        ),
        global_adv(
            "GHSA-g002-tokio-high",
            Some("CVE-2025-11021"),
            "Unbounded channel growth in tokio",
            "high",
            7.5,
            "rust",
            "tokio",
            "< 1.38.1",
            Some("1.38.1"),
            4,
        ),
        global_adv(
            "GHSA-g003-hyper-high",
            Some("CVE-2025-22104"),
            "HTTP/2 header frame flood in hyper",
            "high",
            7.8,
            "rust",
            "hyper",
            "< 1.4.2",
            Some("1.4.2"),
            6,
        ),
        global_adv(
            "GHSA-g004-urllib-med",
            Some("CVE-2025-30112"),
            "Proxy-Authorization header leak across redirects in urllib3",
            "medium",
            5.9,
            "pip",
            "urllib3",
            "< 2.2.3",
            Some("2.2.3"),
            9,
        ),
        global_adv(
            "GHSA-g005-golang-crit",
            Some("CVE-2025-40991"),
            "TLS handshake memory exhaustion in crypto/tls",
            "critical",
            9.4,
            "go",
            "stdlib",
            "< 1.23.4",
            Some("1.23.4"),
            12,
        ),
        global_adv(
            "GHSA-g006-postcss-low",
            Some("CVE-2023-44270"),
            "Line return parsing error in PostCSS",
            "low",
            3.7,
            "npm",
            "postcss",
            "< 8.4.31",
            Some("8.4.31"),
            18,
        ),
    ];

    DemoSecurity { dependabot, code, secrets, quality, repo_advisories, global_advisories, autofixes: HashMap::new() }
}

#[allow(clippy::too_many_arguments)]
fn global_adv(
    ghsa: &str,
    cve: Option<&str>,
    summary: &str,
    severity: &str,
    score: f64,
    ecosystem: &str,
    package: &str,
    range: &str,
    patched: Option<&str>,
    days: u64,
) -> Value {
    let at = data::days_ago(days);
    json!({
        "ghsa_id": ghsa,
        "cve_id": cve,
        "summary": summary,
        "description": format!("{summary}. Upgrade `{package}` to a patched release."),
        "severity": severity,
        "state": "published",
        "author": null,
        "publisher": null,
        "published_at": at,
        "updated_at": at,
        "created_at": data::days_ago(days + 2),
        "cvss": { "vector_string": null, "score": score },
        "cwes": [],
        "vulnerabilities": [{
            "package": { "ecosystem": ecosystem, "name": package },
            "vulnerable_version_range": range,
            "patched_versions": patched,
            "first_patched_version": patched,
        }],
        "html_url": format!("https://github.com/advisories/{ghsa}"),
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
        ("GET", ["dependabot", "alerts"]) => Some(list_dependabot(st, &repo, query)),
        ("GET", ["dependabot", "alerts", num]) => Some(get_dependabot(st, &repo, num.parse().ok()?)),
        ("PATCH", ["dependabot", "alerts", num]) => Some(patch_dependabot(st, &repo, num.parse().ok()?, body, user)),

        ("GET", ["code-scanning", "alerts"]) => Some(list_code(st, &repo, query)),
        ("GET", ["code-scanning", "alerts", num]) => Some(get_code(st, &repo, num.parse().ok()?)),
        ("PATCH", ["code-scanning", "alerts", num]) => Some(patch_code(st, &repo, num.parse().ok()?, body, user)),
        ("GET", ["code-scanning", "alerts", num, "instances"]) => Some(code_instances(st, &repo, num.parse().ok()?)),
        ("GET", ["code-scanning", "analyses"]) => Some(code_analyses(st, &repo)),
        ("GET", ["code-scanning", "default-setup"]) => Some(code_default_setup(st, &repo)),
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

        ("GET", ["code-quality", "findings"]) => Some(list_quality(st, &repo, query)),
        ("GET", ["code-quality", "setup"]) => Some(quality_setup(st, &repo)),

        ("GET", ["security-advisories"]) => Some(list_repo_advisories(st, &repo, query)),
        ("GET", ["security-advisories", ghsa]) => Some(get_repo_advisory(st, &repo, ghsa)),
        _ => None,
    }
}

fn list_dependabot(st: &DemoState, repo: &str, query: &str) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
        return (404, json!({ "message": "no analysis found" }));
    }
    if repo != "acme/rocket" {
        return (200, json!({ "state": "not-configured", "languages": [], "query_suite": "default" }));
    }
    (
        200,
        json!({
            "state": "configured",
            "languages": ["rust", "python"],
            "query_suite": "default",
            "updated_at": data::days_ago(10),
        }),
    )
}

fn get_autofix(st: &DemoState, repo: &str, num: u64) -> (u16, Value) {
    if let Err(e) = check_alert_access(st, repo) {
        return e;
    }
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if repo == "acme/website" {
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
    if !st.repos.contains_key(repo) || repo == "acme/website" {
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
    if !st.repos.contains_key(repo) || repo == "acme/website" {
        return (404, json!({ "message": "Not Found" }));
    }
    if repo != "acme/rocket" {
        return (200, json!({ "enabled": false, "languages": [] }));
    }
    (200, json!({ "enabled": true, "languages": ["rust", "python"] }))
}

fn list_repo_advisories(st: &DemoState, repo: &str, query: &str) -> (u16, Value) {
    if !st.repos.contains_key(repo) {
        return (404, json!({ "message": "Not Found" }));
    }
    if repo != "acme/rocket" {
        return (200, json!([]));
    }
    let states = csv_param(query, "state");
    let severities = csv_param(query, "severity");
    let filtered: Vec<Value> = st
        .security
        .repo_advisories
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
    if repo != "acme/rocket" {
        return (404, json!({ "message": "Not Found" }));
    }
    match st.security.repo_advisories.iter().find(|a| a["ghsa_id"] == ghsa) {
        Some(a) => (200, a.clone()),
        None => (404, json!({ "message": "Not Found" })),
    }
}

fn list_global_advisories(sec: &DemoSecurity, query: &str) -> (u16, Value) {
    let ecosystems = csv_param(query, "ecosystem");
    let severities = csv_param(query, "severity");
    let affects = csv_param(query, "affects");
    let packages = csv_param(query, "package");
    let filtered: Vec<Value> = sec
        .global_advisories
        .iter()
        .filter(|a| matches_csv(&severities, a["severity"].as_str().unwrap_or("")))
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
        (r.status().as_u16(), serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap())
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
}
