//! What the menu of a comment asks: hiding, pinning, earlier versions, who reacted, and blocking its author.

use serde_json::{Value, json};

use super::{DemoState, REACTIONS};

fn posts(st: &mut DemoState) -> impl Iterator<Item = &mut Value> {
    st.issues.values_mut().flat_map(|d| d.review_comments.iter_mut().chain(&mut d.timeline).chain([&mut d.issue]))
}

fn find<'a>(st: &'a mut DemoState, id: &str) -> Option<&'a mut Value> {
    posts(st).find(|post| post["node_id"] == id)
}

pub(super) fn graphql(st: &mut DemoState, query: &str, vars: &Value) -> Option<(u16, Value)> {
    if query.contains("query HiddenComments") {
        let mut lists = serde_json::Map::new();
        for (i, part) in query.split("nodes(ids: ").skip(1).enumerate() {
            let ids: Vec<String> = serde_json::from_str(&format!("{}]", part.split(']').next()?)).ok()?;
            let nodes = ids.iter().map(|id| {
                let hidden = find(st, id).map(|post| post["minimized"].clone()).unwrap_or_default();
                json!({ "id": id, "isMinimized": !hidden.is_null(), "minimizedReason": hidden["reason"] })
            });
            lists.insert(format!("n{i}"), nodes.collect());
        }
        return Some((200, json!({ "data": lists })));
    }
    if query.contains("inimizeComment(") {
        let input = &vars["input"];
        let post = find(st, input["subjectId"].as_str()?)?;
        let reason = input["classifier"].as_str().map(|r| r.to_lowercase().replace('_', "-"));
        post["minimized"] = reason.map_or(Value::Null, |reason| json!({ "reason": reason }));
        return Some((200, json!({ "data": { "minimizeComment": { "clientMutationId": null } } })));
    }
    if query.contains("query CommentVersions") {
        let id = vars["id"].as_str()?;
        let post = find(st, id)?;
        let (now, first) = (post["body"].clone(), post["created_at"].clone());
        let last = if post["updated_at"].is_null() { first.clone() } else { post["updated_at"].clone() };
        let who = json!({ "login": post["user"]["login"] });
        let earlier = format!("{} Not sure yet, let me look again.", now.as_str().unwrap_or_default());
        let version = |n: u8, at: &Value, text: Value| json!({ "id": format!("{id}_{n}"), "editedAt": at, "editor": who, "diff": text, "deletedAt": null });
        let nodes = json!([version(2, &last, now), version(1, &first, json!(earlier))]);
        return Some((200, json!({ "data": { "node": { "userContentEdits": { "nodes": nodes } } } })));
    }
    if query.contains("query Reactors") {
        let id = vars["id"].as_str()?;
        let mine: Vec<bool> =
            REACTIONS.iter().map(|(name, _)| st.my_reactions.contains(&(id.into(), (*name).into()))).collect();
        let post = find(st, id)?;
        let groups = REACTIONS.iter().zip(mine).map(|((name, content), mine)| {
            let count = post["reactions"][*name].as_u64().unwrap_or(0) as usize;
            let others = ["ada-l", "sam-ops", "priya-n", "linus-k"].into_iter();
            let people = mine.then_some("mona-dev").into_iter().chain(others).take(count);
            let nodes: Vec<Value> = people.map(|login| json!({ "login": login })).collect();
            json!({ "content": content, "reactors": { "totalCount": count, "nodes": nodes } })
        });
        let groups: Vec<Value> = groups.collect();
        return Some((200, json!({ "data": { "node": { "reactionGroups": groups } } })));
    }
    None
}

/// An issue has one pinned comment at most.
pub(super) fn pin(st: &mut DemoState, repo: &str, id: u64, by: Option<&Value>) -> Option<(u16, Value)> {
    let issue = st.issues.iter_mut().filter(|((name, _), _)| name == repo).map(|(_, d)| d);
    let issue = issue.into_iter().find(|d| d.timeline.iter().any(|c| c["id"] == id && c["event"] == "commented"));
    let Some(issue) = issue.filter(|d| d.issue["pull_request"].is_null()) else {
        return Some((404, json!({ "message": "Not Found" })));
    };
    for comment in issue.timeline.iter_mut().filter(|c| c["event"] == "commented") {
        if comment["id"] == id || by.is_some() {
            comment["pin"] = Value::Null;
        }
        if let (true, Some(by)) = (comment["id"] == id, by) {
            comment["pin"] = json!({ "pinned_at": comment["updated_at"], "pinned_by": by });
        }
    }
    Some(if by.is_some() { (200, json!({})) } else { (204, Value::Null) })
}

pub(super) fn block(st: &mut DemoState, login: &str, on: bool) -> Option<(u16, Value)> {
    if on && login == "refuse-me" {
        return Some((422, json!({ "message": "User cannot be blocked" })));
    }
    if on && !st.blocked.insert(login.into()) {
        return Some((422, json!({ "message": "Blocked user has already been blocked" })));
    }
    if !on && !st.blocked.remove(login) {
        return Some((404, json!({ "message": "Not Found" })));
    }
    Some((204, Value::Null))
}
