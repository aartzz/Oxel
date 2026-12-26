//! Star lists (`UserList`) GraphQL queries and mutations for the demo GitHub.

use serde_json::{Value, json};

use super::{DemoState, data::ago};

pub(crate) struct DemoStarList {
    pub id: String,
    pub owner: String,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub is_private: bool,
    pub updated_at: String,
    pub repos: Vec<String>,
}

pub(crate) fn build() -> Vec<DemoStarList> {
    vec![
        DemoStarList {
            id: "UL_rust".into(),
            owner: "mona-dev".into(),
            name: "Rust tools".into(),
            slug: "rust-tools".into(),
            description: Some("Flight controllers and fast CLIs in Rust.".into()),
            is_private: false,
            updated_at: ago(2 * 86_400),
            repos: vec!["acme/rocket".into()],
        },
        DemoStarList {
            id: "UL_reading".into(),
            owner: "mona-dev".into(),
            name: "Weekend reading".into(),
            slug: "weekend-reading".into(),
            description: Some("Notes and prototypes to look through later.".into()),
            is_private: true,
            updated_at: ago(5 * 86_400),
            repos: vec![],
        },
        DemoStarList {
            id: "UL_ada_1".into(),
            owner: "ada".into(),
            name: "Flight control".into(),
            slug: "flight-control".into(),
            description: Some("Control loops and guidance references.".into()),
            is_private: false,
            updated_at: ago(7 * 86_400),
            repos: vec!["acme/rocket".into()],
        },
    ]
}

fn repo_node_id(full: &str) -> String {
    format!("R_{}", full.replace('/', "_"))
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-');
    if trimmed.is_empty() { "list".into() } else { trimmed.into() }
}

fn missing_user_scope() -> Option<(u16, Value)> {
    let scopes = std::env::var("DEMO_SCOPES").or_else(|_| std::env::var("OXEL_FAKE_SCOPES")).ok()?;
    if scopes.split([',', ' ']).any(|s| s == "user") {
        return None;
    }
    Some((
        200,
        json!({
            "errors": [{
                "type": "INSUFFICIENT_SCOPES",
                "message": "Your token has not been granted the required scopes to execute this query. Requires scope: ['user']."
            }]
        }),
    ))
}

fn list_summary(list: &DemoStarList) -> Value {
    json!({
        "id": list.id,
        "name": list.name,
        "slug": list.slug,
        "description": list.description,
        "isPrivate": list.is_private,
        "updatedAt": list.updated_at,
        "items": { "totalCount": list.repos.len() },
    })
}

fn card_for(st: &DemoState, full: &str) -> Value {
    let starred = st.starred.contains(full);
    if let Some(repo) = st.repos.get(full) {
        let rust = repo["language"] == "Rust";
        return json!({
            "nameWithOwner": repo["full_name"],
            "description": repo["description"],
            "isPrivate": repo["private"],
            "isArchived": repo["archived"],
            "isFork": repo["fork"],
            "isTemplate": false,
            "parent": null,
            "stargazerCount": repo["stargazers_count"].as_u64().unwrap_or(0) + u64::from(starred),
            "forkCount": repo["forks_count"],
            "primaryLanguage": { "name": repo["language"], "color": if rust { "#dea584" } else { "#3178c6" } },
            "pushedAt": repo["pushed_at"],
            "licenseInfo": { "name": "MIT License", "spdxId": "MIT" },
            "repositoryTopics": { "nodes": [] },
        });
    }
    json!({
        "nameWithOwner": full,
        "description": null,
        "isPrivate": false,
        "isArchived": false,
        "isFork": false,
        "isTemplate": false,
        "parent": null,
        "stargazerCount": u64::from(starred),
        "forkCount": 0,
        "primaryLanguage": null,
        "pushedAt": ago(3600),
        "licenseInfo": null,
        "repositoryTopics": { "nodes": [] },
    })
}

pub fn handle_graphql(st: &mut DemoState, body: &str, me: &Value) -> Option<(u16, Value)> {
    let req: Value = serde_json::from_str(body).ok()?;
    let query = req["query"].as_str()?;
    let vars = &req["variables"];
    let viewer_login = me["login"].as_str().unwrap_or("mona-dev");

    if query.contains("createUserList") {
        if let Some(err) = missing_user_scope() {
            return Some(err);
        }
        let input = &vars["input"];
        let name = input["name"].as_str().unwrap_or_default().trim();
        if name.is_empty() || name == "refuse me" {
            return Some((200, json!({"errors": [{"message": "List could not be created."}]})));
        }
        let id = format!("UL_{}", st.next_id());
        let list = DemoStarList {
            id,
            owner: viewer_login.into(),
            name: name.into(),
            slug: slugify(name),
            description: input
                .get("description")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            is_private: input.get("isPrivate").and_then(Value::as_bool).unwrap_or(false),
            updated_at: ago(0),
            repos: vec![],
        };
        let out = list_summary(&list);
        st.star_lists.push(list);
        return Some((200, json!({"data": {"createUserList": {"list": out}}})));
    }

    if query.contains("updateUserList(") {
        if let Some(err) = missing_user_scope() {
            return Some(err);
        }
        let input = &vars["input"];
        let list_id = input["listId"].as_str().unwrap_or_default();
        let name = input["name"].as_str().unwrap_or_default().trim();
        if name == "refuse me" {
            return Some((200, json!({"errors": [{"message": "List could not be updated."}]})));
        }
        let Some(list) = st.star_lists.iter_mut().find(|l| l.id == list_id && l.owner == viewer_login) else {
            return Some((200, json!({"errors": [{"type": "NOT_FOUND", "message": "List not found."}]})));
        };
        if !name.is_empty() {
            list.name = name.into();
            list.slug = slugify(name);
        }
        if let Some(desc) = input.get("description").and_then(Value::as_str) {
            let trimmed = desc.trim();
            list.description = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        if let Some(priv_flag) = input.get("isPrivate").and_then(Value::as_bool) {
            list.is_private = priv_flag;
        }
        list.updated_at = ago(0);
        let out = list_summary(list);
        return Some((200, json!({"data": {"updateUserList": {"list": out}}})));
    }

    if query.contains("deleteUserList") {
        if let Some(err) = missing_user_scope() {
            return Some(err);
        }
        let list_id = vars["input"]["listId"].as_str().unwrap_or_default();
        if list_id == "UL_refuse" {
            return Some((200, json!({"errors": [{"message": "List could not be deleted."}]})));
        }
        let before = st.star_lists.len();
        st.star_lists.retain(|l| !(l.id == list_id && l.owner == viewer_login));
        if st.star_lists.len() == before {
            return Some((200, json!({"errors": [{"type": "NOT_FOUND", "message": "List not found."}]})));
        }
        return Some((200, json!({"data": {"deleteUserList": {"user": {"login": viewer_login}}}})));
    }

    if query.contains("updateUserListsForItem") {
        if let Some(err) = missing_user_scope() {
            return Some(err);
        }
        let input = &vars["input"];
        let item_id = input["itemId"].as_str().unwrap_or_default();
        let list_ids: Vec<String> =
            input["listIds"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
        if item_id == "R_refuse" || list_ids.iter().any(|id| id == "UL_refuse") {
            return Some((200, json!({"errors": [{"message": "Could not update lists for repository."}]})));
        }
        let repo_full = st
            .repos
            .keys()
            .find(|full| repo_node_id(full) == item_id)
            .cloned()
            .unwrap_or_else(|| item_id.strip_prefix("R_").unwrap_or(item_id).replacen('_', "/", 1));
        let mut updated = Vec::new();
        for list in st.star_lists.iter_mut().filter(|l| l.owner == viewer_login) {
            let want = list_ids.contains(&list.id);
            if want {
                if !list.repos.iter().any(|r| r.eq_ignore_ascii_case(&repo_full)) {
                    list.repos.push(repo_full.clone());
                }
                updated.push(json!({"id": list.id, "name": list.name}));
            } else {
                list.repos.retain(|r| !r.eq_ignore_ascii_case(&repo_full));
            }
        }
        return Some((200, json!({"data": {"updateUserListsForItem": {"lists": updated}}})));
    }

    let name = query.trim_start().strip_prefix("query ")?.split(['(', ' ']).next()?;
    match name {
        "StarLists" => {
            let login = vars["login"].as_str().unwrap_or_default();
            let nodes: Vec<Value> = st
                .star_lists
                .iter()
                .filter(|l| l.owner.eq_ignore_ascii_case(login) && (!l.is_private || l.owner == viewer_login))
                .map(list_summary)
                .collect();
            Some((200, json!({"data": {"user": {"lists": {"totalCount": nodes.len(), "nodes": nodes}}}})))
        }
        "StarListItems" => {
            let id = vars["id"].as_str().unwrap_or_default();
            let Some(list) = st.star_lists.iter().find(|l| l.id == id) else {
                return Some((200, json!({"data": {"node": null}})));
            };
            let nodes: Vec<Value> = list.repos.iter().map(|r| card_for(st, r)).collect();
            Some((
                200,
                json!({
                    "data": {
                        "node": {
                            "items": {
                                "totalCount": nodes.len(),
                                "pageInfo": { "hasNextPage": false, "endCursor": null },
                                "nodes": nodes,
                            }
                        }
                    }
                }),
            ))
        }
        "StarListItemIds" => {
            let id = vars["id"].as_str().unwrap_or_default();
            let Some(list) = st.star_lists.iter().find(|l| l.id == id) else {
                return Some((200, json!({"data": {"node": null}})));
            };
            let start = vars["after"].as_str().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            let end = (start + 100).min(list.repos.len());
            let has_next = end < list.repos.len();
            let nodes: Vec<Value> = list.repos[start..end].iter().map(|r| json!({"id": repo_node_id(r)})).collect();
            Some((
                200,
                json!({
                    "data": {
                        "node": {
                            "items": {
                                "totalCount": list.repos.len(),
                                "pageInfo": {
                                    "hasNextPage": has_next,
                                    "endCursor": has_next.then(|| end.to_string()),
                                },
                                "nodes": nodes,
                            }
                        }
                    }
                }),
            ))
        }
        "RepoStarLists" => {
            let full =
                format!("{}/{}", vars["owner"].as_str().unwrap_or_default(), vars["name"].as_str().unwrap_or_default());
            let id = repo_node_id(&full);
            let starred = st.starred.contains(&full);
            let nodes: Vec<Value> = st
                .star_lists
                .iter()
                .filter(|l| l.owner == viewer_login)
                .map(|l| {
                    let end = l.repos.len().min(100);
                    let has_next = l.repos.len() > 100;
                    let items: Vec<Value> =
                        l.repos[..end].iter().map(|r| json!({"id": repo_node_id(r), "nameWithOwner": r})).collect();
                    json!({
                        "id": l.id,
                        "name": l.name,
                        "slug": l.slug,
                        "description": l.description,
                        "isPrivate": l.is_private,
                        "updatedAt": l.updated_at,
                        "items": {
                            "totalCount": l.repos.len(),
                            "pageInfo": {
                                "hasNextPage": has_next,
                                "endCursor": has_next.then(|| end.to_string()),
                            },
                            "nodes": items,
                        },
                    })
                })
                .collect();
            Some((
                200,
                json!({
                    "data": {
                        "repository": { "id": id, "viewerHasStarred": starred },
                        "viewer": {
                            "lists": {
                                "totalCount": nodes.len(),
                                "pageInfo": { "hasNextPage": false, "endCursor": null },
                                "nodes": nodes,
                            }
                        },
                    }
                }),
            ))
        }
        _ => None,
    }
}
