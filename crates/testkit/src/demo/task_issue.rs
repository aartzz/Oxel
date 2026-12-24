//! Making a sub-issue with one request, and the look at a parent before it.

use serde_json::{Value, json};

use super::{DemoState, add_sub_issue, create_issue};

pub fn handle(st: &mut DemoState, query: &str, vars: &Value, user: &Value) -> Option<(u16, Value)> {
    let refused = |message: &str| Some((200, json!({ "data": null, "errors": [{ "message": message }] })));
    if query.contains("subIssues(last: 100)") && query.starts_with("query($owner") {
        let repo = format!("{}/{}", vars["owner"].as_str()?, vars["name"].as_str()?);
        let at = (repo, vars["number"].as_u64()?);
        let Some(parent) = st.issues.get(&at) else { return refused("Could not resolve to an Issue") };
        let kids = st.sub_issues.get(&at).cloned().unwrap_or_default();
        let nodes: Vec<Value> = kids
            .iter()
            .filter_map(|id| st.issues.iter().find(|(_, d)| d.issue["id"].as_u64() == Some(*id)))
            .map(|((repo, number), d)| {
                json!({ "title": d.issue["title"], "number": number, "repository": { "nameWithOwner": repo } })
            })
            .collect();
        let issue = json!({ "id": parent.issue["node_id"], "subIssues": { "nodes": nodes } });
        let id = &st.repos.get(&at.0)?["node_id"];
        return Some((200, json!({ "data": { "repository": { "id": id, "issue": issue } } })));
    }
    if query.contains("createIssue(") {
        let input = &vars["input"];
        let repo = st.repos.iter().find(|(_, r)| r["node_id"] == input["repositoryId"]).map(|(name, _)| name.clone());
        let parent = st.issues.iter().find(|(_, d)| d.issue["node_id"] == input["parentIssueId"]);
        let (Some(repo), Some(parent)) = (repo, parent.map(|(at, _)| at.clone())) else {
            return refused("Could not resolve to a node with the given id");
        };
        let (_, issue) = create_issue(st, &repo, user, &json!({ "title": input["title"] }).to_string())?;
        let Some(number) = issue["number"].as_u64() else { return refused("Title can't be blank") };
        add_sub_issue(st, &parent.0, parent.1, &json!({ "sub_issue_id": issue["id"] }).to_string())?;
        let issue = json!({ "number": number, "repository": { "nameWithOwner": repo } });
        return Some((200, json!({ "data": { "createIssue": { "issue": issue } } })));
    }
    None
}
