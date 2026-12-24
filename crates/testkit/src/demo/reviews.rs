//! Reviews that aren't submitted yet.

use serde_json::{Value, json};

use super::{DemoState, post_review, submit, to_html};

/// The pull request's number and repository by its node id, or by a review of it.
fn place(st: &DemoState, input: &Value) -> Option<(String, u64)> {
    let of_review = st.pending.iter().find(|(_, r)| r["id"] == input["pullRequestReviewId"]).map(|(k, _)| k.clone());
    let is = |id: &str| input["pullRequestId"] == id;
    of_review.or_else(|| {
        st.issues.iter().find(|(_, d)| d.extra.as_ref().is_some_and(|e| is(&e.node_id))).map(|(k, _)| k.clone())
    })
}

pub(super) fn handle(st: &mut DemoState, query: &str, vars: &Value, user: &Value) -> Option<(u16, Value)> {
    let input = &vars["input"];
    let done = |name: &str, answer: Value| Some((200, json!({ "data": { name: answer } })));
    let refused = |message: &str| Some((200, json!({ "data": null, "errors": [{ "message": message }] })));
    if query.contains("query PendingReview") {
        let at = (format!("{}/{}", vars["owner"].as_str()?, vars["name"].as_str()?), vars["number"].as_u64()?);
        let d = st.issues.get(&at)?;
        let reviews: Vec<&Value> = st.pending.get(&at).into_iter().collect();
        let pull = json!({
            "id": d.extra.as_ref()?.node_id, "headRefOid": d.pr.as_ref()?["head"]["sha"], "reviews": { "nodes": reviews },
        });
        return Some((200, json!({ "data": { "repository": { "pullRequest": pull } } })));
    }
    if query.contains("updatePullRequestReviewComment") || query.contains("deletePullRequestReviewComment") {
        let delete = query.contains("deletePull");
        let id = if delete { &input["id"] } else { &input["pullRequestReviewCommentId"] };
        for review in st.pending.values_mut() {
            let list = review["comments"]["nodes"].as_array_mut()?;
            if delete {
                list.retain(|c| c["id"] != *id);
            }
            for c in list.iter_mut().filter(|c| c["id"] == *id) {
                c["body"] = input["body"].clone();
                c["bodyHTML"] = json!(to_html(input["body"].as_str()?));
            }
            review["comments"]["totalCount"] = json!(list.len());
        }
        return done("clientMutationId", Value::Null);
    }
    let known = ["addPullRequestReview", "submitPullRequestReview", "deletePullRequestReview"];
    if !known.iter().any(|name| query.contains(name)) {
        return None;
    }
    let Some(at) = place(st, input) else { return refused("Could not resolve to a node") };
    if query.contains("submitPull") || query.contains("deletePull") {
        let review = st.pending.remove(&at)?;
        if query.contains("submitPull") {
            let comment = |c: &Value| {
                json!({
                    "path": c["path"], "line": c["line"], "side": c["side"], "body": c["body"], "start_line": c["startLine"],
                    "in_reply_to_id": c["replyTo"]["databaseId"], "whole": c["subjectType"] == "FILE",
                })
            };
            let comments: Vec<Value> = review["comments"]["nodes"].as_array()?.iter().map(comment).collect();
            let body = json!({ "event": input["event"], "body": input["body"], "comments": comments });
            submit(st, &at.0, at.1, user, &body);
        }
        return done("clientMutationId", Value::Null);
    }
    if !query.contains("addPullRequestReviewThread") {
        if input["event"].is_string() {
            post_review(st, &at.0, at.1, user, &input.to_string())?;
            return done("addPullRequestReview", json!({ "pullRequestReview": { "id": "PRR_sent" } }));
        }
        if st.pending.contains_key(&at) {
            return refused("User can only have one pending review per pull request");
        }
        let id = format!("PRR_{}", st.next_id());
        st.pending.insert(at, json!({ "id": id, "comments": { "totalCount": 0, "nodes": [] } }));
        return done("addPullRequestReview", json!({ "pullRequestReview": { "id": id } }));
    }
    let n = st.next_id();
    let d = st.issues.get(&at)?;
    let threads = &d.extra.as_ref()?.threads;
    let root = threads.iter().find(|t| input["pullRequestReviewThreadId"] == t.id.as_str()).map(|t| t.comment_ids[0]);
    // Lines that nobody has stand for ones outside the changes.
    if input["line"].as_u64().is_some_and(|line| line > 9000) {
        return done("addPullRequestReviewThread", json!({ "thread": null }));
    }
    let id = format!("PRRC_{n}");
    let comment = json!({
        "id": id, "databaseId": n, "body": input["body"], "bodyHTML": to_html(input["body"].as_str()?),
        "path": input["path"].as_str().unwrap_or_default(), "line": input["line"], "originalLine": input["line"],
        "startLine": input["startLine"], "subjectType": input["subjectType"], "side": input["side"],
        "originalCommit": { "oid": d.pr.as_ref()?["head"]["sha"] }, "replyTo": root.map(|r| json!({ "databaseId": r })),
    });
    let comments = &mut st.pending.get_mut(&at)?["comments"];
    comments["nodes"].as_array_mut()?.push(comment);
    comments["totalCount"] = json!(comments["nodes"].as_array()?.len());
    if query.contains("ThreadReply") {
        return done("addPullRequestReviewThreadReply", json!({ "comment": { "id": id } }));
    }
    done("addPullRequestReviewThread", json!({ "thread": { "comments": { "nodes": [{ "id": id }] } } }))
}
