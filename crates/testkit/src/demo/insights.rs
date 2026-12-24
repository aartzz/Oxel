//! Repository insights demo endpoints: stats, traffic, community, SBOM, Pulse and stargazers.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{DemoState, data, pct_decode_lossy};

const SBOM_UUID: &str = "8d4f5a2c-9b1e-4c7a-a3e1-6f0b2c4d8e9a";
const SECS_PER_DAY: i64 = 86_400;
const SECS_PER_WEEK: i64 = 7 * SECS_PER_DAY;

#[derive(Default)]
pub struct DemoInsights {
    /// `(repo, stats_path)` pairs already requested once; the first call answers 202.
    warmed: HashSet<(String, String)>,
}

fn param(query: &str, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    query.split('&').find_map(|p| p.strip_prefix(&prefix)).map(pct_decode_lossy).filter(|v| !v.is_empty())
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

/// 52 Sunday 00:00 UTC timestamps ending with the current week.
fn weeks_52() -> Vec<i64> {
    let day = now_unix() / SECS_PER_DAY;
    // 1970-01-01 was Thursday (4); Sunday is 0.
    let dow = (day + 4).rem_euclid(7);
    let current_sunday = (day - dow) * SECS_PER_DAY;
    (0..52).map(|i| current_sunday - (51 - i) * SECS_PER_WEEK).collect()
}

fn unix_to_iso(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let rem = unix % 86_400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Deterministic pseudo-random u64 in `0..bound` without a rand dependency.
fn jitter(seed: u64, bound: u64) -> u64 {
    if bound == 0 {
        return 0;
    }
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (x ^ (x >> 31)) % bound
}

fn has_push(st: &DemoState, repo: &str) -> bool {
    st.repos.get(repo).and_then(|r| r["permissions"]["push"].as_bool()).unwrap_or(false)
}

pub fn handle(
    st: &mut DemoState,
    (method, segs, query, _body): (&str, &[&str], &str, &str),
    accept: Option<&str>,
) -> Option<(u16, Value)> {
    let ["repos", owner, name, rest @ ..] = segs else { return None };
    let repo = format!("{owner}/{name}");
    if !st.repos.contains_key(&repo) {
        return None;
    }
    match (method, rest) {
        ("GET", ["stats", kind @ ("contributors" | "commit_activity" | "punch_card" | "code_frequency")]) => {
            if repo == "acme/website" && *kind == "code_frequency" {
                return Some((422, json!({ "message": "Repository contains more than 10000 commits" })));
            }
            if st.insights.warmed.insert((repo.clone(), format!("stats/{kind}"))) {
                return Some((202, json!({})));
            }
            let body = match *kind {
                "contributors" => contributors(&repo),
                "commit_activity" => commit_activity(&repo),
                "punch_card" => punch_card(&repo),
                "code_frequency" => code_frequency(&repo),
                _ => unreachable!(),
            };
            Some((200, body))
        }
        ("GET", ["traffic", "views"]) => traffic_guarded(st, &repo, || traffic_series(&repo, "views", 180, 62)),
        ("GET", ["traffic", "clones"]) => traffic_guarded(st, &repo, || traffic_series(&repo, "clones", 44, 15)),
        ("GET", ["traffic", "popular", "paths"]) => traffic_guarded(st, &repo, || popular_paths(&repo)),
        ("GET", ["traffic", "popular", "referrers"]) => traffic_guarded(st, &repo, || popular_referrers(&repo)),
        ("GET", ["community", "profile"]) => Some((200, community_profile(st, &repo))),
        ("GET", ["dependency-graph", "sbom", "generate-report"]) => Some((
            201,
            json!({
                "sbom_url": format!("https://api.github.com/repos/{owner}/{name}/dependency-graph/sbom/fetch-report/{SBOM_UUID}")
            }),
        )),
        ("GET", ["dependency-graph", "sbom", "fetch-report", _uuid]) => Some((200, sbom_document(owner, name))),
        ("GET", ["dependency-graph", "compare", rest @ ..]) if !rest.is_empty() => Some((200, dependency_compare())),
        ("GET", ["stargazers"]) if repo == "acme/rocket" && accept.is_some_and(|a| a.contains("star+json")) => {
            Some((200, stargazers(st, &repo, query)))
        }
        _ => None,
    }
}

fn traffic_guarded(st: &DemoState, repo: &str, build: impl FnOnce() -> Value) -> Option<(u16, Value)> {
    if !has_push(st, repo) {
        return Some((403, json!({ "message": "Must have push access to repository" })));
    }
    Some((200, build()))
}

fn contributors(repo: &str) -> Value {
    if repo != "acme/rocket" {
        return json!([]);
    }
    let weeks = weeks_52();
    let roster: [(Value, u64, u64); 5] = [
        (data::user(1, "mona-dev", "Mona Dev", "User"), 10, 7),
        (data::user(3, "ada", "Ada Lin", "User"), 7, 13),
        (data::user(5, "priya-ops", "Priya Ops", "User"), 4, 29),
        (data::user(2, "sam-work", "Sam Work", "User"), 2, 47),
        (data::user(4, "linus-k", "Linus K", "User"), 1, 71),
    ];
    let entries: Vec<Value> = roster
        .into_iter()
        .map(|(author, scale, seed_base)| {
            let mut total = 0u64;
            let weekly: Vec<Value> = weeks
                .iter()
                .enumerate()
                .map(|(i, &w)| {
                    let s = seed_base * 131 + i as u64;
                    let active = jitter(s, 10) >= if scale >= 7 { 1 } else { 4 };
                    let commits = if active { 1 + jitter(s + 1, scale) } else { 0 };
                    let added = if commits > 0 { commits * (18 + jitter(s + 2, 65)) } else { 0 };
                    let removed = if commits > 0 { commits * (6 + jitter(s + 3, 28)) } else { 0 };
                    total += commits;
                    json!({ "w": w, "a": added, "d": removed, "c": commits })
                })
                .collect();
            json!({ "author": author, "total": total, "weeks": weekly })
        })
        .collect();
    Value::Array(entries)
}

fn commit_activity(repo: &str) -> Value {
    let weeks = weeks_52();
    let entries: Vec<Value> = weeks
        .into_iter()
        .enumerate()
        .map(|(i, week)| {
            if repo != "acme/rocket" {
                return json!({ "days": [0, 0, 0, 0, 0, 0, 0], "total": 0, "week": week });
            }
            let days: Vec<u64> = (0..7)
                .map(|d| {
                    let cap = if d == 0 || d == 6 { 3 } else { 9 };
                    jitter((i as u64 + 1) * 17 + d, cap)
                })
                .collect();
            let total: u64 = days.iter().sum();
            json!({ "days": days, "total": total, "week": week })
        })
        .collect();
    Value::Array(entries)
}

fn punch_card(repo: &str) -> Value {
    let mut grid = Vec::with_capacity(7 * 24);
    for day in 0u64..7 {
        for hour in 0u64..24 {
            let commits = if repo != "acme/rocket" {
                0
            } else {
                let weekday = (1..=5).contains(&day);
                let work_hour = (9..=18).contains(&hour);
                match (weekday, work_hour) {
                    (true, true) => 2 + jitter(day * 97 + hour * 13, 14),
                    (true, false) => jitter(day * 53 + hour * 7, 3),
                    (false, true) => jitter(day * 41 + hour * 11, 4),
                    (false, false) => usize::from(jitter(day * 29 + hour * 5, 6) == 0) as u64,
                }
            };
            grid.push(json!([day, hour, commits]));
        }
    }
    Value::Array(grid)
}

fn code_frequency(repo: &str) -> Value {
    if repo != "acme/rocket" {
        return json!([]);
    }
    let entries: Vec<Value> = weeks_52()
        .into_iter()
        .enumerate()
        .map(|(i, week)| {
            let s = (i as u64 + 3) * 59;
            let added = (40 + jitter(s, 920)) as i64;
            let removed = -((15 + jitter(s + 1, 410)) as i64);
            json!([week, added, removed])
        })
        .collect();
    Value::Array(entries)
}

fn traffic_series(repo: &str, key: &str, max_count: u64, max_uniques: u64) -> Value {
    let today_start = (now_unix() / SECS_PER_DAY) * SECS_PER_DAY;
    let mut total_count = 0u64;
    let mut total_uniques = 0u64;
    let mut days = Vec::with_capacity(14);
    for offset in (0..14).rev() {
        let ts = (today_start - offset * SECS_PER_DAY) as u64;
        let (count, uniques) = if repo == "acme/rocket" {
            let s = (offset as u64 + 1) * 83 + key.len() as u64;
            let c = 12 + jitter(s, max_count);
            let u = (4 + jitter(s + 1, max_uniques)).min(c);
            (c, u)
        } else {
            (0, 0)
        };
        total_count += count;
        total_uniques += uniques;
        days.push(json!({ "timestamp": unix_to_iso(ts), "count": count, "uniques": uniques }));
    }
    json!({ "count": total_count, "uniques": total_uniques, key: days })
}

fn popular_paths(repo: &str) -> Value {
    if repo != "acme/rocket" {
        return json!([]);
    }
    json!([
        { "path": "/acme/rocket", "title": "acme/rocket: High-thrust propulsion control", "count": 412, "uniques": 186 },
        { "path": "/acme/rocket/blob/main/src/engine.rs", "title": "rocket/src/engine.rs at main", "count": 168, "uniques": 74 },
        { "path": "/acme/rocket/pulls", "title": "Pull requests · acme/rocket", "count": 119, "uniques": 52 },
        { "path": "/acme/rocket/blob/main/README.md", "title": "rocket/README.md at main", "count": 94, "uniques": 49 },
        { "path": "/acme/rocket/releases", "title": "Releases · acme/rocket", "count": 63, "uniques": 38 },
        { "path": "/acme/rocket/issues", "title": "Issues · acme/rocket", "count": 51, "uniques": 27 },
    ])
}

fn popular_referrers(repo: &str) -> Value {
    if repo != "acme/rocket" {
        return json!([]);
    }
    json!([
        { "referrer": "github.com", "count": 328, "uniques": 141 },
        { "referrer": "docs.rs", "count": 144, "uniques": 68 },
        { "referrer": "news.ycombinator.com", "count": 97, "uniques": 72 },
        { "referrer": "crates.io", "count": 64, "uniques": 33 },
        { "referrer": "lobste.rs", "count": 29, "uniques": 21 },
    ])
}

fn community_profile(st: &DemoState, repo: &str) -> Value {
    let meta = st.repos.get(repo);
    let desc = meta.and_then(|r| r["description"].as_str());
    let docs = meta.and_then(|r| r["homepage"].as_str());
    if repo == "acme/rocket" {
        return json!({
            "health_percentage": 71,
            "description": desc,
            "documentation": docs,
            "files": {
                "code_of_conduct": null,
                "code_of_conduct_file": null,
                "contributing": { "html_url": format!("https://github.com/{repo}/blob/main/CONTRIBUTING.md") },
                "issue_template": { "html_url": format!("https://github.com/{repo}/blob/main/.github/ISSUE_TEMPLATE/bug.yml") },
                "pull_request_template": { "html_url": format!("https://github.com/{repo}/blob/main/.github/PULL_REQUEST_TEMPLATE.md") },
                "license": {
                    "key": "mit",
                    "name": "MIT License",
                    "spdx_id": "MIT",
                    "html_url": format!("https://github.com/{repo}/blob/main/LICENSE"),
                },
                "readme": { "html_url": format!("https://github.com/{repo}/blob/main/README.md") },
            },
        });
    }
    json!({
        "health_percentage": 42,
        "description": desc,
        "documentation": docs,
        "files": {
            "code_of_conduct": null,
            "code_of_conduct_file": null,
            "contributing": null,
            "issue_template": null,
            "pull_request_template": null,
            "license": {
                "key": "mit",
                "name": "MIT License",
                "spdx_id": "MIT",
                "html_url": format!("https://github.com/{repo}/blob/main/LICENSE"),
            },
            "readme": { "html_url": format!("https://github.com/{repo}/blob/main/README.md") },
        },
    })
}

fn sbom_document(owner: &str, name: &str) -> Value {
    let root_id = format!("SPDXRef-com.github.{owner}-{name}");
    let pkg = |id: &str, pkg_name: &str, ver: &str, concluded: &str, declared: &str, purl: &str| {
        json!({
            "SPDXID": id,
            "name": pkg_name,
            "versionInfo": ver,
            "downloadLocation": "NOASSERTION",
            "licenseConcluded": concluded,
            "licenseDeclared": declared,
            "externalRefs": [{
                "referenceCategory": "PACKAGE-MANAGER",
                "referenceType": "purl",
                "referenceLocator": purl,
            }],
        })
    };

    let packages = vec![
        json!({
            "SPDXID": root_id,
            "name": format!("com.github.{owner}/{name}"),
            "versionInfo": "main",
            "downloadLocation": format!("git+https://github.com/{owner}/{name}"),
            "licenseConcluded": "MIT",
            "licenseDeclared": "MIT",
        }),
        // 6 direct dependencies
        pkg("SPDXRef-tokio", "tokio", "1.8.0", "MIT", "MIT", "pkg:cargo/tokio@1.8.0"),
        pkg("SPDXRef-serde", "serde", "1.0.217", "MIT OR Apache-2.0", "MIT OR Apache-2.0", "pkg:cargo/serde@1.0.217"),
        pkg(
            "SPDXRef-thiserror",
            "thiserror",
            "2.0.11",
            "NOASSERTION",
            "MIT OR Apache-2.0",
            "pkg:cargo/thiserror@2.0.11",
        ),
        pkg("SPDXRef-lodash", "lodash", "4.17.20", "MIT", "MIT", "pkg:npm/lodash@4.17.20"),
        pkg("SPDXRef-react", "react", "19.0.0", "MIT", "MIT", "pkg:npm/react@19.0.0"),
        pkg("SPDXRef-checkout", "actions/checkout", "4", "MIT", "MIT", "pkg:githubactions/actions/checkout@4"),
        // 8 transitive dependencies
        pkg("SPDXRef-mio", "mio", "0.7.14", "MIT", "MIT", "pkg:cargo/mio@0.7.14"),
        pkg("SPDXRef-bytes", "bytes", "1.9.0", "MIT", "MIT", "pkg:cargo/bytes@1.9.0"),
        pkg(
            "SPDXRef-pin-project-lite",
            "pin-project-lite",
            "0.2.16",
            "Apache-2.0 OR MIT",
            "Apache-2.0 OR MIT",
            "pkg:cargo/pin-project-lite@0.2.16",
        ),
        pkg(
            "SPDXRef-serde-derive",
            "serde_derive",
            "1.0.217",
            "MIT OR Apache-2.0",
            "MIT OR Apache-2.0",
            "pkg:cargo/serde_derive@1.0.217",
        ),
        pkg("SPDXRef-syn", "syn", "2.0.96", "MIT OR Apache-2.0", "MIT OR Apache-2.0", "pkg:cargo/syn@2.0.96"),
        pkg("SPDXRef-scheduler", "scheduler", "0.25.0", "MIT", "MIT", "pkg:npm/scheduler@0.25.0"),
        pkg("SPDXRef-semver", "semver", "7.6.3", "ISC", "ISC", "pkg:npm/semver@7.6.3"),
        pkg("SPDXRef-cache", "actions/cache", "4", "BSD-3-Clause", "BSD-3-Clause", "pkg:githubactions/actions/cache@4"),
    ];

    let rel = |from: &str, kind: &str, to: &str| {
        json!({
            "spdxElementId": from,
            "relationshipType": kind,
            "relatedSpdxElement": to,
        })
    };
    let relationships = vec![
        rel("SPDXRef-DOCUMENT", "DESCRIBES", &root_id),
        rel(&root_id, "DEPENDS_ON", "SPDXRef-tokio"),
        rel(&root_id, "DEPENDS_ON", "SPDXRef-serde"),
        rel(&root_id, "DEPENDS_ON", "SPDXRef-thiserror"),
        rel(&root_id, "DEPENDS_ON", "SPDXRef-lodash"),
        rel(&root_id, "DEPENDS_ON", "SPDXRef-react"),
        rel(&root_id, "DEPENDS_ON", "SPDXRef-checkout"),
        rel("SPDXRef-tokio", "DEPENDS_ON", "SPDXRef-mio"),
        rel("SPDXRef-tokio", "DEPENDS_ON", "SPDXRef-bytes"),
        rel("SPDXRef-tokio", "DEPENDS_ON", "SPDXRef-pin-project-lite"),
        rel("SPDXRef-serde", "DEPENDS_ON", "SPDXRef-serde-derive"),
        rel("SPDXRef-serde-derive", "DEPENDS_ON", "SPDXRef-syn"),
        rel("SPDXRef-react", "DEPENDS_ON", "SPDXRef-scheduler"),
        rel("SPDXRef-lodash", "DEPENDS_ON", "SPDXRef-semver"),
        rel("SPDXRef-checkout", "DEPENDS_ON", "SPDXRef-cache"),
    ];

    json!({
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": format!("com.github.{owner}/{name}"),
        "documentNamespace": format!("https://spdx.org/spdxdocs/protobom/{SBOM_UUID}"),
        "documentDescribes": [root_id],
        "packages": packages,
        "relationships": relationships,
    })
}

fn dependency_compare() -> Value {
    json!([
        {
            "change_type": "added",
            "manifest": "Cargo.lock",
            "ecosystem": "cargo",
            "name": "tokio-stream",
            "version": "0.1.17",
            "package_url": "pkg:cargo/tokio-stream@0.1.17",
            "license": "MIT",
            "source_repository_url": "https://github.com/tokio-rs/tokio",
            "vulnerabilities": [],
            "scope": "runtime",
        },
        {
            "change_type": "added",
            "manifest": "web/package-lock.json",
            "ecosystem": "npm",
            "name": "lodash",
            "version": "4.17.20",
            "package_url": "pkg:npm/lodash@4.17.20",
            "license": "MIT",
            "source_repository_url": "https://github.com/lodash/lodash",
            "vulnerabilities": [{
                "severity": "high",
                "advisory_ghsa_id": "GHSA-35jh-r3h4-6jhm",
                "advisory_summary": "Command Injection in lodash",
                "advisory_url": "https://github.com/advisories/GHSA-35jh-r3h4-6jhm",
            }],
            "scope": "runtime",
        },
        {
            "change_type": "removed",
            "manifest": "Cargo.lock",
            "ecosystem": "cargo",
            "name": "futures-timer",
            "version": "3.0.2",
            "package_url": "pkg:cargo/futures-timer@3.0.2",
            "license": "MIT OR Apache-2.0",
            "source_repository_url": "https://github.com/async-rs/futures-timer",
            "vulnerabilities": [],
            "scope": "runtime",
        },
    ])
}

fn stargazers(st: &DemoState, repo: &str, query: &str) -> Value {
    let total = st.repos.get(repo).and_then(|r| r["stargazers_count"].as_u64()).unwrap_or(0) as usize;
    let per_page = param(query, "per_page").and_then(|n| n.parse::<usize>().ok()).unwrap_or(30).clamp(1, 100);
    let page = param(query, "page").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).max(1);
    let start = (page - 1).saturating_mul(per_page);
    if start >= total {
        return json!([]);
    }
    let end = (start + per_page).min(total);
    let now = now_unix() as u64;
    let items: Vec<Value> = (start..end)
        .map(|i| {
            let secs_ago = ((total - 1 - i) as u64) * 3600 * 12;
            let ts = unix_to_iso(now.saturating_sub(secs_ago));
            let login = format!("stargazer-{}", i + 1);
            json!({
                "starred_at": ts,
                "user": data::user(20_000 + i as u64, &login, &login, "User"),
            })
        })
        .collect();
    Value::Array(items)
}

pub fn handle_graphql(st: &DemoState, body: &str) -> Option<(u16, Value)> {
    let req: Value = serde_json::from_str(body).ok()?;
    let query = req["query"].as_str()?;
    if !query.contains("query Pulse(") {
        return None;
    }
    let vars = &req["variables"];
    let owner = vars["owner"].as_str().unwrap_or("");
    let name = vars["name"].as_str().unwrap_or("");
    let repo = format!("{owner}/{name}");
    if !st.repos.contains_key(&repo) {
        let empty = json!({ "issueCount": 0, "nodes": [] });
        return Some((
            200,
            json!({
                "data": {
                    "merged": empty,
                    "proposed": empty,
                    "closed": empty,
                    "opened": empty,
                    "repository": null,
                }
            }),
        ));
    }

    let cutoff = data::days_ago(30);
    let mut merged = Vec::new();
    let mut proposed = Vec::new();
    let mut closed = Vec::new();
    let mut opened = Vec::new();

    let mut repo_items: Vec<(u64, &super::IssueData)> =
        st.issues.iter().filter(|((r, _), _)| r == &repo).map(|((_, n), d)| (*n, d)).collect();
    repo_items.sort_by_key(|(n, _)| *n);

    for (_, d) in &repo_items {
        let recent = |v: &Value, field: &str| v[field].as_str().is_some_and(|s| s >= cutoff.as_str());
        if let Some(pr) = &d.pr {
            let is_merged = pr["merged"] == true || pr["merged_at"].is_string();
            let node = pulse_node("PullRequest", pr);
            if is_merged && (recent(pr, "merged_at") || recent(pr, "updated_at")) {
                merged.push(node);
            } else if pr["state"] == "open" && (recent(pr, "created_at") || recent(pr, "updated_at")) {
                proposed.push(node);
            }
        } else {
            let node = pulse_node("Issue", &d.issue);
            if d.issue["state"] == "closed" && (recent(&d.issue, "closed_at") || recent(&d.issue, "updated_at")) {
                closed.push(node);
            } else if d.issue["state"] == "open" && (recent(&d.issue, "created_at") || recent(&d.issue, "updated_at")) {
                opened.push(node);
            }
        }
    }

    // Fall back to existing issue/PR numbers if a Pulse bucket had no recent items.
    if merged.is_empty() && proposed.is_empty() && closed.is_empty() && opened.is_empty() {
        for (_, d) in &repo_items {
            if let Some(pr) = &d.pr {
                proposed.push(pulse_node("PullRequest", pr));
            } else {
                opened.push(pulse_node("Issue", &d.issue));
            }
        }
    }
    if repo == "acme/rocket"
        && merged.is_empty()
        && let Some((_, d)) = repo_items.iter().find(|(_, d)| d.pr.is_some())
        && let Some(pr) = &d.pr
    {
        let mut node = pulse_node("PullRequest", pr);
        node["mergedAt"] = json!(data::days_ago(4));
        node["closedAt"] = json!(data::days_ago(4));
        merged.push(node);
    }
    if repo == "acme/rocket"
        && closed.is_empty()
        && let Some((_, d)) = repo_items.iter().find(|(_, d)| d.pr.is_none())
    {
        let mut node = pulse_node("Issue", &d.issue);
        node["closedAt"] = json!(data::days_ago(2));
        closed.push(node);
    }

    let search = |nodes: Vec<Value>| json!({ "issueCount": nodes.len(), "nodes": nodes });
    let releases = pulse_releases(st, &repo);
    let history = pulse_history(&repo);

    Some((
        200,
        json!({
            "data": {
                "merged": search(merged),
                "proposed": search(proposed),
                "closed": search(closed),
                "opened": search(opened),
                "repository": {
                    "releases": { "nodes": releases },
                    "defaultBranchRef": {
                        "name": "main",
                        "target": {
                            "history": history,
                        },
                    },
                },
            }
        }),
    ))
}

fn pulse_node(typename: &str, item: &Value) -> Value {
    json!({
        "__typename": typename,
        "number": item["number"],
        "title": item["title"],
        "url": item["html_url"],
        "createdAt": item["created_at"],
        "closedAt": item["closed_at"],
        "mergedAt": if typename == "PullRequest" { item["merged_at"].clone() } else { Value::Null },
        "author": {
            "login": item["user"]["login"],
            "avatarUrl": item["user"]["avatar_url"],
        },
    })
}

fn pulse_releases(st: &DemoState, repo: &str) -> Vec<Value> {
    if repo != "acme/rocket" {
        return vec![];
    }
    let from_code: Vec<Value> = st
        .code
        .releases
        .iter()
        .map(|r| {
            json!({
                "name": r["name"],
                "tagName": r["tag_name"],
                "publishedAt": r["published_at"],
                "author": {
                    "login": r["author"]["login"],
                    "avatarUrl": r["author"]["avatar_url"],
                },
            })
        })
        .collect();
    if !from_code.is_empty() {
        return from_code;
    }
    vec![json!({
        "name": "v1.5.0-rc.1",
        "tagName": "v1.5.0-rc.1",
        "publishedAt": data::days_ago(3),
        "author": { "login": "mona-dev", "avatarUrl": "" },
    })]
}

fn pulse_history(repo: &str) -> Value {
    if repo != "acme/rocket" {
        return json!({ "totalCount": 0, "nodes": [] });
    }
    let authors = [
        ("Mona Dev", "mona-dev"),
        ("Ada Lin", "ada"),
        ("Priya Ops", "priya-ops"),
        ("Sam Work", "sam-work"),
        ("Linus K", "linus-k"),
    ];
    let nodes: Vec<Value> = (0..12)
        .map(|i| {
            let (full_name, login) = authors[i % authors.len()];
            let additions = 25 + jitter(i as u64 * 37 + 1, 220);
            let deletions = 8 + jitter(i as u64 * 37 + 2, 95);
            json!({
                "committedDate": data::days_ago((i as u64) * 2 + 1),
                "additions": additions,
                "deletions": deletions,
                "parents": { "totalCount": 1 },
                "author": {
                    "name": full_name,
                    "user": { "login": login, "avatarUrl": "" },
                },
            })
        })
        .collect();
    json!({ "totalCount": 37, "nodes": nodes })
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

    fn get_with_accept(a: &ureq::Agent, url: &str, accept: &str) -> (u16, Value) {
        let mut r = a.get(url).header("Authorization", "Bearer demo-1").header("Accept", accept).call().unwrap();
        (r.status().as_u16(), serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap())
    }

    fn gql(a: &ureq::Agent, base: &str, query: &str, vars: Value) -> Value {
        let mut r = a
            .post(format!("{base}/graphql"))
            .header("Authorization", "Bearer demo-1")
            .send(json!({ "query": query, "variables": vars }).to_string())
            .unwrap();
        assert_eq!(r.status(), 200);
        serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap()
    }

    #[test]
    fn stats_warmup_202_then_200_and_422() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        for path in ["contributors", "commit_activity", "punch_card", "code_frequency"] {
            let url = format!("{base}/repos/acme/rocket/stats/{path}");
            let (s1, v1) = get(&a, &url);
            assert_eq!((s1, v1), (202, json!({})));
            let (s2, v2) = get(&a, &url);
            assert_eq!(s2, 200);
            assert!(!v2.as_array().unwrap().is_empty());
        }

        let (_, contribs) = get(&a, &format!("{base}/repos/acme/rocket/stats/contributors"));
        assert_eq!(contribs.as_array().unwrap().len(), 5);
        assert_eq!(contribs[0]["weeks"].as_array().unwrap().len(), 52);

        let (s, err) = get(&a, &format!("{base}/repos/acme/website/stats/code_frequency"));
        assert_eq!(s, 422);
        assert_eq!(err["message"], "Repository contains more than 10000 commits");

        // Other repos return empty/zero stats after warm-up.
        let url = format!("{base}/repos/acme/website/stats/commit_activity");
        assert_eq!(get(&a, &url).0, 202);
        let (s, weeks) = get(&a, &url);
        assert_eq!(s, 200);
        assert_eq!(weeks.as_array().unwrap().len(), 52);
        assert!(weeks.as_array().unwrap().iter().all(|w| w["total"] == 0));
    }

    #[test]
    fn traffic_permissions_and_community() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        for path in ["views", "clones", "popular/paths", "popular/referrers"] {
            let (s, err) = get(&a, &format!("{base}/repos/linus-k/orbit/traffic/{path}"));
            assert_eq!(s, 403);
            assert_eq!(err["message"], "Must have push access to repository");
        }

        let (s, views) = get(&a, &format!("{base}/repos/acme/rocket/traffic/views"));
        assert_eq!(s, 200);
        assert_eq!(views["views"].as_array().unwrap().len(), 14);

        let (s, clones) = get(&a, &format!("{base}/repos/acme/rocket/traffic/clones"));
        assert_eq!(s, 200);
        assert_eq!(clones["clones"].as_array().unwrap().len(), 14);

        let (s, profile) = get(&a, &format!("{base}/repos/acme/rocket/community/profile"));
        assert_eq!(s, 200);
        assert_eq!(profile["health_percentage"], 71);
        assert!(profile["files"]["code_of_conduct"].is_null());
        assert!(profile["files"]["readme"]["html_url"].is_string());
    }

    #[test]
    fn sbom_chain_and_compare() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        let (s, report) = get(&a, &format!("{base}/repos/acme/rocket/dependency-graph/sbom/generate-report"));
        assert_eq!(s, 201);
        let sbom_url = report["sbom_url"].as_str().unwrap();
        let path = sbom_url.strip_prefix("https://api.github.com").unwrap();

        let (s, doc) = get(&a, &format!("{base}{path}"));
        assert_eq!(s, 200);
        let pkgs = doc["packages"].as_array().unwrap();
        assert!(pkgs.len() >= 14);
        assert!(pkgs.iter().any(|p| p["name"] == "lodash" && p["versionInfo"] == "4.17.20"));
        assert!(pkgs.iter().any(|p| p["name"] == "tokio" && p["versionInfo"] == "1.8.0"));

        let (s, diff) = get(&a, &format!("{base}/repos/acme/rocket/dependency-graph/compare/main...feat"));
        assert_eq!(s, 200);
        assert_eq!(diff.as_array().unwrap().len(), 3);
    }

    #[test]
    fn pulse_graphql_and_stargazers() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        let pulse = gql(
            &a,
            &base,
            "query Pulse($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { name } }",
            json!({ "owner": "acme", "name": "rocket" }),
        );
        let data = &pulse["data"];
        assert!(data["proposed"]["issueCount"].as_u64().unwrap() >= 1);
        assert!(data["opened"]["issueCount"].as_u64().unwrap() >= 1);
        assert_eq!(data["repository"]["defaultBranchRef"]["target"]["history"]["totalCount"], 37);
        assert!(!data["repository"]["releases"]["nodes"].as_array().unwrap().is_empty());

        let accept = "application/vnd.github.star+json";
        let (s1, p1) = get_with_accept(&a, &format!("{base}/repos/acme/rocket/stargazers?per_page=100&page=1"), accept);
        let (s2, p2) = get_with_accept(&a, &format!("{base}/repos/acme/rocket/stargazers?per_page=100&page=2"), accept);
        assert_eq!((s1, s2), (200, 200));
        let a1 = p1.as_array().unwrap();
        let a2 = p2.as_array().unwrap();
        assert_eq!((a1.len(), a2.len()), (100, 100));
        assert!(a1.last().unwrap()["starred_at"].as_str().unwrap() < a2[0]["starred_at"].as_str().unwrap());

        let (s6, p6) = get_with_accept(&a, &format!("{base}/repos/acme/rocket/stargazers?per_page=100&page=6"), accept);
        assert_eq!(s6, 200);
        assert_eq!(p6.as_array().unwrap().len(), 21);
    }
}
