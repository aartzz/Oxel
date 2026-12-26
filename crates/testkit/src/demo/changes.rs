//! Pull requests for the "Files changed" tab of `acme/rocket`:
//! - #43 "Ignition sequence with a second stage": 3 commits, real text snapshots, multi-hunk gaps,
//!   whitespace-only and indented diffs, generated/vendored/lockfile/rename/add/remove files,
//!   CODEOWNERS, `.gitattributes`, and active/outdated/resolved review threads.
//! - #44 "Star catalog": 3,100 files across 30 folders plus a 50,000-line CSV for paging tests.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde_json::{Value, json};

use super::data::{days_ago, empty_reactions, hours_ago, mins_ago, user};
use super::{DemoState, IssueData, PullExtraState, ThreadState, code, pct_decode_lossy, walled};
use crate::Recorded;

const REPO: &str = "acme/rocket";

pub const PR_IGNITION: u64 = 43;
pub const PR_CATALOG: u64 = 44;

pub const IGNITION_BASE: &str = "1900000000000000000000000000000000000000";
pub const IGNITION_C1: &str = "1901000000000000000000000000000000000001";
pub const IGNITION_C2: &str = "1902000000000000000000000000000000000002";
pub const IGNITION_C3: &str = "1903000000000000000000000000000000000003";

pub const CATALOG_BASE: &str = "57a0000000000000000000000000000000000000";
pub const CATALOG_C1: &str = "57a1000000000000000000000000000000000001";

const IGNITION_BRANCH: &str = "feat/second-stage-ignition";
const CATALOG_BRANCH: &str = "feat/star-catalog";

const CODEOWNERS: &str = "\
# Default owners for acme/rocket
* @ada
/src/engine/ @mona-dev @acme/propulsion
docs/ @priya-ops
";

const GITATTRIBUTES: &str = "*.gen.ts linguist-generated=true\n";

type Tree = BTreeMap<String, String>;

struct IgnitionData {
    trees: [Tree; 4],
    commits: [Value; 3],
}

fn ignition_data() -> &'static IgnitionData {
    static DATA: OnceLock<IgnitionData> = OnceLock::new();
    DATA.get_or_init(build_ignition_data)
}

fn mona() -> Value {
    user(1, "mona-dev", "Mona Dev", "User")
}

fn ada() -> Value {
    user(3, "ada", "Ada Lin", "User")
}

fn priya() -> Value {
    user(5, "priya-ops", "Priya Ops", "User")
}

fn git_actor(name: &str, email: &str, date: &str) -> Value {
    json!({"name": name, "email": email, "date": date})
}

pub(crate) fn commit_obj(sha: &str, parent: &str, message: &str, author: &Value, email: &str, date: &str) -> Value {
    let name = author["name"].as_str().unwrap_or("Ada Lin");
    json!({
        "sha": sha,
        "html_url": format!("https://github.com/{REPO}/commit/{sha}"),
        "author": author,
        "committer": author,
        "commit": {
            "message": message,
            "author": git_actor(name, email, date),
            "committer": git_actor(name, email, date),
            "comment_count": 0,
            "verification": {"verified": true, "reason": "valid"},
        },
        "parents": [{"sha": parent}],
    })
}

fn build_ignition_data() -> IgnitionData {
    let mut base = Tree::new();
    base.insert(".github/CODEOWNERS".into(), CODEOWNERS.into());
    base.insert(".gitattributes".into(), GITATTRIBUTES.into());
    base.insert("src/engine/ignition.rs".into(), ignition_rs_base());
    base.insert("src/engine/nozzle.rs".into(), nozzle_rs_base());
    base.insert("src/engine/format.rs".into(), format_rs_base());
    base.insert("Cargo.lock".into(), cargo_lock_base());
    base.insert("web/schema.gen.ts".into(), schema_gen_base());
    base.insert("vendor/tiny/tiny.c".into(), tiny_c_base());
    base.insert("docs/old-checklist.md".into(), old_checklist_md());
    base.insert("assets/plan.txt".into(), flight_plan_txt());

    let mut c1 = base.clone();
    c1.insert("src/engine/ignition.rs".into(), ignition_rs_c1());
    c1.insert("src/engine/nozzle.rs".into(), nozzle_rs_head());
    c1.insert("src/engine/format.rs".into(), format_rs_head());

    let mut c2 = c1.clone();
    c2.insert("src/engine/ignition.rs".into(), ignition_rs_c2());
    c2.insert("Cargo.lock".into(), cargo_lock_head());
    c2.insert("web/schema.gen.ts".into(), schema_gen_head());
    c2.insert("vendor/tiny/tiny.c".into(), tiny_c_head());

    let mut c3 = c2.clone();
    c3.insert("src/engine/ignition.rs".into(), ignition_rs_c3());
    c3.remove("docs/old-checklist.md");
    c3.insert("docs/launch.md".into(), launch_md_head());
    let plan = c3.remove("assets/plan.txt").unwrap();
    c3.insert("assets/flight-plan.txt".into(), plan);

    let author = ada();
    let commits = [
        commit_obj(
            IGNITION_C1,
            IGNITION_BASE,
            "Start second-stage ignition sequence and guard nozzle gimbal",
            &author,
            "ada@acme.invalid",
            &days_ago(2),
        ),
        commit_obj(
            IGNITION_C2,
            IGNITION_C1,
            "Add chamber pressure checks and refresh generated schema",
            &author,
            "ada@acme.invalid",
            &hours_ago(10),
        ),
        commit_obj(
            IGNITION_C3,
            IGNITION_C2,
            "Wire stage-two cutoff, drop temporary purge, and update launch docs",
            &author,
            "ada@acme.invalid",
            &hours_ago(3),
        ),
    ];

    IgnitionData { trees: [base, c1, c2, c3], commits }
}

/// Computes GitHub-style file diff entries from two text snapshots, recognizing pure renames.
fn diff_trees(old: &Tree, new: &Tree, head_sha: &str) -> Vec<Value> {
    let mut removed: Vec<&String> = old.keys().filter(|k| !new.contains_key(*k)).collect();
    let mut added: Vec<&String> = new.keys().filter(|k| !old.contains_key(*k)).collect();
    let mut renames: Vec<(String, String)> = Vec::new();

    removed.retain(|old_path| {
        let old_text = &old[*old_path];
        if let Some(pos) = added.iter().position(|new_path| &new[*new_path] == old_text) {
            let new_path = added.remove(pos);
            renames.push(((*old_path).clone(), new_path.clone()));
            false
        } else {
            true
        }
    });

    let mut entries: BTreeMap<String, Value> = BTreeMap::new();

    for (old_path, new_path) in renames {
        let text = &new[&new_path];
        entries.insert(
            new_path.clone(),
            json!({
                "sha": code::blob_sha(text),
                "filename": new_path,
                "previous_filename": old_path,
                "status": "renamed",
                "additions": 0,
                "deletions": 0,
                "changes": 0,
                "patch": Value::Null,
                "blob_url": format!("https://github.com/{REPO}/blob/{head_sha}/{new_path}"),
            }),
        );
    }

    for path in removed {
        let text = &old[path];
        let (patch, plus, minus) = unified_patch(text, "");
        entries.insert(
            path.clone(),
            json!({
                "sha": code::blob_sha(text),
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

    for path in added {
        let text = &new[path];
        let (patch, plus, minus) = unified_patch("", text);
        entries.insert(
            path.clone(),
            json!({
                "sha": code::blob_sha(text),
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

    for (path, new_text) in new {
        let Some(old_text) = old.get(path) else { continue };
        if old_text == new_text {
            continue;
        }
        let (patch, plus, minus) = unified_patch(old_text, new_text);
        entries.insert(
            path.clone(),
            json!({
                "sha": code::blob_sha(new_text),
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

    entries.into_values().collect()
}

pub(crate) fn unified_patch(was: &str, is: &str) -> (String, usize, usize) {
    let diff = similar::TextDiff::from_lines(was, is).unified_diff().context_radius(3).to_string();
    let trimmed = diff.trim_end_matches('\n').to_string();
    let lines = trimmed.lines().skip_while(|l| !l.starts_with("@@"));
    let plus = lines.clone().filter(|l| l.starts_with('+')).count();
    let minus = lines.filter(|l| l.starts_with('-')).count();
    (trimmed, plus, minus)
}

fn first_hunk_containing(patch: &str, needle: &str) -> String {
    let mut current = Vec::new();
    let mut found = false;
    for line in patch.lines() {
        if line.starts_with("@@") {
            if found {
                break;
            }
            current.clear();
        }
        if line.contains(needle) {
            found = true;
        }
        current.push(line);
    }
    current.join("\n")
}

pub(crate) fn line_number_of(text: &str, needle: &str) -> u64 {
    text.lines().position(|l| l.contains(needle)).map_or(1, |i| i as u64 + 1)
}

/// Registers PR #43, PR #44, and the base `.github/CODEOWNERS` and `.gitattributes` files.
pub fn install(st: &mut DemoState) {
    st.code.files.insert(".github/CODEOWNERS".into(), CODEOWNERS.into());
    st.code.files.insert(".gitattributes".into(), GITATTRIBUTES.into());

    let repo = st.repos.get(REPO).cloned().unwrap_or_else(|| json!({"full_name": REPO}));
    st.issues.insert((REPO.into(), PR_IGNITION), pr_ignition(&repo));
    st.issues.insert((REPO.into(), PR_CATALOG), pr_catalog(&repo));

    let next = st.next_number.entry(REPO.into()).or_insert(1);
    *next = (*next).max(PR_CATALOG + 1);
}

fn pr_ignition(repo: &Value) -> IssueData {
    let data = ignition_data();
    let files = diff_trees(&data.trees[0], &data.trees[3], IGNITION_C3);
    let additions: u64 = files.iter().filter_map(|f| f["additions"].as_u64()).sum();
    let deletions: u64 = files.iter().filter_map(|f| f["deletions"].as_u64()).sum();
    let changed_files = files.len() as u64;

    let created = days_ago(2);
    let updated = hours_ago(3);
    let author = ada();
    let reviewer = mona();
    let title = "Ignition sequence with a second stage";
    let body = "Adds second-stage ignition timing, nozzle gimbal guards, and updated launch docs.";
    let body_html = "<p>Adds second-stage ignition timing, nozzle gimbal guards, and updated launch docs.</p>";

    let pr = json!({
        "id": 4300, "node_id": "PR_acme_rocket_43", "number": PR_IGNITION,
        "title": title, "state": "open", "draft": false, "merged": false,
        "merged_at": null, "merged_by": null, "merge_commit_sha": null,
        "mergeable": true, "mergeable_state": "clean", "rebaseable": true,
        "html_url": format!("https://github.com/{REPO}/pull/{PR_IGNITION}"),
        "user": author, "body": body, "body_html": body_html,
        "author_association": "MEMBER",
        "labels": [], "assignees": [author],
        "requested_reviewers": [reviewer], "requested_teams": [],
        "milestone": null,
        "created_at": created, "updated_at": updated, "closed_at": null,
        "comments": 0, "review_comments": 4, "commits": 3,
        "additions": additions, "deletions": deletions, "changed_files": changed_files,
        "head": {"label": format!("acme:{IGNITION_BRANCH}"), "ref": IGNITION_BRANCH, "sha": IGNITION_C3, "user": author, "repo": repo},
        "base": {"label": "acme:main", "ref": "main", "sha": IGNITION_BASE, "user": repo["owner"], "repo": repo},
        "auto_merge": null, "locked": false, "maintainer_can_modify": true,
    });

    let issue = json!({
        "id": 4300, "node_id": "PR_acme_rocket_43", "number": PR_IGNITION,
        "title": title, "state": "open", "state_reason": null,
        "html_url": format!("https://github.com/{REPO}/pull/{PR_IGNITION}"),
        "user": author, "labels": [], "assignees": [author],
        "milestone": null, "comments": 0,
        "created_at": created, "updated_at": updated, "closed_at": null,
        "body": body, "body_html": body_html,
        "author_association": "MEMBER", "draft": false, "locked": false,
        "pull_request": {"html_url": format!("https://github.com/{REPO}/pull/{PR_IGNITION}"), "merged_at": null},
        "repository_url": format!("https://api.github.com/repos/{REPO}"),
        "reactions": empty_reactions(),
        "closed_by": null,
    });

    let timeline = vec![
        json!({
            "event": "committed", "sha": IGNITION_C1,
            "message": data.commits[0]["commit"]["message"],
            "author": data.commits[0]["commit"]["author"],
            "committer": data.commits[0]["commit"]["committer"],
            "html_url": data.commits[0]["html_url"],
        }),
        json!({
            "event": "reviewed", "id": 943, "node_id": "PRR_943",
            "user": reviewer, "actor": reviewer,
            "state": "commented",
            "body": "Reviewed the first pass of the stage-two ignition sequence and nozzle guard.",
            "body_html": "<p>Reviewed the first pass of the stage-two ignition sequence and nozzle guard.</p>",
            "submitted_at": hours_ago(18), "created_at": hours_ago(18),
            "commit_id": IGNITION_C1,
            "html_url": format!("https://github.com/{REPO}/pull/{PR_IGNITION}#pullrequestreview-943"),
            "author_association": "MEMBER",
        }),
        json!({
            "event": "committed", "sha": IGNITION_C2,
            "message": data.commits[1]["commit"]["message"],
            "author": data.commits[1]["commit"]["author"],
            "committer": data.commits[1]["commit"]["committer"],
            "html_url": data.commits[1]["html_url"],
        }),
        json!({
            "event": "committed", "sha": IGNITION_C3,
            "message": data.commits[2]["commit"]["message"],
            "author": data.commits[2]["commit"]["author"],
            "committer": data.commits[2]["commit"]["committer"],
            "html_url": data.commits[2]["html_url"],
        }),
    ];

    let c1_ignition_patch =
        unified_patch(&data.trees[0]["src/engine/ignition.rs"], &data.trees[1]["src/engine/ignition.rs"]).0;
    let final_ignition_patch =
        unified_patch(&data.trees[0]["src/engine/ignition.rs"], &data.trees[3]["src/engine/ignition.rs"]).0;
    let final_nozzle_patch =
        unified_patch(&data.trees[0]["src/engine/nozzle.rs"], &data.trees[3]["src/engine/nozzle.rs"]).0;

    let active_line = line_number_of(&data.trees[3]["src/engine/ignition.rs"], "STAGE2_CUTOFF_MS");
    let outdated_line = line_number_of(&data.trees[1]["src/engine/ignition.rs"], "LEGACY_PURGE_MS");
    let nozzle_line = line_number_of(&data.trees[3]["src/engine/nozzle.rs"], "let max_deg = 9.0;");

    let active_hunk = first_hunk_containing(&final_ignition_patch, "STAGE2_CUTOFF_MS");
    let outdated_hunk = first_hunk_containing(&c1_ignition_patch, "LEGACY_PURGE_MS");
    let nozzle_hunk = first_hunk_containing(&final_nozzle_patch, "let max_deg = 9.0;");

    let review_comments = vec![
        // Active thread on a line in the final diff of ignition.rs.
        json!({
            "id": 1431, "node_id": "PRRC_1431", "pull_request_review_id": 943, "in_reply_to_id": null,
            "user": reviewer,
            "body": "Should `STAGE2_CUTOFF_MS` be configurable from the flight profile?",
            "body_html": "<p>Should <code>STAGE2_CUTOFF_MS</code> be configurable from the flight profile?</p>",
            "path": "src/engine/ignition.rs", "line": active_line, "original_line": active_line, "side": "RIGHT",
            "diff_hunk": active_hunk, "commit_id": IGNITION_C3, "original_commit_id": IGNITION_C3,
            "created_at": hours_ago(2), "updated_at": hours_ago(2),
            "html_url": format!("https://github.com/{REPO}/pull/{PR_IGNITION}#discussion_r1431"),
            "author_association": "MEMBER", "reactions": empty_reactions(), "subject_type": "line",
        }),
        json!({
            "id": 1434, "node_id": "PRRC_1434", "pull_request_review_id": 943, "in_reply_to_id": 1431,
            "user": author,
            "body": "Good idea — keeping a safe default here and wiring profile overrides next.",
            "body_html": "<p>Good idea — keeping a safe default here and wiring profile overrides next.</p>",
            "path": "src/engine/ignition.rs", "line": active_line, "original_line": active_line, "side": "RIGHT",
            "diff_hunk": active_hunk, "commit_id": IGNITION_C3, "original_commit_id": IGNITION_C3,
            "created_at": hours_ago(1), "updated_at": hours_ago(1),
            "html_url": format!("https://github.com/{REPO}/pull/{PR_IGNITION}#discussion_r1434"),
            "author_association": "MEMBER", "reactions": empty_reactions(), "subject_type": "line",
        }),
        // Outdated thread made on commit 1 on the line that commit 3 deleted.
        json!({
            "id": 1432, "node_id": "PRRC_1432", "pull_request_review_id": 943, "in_reply_to_id": null,
            "user": reviewer,
            "body": "Can we drop `LEGACY_PURGE_MS` once the second-stage cutoff is wired up?",
            "body_html": "<p>Can we drop <code>LEGACY_PURGE_MS</code> once the second-stage cutoff is wired up?</p>",
            "path": "src/engine/ignition.rs", "line": null, "original_line": outdated_line, "side": "RIGHT",
            "diff_hunk": outdated_hunk, "commit_id": IGNITION_C3, "original_commit_id": IGNITION_C1,
            "created_at": hours_ago(18), "updated_at": hours_ago(18),
            "html_url": format!("https://github.com/{REPO}/pull/{PR_IGNITION}#discussion_r1432"),
            "author_association": "MEMBER", "reactions": empty_reactions(), "subject_type": "line",
        }),
        // Resolved thread on nozzle.rs.
        json!({
            "id": 1433, "node_id": "PRRC_1433", "pull_request_review_id": 943, "in_reply_to_id": null,
            "user": reviewer,
            "body": "9.0 degrees matches the new actuator stops — looks good.",
            "body_html": "<p>9.0 degrees matches the new actuator stops — looks good.</p>",
            "path": "src/engine/nozzle.rs", "line": nozzle_line, "original_line": nozzle_line, "side": "RIGHT",
            "diff_hunk": nozzle_hunk, "commit_id": IGNITION_C3, "original_commit_id": IGNITION_C1,
            "created_at": hours_ago(18), "updated_at": hours_ago(18),
            "html_url": format!("https://github.com/{REPO}/pull/{PR_IGNITION}#discussion_r1433"),
            "author_association": "MEMBER", "reactions": empty_reactions(), "subject_type": "line",
        }),
    ];

    let viewed: HashMap<String, String> =
        files.iter().filter_map(|f| f["filename"].as_str()).map(|p| (p.into(), "UNVIEWED".into())).collect();

    let extra = PullExtraState {
        node_id: "PR_acme_rocket_43".into(),
        review_decision: "REVIEW_REQUIRED".into(),
        subscription: "SUBSCRIBED".into(),
        latest_reviews: vec![
            json!({"databaseId": 943, "state": "COMMENTED", "author": {"login": "mona-dev", "avatarUrl": ""}}),
        ],
        latest_opinionated_reviews: vec![],
        code_owners: vec![],
        suggested_reviewers: vec![],
        threads: vec![
            ThreadState { id: "PRRT_1431".into(), resolved: false, comment_ids: vec![1431, 1434] },
            ThreadState { id: "PRRT_1432".into(), resolved: false, comment_ids: vec![1432] },
            ThreadState { id: "PRRT_1433".into(), resolved: true, comment_ids: vec![1433] },
        ],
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
        check_runs: json!({"total_count": 0, "check_runs": []}),
        status: json!({"state": "success", "total_count": 0, "statuses": []}),
        extra: Some(extra),
    }
}

fn pr_catalog(repo: &Value) -> IssueData {
    let created = hours_ago(6);
    let updated = mins_ago(40);
    let author = priya();
    let title = "Star catalog";
    let body = "Updates 3,100 star entries across 30 sectors and adds the merged `catalog/all.csv`.";
    let body_html =
        "<p>Updates 3,100 star entries across 30 sectors and adds the merged <code>catalog/all.csv</code>.</p>";

    let mut files = Vec::with_capacity(3101);
    let mut csv_patch = String::with_capacity(1_550_000);
    csv_patch.push_str("@@ -0,0 +1,50000 @@\n+id,ra,dec,mag\n");
    for i in 1..50_000u32 {
        let _ = writeln!(
            csv_patch,
            "+{i},{:.2},{:.2},{:.2}",
            (i % 360) as f64,
            ((i % 180) as f64) - 90.0,
            (i % 60) as f64 * 0.1
        );
    }
    csv_patch.pop(); // drop trailing newline
    files.push(json!({
        "sha": "57a1ffffffffffffffffffffffffffffffffffff",
        "filename": "catalog/all.csv",
        "previous_filename": Value::Null,
        "status": "added",
        "additions": 50_000,
        "deletions": 0,
        "changes": 50_000,
        "patch": csv_patch,
        "blob_url": format!("https://github.com/{REPO}/blob/{CATALOG_C1}/catalog/all.csv"),
    }));

    for i in 1..=3100usize {
        let sector = (i - 1) * 30 / 3100;
        let folder = format!("{}{}", (b'a' + (sector / 26) as u8) as char, (b'a' + (sector % 26) as u8) as char);
        let filename = format!("catalog/{folder}/star-{i:04}.txt");
        let patch = format!(
            "@@ -1,3 +1,3 @@\n id={i:04}\n-mag={:.2}\n+mag={:.2}\n sector={folder}",
            4.0 + (i % 50) as f64 * 0.05,
            3.9 + (i % 50) as f64 * 0.05,
        );
        files.push(json!({
            "sha": format!("57a100000000000000000000000000000000{i:04}"),
            "filename": filename,
            "previous_filename": Value::Null,
            "status": "modified",
            "additions": 1,
            "deletions": 1,
            "changes": 2,
            "patch": patch,
            "blob_url": format!("https://github.com/{REPO}/blob/{CATALOG_C1}/{filename}"),
        }));
    }

    let commit = commit_obj(
        CATALOG_C1,
        CATALOG_BASE,
        "Refresh star catalog entries and export all.csv",
        &author,
        "priya@acme.invalid",
        &created,
    );

    let pr = json!({
        "id": 4400, "node_id": "PR_acme_rocket_44", "number": PR_CATALOG,
        "title": title, "state": "open", "draft": false, "merged": false,
        "merged_at": null, "merged_by": null, "merge_commit_sha": null,
        "mergeable": true, "mergeable_state": "clean", "rebaseable": true,
        "html_url": format!("https://github.com/{REPO}/pull/{PR_CATALOG}"),
        "user": author, "body": body, "body_html": body_html,
        "author_association": "MEMBER",
        "labels": [], "assignees": [author],
        "requested_reviewers": [mona()], "requested_teams": [],
        "milestone": null,
        "created_at": created, "updated_at": updated, "closed_at": null,
        "comments": 0, "review_comments": 0, "commits": 1,
        "additions": 53_100, "deletions": 3_100, "changed_files": files.len(),
        "head": {"label": format!("acme:{CATALOG_BRANCH}"), "ref": CATALOG_BRANCH, "sha": CATALOG_C1, "user": author, "repo": repo},
        "base": {"label": "acme:main", "ref": "main", "sha": CATALOG_BASE, "user": repo["owner"], "repo": repo},
        "auto_merge": null, "locked": false, "maintainer_can_modify": true,
    });

    let issue = json!({
        "id": 4400, "node_id": "PR_acme_rocket_44", "number": PR_CATALOG,
        "title": title, "state": "open", "state_reason": null,
        "html_url": format!("https://github.com/{REPO}/pull/{PR_CATALOG}"),
        "user": author, "labels": [], "assignees": [author],
        "milestone": null, "comments": 0,
        "created_at": created, "updated_at": updated, "closed_at": null,
        "body": body, "body_html": body_html,
        "author_association": "MEMBER", "draft": false, "locked": false,
        "pull_request": {"html_url": format!("https://github.com/{REPO}/pull/{PR_CATALOG}"), "merged_at": null},
        "repository_url": format!("https://api.github.com/repos/{REPO}"),
        "reactions": empty_reactions(),
        "closed_by": null,
    });

    let timeline = vec![json!({
        "event": "committed", "sha": CATALOG_C1,
        "message": commit["commit"]["message"],
        "author": commit["commit"]["author"],
        "committer": commit["commit"]["committer"],
        "html_url": commit["html_url"],
    })];

    let extra = PullExtraState {
        node_id: "PR_acme_rocket_44".into(),
        review_decision: "REVIEW_REQUIRED".into(),
        subscription: "SUBSCRIBED".into(),
        latest_reviews: vec![],
        latest_opinionated_reviews: vec![],
        code_owners: vec![],
        suggested_reviewers: vec![],
        threads: vec![],
        viewed: HashMap::new(),
        closing_issues: vec![],
        queued: false,
        auto_merge: None,
        archived: false,
    };

    IssueData {
        issue,
        pr: Some(pr),
        timeline,
        review_comments: vec![],
        files,
        commits: vec![commit],
        check_runs: json!({"total_count": 0, "check_runs": []}),
        status: json!({"state": "success", "total_count": 0, "statuses": []}),
        extra: Some(extra),
    }
}

pub(crate) type PagedReply = (u16, Vec<(String, String)>, Value);

/// Handles paged `GET /repos/{owner}/{name}/pulls/{num}/files` for every pull request
/// and paged `GET /repos/acme/rocket/commits/{CATALOG_C1}` (300 files per page).
pub(crate) fn handle_paged(state: &Mutex<DemoState>, base_url: &str, rec: &Recorded) -> Option<PagedReply> {
    if rec.method != "GET" {
        return None;
    }
    let (base, query) = rec.path.split_once('?').unwrap_or((&rec.path, ""));
    let segs: Vec<&str> = base.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    if walled::refuse(rec, &segs, query).is_some() {
        return None;
    }
    let param = |key: &str| {
        query.split('&').find_map(|p| p.strip_prefix(key)?.strip_prefix('=')).and_then(|v| v.parse::<usize>().ok())
    };
    match segs.as_slice() {
        ["repos", owner, name, "pulls", num, "files"] => {
            let n: u64 = num.parse().ok()?;
            let st = state.lock().unwrap();
            let _ = st.user_for(rec.authorization.as_deref())?;
            let files = &st.issues.get(&(format!("{owner}/{name}"), n))?.files;

            let per_page = param("per_page").unwrap_or(30).clamp(1, 100);
            let page = param("page").unwrap_or(1).max(1);
            let start = (page - 1).saturating_mul(per_page);
            let end = start.saturating_add(per_page).min(files.len());
            let slice = if start < files.len() { files[start..end].to_vec() } else { Vec::new() };

            let mut headers = Vec::new();
            if end < files.len() {
                let next = page + 1;
                let last = files.len().div_ceil(per_page);
                let link = format!(
                    "<{base_url}/repos/{owner}/{name}/pulls/{n}/files?per_page={per_page}&page={next}>; rel=\"next\", \
                     <{base_url}/repos/{owner}/{name}/pulls/{n}/files?per_page={per_page}&page={last}>; rel=\"last\""
                );
                headers.push(("Link".into(), link));
            }
            Some((200, headers, Value::Array(slice)))
        }
        ["repos", "acme", "rocket", "commits", sha] if *sha == CATALOG_C1 => {
            let st = state.lock().unwrap();
            let _ = st.user_for(rec.authorization.as_deref())?;
            let d = st.issues.get(&(REPO.into(), PR_CATALOG))?;

            let per_page = param("per_page").unwrap_or(300).clamp(1, 300);
            let page = param("page").unwrap_or(1).max(1);
            let start = (page - 1).saturating_mul(per_page);
            let end = start.saturating_add(per_page).min(d.files.len());
            let slice = if start < d.files.len() { d.files[start..end].to_vec() } else { Vec::new() };

            let mut full = d.commits[0].clone();
            full["stats"] = json!({"additions": 53_100, "deletions": 3_100, "total": 56_200});
            full["files"] = Value::Array(slice);

            let mut headers = Vec::new();
            if end < d.files.len() {
                let next = page + 1;
                let last = d.files.len().div_ceil(per_page);
                let link = format!(
                    "<{base_url}/repos/{REPO}/commits/{sha}?per_page={per_page}&page={next}>; rel=\"next\", \
                     <{base_url}/repos/{REPO}/commits/{sha}?per_page={per_page}&page={last}>; rel=\"last\""
                );
                headers.push(("Link".into(), link));
            }
            Some((200, headers, full))
        }
        _ => None,
    }
}

fn ignition_index(rev: &str) -> Option<usize> {
    match rev {
        IGNITION_BASE => Some(0),
        IGNITION_C1 => Some(1),
        IGNITION_C2 => Some(2),
        IGNITION_C3 | IGNITION_BRANCH => Some(3),
        _ => None,
    }
}

/// Handles `commits/{sha}`, `compare/{a}...{b}`, and `contents/{path}?ref={sha}` for PR #43.
pub(crate) fn handle(
    _st: &DemoState,
    (method, segs, query, _body): (&str, &[&str], &str, &str),
    accept: Option<&str>,
) -> Option<(u16, Value)> {
    if method != "GET" {
        return None;
    }
    let ["repos", "acme", "rocket", rest @ ..] = segs else { return None };
    let data = ignition_data();

    match rest {
        ["commits", sha] => {
            let idx = match *sha {
                IGNITION_C1 => 1,
                IGNITION_C2 => 2,
                IGNITION_C3 => 3,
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
            let ia = ignition_index(a)?;
            let ib = ignition_index(b)?;
            let sha_at = |i: usize| [IGNITION_BASE, IGNITION_C1, IGNITION_C2, IGNITION_C3][i];
            let commit_at = |i: usize| {
                if i == 0 { json!({"sha": IGNITION_BASE}) } else { data.commits[i - 1].clone() }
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
            let idx = ignition_index(&rev)?;
            let joined = path.iter().map(|s| pct_decode_lossy(s)).collect::<Vec<_>>().join("/");
            let Some(text) = data.trees[idx].get(&joined) else {
                return Some((404, json!({"message": "Not Found"})));
            };
            if accept.is_some_and(|a| a.contains("raw+json")) {
                return Some((200, Value::String(text.clone())));
            }
            Some((
                200,
                json!({
                    "name": joined.rsplit('/').next().unwrap_or(&joined),
                    "path": joined,
                    "sha": code::blob_sha(text),
                    "size": text.len(),
                    "type": "file",
                    "encoding": "base64",
                    "content": BASE64_STANDARD.encode(text.as_bytes()),
                    "html_url": format!("https://github.com/{REPO}/blob/{rev}/{joined}"),
                }),
            ))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// File texts for PR #43
// ---------------------------------------------------------------------------

/// 160-line Rust file with 4 change sites separated by exact hidden gaps of 5, 30, and 60 lines
/// (with 3 lines of unified-diff context), followed by 33 unchanged lines.
fn ignition_rs_base() -> String {
    let lines: Vec<String> = vec![
        "//! Multi-stage ignition controller for Acme Rocket.".into(), // 1
        "".into(),                                                     // 2
        "use std::time::Duration;".into(),                             // 3
        "".into(),                                                     // 4
        "/// Maximum chamber pressure before cutoff (bar).".into(),    // 5
        "pub const MAX_CHAMBER_BAR: f64 = 240.0;".into(),              // 6
        "pub const STAGE1_WARMUP_MS: u64 = 800;".into(),               // 7  <-- hunk 1 (c1)
        "pub const MIN_IGNITER_VOLTS: f32 = 24.0;".into(),             // 8
        "pub const LOX_CHILL_TARGET_K: f64 = 92.0;".into(),            // 9
        "pub const FUEL_PREPRESS_BAR: f64 = 4.2;".into(),              // 10
        // --- 5-line hidden gap (11..=15) ---
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]".into(), // 11
        "pub enum Stage {".into(),                             // 12
        "    First,".into(),                                   // 13
        "    Second,".into(),                                  // 14
        "}".into(),                                            // 15
        // --- 3 context lines (16..=18) ---
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]".into(), // 16
        "pub enum IgnitionPhase {".into(),                     // 17
        "    Idle,".into(),                                    // 18
        "    Chilldown,".into(),                               // 19 <-- hunk 2 (c2)
        // --- 3 context lines (20..=22) ---
        "    Spinup,".into(),   // 20
        "    MainBurn,".into(), // 21
        "    Cutoff,".into(),   // 22
        // --- 30-line hidden gap (23..=52) ---
        "}".into(),                                             // 23
        "".into(),                                              // 24
        "#[derive(Debug, Clone)]".into(),                       // 25
        "pub struct Sensors {".into(),                          // 26
        "    pub chamber_bar: f64,".into(),                     // 27
        "    pub lox_temp_k: f64,".into(),                      // 28
        "    pub fuel_bar: f64,".into(),                        // 29
        "    pub igniter_v: f32,".into(),                       // 30
        "    pub turbopump_rpm: u32,".into(),                   // 31
        "}".into(),                                             // 32
        "".into(),                                              // 33
        "impl Sensors {".into(),                                // 34
        "    pub fn nominal() -> Self {".into(),                // 35
        "        Self {".into(),                                // 36
        "            chamber_bar: 185.0,".into(),               // 37
        "            lox_temp_k: 90.5,".into(),                 // 38
        "            fuel_bar: 4.5,".into(),                    // 39
        "            igniter_v: 28.0,".into(),                  // 40
        "            turbopump_rpm: 31_000,".into(),            // 41
        "        }".into(),                                     // 42
        "    }".into(),                                         // 43
        "".into(),                                              // 44
        "    pub fn igniter_armed(&self) -> bool {".into(),     // 45
        "        self.igniter_v >= MIN_IGNITER_VOLTS".into(),   // 46
        "    }".into(),                                         // 47
        "".into(),                                              // 48
        "    pub fn chilled(&self) -> bool {".into(),           // 49
        "        self.lox_temp_k <= LOX_CHILL_TARGET_K".into(), // 50
        "    }".into(),                                         // 51
        "}".into(),                                             // 52
        // --- 3 context lines (53..=55) ---
        "".into(),                          // 53
        "pub struct Sequence {".into(),     // 54
        "    stage: Stage,".into(),         // 55
        "    phase: IgnitionPhase,".into(), // 56 <-- hunk 3 (c2)
        // --- 3 context lines (57..=59) ---
        "    elapsed_ms: u64,".into(), // 57
        "    aborted: bool,".into(),   // 58
        "}".into(),                    // 59
        // --- 60-line hidden gap (60..=119) ---
        "".into(),                                                                          // 60
        "impl Sequence {".into(),                                                           // 61
        "    pub fn new(stage: Stage) -> Self {".into(),                                    // 62
        "        Self {".into(),                                                            // 63
        "            stage,".into(),                                                        // 64
        "            phase: IgnitionPhase::Idle,".into(),                                   // 65
        "            elapsed_ms: 0,".into(),                                                // 66
        "            aborted: false,".into(),                                               // 67
        "        }".into(),                                                                 // 68
        "    }".into(),                                                                     // 69
        "".into(),                                                                          // 70
        "    pub fn stage(&self) -> Stage {".into(),                                        // 71
        "        self.stage".into(),                                                        // 72
        "    }".into(),                                                                     // 73
        "".into(),                                                                          // 74
        "    pub fn phase(&self) -> IgnitionPhase {".into(),                                // 75
        "        self.phase".into(),                                                        // 76
        "    }".into(),                                                                     // 77
        "".into(),                                                                          // 78
        "    pub fn elapsed(&self) -> Duration {".into(),                                   // 79
        "        Duration::from_millis(self.elapsed_ms)".into(),                            // 80
        "    }".into(),                                                                     // 81
        "".into(),                                                                          // 82
        "    pub fn is_aborted(&self) -> bool {".into(),                                    // 83
        "        self.aborted".into(),                                                      // 84
        "    }".into(),                                                                     // 85
        "".into(),                                                                          // 86
        "    pub fn abort(&mut self) {".into(),                                             // 87
        "        self.aborted = true;".into(),                                              // 88
        "        self.phase = IgnitionPhase::Cutoff;".into(),                               // 89
        "    }".into(),                                                                     // 90
        "".into(),                                                                          // 91
        "    pub fn check_pressure(&self, s: &Sensors) -> bool {".into(),                   // 92
        "        s.chamber_bar <= MAX_CHAMBER_BAR".into(),                                  // 93
        "    }".into(),                                                                     // 94
        "".into(),                                                                          // 95
        "    pub fn check_fuel(&self, s: &Sensors) -> bool {".into(),                       // 96
        "        s.fuel_bar >= FUEL_PREPRESS_BAR".into(),                                   // 97
        "    }".into(),                                                                     // 98
        "".into(),                                                                          // 99
        "    pub fn advance(&mut self, dt_ms: u64, s: &Sensors) -> IgnitionPhase {".into(), // 100
        "        if self.aborted {".into(),                                                 // 101
        "            return IgnitionPhase::Cutoff;".into(),                                 // 102
        "        }".into(),                                                                 // 103
        "        self.elapsed_ms += dt_ms;".into(),                                         // 104
        "        if !self.check_pressure(s) {".into(),                                      // 105
        "            self.abort();".into(),                                                 // 106
        "            return self.phase;".into(),                                            // 107
        "        }".into(),                                                                 // 108
        "        match self.phase {".into(),                                                // 109
        "            IgnitionPhase::Idle if s.igniter_armed() => {".into(),                 // 110
        "                self.phase = IgnitionPhase::Chilldown;".into(),                    // 111
        "            }".into(),                                                             // 112
        "            IgnitionPhase::Chilldown if s.chilled() => {".into(),                  // 113
        "                self.phase = IgnitionPhase::Spinup;".into(),                       // 114
        "            }".into(),                                                             // 115
        "            IgnitionPhase::Spinup if s.turbopump_rpm >= 25_000 => {".into(),       // 116
        "                self.phase = IgnitionPhase::MainBurn;".into(),                     // 117
        "            }".into(),                                                             // 118
        "            _ => {}".into(),                                                       // 119
        // --- 3 context lines (120..=122) ---
        "        }".into(),          // 120
        "        self.phase".into(), // 121
        "    }".into(),              // 122
        // --- hunk 4 (c3): lines 123..=124 ---
        "    pub fn should_cutoff(&self) -> bool {".into(), // 123
        "        self.elapsed_ms >= 162_000".into(),        // 124
        // --- 3 context lines (125..=127) ---
        "    }".into(), // 125
        "}".into(),     // 126
        "".into(),      // 127
        // --- 33 unchanged trailing lines (128..=160) ---
        "pub fn estimate_impulse(thrust_kn: f64, burn_s: f64) -> f64 {".into(), // 128
        "    (thrust_kn * burn_s).max(0.0)".into(),                             // 129
        "}".into(),                                                             // 130
        "".into(),                                                              // 131
        "pub fn throttle_floor(stage: Stage) -> f64 {".into(),                  // 132
        "    match stage {".into(),                                             // 133
        "        Stage::First => 0.40,".into(),                                 // 134
        "        Stage::Second => 0.25,".into(),                                // 135
        "    }".into(),                                                         // 136
        "}".into(),                                                             // 137
        "".into(),                                                              // 138
        "pub fn mix_ratio(lox_kg_s: f64, fuel_kg_s: f64) -> f64 {".into(),      // 139
        "    if fuel_kg_s <= 0.0 {".into(),                                     // 140
        "        0.0".into(),                                                   // 141
        "    } else {".into(),                                                  // 142
        "        lox_kg_s / fuel_kg_s".into(),                                  // 143
        "    }".into(),                                                         // 144
        "}".into(),                                                             // 145
        "".into(),                                                              // 146
        "#[cfg(test)]".into(),                                                  // 147
        "mod tests {".into(),                                                   // 148
        "    use super::*;".into(),                                             // 149
        "".into(),                                                              // 150
        "    #[test]".into(),                                                   // 151
        "    fn nominal_sensors_arm_igniter() {".into(),                        // 152
        "        let s = Sensors::nominal();".into(),                           // 153
        "        assert!(s.igniter_armed());".into(),                           // 154
        "        assert!(s.chilled());".into(),                                 // 155
        "    }".into(),                                                         // 156
        "".into(),                                                              // 157
        "    #[test]".into(),                                                   // 158
        "    fn mix_ratio_handles_zero() {".into(),                             // 159
        "        assert_eq!(mix_ratio(10.0, 0.0), 0.0);".into(),                // 160
        "    }".into(),                                                         // 161
        "}".into(),                                                             // 162
    ];
    format!("{}\n", lines.join("\n"))
}

fn ignition_rs_c1() -> String {
    ignition_rs_base().replace(
        "pub const STAGE1_WARMUP_MS: u64 = 800;",
        "pub const STAGE1_WARMUP_MS: u64 = 650;\npub const LEGACY_PURGE_MS: u64 = 120;",
    )
}

fn ignition_rs_c2() -> String {
    ignition_rs_c1()
        .replace("    Chilldown,", "    Chilldown, // stage 1\n    StageSeparate,")
        .replace("    phase: IgnitionPhase,", "    phase: IgnitionPhase, // current\n    stage2_armed: bool,")
}

fn ignition_rs_c3() -> String {
    ignition_rs_c2()
        .replace("pub const LEGACY_PURGE_MS: u64 = 120;\n", "")
        .replace(
            "    pub fn should_cutoff(&self) -> bool {\n        self.elapsed_ms >= 162_000",
            "    pub const STAGE2_CUTOFF_MS: u64 = 397_000;\n\n    pub fn should_cutoff(&self) -> bool {\n        let limit = match self.stage {\n            Stage::First => 162_000,\n            Stage::Second => Self::STAGE2_CUTOFF_MS,\n        };\n        self.elapsed_ms >= limit",
        )
}

fn nozzle_rs_base() -> String {
    "\
//! Thrust-vectoring nozzle gimbal actuator.

pub struct Nozzle {
    pub gimbal_enabled: bool,
    pub pitch_deg: f64,
    pub yaw_deg: f64,
}

impl Nozzle {
    pub fn apply_command(&mut self, pitch: f64, yaw: f64, dt: f64) {
        let max_deg = 7.5;
        let max_rate = 18.0;
        let step = max_rate * dt;
        let target_pitch = pitch.clamp(-max_deg, max_deg);
        let target_yaw = yaw.clamp(-max_deg, max_deg);
        let dp = (target_pitch - self.pitch_deg).clamp(-step, step);
        let dy = (target_yaw - self.yaw_deg).clamp(-step, step);
        let next_pitch = self.pitch_deg + dp;
        let next_yaw = self.yaw_deg + dy;
        let radial = (next_pitch * next_pitch + next_yaw * next_yaw).sqrt();
        let scale = if radial > max_deg { max_deg / radial } else { 1.0 };
        self.pitch_deg = next_pitch * scale;
        self.yaw_deg = next_yaw * scale;
        debug_assert!(self.pitch_deg.is_finite());
        debug_assert!(self.yaw_deg.is_finite());
    }
}
"
    .into()
}

fn nozzle_rs_head() -> String {
    "\
//! Thrust-vectoring nozzle gimbal actuator.

pub struct Nozzle {
    pub gimbal_enabled: bool,
    pub pitch_deg: f64,
    pub yaw_deg: f64,
}

impl Nozzle {
    pub fn apply_command(&mut self, pitch: f64, yaw: f64, dt: f64) {
        if self.gimbal_enabled {
            let max_deg = 9.0;
            let max_rate = 18.0;
            let step = max_rate * dt;
            let target_pitch = pitch.clamp(-max_deg, max_deg);
            let target_yaw = yaw.clamp(-max_deg, max_deg);
            let dp = (target_pitch - self.pitch_deg).clamp(-step, step);
            let dy = (target_yaw - self.yaw_deg).clamp(-step, step);
            let next_pitch = self.pitch_deg + dp;
            let next_yaw = self.yaw_deg + dy;
            let radial = (next_pitch * next_pitch + next_yaw * next_yaw).sqrt();
            let scale = if radial > max_deg { max_deg / radial } else { 1.0 };
            self.pitch_deg = next_pitch * scale;
            self.yaw_deg = next_yaw * scale;
            debug_assert!(self.pitch_deg.is_finite());
            debug_assert!(self.yaw_deg.is_finite());
        }
    }
}
"
    .into()
}

fn format_rs_base() -> String {
    "\
//! Formatting helpers for telemetry readouts.

pub fn format_bar(bar: f64) -> String {
  format!(\"{:.1} bar\", bar)
}

pub fn format_temp(kelvin: f64) -> String {
  let celsius = kelvin-273.15;
  format!(\"{:.1} C\", celsius)
}
"
    .into()
}

fn format_rs_head() -> String {
    "\
//! Formatting helpers for telemetry readouts.

pub fn format_bar(bar: f64) -> String {
    format!(\"{:.1} bar\", bar)
}

pub fn format_temp(kelvin: f64) -> String {
    let celsius = kelvin - 273.15;
    format!(\"{:.1} C\", celsius)
}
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
 \"serde\",
]

[[package]]
name = \"serde\"
version = \"1.0.215\"
source = \"registry+https://github.com/rust-lang/crates.io-index\"
checksum = \"0000000000000000000000000000000000000000000000000000000000000215\"
"
    .into()
}

fn cargo_lock_head() -> String {
    cargo_lock_base().replace("version = \"1.0.215\"", "version = \"1.0.219\"").replace("00000215", "00000219")
}

fn schema_gen_base() -> String {
    "\
// Code generated by schema-gen; DO NOT EDIT.
export interface IgnitionTelemetry {
  stage: 1 | 2;
  chamberBar: number;
  phase: \"idle\" | \"chilldown\" | \"spinup\" | \"main_burn\" | \"cutoff\";
}
"
    .into()
}

fn schema_gen_head() -> String {
    "\
// Code generated by schema-gen; DO NOT EDIT.
export interface IgnitionTelemetry {
  stage: 1 | 2;
  chamberBar: number;
  stage2Armed: boolean;
  phase: \"idle\" | \"chilldown\" | \"stage_separate\" | \"spinup\" | \"main_burn\" | \"cutoff\";
}
"
    .into()
}

fn tiny_c_base() -> String {
    "\
/* Vendored CRC-8 helper for sensor framing. */
#include <stdint.h>

uint8_t tiny_crc8(const uint8_t *buf, uint32_t len) {
    uint8_t crc = 0x00;
    for (uint32_t i = 0; i < len; i++) {
        crc ^= buf[i];
    }
    return crc;
}
"
    .into()
}

fn tiny_c_head() -> String {
    "\
/* Vendored CRC-8 helper for sensor framing. */
#include <stdint.h>

uint8_t tiny_crc8(const uint8_t *buf, uint32_t len) {
    uint8_t crc = 0xff;
    for (uint32_t i = 0; i < len; i++) {
        crc ^= buf[i];
    }
    return crc;
}
"
    .into()
}

fn old_checklist_md() -> String {
    "\
# Legacy Pre-Launch Checklist

- [x] Verify stage-1 LOX chilldown
- [x] Confirm manual purge valve closed
"
    .into()
}

fn launch_md_head() -> String {
    "\
# Two-Stage Launch Checklist

1. Verify stage-1 chilldown and igniter voltage.
2. Confirm stage-2 separation interlocks are armed.
3. Monitor `STAGE2_CUTOFF_MS` telemetry on ascent.
"
    .into()
}

fn flight_plan_txt() -> String {
    "\
T+00:00 Liftoff
T+02:42 Main engine cutoff (MECO)
T+02:46 Stage separation and second-stage ignition
T+09:23 Second-stage engine cutoff (SECO)
"
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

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

    /// Applies a unified diff patch (3 lines of context, git format) to `base`.
    fn apply_patch(base: &str, patch: &str) -> String {
        let orig: Vec<&str> = base.lines().collect();
        let mut out: Vec<String> = Vec::new();
        let mut pos: usize = 0;

        let mut lines = patch.lines().peekable();
        while let Some(header) = lines.next() {
            if !header.starts_with("@@ ") {
                continue;
            }
            let old_part = header.split_whitespace().nth(1).unwrap();
            let old_start: usize = old_part.trim_start_matches('-').split(',').next().unwrap().parse().unwrap();
            let target_idx = old_start.saturating_sub(1);
            while pos < target_idx {
                out.push(orig[pos].to_string());
                pos += 1;
            }
            while let Some(&line) = lines.peek() {
                if line.starts_with("@@ ") {
                    break;
                }
                lines.next();
                if let Some(rest) = line.strip_prefix(' ') {
                    assert_eq!(orig[pos], rest, "context mismatch at line {}", pos + 1);
                    out.push(rest.to_string());
                    pos += 1;
                } else if let Some(rest) = line.strip_prefix('-') {
                    assert_eq!(orig[pos], rest, "deletion mismatch at line {}", pos + 1);
                    pos += 1;
                } else if let Some(rest) = line.strip_prefix('+') {
                    out.push(rest.to_string());
                }
            }
        }
        while pos < orig.len() {
            out.push(orig[pos].to_string());
            pos += 1;
        }
        if out.is_empty() { String::new() } else { format!("{}\n", out.join("\n")) }
    }

    #[test]
    fn pull_1_patches_apply_to_base_and_gaps_match() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();

        let (status, _, files) =
            get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_IGNITION}/files?per_page=100"));
        assert_eq!(status, 200);
        let files = files.as_array().unwrap();
        assert_eq!(files.len(), 9);

        let data = ignition_data();
        for f in files {
            let path = f["filename"].as_str().unwrap();
            let st = f["status"].as_str().unwrap();
            match st {
                "renamed" => {
                    let prev = f["previous_filename"].as_str().unwrap();
                    assert_eq!(data.trees[0][prev], data.trees[3][path]);
                    assert!(f["patch"].is_null());
                }
                "removed" => {
                    let applied = apply_patch(&data.trees[0][path], f["patch"].as_str().unwrap());
                    assert_eq!(applied, "");
                }
                "added" => {
                    let applied = apply_patch("", f["patch"].as_str().unwrap());
                    assert_eq!(applied, data.trees[3][path]);
                }
                "modified" => {
                    let applied = apply_patch(&data.trees[0][path], f["patch"].as_str().unwrap());
                    assert_eq!(applied, data.trees[3][path], "patch mismatch for {path}");
                }
                other => panic!("unexpected status {other}"),
            }
        }

        // Verify ignition.rs hunk gaps are 5, 30, 60 and >20 unchanged lines follow the last hunk.
        let ig = files.iter().find(|f| f["filename"] == "src/engine/ignition.rs").unwrap();
        let hunks: Vec<(usize, usize)> = ig["patch"]
            .as_str()
            .unwrap()
            .lines()
            .filter(|l| l.starts_with("@@ "))
            .map(|h| {
                let old = h.split_whitespace().nth(1).unwrap().trim_start_matches('-');
                let (start, count) = old.split_once(',').unwrap();
                (start.parse::<usize>().unwrap(), count.parse::<usize>().unwrap())
            })
            .collect();
        assert_eq!(hunks.len(), 4);
        let gaps: Vec<usize> = hunks.windows(2).map(|w| w[1].0 - (w[0].0 + w[0].1)).collect();
        assert_eq!(gaps, vec![5, 30, 60]);
        let base_lines = data.trees[0]["src/engine/ignition.rs"].lines().count();
        let last = hunks.last().unwrap();
        let trailing = base_lines - (last.0 + last.1 - 1);
        assert!(trailing > 20, "expected >20 trailing lines, got {trailing}");
    }

    #[test]
    fn compare_commits_raw_contents_and_graphql_outdated() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();

        // Compare c1...c3 has files and commits.
        let (s, _, cmp) = get_json(&a, &format!("{base_url}/repos/{REPO}/compare/{IGNITION_C1}...{IGNITION_C3}"));
        assert_eq!(s, 200);
        assert_eq!(cmp["merge_base_commit"]["sha"], IGNITION_C1);
        assert_eq!(cmp["commits"].as_array().unwrap().len(), 2);
        assert!(!cmp["files"].as_array().unwrap().is_empty());

        // Single commit detail has files, stats, parents.
        let (s, _, c2) = get_json(&a, &format!("{base_url}/repos/{REPO}/commits/{IGNITION_C2}"));
        assert_eq!(s, 200);
        assert_eq!(c2["parents"][0]["sha"], IGNITION_C1);
        assert!(!c2["files"].as_array().unwrap().is_empty());
        assert!(c2["stats"]["total"].as_u64().unwrap() > 0);

        // Raw contents at commit shas and at main (CODEOWNERS, .gitattributes), plus 404 when absent.
        let get_raw = |path: &str, r: &str| {
            a.get(format!("{base_url}/repos/{REPO}/contents/{path}?ref={r}"))
                .header("Authorization", "Bearer demo-1")
                .header("Accept", "application/vnd.github.raw+json")
                .call()
                .unwrap()
        };
        let mut r_c1 = get_raw("src/engine/ignition.rs", IGNITION_C1);
        assert_eq!(r_c1.status(), 200);
        assert!(r_c1.body_mut().read_to_string().unwrap().contains("LEGACY_PURGE_MS"));

        let mut r_c3 = get_raw("src/engine/ignition.rs", IGNITION_C3);
        assert_eq!(r_c3.status(), 200);
        assert!(!r_c3.body_mut().read_to_string().unwrap().contains("LEGACY_PURGE_MS"));

        assert_eq!(get_raw("docs/launch.md", IGNITION_BASE).status(), 404);
        assert_eq!(get_raw("docs/old-checklist.md", IGNITION_C3).status(), 404);

        let mut owners = get_raw(".github/CODEOWNERS", "main");
        assert_eq!(owners.status(), 200);
        assert!(owners.body_mut().read_to_string().unwrap().contains("@mona-dev @acme/propulsion"));

        let mut attrs = get_raw(".gitattributes", "main");
        assert_eq!(attrs.status(), 200);
        assert!(attrs.body_mut().read_to_string().unwrap().contains("linguist-generated=true"));

        // PullExtra GraphQL reports the deleted-line thread as isOutdated: true.
        let mut gql = a
            .post(format!("{base_url}/graphql"))
            .header("Authorization", "Bearer demo-1")
            .send(
                json!({
                    "query": "query PullExtra($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads{nodes{id isResolved isOutdated}}}}}",
                    "variables": {"owner": "acme", "name": "rocket", "number": PR_IGNITION}
                })
                .to_string(),
            )
            .unwrap();
        assert_eq!(gql.status(), 200);
        let val: Value = serde_json::from_str(&gql.body_mut().read_to_string().unwrap()).unwrap();
        let threads = val["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"].as_array().unwrap();
        assert!(threads.iter().any(|t| t["id"] == "PRRT_1432" && t["isOutdated"] == true));
        assert!(threads.iter().any(|t| t["id"] == "PRRT_1433" && t["isResolved"] == true));
        assert!(threads.iter().any(|t| t["id"] == "PRRT_1431" && t["isOutdated"] == false && t["isResolved"] == false));
    }

    #[test]
    fn big_pull_files_are_paged_with_link_header() {
        let gh = demo::start_on(0);
        let a = agent();
        let base_url = gh.url();

        let (s1, link1, page1) =
            get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_CATALOG}/files?per_page=100&page=1"));
        assert_eq!(s1, 200);
        assert_eq!(page1.as_array().unwrap().len(), 100);
        assert_eq!(page1[0]["filename"], "catalog/all.csv");
        assert_eq!(page1[0]["additions"], 50_000);
        let link1 = link1.expect("Link header on page 1");
        assert!(link1.contains("rel=\"next\""));
        assert!(link1.contains("page=2"));

        let (s2, link2, page2) =
            get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_CATALOG}/files?per_page=100&page=2"));
        assert_eq!(s2, 200);
        assert_eq!(page2.as_array().unwrap().len(), 100);
        assert!(link2.unwrap().contains("page=3"));
        assert_ne!(page1[0]["filename"], page2[0]["filename"]);

        let (s_last, link_last, last_page) =
            get_json(&a, &format!("{base_url}/repos/{REPO}/pulls/{PR_CATALOG}/files?per_page=100&page=32"));
        assert_eq!(s_last, 200);
        assert_eq!(last_page.as_array().unwrap().len(), 1);
        assert_eq!(last_page[0]["filename"], "catalog/bd/star-3100.txt");
        assert!(link_last.is_none());
    }
}
