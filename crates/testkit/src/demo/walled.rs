//! An organization that hasn't approved Oxel. GitHub's own `gh` gets in: its tokens start with
//! `fake-gh-`, which is what `crates/gh/tests/fake_gh.sh` sends.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::{IssueData, PullExtraState, data};
use crate::Recorded;

const OWNER: &str = "walled";
pub(super) const REPO: &str = "walled/vault";

/// GitHub's own words.
const WORDS: &str = "Although you appear to have the correct authorization credentials, the `walled` organization \
                     has enabled OAuth App access restrictions, meaning that data access to third-parties is limited. \
                     For more information on these restrictions, including how to enable this app, visit \
                     https://docs.github.com/articles/restricting-access-to-your-organization-s-data/";

/// The refusal, if a request is about the organization and doesn't come from `gh`.
pub(super) fn refuse(rec: &Recorded, segs: &[&str], query: &str) -> Option<(u16, Value)> {
    if rec.authorization.as_deref().is_some_and(|a| a.starts_with("Bearer fake-gh-")) {
        return None;
    }
    let refused = Some((403, json!({"message": WORDS})));
    match segs {
        ["repos" | "orgs", OWNER, ..] | ["user", "starred", OWNER, ..] => refused,
        ["search", ..] if query.contains("walled%2F") || query.contains("walled/") => {
            let why = "The listed users and repositories cannot be searched either because the resources do not exist \
                       or you do not have permission to view them.";
            Some((422, json!({"message": "Validation Failed", "errors": [{"message": why}]})))
        }
        ["graphql"] => {
            let body: Value = serde_json::from_str(&rec.body).ok()?;
            let vars = &body["variables"];
            let about = vars["owner"] == OWNER
                || vars["repo"].as_str().is_some_and(|r| r.starts_with("walled/"))
                || vars["text"].as_str().is_some_and(|t| t.contains("repo:walled/"))
                // Changes only name an id.
                || vars.to_string().contains("_walled_");
            about.then(|| {
                (200, json!({"data": {"repository": null}, "errors": [{"type": "FORBIDDEN", "message": WORDS}]}))
            })
        }
        _ => None,
    }
}

pub(super) fn add(repos: &mut HashMap<String, Value>, issues: &mut HashMap<(String, u64), IssueData>) {
    let mut repo = data::repo_json(105, OWNER, 1005, "vault", "Rust", "Keeps the launch codes");
    repo["private"] = json!(true);
    repo["visibility"] = json!("private");
    issues.insert((REPO.into(), 12), pull(&repo));
    issues.insert((REPO.into(), 11), issue());
    repos.insert(REPO.into(), repo);
}

fn comment(id: u64, who: Value, text: &str, on: &str) -> Value {
    let at = data::hours_ago(3);
    json!({
        "event": "commented", "id": id, "node_id": format!("IC_walled_{id}"), "actor": who, "user": who,
        "body": text, "body_html": format!("<p>{text}</p>"), "created_at": at, "updated_at": at,
        "html_url": format!("https://github.com/{REPO}/{on}#issuecomment-{id}"),
        "author_association": "MEMBER", "reactions": data::empty_reactions(),
    })
}

/// What an issue and a pull request have in common.
fn base(number: u64, node: &str, title: &str, body: &str, who: &Value) -> Value {
    json!({
        "id": number * 100_000, "node_id": node, "number": number, "title": title,
        "state": "open", "state_reason": null, "user": who, "body": body, "body_html": format!("<p>{body}</p>"),
        "labels": [], "assignees": [], "milestone": null, "comments": 1,
        "created_at": data::days_ago(3), "updated_at": data::hours_ago(3), "closed_at": null,
        "author_association": "MEMBER", "draft": false, "locked": false,
        "repository_url": format!("https://api.github.com/repos/{REPO}"),
        "reactions": data::empty_reactions(), "closed_by": null, "pull_request": null,
    })
}

fn issue() -> IssueData {
    let ada = data::user(3, "ada", "Ada Lin", "User");
    let mut issue = base(11, "I_walled_vault_11", "The codes are in the wiki", "Anyone can read them there.", &ada);
    issue["html_url"] = json!(format!("https://github.com/{REPO}/issues/11"));
    let mona = data::user(1, "mona-dev", "Mona Dev", "User");
    let timeline = vec![comment(110_001, mona, "Moving them to the vault.", "issues/11")];
    IssueData {
        issue,
        pr: None,
        timeline,
        review_comments: vec![],
        files: vec![],
        commits: vec![],
        check_runs: json!({"total_count": 0, "check_runs": []}),
        status: json!({"state": "success", "total_count": 0, "statuses": []}),
        extra: None,
    }
}

fn pull(repo: &Value) -> IssueData {
    let priya = data::user(5, "priya-ops", "Priya Ops", "User");
    let (head, node) = ("1212121212121212121212121212121212121212", "PR_walled_vault_12");
    let sides = "0101010101010101010101010101010101010101";
    let url = format!("https://github.com/{REPO}/pull/12");
    let body = "Every key gets a new one each month, and the old one stays valid for a day.";
    let mut issue = base(12, node, "Rotate the signing keys every month", body, &priya);
    issue["html_url"] = json!(url);
    issue["pull_request"] = json!({"html_url": url, "merged_at": null});
    let mut pr = base(12, node, "Rotate the signing keys every month", body, &priya);
    let more = json!({
        "html_url": url, "merged": false, "merged_at": null, "merged_by": null, "merge_commit_sha": null,
        "mergeable": true, "mergeable_state": "clean", "rebaseable": true, "auto_merge": null,
        "maintainer_can_modify": true, "requested_reviewers": [], "requested_teams": [],
        "review_comments": 0, "commits": 1, "additions": 2, "deletions": 1, "changed_files": 1,
        "head": {"label": "walled:rotate-keys", "ref": "rotate-keys", "sha": head, "user": priya, "repo": repo},
        "base": {"label": "walled:main", "ref": "main", "sha": sides, "user": repo["owner"], "repo": repo},
    });
    if let (Some(pr), Value::Object(more)) = (pr.as_object_mut(), more) {
        pr.extend(more);
    }
    let when = data::days_ago(3);
    let by = json!({"name": "Priya Ops", "email": "priya@walled.invalid", "date": when});
    IssueData {
        issue,
        pr: Some(pr),
        timeline: vec![comment(120_001, priya.clone(), "Tried it on the spare tower.", "pull/12")],
        review_comments: vec![],
        files: vec![json!({
            "sha": "f1201", "filename": "src/keys.rs", "previous_filename": null, "status": "modified",
            "additions": 2, "deletions": 1, "changes": 3,
            "patch": "@@ -1,3 +1,4 @@\n-const LIFETIME: Days = Days::MAX;\n+const LIFETIME: Days = Days(30);\n+const GRACE: Days = Days(1);\n pub fn rotate(keys: &mut Keys) {}",
            "blob_url": format!("https://github.com/{REPO}/blob/{head}/src/keys.rs"),
        })],
        commits: vec![json!({
            "sha": head, "html_url": format!("https://github.com/{REPO}/commit/{head}"),
            "author": priya, "committer": priya, "parents": [{"sha": sides}],
            "commit": {"message": "Rotate keys every month", "author": by, "committer": by, "comment_count": 0},
        })],
        check_runs: json!({"total_count": 0, "check_runs": []}),
        status: json!({"state": "success", "total_count": 0, "statuses": []}),
        extra: Some(PullExtraState {
            node_id: node.into(),
            review_decision: "REVIEW_REQUIRED".into(),
            subscription: "SUBSCRIBED".into(),
            latest_reviews: vec![],
            latest_opinionated_reviews: vec![],
            code_owners: vec![],
            suggested_reviewers: vec![],
            threads: vec![],
            viewed: HashMap::from([("src/keys.rs".into(), "UNVIEWED".into())]),
            closing_issues: vec![],
            queued: false,
            auto_merge: None,
            archived: false,
        }),
    }
}
