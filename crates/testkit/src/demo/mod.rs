mod code;
mod data;

use crate::{FakeGitHub, Recorded};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub struct DemoState {
    pub(crate) next_id: u64,
    pub(crate) users: HashMap<String, Value>,
    pub(crate) repos: HashMap<String, Value>,
    pub(crate) issues: HashMap<(String, u64), IssueData>,
    pub(crate) notifications: HashMap<u64, Vec<Value>>,
    pub(crate) inbox_items: HashMap<(String, u64), Value>,
    pub(crate) code: code::DemoCode,
}

pub(crate) struct IssueData {
    pub issue: Value,
    pub pr: Option<Value>,
    pub timeline: Vec<Value>,
    pub review_comments: Vec<Value>,
    pub files: Vec<Value>,
    pub commits: Vec<Value>,
    pub check_runs: Value,
    pub status: Value,
    pub extra: Option<PullExtraState>,
}

pub(crate) struct PullExtraState {
    pub node_id: String,
    pub review_decision: String,
    pub latest_reviews: Vec<Value>,
    pub threads: Vec<ThreadState>,
    pub viewed: HashMap<String, String>,
    pub closing_issues: Vec<Value>,
}

pub(crate) struct ThreadState {
    pub id: String,
    pub resolved: bool,
    pub comment_ids: Vec<u64>,
}

impl DemoState {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    fn user_for(&self, auth: Option<&str>) -> Option<Value> {
        let tok = auth?.strip_prefix("Bearer ")?;
        self.users.get(tok).cloned()
    }
}

pub fn start_on(port: u16) -> FakeGitHub {
    let gh = FakeGitHub::start_on(port);
    install(&gh);
    gh
}

pub fn install(gh: &FakeGitHub) {
    gh.add_user_with_token(1, "mona-dev", "demo-1");
    gh.add_user_with_token(2, "sam-work", "demo-2");
    let state = Arc::new(Mutex::new(data::build_state()));
    gh.on_any(move |rec| handle_request(&state, rec));
}

fn handle_request(state: &Mutex<DemoState>, rec: &Recorded) -> Option<(u16, Value)> {
    // Check special body triggers before acquiring the state lock so "slow" doesn't block other requests.
    if (rec.method == "POST" || rec.method == "PATCH")
        && let Ok(v) = serde_json::from_str::<Value>(&rec.body)
        && let Some(body) = v.get("body").and_then(Value::as_str)
    {
        if body.contains("fail422") {
            return Some((422, json!({"message": "Validation Failed"})));
        }
        if body.contains("slow") {
            thread::sleep(Duration::from_secs(5));
        }
    }

    let mut st = state.lock().unwrap();
    let user = st.user_for(rec.authorization.as_deref())?;
    let (base, query) = rec.path.split_once('?').unwrap_or((&rec.path, ""));
    let segs: Vec<&str> = base.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();

    match (rec.method.as_str(), segs.as_slice()) {
        ("GET", ["user"]) => Some((200, user)),
        ("GET", ["notifications"]) => {
            let uid = user["id"].as_u64().unwrap_or(1);
            let list = st.notifications.get(&uid).cloned().unwrap_or_default();
            Some((200, Value::Array(list)))
        }
        ("PATCH", ["notifications", "threads", tid]) => {
            let uid = user["id"].as_u64().unwrap_or(1);
            if let Some(list) = st.notifications.get_mut(&uid)
                && let Some(n) = list.iter_mut().find(|n| n["id"].as_str() == Some(*tid))
            {
                n["unread"] = json!(false);
                n["last_read_at"] = json!(data::now_iso());
            }
            Some((205, json!({})))
        }
        ("DELETE", ["notifications", "threads", tid]) => {
            let uid = user["id"].as_u64().unwrap_or(1);
            if let Some(list) = st.notifications.get_mut(&uid) {
                list.retain(|n| n["id"].as_str() != Some(*tid));
            }
            Some((204, json!({})))
        }
        ("PUT", ["notifications", "threads", _, "subscription"]) => {
            Some((200, json!({"subscribed": false, "ignored": true})))
        }
        ("GET", ["search", "issues"]) => Some((200, handle_search(&st, query))),
        ("POST", ["graphql"]) => handle_graphql(&mut st, &rec.body),
        ("GET", ["repos", owner, name]) => {
            let repo = format!("{owner}/{name}");
            st.repos.get(&repo).cloned().map(|v| (200, v))
        }
        ("GET", ["repos", owner, name, "pulls", num]) => {
            let n: u64 = num.parse().ok()?;
            st.issues.get(&(format!("{owner}/{name}"), n)).and_then(|d| d.pr.clone()).map(|v| (200, v))
        }
        ("GET", ["repos", owner, name, "issues", num]) => {
            let n: u64 = num.parse().ok()?;
            st.issues.get(&(format!("{owner}/{name}"), n)).map(|d| (200, d.issue.clone()))
        }
        ("GET", ["repos", owner, name, "issues", num, "timeline"]) => {
            let n: u64 = num.parse().ok()?;
            st.issues.get(&(format!("{owner}/{name}"), n)).map(|d| (200, Value::Array(d.timeline.clone())))
        }
        ("GET", ["repos", owner, name, "pulls", num, "comments"]) => {
            let n: u64 = num.parse().ok()?;
            st.issues.get(&(format!("{owner}/{name}"), n)).map(|d| (200, Value::Array(d.review_comments.clone())))
        }
        ("GET", ["repos", owner, name, "pulls", num, "files"]) => {
            let n: u64 = num.parse().ok()?;
            st.issues.get(&(format!("{owner}/{name}"), n)).map(|d| (200, Value::Array(d.files.clone())))
        }
        ("GET", ["repos", owner, name, "pulls", num, "commits"]) => {
            let n: u64 = num.parse().ok()?;
            st.issues.get(&(format!("{owner}/{name}"), n)).map(|d| (200, Value::Array(d.commits.clone())))
        }
        ("GET", ["repos", owner, name, "commits", sha, "check-runs"]) => {
            let repo = format!("{owner}/{name}");
            let hit = st
                .issues
                .iter()
                .find(|((r, _), d)| r == &repo && d.pr.as_ref().and_then(|p| p["head"]["sha"].as_str()) == Some(*sha));
            Some((200, hit.map_or_else(|| json!({"total_count": 0, "check_runs": []}), |(_, d)| d.check_runs.clone())))
        }
        ("GET", ["repos", owner, name, "commits", sha, "status"]) => {
            let repo = format!("{owner}/{name}");
            let hit = st
                .issues
                .iter()
                .find(|((r, _), d)| r == &repo && d.pr.as_ref().and_then(|p| p["head"]["sha"].as_str()) == Some(*sha));
            Some((
                200,
                hit.map_or_else(
                    || json!({"state": "success", "total_count": 0, "statuses": []}),
                    |(_, d)| d.status.clone(),
                ),
            ))
        }
        ("POST", ["repos", owner, name, "issues", num, "comments"]) => {
            post_issue_comment(&mut st, &format!("{owner}/{name}"), num.parse().ok()?, &user, &rec.body)
        }
        ("PATCH", ["repos", owner, name, "issues", "comments", cid]) => {
            patch_issue_comment(&mut st, &format!("{owner}/{name}"), cid.parse().ok()?, &rec.body)
        }
        ("DELETE", ["repos", owner, name, "issues", "comments", cid]) => {
            delete_issue_comment(&mut st, &format!("{owner}/{name}"), cid.parse().ok()?)
        }
        ("POST", ["repos", owner, name, "pulls", num, "reviews"]) => {
            post_review(&mut st, &format!("{owner}/{name}"), num.parse().ok()?, &user, &rec.body)
        }
        ("POST", ["repos", owner, name, "pulls", num, "comments", cid, "replies"]) => post_review_reply(
            &mut st,
            &format!("{owner}/{name}"),
            num.parse().ok()?,
            cid.parse().ok()?,
            &user,
            &rec.body,
        ),
        ("PATCH", ["repos", owner, name, "issues", num]) => {
            patch_issue(&mut st, &format!("{owner}/{name}"), num.parse().ok()?, &user, &rec.body)
        }
        ("PUT", ["repos", owner, name, "pulls", num, "merge"]) => {
            merge_pr(&mut st, &format!("{owner}/{name}"), num.parse().ok()?, &user)
        }
        ("POST", ["repos", owner, name, "issues", num, "reactions"]) => {
            post_issue_reaction(&mut st, &format!("{owner}/{name}"), num.parse().ok()?, &user, &rec.body)
        }
        ("POST", ["repos", owner, name, "issues", "comments", cid, "reactions"]) => {
            post_comment_reaction(&mut st, &format!("{owner}/{name}"), cid.parse().ok()?, false, &user, &rec.body)
        }
        ("POST", ["repos", owner, name, "pulls", "comments", cid, "reactions"]) => {
            post_comment_reaction(&mut st, &format!("{owner}/{name}"), cid.parse().ok()?, true, &user, &rec.body)
        }
        ("GET", _) => code::handle_rest(&st.code, &segs, query, rec.accept.as_deref()),
        _ => None,
    }
}

fn handle_search(st: &DemoState, query: &str) -> Value {
    let q = query.split('&').find_map(|p| p.strip_prefix("q=")).map(pct_decode_lossy).unwrap_or_default();
    let tokens: Vec<&str> = q.split_whitespace().collect();
    let want_pr = tokens.contains(&"is:pr");
    let want_issue = tokens.contains(&"is:issue");
    let want_open = tokens.contains(&"is:open");
    let want_closed = tokens.contains(&"is:closed");

    let mut items: Vec<Value> = st
        .issues
        .values()
        .map(|d| &d.issue)
        .filter(|i| {
            let is_pr = !i["pull_request"].is_null();
            let state = i["state"].as_str().unwrap_or("");
            (!want_pr || is_pr)
                && (!want_issue || !is_pr)
                && (!want_open || state == "open")
                && (!want_closed || state == "closed")
        })
        .cloned()
        .collect();
    items.sort_by(|a, b| b["updated_at"].as_str().cmp(&a["updated_at"].as_str()));
    json!({"total_count": items.len(), "incomplete_results": false, "items": items})
}

fn handle_graphql(st: &mut DemoState, body: &str) -> Option<(u16, Value)> {
    let req: Value = serde_json::from_str(body).ok()?;
    let query = req.get("query").and_then(Value::as_str)?;
    let vars = req.get("variables").cloned().unwrap_or_else(|| json!({}));

    if query.contains("PullExtra") {
        let owner = vars["owner"].as_str().unwrap_or("");
        let name = vars["name"].as_str().unwrap_or("");
        let num = vars["number"].as_u64().unwrap_or(0);
        return Some((200, pull_extra_reply(st, &format!("{owner}/{name}"), num)));
    }
    if query.contains("issueOrPullRequest") {
        return Some((200, inbox_graphql_reply(st, query, &vars)));
    }
    if query.contains("resolveReviewThread") || query.contains("unresolveReviewThread") {
        let resolve = !query.contains("unresolveReviewThread");
        let tid = var_str(&vars, "threadId").or_else(|| var_str(&vars, "id")).unwrap_or_default();
        for d in st.issues.values_mut() {
            if let Some(ex) = &mut d.extra
                && let Some(t) = ex.threads.iter_mut().find(|t| t.id == tid)
            {
                t.resolved = resolve;
            }
        }
        let key = if resolve { "resolveReviewThread" } else { "unresolveReviewThread" };
        return Some((200, json!({"data": {key: {"thread": {"id": tid, "isResolved": resolve}}}})));
    }
    if query.contains("markFileAsViewed") || query.contains("unmarkFileAsViewed") {
        let viewed = !query.contains("unmarkFileAsViewed");
        let pr_id = var_str(&vars, "pullRequestId").or_else(|| var_str(&vars, "id")).unwrap_or_default();
        let path = var_str(&vars, "path").unwrap_or_default();
        let state_str = if viewed { "VIEWED" } else { "UNVIEWED" };
        for d in st.issues.values_mut() {
            if let Some(ex) = &mut d.extra
                && (pr_id.is_empty() || ex.node_id == pr_id)
            {
                ex.viewed.insert(path.clone(), state_str.into());
            }
        }
        let key = if viewed { "markFileAsViewed" } else { "unmarkFileAsViewed" };
        return Some((200, json!({"data": {key: {"pullRequest": {"id": pr_id}}}})));
    }
    if query.contains("markPullRequestReadyForReview") || query.contains("convertPullRequestToDraft") {
        let draft = query.contains("convertPullRequestToDraft");
        let pr_id = var_str(&vars, "pullRequestId").or_else(|| var_str(&vars, "id")).unwrap_or_default();
        for d in st.issues.values_mut() {
            if d.extra.as_ref().is_some_and(|e| e.node_id == pr_id) {
                d.issue["draft"] = json!(draft);
                if let Some(pr) = &mut d.pr {
                    pr["draft"] = json!(draft);
                }
            }
        }
        let key = if draft { "convertPullRequestToDraft" } else { "markPullRequestReadyForReview" };
        return Some((200, json!({"data": {key: {"pullRequest": {"id": pr_id, "isDraft": draft}}}})));
    }
    code::handle_graphql(&st.code, query, &vars)
}

fn pull_extra_reply(st: &DemoState, repo: &str, num: u64) -> Value {
    let Some(d) = st.issues.get(&(repo.into(), num)) else {
        return json!({"data": {"repository": null}});
    };
    let Some(pr) = &d.pr else {
        return json!({"data": {"repository": null}});
    };
    let Some(ex) = &d.extra else {
        return json!({"data": {"repository": null}});
    };
    let threads: Vec<Value> = ex
        .threads
        .iter()
        .map(|t| {
            let comments: Vec<Value> = t.comment_ids.iter().map(|id| json!({"databaseId": id})).collect();
            json!({
                "id": t.id, "isResolved": t.resolved, "isOutdated": false,
                "viewerCanResolve": true, "viewerCanUnresolve": true, "viewerCanReply": true,
                "comments": {"nodes": comments},
            })
        })
        .collect();
    let files: Vec<Value> = d
        .files
        .iter()
        .filter_map(|f| f["filename"].as_str())
        .map(|p| {
            let v = ex.viewed.get(p).map(String::as_str).unwrap_or("UNVIEWED");
            json!({"path": p, "viewerViewedState": v})
        })
        .collect();
    json!({
        "data": {
            "repository": {
                "viewerPermission": "WRITE",
                "mergeCommitAllowed": true,
                "squashMergeAllowed": true,
                "rebaseMergeAllowed": true,
                "autoMergeAllowed": true,
                "viewerDefaultMergeMethod": "SQUASH",
                "pullRequest": {
                    "id": ex.node_id,
                    "headRefOid": pr["head"]["sha"],
                    "mergeable": "MERGEABLE",
                    "mergeStateStatus": "UNSTABLE",
                    "reviewDecision": ex.review_decision,
                    "isInMergeQueue": false,
                    "isDraft": pr["draft"],
                    "viewerCanUpdate": true,
                    "viewerDidAuthor": pr["user"]["login"].as_str() == Some("mona-dev"),
                    "viewerCanEnableAutoMerge": true,
                    "viewerCanDisableAutoMerge": false,
                    "viewerSubscription": "SUBSCRIBED",
                    "viewerCanReact": true,
                    "autoMergeRequest": null,
                    "latestReviews": {"nodes": ex.latest_reviews},
                    "reviewThreads": {"nodes": threads},
                    "files": {"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": files},
                    "closingIssuesReferences": {"nodes": ex.closing_issues},
                }
            }
        }
    })
}

fn inbox_graphql_reply(st: &DemoState, query: &str, vars: &Value) -> Value {
    let mut out = serde_json::Map::new();
    let mut rest = query;
    while let Some(pos) = rest.find("issueOrPullRequest(number:") {
        let prefix = &rest[..pos];
        let alias = prefix
            .rfind(":repository(")
            .and_then(|i| prefix[..i].rsplit(|c: char| !c.is_ascii_alphanumeric()).next())
            .map(str::to_string);
        let after = &rest[pos + "issueOrPullRequest(number:".len()..];
        let num_str: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let (Some(alias), Ok(num)) = (alias, num_str.parse::<u64>()) {
            let idx = alias.trim_start_matches('r');
            let owner = vars[format!("o{idx}")].as_str().unwrap_or("");
            let name = vars[format!("n{idx}")].as_str().unwrap_or("");
            let repo = format!("{owner}/{name}");
            let item = lookup_inbox_item(st, &repo, num);
            out.insert(alias, json!({"item": item}));
        }
        rest = after;
    }
    json!({"data": Value::Object(out)})
}

fn lookup_inbox_item(st: &DemoState, repo: &str, num: u64) -> Value {
    if let Some(d) = st.issues.get(&(repo.into(), num)) {
        if let Some(pr) = &d.pr {
            let state = if pr["merged"] == true {
                "MERGED"
            } else if pr["state"] == "closed" {
                "CLOSED"
            } else {
                "OPEN"
            };
            return json!({
                "__typename": "PullRequest",
                "title": pr["title"],
                "state": state,
                "isDraft": pr["draft"],
                "updatedAt": pr["updated_at"],
                "author": {"login": pr["user"]["login"]},
            });
        }
        let state = if d.issue["state"] == "closed" { "CLOSED" } else { "OPEN" };
        let reason = d.issue["state_reason"].as_str().map(|s| s.to_ascii_uppercase());
        return json!({
            "__typename": "Issue",
            "title": d.issue["title"],
            "state": state,
            "stateReason": reason,
            "updatedAt": d.issue["updated_at"],
            "author": {"login": d.issue["user"]["login"]},
        });
    }
    st.inbox_items.get(&(repo.into(), num)).cloned().unwrap_or(Value::Null)
}

fn post_issue_comment(st: &mut DemoState, repo: &str, num: u64, user: &Value, body: &str) -> Option<(u16, Value)> {
    let payload: Value = serde_json::from_str(body).ok()?;
    let text = payload["body"].as_str()?.to_string();
    let id = st.next_id();
    let now = data::now_iso();
    let html = format!("<p>{}</p>", escape_html(&text));
    let comment = json!({
        "event": "commented", "id": id, "node_id": format!("IC_{id}"),
        "actor": user, "user": user, "body": text, "body_html": html,
        "created_at": now, "updated_at": now,
        "html_url": format!("https://github.com/{repo}/issues/{num}#issuecomment-{id}"),
        "author_association": "MEMBER", "reactions": data::empty_reactions(),
    });
    let d = st.issues.get_mut(&(repo.into(), num))?;
    d.timeline.push(comment.clone());
    bump_u64(&mut d.issue["comments"], 1);
    d.issue["updated_at"] = json!(now);
    if let Some(pr) = &mut d.pr {
        bump_u64(&mut pr["comments"], 1);
        pr["updated_at"] = json!(now);
    }
    Some((201, comment))
}

fn patch_issue_comment(st: &mut DemoState, repo: &str, cid: u64, body: &str) -> Option<(u16, Value)> {
    let payload: Value = serde_json::from_str(body).ok()?;
    let text = payload["body"].as_str()?.to_string();
    let html = format!("<p>{}</p>", escape_html(&text));
    let now = data::now_iso();
    for ((r, _), d) in &mut st.issues {
        if r == repo
            && let Some(ev) = d.timeline.iter_mut().find(|e| e["event"] == "commented" && e["id"].as_u64() == Some(cid))
        {
            ev["body"] = json!(text);
            ev["body_html"] = json!(html);
            ev["updated_at"] = json!(now);
            return Some((200, ev.clone()));
        }
    }
    None
}

fn delete_issue_comment(st: &mut DemoState, repo: &str, cid: u64) -> Option<(u16, Value)> {
    for ((r, _), d) in &mut st.issues {
        if r == repo {
            let before = d.timeline.len();
            d.timeline.retain(|e| !(e["event"] == "commented" && e["id"].as_u64() == Some(cid)));
            if d.timeline.len() < before {
                dec_u64(&mut d.issue["comments"]);
                if let Some(pr) = &mut d.pr {
                    dec_u64(&mut pr["comments"]);
                }
                return Some((204, json!({})));
            }
        }
    }
    None
}

fn post_review(st: &mut DemoState, repo: &str, num: u64, user: &Value, body: &str) -> Option<(u16, Value)> {
    let payload: Value = serde_json::from_str(body).ok()?;
    let event = payload["event"].as_str().unwrap_or("COMMENT");
    let text = payload["body"].as_str().unwrap_or("");
    let state = match event {
        "APPROVE" => "approved",
        "REQUEST_CHANGES" => "changes_requested",
        _ => "commented",
    };
    let gql_state = match event {
        "APPROVE" => "APPROVED",
        "REQUEST_CHANGES" => "CHANGES_REQUESTED",
        _ => "COMMENTED",
    };
    let review_id = st.next_id();
    let now = data::now_iso();
    let html = if text.is_empty() { String::new() } else { format!("<p>{}</p>", escape_html(text)) };
    let head_sha = st.issues.get(&(repo.into(), num))?.pr.as_ref()?["head"]["sha"].as_str().unwrap_or("").to_string();
    let review = json!({
        "event": "reviewed", "id": review_id, "node_id": format!("PRR_{review_id}"),
        "user": user, "actor": user, "state": state, "body": text, "body_html": html,
        "submitted_at": now, "created_at": now, "commit_id": head_sha,
        "html_url": format!("https://github.com/{repo}/pull/{num}#pullrequestreview-{review_id}"),
        "author_association": "MEMBER",
    });

    let mut new_comments = Vec::new();
    let mut new_threads = Vec::new();
    if let Some(arr) = payload["comments"].as_array() {
        for c in arr {
            let cid = st.next_id();
            let cbody = c["body"].as_str().unwrap_or("");
            let path = c["path"].as_str().unwrap_or("");
            let line = c["line"].as_u64();
            let side = c["side"].as_str().unwrap_or("RIGHT");
            new_comments.push(json!({
                "id": cid, "node_id": format!("PRRC_{cid}"),
                "pull_request_review_id": review_id, "in_reply_to_id": null,
                "user": user, "body": cbody, "body_html": format!("<p>{}</p>", escape_html(cbody)),
                "path": path, "line": line, "original_line": line, "side": side,
                "diff_hunk": "", "commit_id": head_sha, "original_commit_id": head_sha,
                "created_at": now, "updated_at": now,
                "html_url": format!("https://github.com/{repo}/pull/{num}#discussion_r{cid}"),
                "author_association": "MEMBER", "reactions": data::empty_reactions(), "subject_type": "line",
            }));
            new_threads.push(ThreadState { id: format!("PRRT_{cid}"), resolved: false, comment_ids: vec![cid] });
        }
    }

    let d = st.issues.get_mut(&(repo.into(), num))?;
    d.timeline.push(review.clone());
    let added = new_comments.len() as u64;
    d.review_comments.extend(new_comments);
    if let Some(pr) = &mut d.pr {
        bump_u64(&mut pr["review_comments"], added);
    }
    if let Some(ex) = &mut d.extra {
        if matches!(gql_state, "APPROVED" | "CHANGES_REQUESTED") {
            ex.review_decision = gql_state.into();
        }
        let login = user["login"].as_str().unwrap_or("");
        ex.latest_reviews.retain(|r| r["author"]["login"].as_str() != Some(login));
        ex.latest_reviews.push(json!({"state": gql_state, "author": {"login": login, "avatarUrl": ""}}));
        ex.threads.extend(new_threads);
    }
    Some((200, review))
}

fn post_review_reply(
    st: &mut DemoState,
    repo: &str,
    num: u64,
    parent_id: u64,
    user: &Value,
    body: &str,
) -> Option<(u16, Value)> {
    let payload: Value = serde_json::from_str(body).ok()?;
    let text = payload["body"].as_str()?.to_string();
    let cid = st.next_id();
    let now = data::now_iso();
    let d = st.issues.get_mut(&(repo.into(), num))?;
    let parent = d.review_comments.iter().find(|c| c["id"].as_u64() == Some(parent_id))?.clone();
    let root_id = parent["in_reply_to_id"].as_u64().unwrap_or(parent_id);
    let reply = json!({
        "id": cid, "node_id": format!("PRRC_{cid}"),
        "pull_request_review_id": parent["pull_request_review_id"],
        "in_reply_to_id": root_id,
        "user": user, "body": text, "body_html": format!("<p>{}</p>", escape_html(&text)),
        "path": parent["path"], "line": parent["line"], "original_line": parent["original_line"],
        "side": parent["side"], "diff_hunk": parent["diff_hunk"],
        "commit_id": parent["commit_id"], "original_commit_id": parent["original_commit_id"],
        "created_at": now, "updated_at": now,
        "html_url": format!("https://github.com/{repo}/pull/{num}#discussion_r{cid}"),
        "author_association": "MEMBER", "reactions": data::empty_reactions(), "subject_type": "line",
    });
    d.review_comments.push(reply.clone());
    if let Some(pr) = &mut d.pr {
        bump_u64(&mut pr["review_comments"], 1);
    }
    if let Some(ex) = &mut d.extra
        && let Some(t) = ex.threads.iter_mut().find(|t| t.comment_ids.contains(&root_id))
    {
        t.comment_ids.push(cid);
    }
    Some((201, reply))
}

fn patch_issue(st: &mut DemoState, repo: &str, num: u64, user: &Value, body: &str) -> Option<(u16, Value)> {
    let payload: Value = serde_json::from_str(body).ok()?;
    let now = data::now_iso();
    let ev_id = st.next_id();
    let d = st.issues.get_mut(&(repo.into(), num))?;
    if let Some(title) = payload.get("title").and_then(Value::as_str) {
        let old = d.issue["title"].as_str().unwrap_or("").to_string();
        d.issue["title"] = json!(title);
        if let Some(pr) = &mut d.pr {
            pr["title"] = json!(title);
        }
        d.timeline.push(json!({"event": "renamed", "id": ev_id, "actor": user, "rename": {"from": old, "to": title}, "created_at": now}));
    }
    if let Some(state) = payload.get("state").and_then(Value::as_str) {
        d.issue["state"] = json!(state);
        if state == "closed" {
            d.issue["closed_at"] = json!(now);
            d.issue["closed_by"] = user.clone();
        } else {
            d.issue["closed_at"] = Value::Null;
            d.issue["closed_by"] = Value::Null;
        }
        if let Some(pr) = &mut d.pr {
            pr["state"] = json!(state);
            pr["closed_at"] = d.issue["closed_at"].clone();
        }
        let ev_name = if state == "closed" { "closed" } else { "reopened" };
        d.timeline.push(json!({"event": ev_name, "id": ev_id, "actor": user, "state_reason": payload.get("state_reason"), "created_at": now}));
    }
    if let Some(reason) = payload.get("state_reason") {
        d.issue["state_reason"] = reason.clone();
    }
    d.issue["updated_at"] = json!(now);
    Some((200, d.issue.clone()))
}

fn merge_pr(st: &mut DemoState, repo: &str, num: u64, user: &Value) -> Option<(u16, Value)> {
    let now = data::now_iso();
    let ev_id = st.next_id();
    let sha = format!("merged{ev_id:034}");
    let d = st.issues.get_mut(&(repo.into(), num))?;
    let pr = d.pr.as_mut()?;
    pr["merged"] = json!(true);
    pr["state"] = json!("closed");
    pr["merged_at"] = json!(now);
    pr["closed_at"] = json!(now);
    pr["merged_by"] = user.clone();
    pr["merge_commit_sha"] = json!(sha);
    pr["updated_at"] = json!(now);
    d.issue["state"] = json!("closed");
    d.issue["closed_at"] = json!(now);
    d.issue["pull_request"]["merged_at"] = json!(now);
    d.issue["updated_at"] = json!(now);
    d.timeline.push(json!({"event": "merged", "id": ev_id, "actor": user, "commit_id": sha, "created_at": now}));
    Some((200, json!({"sha": sha, "merged": true, "message": "Pull Request successfully merged"})))
}

fn post_issue_reaction(st: &mut DemoState, repo: &str, num: u64, user: &Value, body: &str) -> Option<(u16, Value)> {
    let content = serde_json::from_str::<Value>(body).ok()?["content"].as_str()?.to_string();
    let id = st.next_id();
    let d = st.issues.get_mut(&(repo.into(), num))?;
    bump_reaction(&mut d.issue["reactions"], &content);
    Some((201, json!({"id": id, "content": content, "user": user})))
}

fn post_comment_reaction(
    st: &mut DemoState,
    repo: &str,
    cid: u64,
    is_review: bool,
    user: &Value,
    body: &str,
) -> Option<(u16, Value)> {
    let content = serde_json::from_str::<Value>(body).ok()?["content"].as_str()?.to_string();
    let id = st.next_id();
    for ((r, _), d) in &mut st.issues {
        if r != repo {
            continue;
        }
        let target = if is_review {
            d.review_comments.iter_mut().find(|c| c["id"].as_u64() == Some(cid))
        } else {
            d.timeline.iter_mut().find(|e| e["event"] == "commented" && e["id"].as_u64() == Some(cid))
        };
        if let Some(c) = target {
            bump_reaction(&mut c["reactions"], &content);
            return Some((201, json!({"id": id, "content": content, "user": user})));
        }
    }
    None
}

fn bump_reaction(reactions: &mut Value, content: &str) {
    if let Some(obj) = reactions.as_object_mut()
        && let Some(v) = obj.get_mut(content)
    {
        bump_u64(v, 1);
        if let Some(tot) = obj.get_mut("total_count") {
            bump_u64(tot, 1);
        }
    }
}

fn bump_u64(v: &mut Value, by: u64) {
    *v = json!(v.as_u64().unwrap_or(0).saturating_add(by));
}
fn dec_u64(v: &mut Value) {
    *v = json!(v.as_u64().unwrap_or(0).saturating_sub(1));
}
fn var_str(vars: &Value, key: &str) -> Option<String> {
    vars.get(key).or_else(|| vars.get("input").and_then(|i| i.get(key))).and_then(Value::as_str).map(String::from)
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

fn pct_decode_lossy(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => {
                if let (Some(hi), Some(lo)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16)) {
                    out.push(((hi << 4) | lo) as u8);
                    i += 3;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into()
    }
    fn get_json(a: &ureq::Agent, url: &str, tok: &str) -> (u16, Value) {
        let mut r = a.get(url).header("Authorization", format!("Bearer {tok}")).call().unwrap();
        let status = r.status().as_u16();
        let val = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
        (status, val)
    }

    #[test]
    fn demo_gets_and_comment_post_visible_on_refetch() {
        let gh = start_on(0);
        let a = agent();
        let base = gh.url();

        let (s1, notifs) = get_json(&a, &format!("{base}/notifications?all=true&per_page=50"), "demo-1");
        assert_eq!(s1, 200);
        assert_eq!(notifs.as_array().unwrap().len(), 25);

        let (s2, pr) = get_json(&a, &format!("{base}/repos/acme/rocket/pulls/42"), "demo-1");
        assert_eq!(s2, 200);
        assert_eq!(pr["number"], 42);
        assert!(pr["body_html"].as_str().unwrap().contains("markdown-alert-note"));

        let (s3, search) = get_json(&a, &format!("{base}/search/issues?q=is%3Apr+is%3Aopen"), "demo-1");
        assert_eq!(s3, 200);
        assert_eq!(search["total_count"], 2);

        let post = a
            .post(format!("{base}/repos/acme/rocket/issues/42/comments"))
            .header("Authorization", "Bearer demo-1")
            .send(r#"{"body":"Hello <world>!"}"#)
            .unwrap();
        assert_eq!(post.status(), 201);

        let (s4, timeline) =
            get_json(&a, &format!("{base}/repos/acme/rocket/issues/42/timeline?per_page=100"), "demo-1");
        assert_eq!(s4, 200);
        let last = timeline.as_array().unwrap().last().unwrap();
        assert_eq!(last["event"], "commented");
        assert_eq!(last["user"]["login"], "mona-dev");
        assert_eq!(last["body_html"], "<p>Hello &lt;world&gt;!</p>");

        let mut gql = a
            .post(format!("{base}/graphql"))
            .header("Authorization", "Bearer demo-1")
            .send(r#"{"query":"query($o0:String!,$n0:String!,){r0:repository(owner:$o0,name:$n0){item:issueOrPullRequest(number:42){...I ...P}}}","variables":{"o0":"acme","n0":"rocket"}}"#)
            .unwrap();
        assert_eq!(gql.status(), 200);
        let gql_val: Value = serde_json::from_str(&gql.body_mut().read_to_string().unwrap()).unwrap();
        assert_eq!(gql_val["data"]["r0"]["item"]["__typename"], "PullRequest");
        assert_eq!(gql_val["data"]["r0"]["item"]["state"], "OPEN");
    }

    #[test]
    fn demo_code_browsing_endpoints() {
        let gh = start_on(0);
        let a = agent();
        let base = gh.url();

        let (s, tree) = get_json(&a, &format!("{base}/repos/acme/rocket/git/trees/main?recursive=1"), "demo-1");
        assert_eq!(s, 200);
        assert!(tree["tree"].as_array().unwrap().len() >= 30);

        let mut raw = a
            .get(format!("{base}/repos/acme/rocket/contents/src/telemetry/generated_table.rs?ref=main"))
            .header("Authorization", "Bearer demo-1")
            .header("Accept", "application/vnd.github.raw+json")
            .call()
            .unwrap();
        assert_eq!(raw.status(), 200);
        let text = raw.body_mut().read_to_string().unwrap();
        assert_eq!(text.lines().count(), 3000);

        let mut readme = a
            .get(format!("{base}/repos/acme/rocket/readme"))
            .header("Authorization", "Bearer demo-1")
            .header("Accept", "application/vnd.github.html+json")
            .call()
            .unwrap();
        assert_eq!(readme.status(), 200);
        assert!(readme.body_mut().read_to_string().unwrap().contains("<table>"));

        let (s, langs) = get_json(&a, &format!("{base}/repos/acme/rocket/languages"), "demo-1");
        assert_eq!(s, 200);
        assert!(langs["Rust"].as_u64().unwrap() > 0);

        let (s, rels) = get_json(&a, &format!("{base}/repos/acme/rocket/releases"), "demo-1");
        assert_eq!(s, 200);
        assert_eq!(rels.as_array().unwrap().len(), 2);

        let (s, search) = get_json(&a, &format!("{base}/search/code?q=repo:acme/rocket+PidController"), "demo-1");
        assert_eq!(s, 200);
        assert!(search["total_count"].as_u64().unwrap() >= 1);
    }
}
