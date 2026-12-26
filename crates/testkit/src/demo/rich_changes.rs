//! Pull request #45 ("Refresh the launch handbook") for rich-diff and check-annotation testing
//! in `acme/rocket`:
//! - Markdown, PNG, SVG, Jupyter notebook, CSV, Cargo.lock, Git LFS pointer, submodule,
//!   mode-only shell script, and moved-function Rust diffs across 2 commits.
//! - Check-run annotations (`failure`, 2-line `warning`, `notice`) on changed lines of `src/ignite.rs`.
//! - Dependency-graph compare (raised package, new vulnerable package, removed package).
//! - CODEOWNERS errors endpoint.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde_json::{Value, json};

use super::changes::{commit_obj, line_number_of, unified_patch};
use super::data::{days_ago, empty_reactions, hours_ago, user};
use super::{DemoState, IssueData, PullExtraState, ThreadState, code, escape_html, pct_decode_lossy};

const REPO: &str = "acme/rocket";

pub const PR_HANDBOOK: u64 = 45;

pub const HANDBOOK_BASE: &str = "4500000000000000000000000000000000000000";
pub const HANDBOOK_C1: &str = "4501000000000000000000000000000000000001";
pub const HANDBOOK_C2: &str = "4502000000000000000000000000000000000002";

const HANDBOOK_BRANCH: &str = "docs/refresh-launch-handbook";

pub const CHECK_RUN_ID: u64 = 4501;

const PLUME_BASE: &[u8] = include_bytes!("artifact.png");
const PLUME_HEAD: &[u8] = include_bytes!("samples/thrust.png");

const SUBMODULE_OLD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SUBMODULE_NEW: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[derive(Clone, PartialEq, Eq)]
enum Blob {
    Text { body: String, mode: &'static str },
    Binary(&'static [u8]),
}

impl Blob {
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Text { body, .. } => body.as_bytes(),
            Self::Binary(bytes) => bytes,
        }
    }

    fn sha(&self) -> String {
        match self {
            Self::Text { body, .. } => code::blob_sha(body),
            Self::Binary(bytes) => code::blob_sha(&String::from_utf8_lossy(bytes)),
        }
    }
}

type Tree = BTreeMap<String, Blob>;

struct HandbookData {
    trees: [Tree; 3],
    commits: [Value; 2],
}

fn handbook_data() -> &'static HandbookData {
    static DATA: OnceLock<HandbookData> = OnceLock::new();
    DATA.get_or_init(build_handbook_data)
}

fn mona() -> Value {
    user(1, "mona-dev", "Mona Dev", "User")
}

fn ada() -> Value {
    user(3, "ada", "Ada Lin", "User")
}

fn text_blob(body: impl Into<String>) -> Blob {
    Blob::Text { body: body.into(), mode: "100644" }
}

fn exec_blob(body: impl Into<String>) -> Blob {
    Blob::Text { body: body.into(), mode: "100755" }
}

fn build_handbook_data() -> HandbookData {
    let mut base = Tree::new();
    base.insert("docs/handbook.md".into(), text_blob(handbook_md_base()));
    base.insert("assets/plume.png".into(), Blob::Binary(PLUME_BASE));
    base.insert("assets/old-logo.png".into(), Blob::Binary(PLUME_BASE));
    base.insert("assets/badge.svg".into(), text_blob(badge_svg_base()));
    base.insert("analysis/burn.ipynb".into(), text_blob(burn_ipynb_base()));
    base.insert("data/readings.csv".into(), text_blob(readings_csv_base()));
    base.insert("Cargo.lock".into(), text_blob(cargo_lock_base()));
    base.insert("models/engine.bin".into(), text_blob(lfs_pointer_base()));
    base.insert("vendor/telemetry".into(), text_blob(format!("Subproject commit {SUBMODULE_OLD}\n")));
    base.insert("scripts/launch.sh".into(), text_blob(launch_sh()));
    base.insert("src/ignite.rs".into(), text_blob(ignite_rs_base()));

    let mut c1 = base.clone();
    c1.insert("docs/handbook.md".into(), text_blob(handbook_md_head()));
    c1.insert("assets/plume.png".into(), Blob::Binary(PLUME_HEAD));
    c1.remove("assets/old-logo.png");
    c1.insert("assets/patch.png".into(), Blob::Binary(PLUME_HEAD));
    c1.insert("assets/badge.svg".into(), text_blob(badge_svg_head()));
    c1.insert("analysis/burn.ipynb".into(), text_blob(burn_ipynb_head()));
    c1.insert("data/readings.csv".into(), text_blob(readings_csv_head()));

    let mut c2 = c1.clone();
    c2.insert("Cargo.lock".into(), text_blob(cargo_lock_head()));
    c2.insert("models/engine.bin".into(), text_blob(lfs_pointer_head()));
    c2.insert("vendor/telemetry".into(), text_blob(format!("Subproject commit {SUBMODULE_NEW}\n")));
    c2.insert("scripts/launch.sh".into(), exec_blob(launch_sh()));
    c2.insert("src/ignite.rs".into(), text_blob(ignite_rs_head()));

    let author = ada();
    let commits = [
        commit_obj(
            HANDBOOK_C1,
            HANDBOOK_BASE,
            "Refresh handbook docs, visuals, notebook, and sensor readings",
            &author,
            "ada@acme.invalid",
            &days_ago(1),
        ),
        commit_obj(
            HANDBOOK_C2,
            HANDBOOK_C1,
            "Update dependencies, LFS model, telemetry submodule, script mode, and ignite.rs",
            &author,
            "ada@acme.invalid",
            &hours_ago(2),
        ),
    ];

    HandbookData { trees: [base, c1, c2], commits }
}

/// Computes GitHub-style file diff entries from two rich snapshots (supporting binaries and mode-only edits).
fn diff_trees(old: &Tree, new: &Tree, head_sha: &str) -> Vec<Value> {
    let mut entries: BTreeMap<String, Value> = BTreeMap::new();

    for (path, old_blob) in old {
        if new.contains_key(path) {
            continue;
        }
        match old_blob {
            Blob::Text { body, .. } => {
                let (patch, plus, minus) = unified_patch(body, "");
                entries.insert(
                    path.clone(),
                    json!({
                        "sha": old_blob.sha(),
                        "filename": path,
                        "previous_filename": Value::Null,
                        "status": "removed",
                        "additions": plus,
                        "deletions": minus,
                        "changes": plus + minus,
                        "patch": patch,
                        "blob_url": format!("https://github.com/{REPO}/blob/{head_sha}/{path}"),
                    }),
                );
            }
            Blob::Binary(_) => {
                entries.insert(
                    path.clone(),
                    json!({
                        "sha": old_blob.sha(),
                        "filename": path,
                        "previous_filename": Value::Null,
                        "status": "removed",
                        "additions": 0,
                        "deletions": 0,
                        "changes": 0,
                        "blob_url": format!("https://github.com/{REPO}/blob/{head_sha}/{path}"),
                    }),
                );
            }
        }
    }

    for (path, new_blob) in new {
        let Some(old_blob) = old.get(path) else {
            match new_blob {
                Blob::Text { body, .. } => {
                    let (patch, plus, minus) = unified_patch("", body);
                    entries.insert(
                        path.clone(),
                        json!({
                            "sha": new_blob.sha(),
                            "filename": path,
                            "previous_filename": Value::Null,
                            "status": "added",
                            "additions": plus,
                            "deletions": minus,
                            "changes": plus + minus,
                            "patch": patch,
                            "blob_url": format!("https://github.com/{REPO}/blob/{head_sha}/{path}"),
                        }),
                    );
                }
                Blob::Binary(_) => {
                    entries.insert(
                        path.clone(),
                        json!({
                            "sha": new_blob.sha(),
                            "filename": path,
                            "previous_filename": Value::Null,
                            "status": "added",
                            "additions": 0,
                            "deletions": 0,
                            "changes": 0,
                            "blob_url": format!("https://github.com/{REPO}/blob/{head_sha}/{path}"),
                        }),
                    );
                }
            }
            continue;
        };
        if old_blob == new_blob {
            continue;
        }
        match (old_blob, new_blob) {
            (Blob::Binary(_), Blob::Binary(_)) => {
                entries.insert(
                    path.clone(),
                    json!({
                        "sha": new_blob.sha(),
                        "filename": path,
                        "previous_filename": Value::Null,
                        "status": "modified",
                        "additions": 0,
                        "deletions": 0,
                        "changes": 0,
                        "blob_url": format!("https://github.com/{REPO}/blob/{head_sha}/{path}"),
                    }),
                );
            }
            (Blob::Text { body: old_text, .. }, Blob::Text { body: new_text, .. }) if old_text == new_text => {
                // Mode-only change: status "modified", changes 0, no patch.
                entries.insert(
                    path.clone(),
                    json!({
                        "sha": new_blob.sha(),
                        "filename": path,
                        "previous_filename": Value::Null,
                        "status": "modified",
                        "additions": 0,
                        "deletions": 0,
                        "changes": 0,
                        "blob_url": format!("https://github.com/{REPO}/blob/{head_sha}/{path}"),
                    }),
                );
            }
            (Blob::Text { body: old_text, .. }, Blob::Text { body: new_text, .. }) => {
                let (patch, plus, minus) = unified_patch(old_text, new_text);
                entries.insert(
                    path.clone(),
                    json!({
                        "sha": new_blob.sha(),
                        "filename": path,
                        "previous_filename": Value::Null,
                        "status": "modified",
                        "additions": plus,
                        "deletions": minus,
                        "changes": plus + minus,
                        "patch": patch,
                        "blob_url": format!("https://github.com/{REPO}/blob/{head_sha}/{path}"),
                    }),
                );
            }
            _ => {}
        }
    }

    entries.into_values().collect()
}

/// Registers PR #45 ("Refresh the launch handbook") in `acme/rocket`.
pub fn install(st: &mut DemoState) {
    let repo = st.repos.get(REPO).cloned().unwrap_or_else(|| json!({"full_name": REPO}));
    st.issues.insert((REPO.into(), PR_HANDBOOK), pr_handbook(&repo));

    let next = st.next_number.entry(REPO.into()).or_insert(1);
    *next = (*next).max(PR_HANDBOOK + 1);
}

fn pr_handbook(repo: &Value) -> IssueData {
    let data = handbook_data();
    let files = diff_trees(&data.trees[0], &data.trees[2], HANDBOOK_C2);
    let additions: u64 = files.iter().filter_map(|f| f["additions"].as_u64()).sum();
    let deletions: u64 = files.iter().filter_map(|f| f["deletions"].as_u64()).sum();
    let changed_files = files.len() as u64;

    let created = days_ago(1);
    let updated = hours_ago(2);
    let author = ada();
    let reviewer = mona();
    let title = "Refresh the launch handbook";
    let body = "Refreshes the launch handbook, plume imagery, burn notebook, sensor readings, dependencies, and ignition helpers.";
    let body_html = "<p>Refreshes the launch handbook, plume imagery, burn notebook, sensor readings, dependencies, and ignition helpers.</p>";

    let pr = json!({
        "id": 4500, "node_id": "PR_acme_rocket_45", "number": PR_HANDBOOK,
        "title": title, "state": "open", "draft": false, "merged": false,
        "merged_at": null, "merged_by": null, "merge_commit_sha": null,
        "mergeable": true, "mergeable_state": "unstable", "rebaseable": true,
        "html_url": format!("https://github.com/{REPO}/pull/{PR_HANDBOOK}"),
        "user": author, "body": body, "body_html": body_html,
        "author_association": "MEMBER",
        "labels": [], "assignees": [author],
        "requested_reviewers": [reviewer], "requested_teams": [],
        "milestone": null,
        "created_at": created, "updated_at": updated, "closed_at": null,
        "comments": 0, "review_comments": 1, "commits": 2,
        "additions": additions, "deletions": deletions, "changed_files": changed_files,
        "head": {"label": format!("acme:{HANDBOOK_BRANCH}"), "ref": HANDBOOK_BRANCH, "sha": HANDBOOK_C2, "user": author, "repo": repo},
        "base": {"label": "acme:main", "ref": "main", "sha": HANDBOOK_BASE, "user": repo["owner"], "repo": repo},
        "auto_merge": null, "locked": false, "maintainer_can_modify": true,
    });

    let issue = json!({
        "id": 4500, "node_id": "PR_acme_rocket_45", "number": PR_HANDBOOK,
        "title": title, "state": "open", "state_reason": null,
        "html_url": format!("https://github.com/{REPO}/pull/{PR_HANDBOOK}"),
        "user": author, "labels": [], "assignees": [author],
        "milestone": null, "comments": 0,
        "created_at": created, "updated_at": updated, "closed_at": null,
        "body": body, "body_html": body_html,
        "author_association": "MEMBER", "draft": false, "locked": false,
        "pull_request": {"html_url": format!("https://github.com/{REPO}/pull/{PR_HANDBOOK}"), "merged_at": null},
        "repository_url": format!("https://api.github.com/repos/{REPO}"),
        "reactions": empty_reactions(),
        "closed_by": null,
    });

    let timeline = vec![
        json!({
            "event": "committed", "sha": HANDBOOK_C1,
            "message": data.commits[0]["commit"]["message"],
            "author": data.commits[0]["commit"]["author"],
            "committer": data.commits[0]["commit"]["committer"],
            "html_url": data.commits[0]["html_url"],
        }),
        json!({
            "event": "committed", "sha": HANDBOOK_C2,
            "message": data.commits[1]["commit"]["message"],
            "author": data.commits[1]["commit"]["author"],
            "committer": data.commits[1]["commit"]["committer"],
            "html_url": data.commits[1]["html_url"],
        }),
    ];

    let check_runs = json!({
        "total_count": 1,
        "check_runs": [
            {
                "id": CHECK_RUN_ID,
                "name": "cargo clippy & ignite-lint",
                "status": "completed",
                "conclusion": "failure",
                "started_at": hours_ago(2),
                "completed_at": hours_ago(2),
                "html_url": format!("https://github.com/{REPO}/actions/runs/4500/job/{CHECK_RUN_ID}"),
                "details_url": null,
                "app": {"id": 15368, "slug": "github-actions", "name": "GitHub Actions"},
                "output": {
                    "title": "1 failure, 1 warning, 1 notice in src/ignite.rs",
                    "summary": "Found 3 annotations on changed lines in `src/ignite.rs`.",
                    "annotations_count": 3,
                    "annotations_url": format!("https://api.github.com/repos/{REPO}/check-runs/{CHECK_RUN_ID}/annotations"),
                },
            }
        ]
    });

    let viewed: HashMap<String, String> =
        files.iter().filter_map(|f| f["filename"].as_str()).map(|p| (p.into(), "UNVIEWED".into())).collect();

    let review_comments = vec![json!({
        "id": 1451, "node_id": "PRRC_1451", "pull_request_review_id": null, "in_reply_to_id": null,
        "user": reviewer,
        "body": "The new plume render is much sharper — looks great for the handbook.",
        "body_html": "<p>The new plume render is much sharper — looks great for the handbook.</p>",
        "path": "assets/plume.png", "line": null, "original_line": null, "side": null,
        "diff_hunk": "", "commit_id": HANDBOOK_C2, "original_commit_id": HANDBOOK_C1,
        "created_at": hours_ago(1), "updated_at": hours_ago(1),
        "html_url": format!("https://github.com/{REPO}/pull/{PR_HANDBOOK}#discussion_r1451"),
        "author_association": "MEMBER", "reactions": empty_reactions(), "subject_type": "file",
    })];

    let extra = PullExtraState {
        node_id: "PR_acme_rocket_45".into(),
        review_decision: "REVIEW_REQUIRED".into(),
        subscription: "SUBSCRIBED".into(),
        latest_reviews: vec![],
        latest_opinionated_reviews: vec![],
        code_owners: vec![],
        suggested_reviewers: vec![],
        threads: vec![ThreadState { id: "PRRT_1451".into(), resolved: false, comment_ids: vec![1451] }],
        viewed,
        closing_issues: vec![],
        queued: false,
        auto_merge: None,
        archived: false,
    };

    IssueData {
        issue,
        pr: Some(pr),
        timeline,
        review_comments,
        files,
        commits: data.commits.to_vec(),
        check_runs,
        status: json!({"state": "failure", "total_count": 0, "statuses": []}),
        extra: Some(extra),
    }
}

fn handbook_index(rev: &str) -> Option<usize> {
    match rev {
        HANDBOOK_BASE => Some(0),
        HANDBOOK_C1 => Some(1),
        HANDBOOK_C2 | HANDBOOK_BRANCH => Some(2),
        _ => None,
    }
}

fn check_run_annotations() -> Value {
    let head_ignite = ignite_rs_head();
    let max_burn_line = line_number_of(&head_ignite, "pub const MAX_BURN_SECONDS: u64 = 180;");
    let warn_start = line_number_of(&head_ignite, "let pressure_ok =");
    let notice_line = line_number_of(&head_ignite, "pub fn check_chamber_bounds(");
    let blob_href = format!("https://github.com/{REPO}/blob/{HANDBOOK_C2}/src/ignite.rs");

    json!([
        {
            "path": "src/ignite.rs",
            "start_line": max_burn_line,
            "end_line": max_burn_line,
            "start_column": 1,
            "end_column": 40,
            "annotation_level": "failure",
            "title": "Burn duration exceeds Pad A thermal envelope",
            "message": "MAX_BURN_SECONDS = 180 exceeds the 165s static-fire safety limit.",
            "raw_details": "rule: ignite/max-burn-seconds\nactual: 180\nlimit: 165\nSee docs/handbook.md#pre-flight-checklist",
            "blob_href": blob_href,
        },
        {
            "path": "src/ignite.rs",
            "start_line": warn_start,
            "end_line": warn_start + 1,
            "start_column": null,
            "end_column": null,
            "annotation_level": "warning",
            "title": "Unchecked floating-point range comparison",
            "message": "NaN readings bypass both range checks; consider checking `is_finite()`.",
            "raw_details": null,
            "blob_href": blob_href,
        },
        {
            "path": "src/ignite.rs",
            "start_line": notice_line,
            "end_line": notice_line,
            "start_column": null,
            "end_column": null,
            "annotation_level": "notice",
            "title": "Relocated helper function",
            "message": "`check_chamber_bounds` was moved; verify callers and doc links remain valid.",
            "raw_details": null,
            "blob_href": blob_href,
        },
    ])
}

fn dependency_graph_compare() -> Value {
    json!([
        {
            "change_type": "removed",
            "manifest": "Cargo.lock",
            "ecosystem": "cargo",
            "name": "serde",
            "version": "1.0.215",
            "package_url": "pkg:cargo/serde@1.0.215",
            "license": "MIT OR Apache-2.0",
            "source_repository_url": "https://github.com/serde-rs/serde",
            "scope": "runtime",
            "vulnerabilities": [],
        },
        {
            "change_type": "added",
            "manifest": "Cargo.lock",
            "ecosystem": "cargo",
            "name": "serde",
            "version": "1.0.219",
            "package_url": "pkg:cargo/serde@1.0.219",
            "license": "MIT OR Apache-2.0",
            "source_repository_url": "https://github.com/serde-rs/serde",
            "scope": "runtime",
            "vulnerabilities": [],
        },
        {
            "change_type": "added",
            "manifest": "Cargo.lock",
            "ecosystem": "cargo",
            "name": "tar-archive",
            "version": "0.4.2",
            "package_url": "pkg:cargo/tar-archive@0.4.2",
            "license": "MIT",
            "source_repository_url": "https://github.com/acme/tar-archive",
            "scope": "runtime",
            "vulnerabilities": [
                {
                    "severity": "high",
                    "advisory_ghsa_id": "GHSA-9x4m-7p2q-8v3r",
                    "advisory_summary": "Path traversal when unpacking crafted tar headers",
                    "advisory_url": "https://github.com/advisories/GHSA-9x4m-7p2q-8v3r",
                }
            ],
        },
        {
            "change_type": "removed",
            "manifest": "Cargo.lock",
            "ecosystem": "cargo",
            "name": "legacy-crc",
            "version": "0.3.1",
            "package_url": "pkg:cargo/legacy-crc@0.3.1",
            "license": "Apache-2.0",
            "source_repository_url": "https://github.com/acme/legacy-crc",
            "scope": "runtime",
            "vulnerabilities": [],
        },
    ])
}

fn codeowners_errors() -> Value {
    json!({
        "errors": [
            {
                "line": 3,
                "column": 25,
                "kind": "Unknown owner",
                "source": "/src/engine/ @mona-dev @acme/propulsion",
                "suggestion": "The pattern `/src/engine/` references `@acme/propulsion`, which does not have write access to this repository.",
                "message": "Unknown owner on line 3:\n\n  /src/engine/ @mona-dev @acme/propulsion\n                         ^\n",
                "path": ".github/CODEOWNERS",
            }
        ]
    })
}

/// Handles PR #45 endpoints: `commits/{sha}`, `compare/{a}...{b}`, `contents/{path}?ref={sha}`,
/// `check-runs/{id}/annotations`, `dependency-graph/compare/{base}...{head}`, and `codeowners/errors`.
pub(crate) fn handle(
    _st: &DemoState,
    (method, segs, query, _body): (&str, &[&str], &str, &str),
    accept: Option<&str>,
) -> Option<(u16, Value)> {
    if method != "GET" {
        return None;
    }
    let ["repos", "acme", "rocket", rest @ ..] = segs else { return None };
    let data = handbook_data();
    let want_raw = accept.is_some_and(|a| a.contains("raw+json"));
    let want_html = accept.is_some_and(|a| a.contains("html+json"));

    match rest {
        ["check-runs", id, "annotations"] if id.parse::<u64>().ok() == Some(CHECK_RUN_ID) => {
            Some((200, check_run_annotations()))
        }
        ["dependency-graph", "compare", spec @ ..] if !spec.is_empty() => {
            let joined = spec.iter().map(|s| pct_decode_lossy(s)).collect::<Vec<_>>().join("/");
            let (a, b) = joined.split_once("...")?;
            if a == HANDBOOK_BASE && (b == HANDBOOK_C2 || b == HANDBOOK_BRANCH) {
                Some((200, dependency_graph_compare()))
            } else {
                None
            }
        }
        ["codeowners", "errors"] => Some((200, codeowners_errors())),
        ["commits", sha] => {
            let idx = match *sha {
                HANDBOOK_C1 => 1,
                HANDBOOK_C2 => 2,
                _ => return None,
            };
            let files = diff_trees(&data.trees[idx - 1], &data.trees[idx], sha);
            let sum = |key: &str| files.iter().filter_map(|f| f[key].as_u64()).sum::<u64>();
            let mut full = data.commits[idx - 1].clone();
            full["stats"] = json!({
                "additions": sum("additions"),
                "deletions": sum("deletions"),
                "total": sum("changes"),
            });
            full["files"] = Value::Array(files);
            Some((200, full))
        }
        ["compare", spec @ ..] => {
            let joined = spec.iter().map(|s| pct_decode_lossy(s)).collect::<Vec<_>>().join("/");
            let (a, b) = joined.split_once("...")?;
            let ia = handbook_index(a)?;
            let ib = handbook_index(b)?;
            let sha_at = |i: usize| [HANDBOOK_BASE, HANDBOOK_C1, HANDBOOK_C2][i];
            let commit_at = |i: usize| {
                if i == 0 { json!({"sha": HANDBOOK_BASE}) } else { data.commits[i - 1].clone() }
            };
            let (status, ahead_by, behind_by, merge_base, commits, files) = if ia <= ib {
                let commits: Vec<Value> = (ia..ib).map(|i| data.commits[i].clone()).collect();
                let files = diff_trees(&data.trees[ia], &data.trees[ib], sha_at(ib));
                let status = if ia == ib { "identical" } else { "ahead" };
                (status, ib - ia, 0, ia, commits, files)
            } else {
                ("behind", 0, ia - ib, ib, Vec::new(), Vec::new())
            };
            Some((
                200,
                json!({
                    "status": status,
                    "ahead_by": ahead_by,
                    "behind_by": behind_by,
                    "total_commits": commits.len(),
                    "base_commit": commit_at(ia),
                    "merge_base_commit": commit_at(merge_base),
                    "commits": commits,
                    "files": files,
                }),
            ))
        }
        ["contents", path @ ..] => {
            let rev = query.split('&').find_map(|p| p.strip_prefix("ref=")).map(pct_decode_lossy)?;
            let idx = handbook_index(&rev)?;
            let joined = path.iter().map(|s| pct_decode_lossy(s)).collect::<Vec<_>>().join("/");
            let Some(blob) = data.trees[idx].get(&joined) else {
                return Some((404, json!({"message": "Not Found"})));
            };
            if want_html && joined == "docs/handbook.md" {
                let html = if idx == 0 { HANDBOOK_HTML_BASE } else { HANDBOOK_HTML_HEAD };
                return Some((200, Value::String(html.into())));
            }
            if want_raw {
                let raw = match blob {
                    Blob::Text { body, .. } => body.clone(),
                    Blob::Binary(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                };
                return Some((200, Value::String(raw)));
            }
            if want_html && let Blob::Text { body, .. } = blob {
                return Some((200, Value::String(format!("<pre>{}</pre>", escape_html(body)))));
            }
            let bytes = blob.as_bytes();
            Some((
                200,
                json!({
                    "name": joined.rsplit('/').next().unwrap_or(&joined),
                    "path": joined,
                    "sha": blob.sha(),
                    "size": bytes.len(),
                    "type": "file",
                    "encoding": "base64",
                    "content": BASE64_STANDARD.encode(bytes),
                    "html_url": format!("https://github.com/{REPO}/blob/{rev}/{joined}"),
                    "download_url": format!("https://raw.githubusercontent.com/{REPO}/{rev}/{joined}"),
                }),
            ))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// File contents for PR #45
// ---------------------------------------------------------------------------

const HANDBOOK_HTML_BASE: &str = "\
<div id=\"file\" class=\"md\" data-path=\"docs/handbook.md\">\
<article class=\"markdown-body entry-content container-lg\" itemprop=\"text\">\
<h1>Launch Handbook</h1>\
<p>This handbook covers pre-flight verification for single-stage test firings on Pad A.</p>\
<h2>Pre-flight Checklist</h2>\
<ul>\
<li>Verify LOX tank pressure is nominal</li>\
<li>Confirm telemetry downlink lock</li>\
</ul>\
<h2>Legacy Manual Override</h2>\
<p>Pull the red handle on console 2 to abort manually during ground tests.</p>\
</article></div>";

const HANDBOOK_HTML_HEAD: &str = "\
<div id=\"file\" class=\"md\" data-path=\"docs/handbook.md\">\
<article class=\"markdown-body entry-content container-lg\" itemprop=\"text\">\
<h1>Launch Handbook</h1>\
<p>This handbook covers pre-flight verification and automated abort limits for two-stage orbital flights on Pad A and Pad B.</p>\
<h2>Pre-flight Checklist</h2>\
<ul>\
<li>Verify LOX tank pressure is nominal</li>\
<li>Confirm telemetry downlink lock</li>\
<li>Arm autonomous flight termination system</li>\
</ul>\
</article></div>";

fn handbook_md_base() -> String {
    "\
# Launch Handbook

This handbook covers pre-flight verification for single-stage test firings on Pad A.

## Pre-flight Checklist

- Verify LOX tank pressure is nominal
- Confirm telemetry downlink lock

## Legacy Manual Override

Pull the red handle on console 2 to abort manually during ground tests.
"
    .into()
}

fn handbook_md_head() -> String {
    "\
# Launch Handbook

This handbook covers pre-flight verification and automated abort limits for two-stage orbital flights on Pad A and Pad B.

## Pre-flight Checklist

- Verify LOX tank pressure is nominal
- Confirm telemetry downlink lock
- Arm autonomous flight termination system
"
    .into()
}

fn badge_svg_base() -> String {
    "\
<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"24\" viewBox=\"0 0 120 24\">
  <rect width=\"120\" height=\"24\" rx=\"4\" fill=\"#57606a\"/>
  <text x=\"60\" y=\"16\" text-anchor=\"middle\" fill=\"#ffffff\" font-size=\"12\">LAUNCH v1</text>
</svg>
"
    .into()
}

fn badge_svg_head() -> String {
    "\
<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"140\" height=\"24\" viewBox=\"0 0 140 24\">
  <rect width=\"140\" height=\"24\" rx=\"4\" fill=\"#1a7f37\"/>
  <text x=\"70\" y=\"16\" text-anchor=\"middle\" fill=\"#ffffff\" font-size=\"12\">LAUNCH v2</text>
</svg>
"
    .into()
}

fn burn_ipynb_base() -> String {
    "\
{
 \"cells\": [
  {
   \"cell_type\": \"markdown\",
   \"metadata\": {},
   \"source\": [
    \"# Burn Analysis\\n\",
    \"\\n\",
    \"Static-fire chamber telemetry.\"
   ]
  },
  {
   \"cell_type\": \"code\",
   \"execution_count\": 1,
   \"metadata\": {},
   \"source\": [
    \"thrust_kn = [820.0, 845.2, 851.7]\\n\",
    \"print(f\\\"peak={max(thrust_kn):.1f} kN\\\")\"
   ],
   \"outputs\": [
    {
     \"output_type\": \"stream\",
     \"name\": \"stdout\",
     \"text\": [
      \"peak=851.7 kN\\n\"
     ]
    }
   ]
  }
 ],
 \"metadata\": {
  \"language_info\": {
   \"name\": \"python\"
  }
 },
 \"nbformat\": 4,
 \"nbformat_minor\": 5
}
"
    .into()
}

fn burn_ipynb_head() -> String {
    "\
{
 \"cells\": [
  {
   \"cell_type\": \"markdown\",
   \"metadata\": {},
   \"source\": [
    \"# Burn Analysis\\n\",
    \"\\n\",
    \"Static-fire chamber telemetry.\"
   ]
  },
  {
   \"cell_type\": \"code\",
   \"execution_count\": 1,
   \"metadata\": {},
   \"source\": [
    \"thrust_kn = [820.0, 845.2, 851.7, 862.4]\\n\",
    \"print(f\\\"peak={max(thrust_kn):.1f} kN\\\")\"
   ],
   \"outputs\": [
    {
     \"output_type\": \"stream\",
     \"name\": \"stdout\",
     \"text\": [
      \"peak=862.4 kN\\n\"
     ]
    }
   ]
  },
  {
   \"cell_type\": \"markdown\",
   \"metadata\": {},
   \"source\": [
    \"## Summary\\n\",
    \"\\n\",
    \"Peak thrust increased by 10.7 kN after injector tuning.\"
   ]
  }
 ],
 \"metadata\": {
  \"language_info\": {
   \"name\": \"python\"
  }
 },
 \"nbformat\": 4,
 \"nbformat_minor\": 5
}
"
    .into()
}

fn readings_csv_base() -> String {
    "\
sensor,value,unit,status
chamber_p,238.4,bar,ok
lox_temp,91.2,K,ok
purge_valve,0.0,bar,legacy
fuel_p,4.4,bar,ok
"
    .into()
}

fn readings_csv_head() -> String {
    "\
sensor,value,unit,status
chamber_p,241.0,bar,ok
lox_temp,91.2,K,ok
fuel_p,4.4,bar,ok
stage2_igniter,28.1,V,ok
"
    .into()
}

fn cargo_lock_base() -> String {
    "\
# This file is automatically @generated by Cargo.
version = 4

[[package]]
name = \"acme-rocket\"
version = \"1.4.0\"
dependencies = [
 \"legacy-crc\",
 \"serde\",
]

[[package]]
name = \"legacy-crc\"
version = \"0.3.1\"
source = \"registry+https://github.com/rust-lang/crates.io-index\"
checksum = \"0000000000000000000000000000000000000000000000000000000000000031\"

[[package]]
name = \"serde\"
version = \"1.0.215\"
source = \"registry+https://github.com/rust-lang/crates.io-index\"
checksum = \"0000000000000000000000000000000000000000000000000000000000000215\"
"
    .into()
}

fn cargo_lock_head() -> String {
    "\
# This file is automatically @generated by Cargo.
version = 4

[[package]]
name = \"acme-rocket\"
version = \"1.4.0\"
dependencies = [
 \"serde\",
 \"tar-archive\",
]

[[package]]
name = \"serde\"
version = \"1.0.219\"
source = \"registry+https://github.com/rust-lang/crates.io-index\"
checksum = \"0000000000000000000000000000000000000000000000000000000000000219\"

[[package]]
name = \"tar-archive\"
version = \"0.4.2\"
source = \"registry+https://github.com/rust-lang/crates.io-index\"
checksum = \"0000000000000000000000000000000000000000000000000000000000000042\"
"
    .into()
}

fn lfs_pointer_base() -> String {
    "\
version https://git-lfs.github.com/spec/v1
oid sha256:1111111111111111111111111111111111111111111111111111111111111111
size 1048576
"
    .into()
}

fn lfs_pointer_head() -> String {
    "\
version https://git-lfs.github.com/spec/v1
oid sha256:2222222222222222222222222222222222222222222222222222222222222222
size 1572864
"
    .into()
}

fn launch_sh() -> String {
    "\
#!/usr/bin/env bash
set -euo pipefail
echo \"Running pre-launch checks for acme/rocket\"
"
    .into()
}

const MOVED_CHAMBER_FN: &str = "\
pub fn check_chamber_bounds(bar: f64, temp_k: f64) -> bool {
    let min_bar = 120.0;
    let max_bar = 250.0;
    let pressure_ok = bar >= min_bar && bar <= max_bar;
    let temp_ok = temp_k >= 85.0 && temp_k <= 110.0;
    let both_ok = pressure_ok && temp_ok;
    both_ok
}";

fn ignite_rs_base() -> String {
    format!(
        "\
//! Igniter startup and chamber validation helpers.

{MOVED_CHAMBER_FN}

pub const MIN_IGNITER_VOLTS: f32 = 24.0;
pub const MAX_BURN_SECONDS: u64 = 162;

pub struct IgniterState {{
    pub armed: bool,
    pub voltage_v: f32,
    pub elapsed_s: u64,
}}

impl IgniterState {{
    pub fn ready(&self) -> bool {{
        self.armed && self.voltage_v >= MIN_IGNITER_VOLTS
    }}

    pub fn within_burn_limit(&self) -> bool {{
        self.elapsed_s <= MAX_BURN_SECONDS
    }}
}}
"
    )
}

fn ignite_rs_head() -> String {
    format!(
        "\
//! Igniter startup and chamber validation helpers.

pub const MIN_IGNITER_VOLTS: f32 = 24.0;
pub const MAX_BURN_SECONDS: u64 = 180;

pub struct IgniterState {{
    pub armed: bool,
    pub voltage_v: f32,
    pub elapsed_s: u64,
}}

impl IgniterState {{
    pub fn ready(&self) -> bool {{
        self.armed && self.voltage_v >= MIN_IGNITER_VOLTS
    }}

    pub fn within_burn_limit(&self) -> bool {{
        self.elapsed_s <= MAX_BURN_SECONDS
    }}
}}

{MOVED_CHAMBER_FN}
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;
    use crate::demo::changes::{CATALOG_C1, PR_CATALOG};

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into()
    }

    fn get_json(a: &ureq::Agent, url: &str) -> (u16, Option<String>, Value) {
        let mut r = a.get(url).header("Authorization", "Bearer demo-1").call().unwrap();
        let status = r.status().as_u16();
        let link = r.headers().get("Link").and_then(|v| v.to_str().ok()).map(String::from);
        let val = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
        (status, link, val)
    }

    fn added_line_numbers(patch: &str) -> Vec<u64> {
        let mut out = Vec::new();
        let mut new_line = 0u64;
        for line in patch.lines() {
            if let Some(rest) = line.strip_prefix("@@ ") {
                let plus_part = rest.split_whitespace().nth(1).unwrap().trim_start_matches('+');
                new_line = plus_part.split(',').next().unwrap().parse().unwrap();
            } else if line.starts_with('+') {
                out.push(new_line);
                new_line += 1;
            } else if line.starts_with(' ') {
                new_line += 1;
            }
        }
        out
    }

    #[test]
    fn pr45_metadata_files_and_contents() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();

        let (s, _, pr) = get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}"));
        assert_eq!(s, 200);
        assert_eq!(pr["title"], "Refresh the launch handbook");
        assert_eq!(pr["state"], "open");
        assert_ne!(pr["user"]["login"], "mona-dev");
        assert_eq!(pr["commits"], 2);
        assert_eq!(pr["base"]["sha"], HANDBOOK_BASE);
        assert_eq!(pr["head"]["sha"], HANDBOOK_C2);

        let (s, _, commits) = get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/commits"));
        assert_eq!(s, 200);
        assert_eq!(commits.as_array().unwrap().len(), 2);

        let (s, _, files) = get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/files?per_page=100"));
        assert_eq!(s, 200);
        let files = files.as_array().unwrap();
        assert_eq!(files.len(), 12);

        let file = |name: &str| files.iter().find(|f| f["filename"] == name).unwrap();

        // Binary PNG has no patch; base and head PNGs are valid and differ in size.
        let plume = file("assets/plume.png");
        assert_eq!(plume["status"], "modified");
        assert!(plume.get("patch").is_none());
        let (sb, _, jb) =
            get_json(&a, &format!("{base_url}/repos/{REPO}/contents/assets/plume.png?ref={HANDBOOK_BASE}"));
        let (sh, _, jh) = get_json(&a, &format!("{base_url}/repos/{REPO}/contents/assets/plume.png?ref={HANDBOOK_C2}"));
        assert_eq!((sb, sh), (200, 200));
        let b_bytes = BASE64_STANDARD.decode(jb["content"].as_str().unwrap()).unwrap();
        let h_bytes = BASE64_STANDARD.decode(jh["content"].as_str().unwrap()).unwrap();
        assert!(b_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(h_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_ne!(b_bytes.len(), h_bytes.len());

        // Mode-only script has status modified, changes 0, no patch.
        let launch = file("scripts/launch.sh");
        assert_eq!(launch["status"], "modified");
        assert_eq!(launch["changes"], 0);
        assert!(launch.get("patch").is_none());

        // Submodule patch contains -Subproject commit and +Subproject commit.
        let sub = file("vendor/telemetry");
        let sub_patch = sub["patch"].as_str().unwrap();
        assert!(sub_patch.contains(&format!("-Subproject commit {SUBMODULE_OLD}")));
        assert!(sub_patch.contains(&format!("+Subproject commit {SUBMODULE_NEW}")));

        // LFS pointer has a normal text patch.
        let lfs = file("models/engine.bin");
        assert!(lfs["patch"].as_str().unwrap().contains("version https://git-lfs.github.com/spec/v1"));

        // docs/handbook.md supports html+json for both base and head.
        let get_html = |rev: &str| {
            let mut r = a
                .get(format!("{base_url}/repos/{REPO}/contents/docs/handbook.md?ref={rev}"))
                .header("Authorization", "Bearer demo-1")
                .header("Accept", "application/vnd.github.html+json")
                .call()
                .unwrap();
            assert_eq!(r.status(), 200);
            r.body_mut().read_to_string().unwrap()
        };
        let html_base = get_html(HANDBOOK_BASE);
        let html_head = get_html(HANDBOOK_C2);
        assert!(html_base.contains("Legacy Manual Override"));
        assert!(!html_head.contains("Legacy Manual Override"));
        assert!(html_head.contains("Arm autonomous flight termination system"));

        // Every file is readable at base and head via raw+json when present at that revision.
        for f in files {
            let name = f["filename"].as_str().unwrap();
            let status = f["status"].as_str().unwrap();
            for rev in [HANDBOOK_BASE, HANDBOOK_C2] {
                let expected = match (status, rev) {
                    ("added", HANDBOOK_BASE) | ("removed", HANDBOOK_C2) => 404,
                    _ => 200,
                };
                let r = a
                    .get(format!("{base_url}/repos/{REPO}/contents/{name}?ref={rev}"))
                    .header("Authorization", "Bearer demo-1")
                    .header("Accept", "application/vnd.github.raw+json")
                    .call()
                    .unwrap();
                assert_eq!(r.status(), expected, "unexpected raw status for {name}@{rev}");
            }
        }
    }

    #[test]
    fn pr45_annotations_dependency_graph_and_codeowners_errors() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();

        // Check run shows on head commit with output.annotations_count == 3.
        let (s, _, runs) = get_json(&a, &format!("{base_url}/repos/{REPO}/commits/{HANDBOOK_C2}/check-runs"));
        assert_eq!(s, 200);
        let run = &runs["check_runs"][0];
        assert_eq!(run["id"], CHECK_RUN_ID);
        assert_eq!(run["output"]["annotations_count"], 3);

        // Annotations endpoint returns failure, 2-line warning, and notice on changed lines of src/ignite.rs.
        let (s, _, anns) = get_json(&a, &format!("{base_url}/repos/{REPO}/check-runs/{CHECK_RUN_ID}/annotations"));
        assert_eq!(s, 200);
        let anns = anns.as_array().unwrap();
        assert_eq!(anns.len(), 3);
        let fail = anns.iter().find(|x| x["annotation_level"] == "failure").unwrap();
        assert!(fail["title"].as_str().is_some());
        assert!(fail["raw_details"].as_str().is_some());
        let warn = anns.iter().find(|x| x["annotation_level"] == "warning").unwrap();
        assert_eq!(warn["end_line"].as_u64().unwrap(), warn["start_line"].as_u64().unwrap() + 1);
        let notice = anns.iter().find(|x| x["annotation_level"] == "notice").unwrap();
        assert_eq!(notice["path"], "src/ignite.rs");

        // Verify all annotation lines are added/changed lines in src/ignite.rs's diff.
        let (s, _, files) = get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/files?per_page=100"));
        assert_eq!(s, 200);
        let ignite = files.as_array().unwrap().iter().find(|f| f["filename"] == "src/ignite.rs").unwrap();
        let added_lines = added_line_numbers(ignite["patch"].as_str().unwrap());
        for ann in anns {
            let start = ann["start_line"].as_u64().unwrap();
            let end = ann["end_line"].as_u64().unwrap();
            for line in start..=end {
                assert!(added_lines.contains(&line), "annotation line {line} not in changed lines {added_lines:?}");
            }
        }
        assert!(MOVED_CHAMBER_FN.lines().count() >= 6);

        // Single commits and compare endpoint work for PR 45.
        let (s, _, c1) = get_json(&a, &format!("{base_url}/repos/{REPO}/commits/{HANDBOOK_C1}"));
        assert_eq!(s, 200);
        assert_eq!(c1["files"].as_array().unwrap().len(), 7);
        let (s, _, c2) = get_json(&a, &format!("{base_url}/repos/{REPO}/commits/{HANDBOOK_C2}"));
        assert_eq!(s, 200);
        assert_eq!(c2["files"].as_array().unwrap().len(), 5);
        let (s, _, cmp) = get_json(&a, &format!("{base_url}/repos/{REPO}/compare/{HANDBOOK_BASE}...{HANDBOOK_C2}"));
        assert_eq!(s, 200);
        assert_eq!(cmp["commits"].as_array().unwrap().len(), 2);
        assert_eq!(cmp["files"].as_array().unwrap().len(), 12);

        // Dependency graph compare for PR 45.
        let (s, _, deps) =
            get_json(&a, &format!("{base_url}/repos/{REPO}/dependency-graph/compare/{HANDBOOK_BASE}...{HANDBOOK_C2}"));
        assert_eq!(s, 200);
        let deps = deps.as_array().unwrap();
        assert_eq!(deps.len(), 4);
        assert!(deps.iter().any(|d| d["name"] == "serde" && d["change_type"] == "removed"));
        assert!(deps.iter().any(|d| d["name"] == "serde" && d["change_type"] == "added"));
        assert!(deps.iter().any(|d| { d["change_type"] == "added" && d["vulnerabilities"][0]["severity"] == "high" }));
        assert!(deps.iter().any(|d| d["name"] == "legacy-crc" && d["change_type"] == "removed"));

        // CODEOWNERS errors endpoint.
        let (s, _, errs) = get_json(&a, &format!("{base_url}/repos/{REPO}/codeowners/errors?ref={HANDBOOK_C2}"));
        assert_eq!(s, 200);
        let err = &errs["errors"][0];
        for key in ["line", "column", "kind", "source", "suggestion", "message", "path"] {
            assert!(!err[key].is_null(), "missing codeowners error field {key}");
        }
    }

    #[test]
    fn pr44_commit_files_are_paged_in_300_file_pages() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();

        let (s1, link1, p1) = get_json(&a, &format!("{base_url}/repos/{REPO}/commits/{CATALOG_C1}"));
        assert_eq!(s1, 200);
        assert_eq!(p1["sha"], CATALOG_C1);
        assert_eq!(p1["files"].as_array().unwrap().len(), 300);
        let link1 = link1.expect("Link header on page 1 of commit");
        assert!(link1.contains("rel=\"next\""));
        assert!(link1.contains("page=2"));

        let (s2, link2, p2) = get_json(&a, &format!("{base_url}/repos/{REPO}/commits/{CATALOG_C1}?page=2"));
        assert_eq!(s2, 200);
        assert_eq!(p2["sha"], CATALOG_C1);
        assert_eq!(p2["files"].as_array().unwrap().len(), 300);
        assert_ne!(p1["files"][0]["filename"], p2["files"][0]["filename"]);
        assert!(link2.unwrap().contains("page=3"));

        // Page 11 has the final 101 of 3101 files and no next Link.
        let (s11, link11, p11) = get_json(&a, &format!("{base_url}/repos/{REPO}/commits/{CATALOG_C1}?page=11"));
        assert_eq!(s11, 200);
        assert_eq!(p11["sha"], CATALOG_C1);
        assert_eq!(p11["files"].as_array().unwrap().len(), 101);
        assert!(link11.is_none());

        // Sanity check PR 44 still reports all files.
        let (sp, _, pr44) = get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_CATALOG}"));
        assert_eq!(sp, 200);
        assert_eq!(pr44["changed_files"], 3101);
    }

    #[test]
    fn pr45_contents_at_all_revisions() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();
        let data = handbook_data();
        let revs = [(0, HANDBOOK_BASE), (1, HANDBOOK_C1), (2, HANDBOOK_C2)];

        let (s, _, files) = get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/files?per_page=100"));
        assert_eq!(s, 200);
        let paths: Vec<String> =
            files.as_array().unwrap().iter().map(|f| f["filename"].as_str().unwrap().to_string()).collect();

        for path in &paths {
            for (idx, rev) in revs {
                let url = format!("{base_url}/repos/{REPO}/contents/{path}?ref={rev}");
                let expected = data.trees[idx].get(path);

                let (status, _, json) = get_json(&a, &url);
                let mut raw_resp = a
                    .get(&url)
                    .header("Authorization", "Bearer demo-1")
                    .header("Accept", "application/vnd.github.raw+json")
                    .call()
                    .unwrap();

                match expected {
                    None => {
                        assert_eq!(status, 404, "expected 404 for {path}@{rev}");
                        assert_eq!(raw_resp.status(), 404, "expected raw 404 for {path}@{rev}");
                    }
                    Some(blob) => {
                        assert_eq!(status, 200, "expected 200 for {path}@{rev}");
                        assert_eq!(json["encoding"], "base64");
                        assert_eq!(json["size"], blob.as_bytes().len());
                        assert_eq!(
                            json["download_url"],
                            format!("https://raw.githubusercontent.com/{REPO}/{rev}/{path}")
                        );
                        let decoded = BASE64_STANDARD.decode(json["content"].as_str().unwrap()).unwrap();
                        assert_eq!(decoded, blob.as_bytes());

                        assert_eq!(raw_resp.status(), 200, "expected raw 200 for {path}@{rev}");
                        let raw_body = raw_resp.body_mut().read_to_string().unwrap();
                        if let Blob::Text { body, .. } = blob {
                            assert_eq!(&raw_body, body);
                        }
                    }
                }
            }
        }

        // Rendered HTML for docs/handbook.md at all three revisions.
        for (idx, rev) in revs {
            let mut r = a
                .get(format!("{base_url}/repos/{REPO}/contents/docs/handbook.md?ref={rev}"))
                .header("Authorization", "Bearer demo-1")
                .header("Accept", "application/vnd.github.html+json")
                .call()
                .unwrap();
            assert_eq!(r.status(), 200);
            let html = r.body_mut().read_to_string().unwrap();
            if idx == 0 {
                assert!(html.contains("Legacy Manual Override"));
            } else {
                assert!(html.contains("Arm autonomous flight termination system"));
            }
        }

        // Non-existent path answers 404 at every revision.
        for (_, rev) in revs {
            let (s, _, _) = get_json(&a, &format!("{base_url}/repos/{REPO}/contents/no/such/file.txt?ref={rev}"));
            assert_eq!(s, 404);
        }
    }

    #[test]
    fn pr45_added_and_removed_files() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();

        let (s, _, files) = get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/files?per_page=100"));
        assert_eq!(s, 200);
        let files = files.as_array().unwrap();

        let patch_png = files.iter().find(|f| f["filename"] == "assets/patch.png").unwrap();
        assert_eq!(patch_png["status"], "added");
        assert!(patch_png.get("patch").is_none());
        assert_eq!(patch_png["changes"], 0);

        let old_logo = files.iter().find(|f| f["filename"] == "assets/old-logo.png").unwrap();
        assert_eq!(old_logo["status"], "removed");
        assert!(old_logo.get("patch").is_none());
        assert_eq!(old_logo["changes"], 0);

        // diff_trees also emits entries for removed text files.
        let mut old = Tree::new();
        old.insert("gone.txt".into(), text_blob("line1\nline2\n"));
        old.insert("gone.bin".into(), Blob::Binary(PLUME_BASE));
        let mut new = Tree::new();
        new.insert("added.bin".into(), Blob::Binary(PLUME_HEAD));
        let diff = diff_trees(&old, &new, HANDBOOK_C2);
        let gone_txt = diff.iter().find(|f| f["filename"] == "gone.txt").unwrap();
        assert_eq!(gone_txt["status"], "removed");
        assert_eq!(gone_txt["deletions"], 2);
        assert!(gone_txt["patch"].as_str().unwrap().contains("-line1"));
        let gone_bin = diff.iter().find(|f| f["filename"] == "gone.bin").unwrap();
        assert_eq!(gone_bin["status"], "removed");
        assert!(gone_bin.get("patch").is_none());
        let added_bin = diff.iter().find(|f| f["filename"] == "added.bin").unwrap();
        assert_eq!(added_bin["status"], "added");
        assert!(added_bin.get("patch").is_none());
    }

    #[test]
    fn pr45_whole_file_comments_and_threads() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();

        // Existing whole-file comment by mona-dev on assets/plume.png.
        let (s, _, comments) = get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/comments"));
        assert_eq!(s, 200);
        let comments = comments.as_array().unwrap();
        let existing = comments.iter().find(|c| c["id"] == 1451).unwrap();
        assert_eq!(existing["user"]["login"], "mona-dev");
        assert_eq!(existing["path"], "assets/plume.png");
        assert_eq!(existing["subject_type"], "file");
        assert!(existing["line"].is_null());
        assert!(existing["original_line"].is_null());

        let fetch_threads = || {
            let mut r = a
                .post(format!("{base_url}/graphql"))
                .header("Authorization", "Bearer demo-1")
                .send(
                    json!({
                        "query": "query PullExtra($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads{nodes{id isResolved isOutdated comments{nodes{databaseId}}}}}}}",
                        "variables": {"owner": "acme", "name": "rocket", "number": PR_HANDBOOK},
                    })
                    .to_string(),
                )
                .unwrap();
            assert_eq!(r.status(), 200);
            let v: Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
            v["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"].as_array().unwrap().clone()
        };

        let threads = fetch_threads();
        assert!(threads.iter().any(|t| {
            t["id"] == "PRRT_1451"
                && t["isResolved"] == false
                && t["isOutdated"] == false
                && t["comments"]["nodes"][0]["databaseId"] == 1451
        }));

        // POST a whole-file comment without line or side.
        let mut r = a
            .post(format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/comments"))
            .header("Authorization", "Bearer demo-1")
            .send(
                json!({
                    "subject_type": "file",
                    "path": "assets/patch.png",
                    "commit_id": HANDBOOK_C2,
                    "body": "Mission patch colors look crisp.",
                })
                .to_string(),
            )
            .unwrap();
        assert_eq!(r.status(), 201);
        let file_comment: Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
        assert_eq!(file_comment["subject_type"], "file");
        assert!(file_comment["line"].is_null());
        assert!(file_comment["original_line"].is_null());
        assert_eq!(file_comment["path"], "assets/patch.png");
        assert_eq!(file_comment["commit_id"], HANDBOOK_C2);

        // POST a line comment.
        let mut r = a
            .post(format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/comments"))
            .header("Authorization", "Bearer demo-1")
            .send(
                json!({
                    "path": "src/ignite.rs",
                    "commit_id": HANDBOOK_C2,
                    "line": 4,
                    "side": "RIGHT",
                    "body": "Double-check MAX_BURN_SECONDS.",
                })
                .to_string(),
            )
            .unwrap();
        assert_eq!(r.status(), 201);
        let line_comment: Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
        assert_eq!(line_comment["subject_type"], "line");
        assert_eq!(line_comment["line"], 4);
        assert_eq!(line_comment["original_line"], 4);

        // A review takes only comments on lines.
        let review = |comments: Value| {
            let sent = a
                .post(format!("{base_url}/repos/{REPO}/pulls/{PR_HANDBOOK}/reviews"))
                .header("Authorization", "Bearer demo-1")
                .send(json!({ "event": "COMMENT", "body": "", "comments": comments }).to_string());
            sent.unwrap().status()
        };
        assert_eq!(review(json!([{"subject_type": "file", "path": "assets/badge.svg", "body": "Clean."}])), 422);
        assert_eq!(review(json!([{"path": "src/ignite.rs", "line": 3, "side": "RIGHT", "body": "Fine."}])), 200);

        // Newly posted whole-file comment thread is not marked outdated.
        let file_cid = file_comment["id"].as_u64().unwrap();
        let threads = fetch_threads();
        assert!(
            threads.iter().any(|t| { t["isOutdated"] == false && t["comments"]["nodes"][0]["databaseId"] == file_cid })
        );
    }
}
