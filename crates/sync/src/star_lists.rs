//! GraphQL wants and outbox actions for GitHub star lists (`UserList`).

use github::{
    ApiError, Client, Method,
    star_lists::{RepoStarListsAnswer, StarListItemIdsAnswer},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::Store;

use crate::{Want, cards, patch::Pages, profile};

/// GitHub's character limit for a star list's name.
pub const MAX_LIST_NAME_LEN: usize = 32;

/// GitHub's character limit for a star list's description.
pub const MAX_LIST_DESC_LEN: usize = 160;

const CARD: &str = "\
fragment Card on Repository {
  nameWithOwner description isPrivate isArchived isFork isTemplate parent { nameWithOwner }
  stargazerCount forkCount primaryLanguage { name color } pushedAt licenseInfo { name spdxId }
  repositoryTopics(first: 10) { nodes { topic { name } } }
}";

const LISTS_QUERY: &str = "\
query StarLists($login: String!) {
  user(login: $login) {
    lists(first: 100) {
      totalCount
      nodes { id name slug description isPrivate updatedAt items(first: 1) { totalCount } }
    }
  }
}";

const LIST_ITEMS_QUERY: &str = "\
query StarListItems($id: ID!, $after: String) {
  node(id: $id) {
    ... on UserList {
      items(first: 30, after: $after) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes { ... on Repository { ...Card } }
      }
    }
  }
}";

const REPO_LISTS_QUERY: &str = "\
query RepoStarLists($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    id
    viewerHasStarred
  }
  viewer {
    lists(first: 100) {
      totalCount
      pageInfo { hasNextPage endCursor }
      nodes {
        id name slug description isPrivate updatedAt
        items(first: 100) {
          totalCount
          pageInfo { hasNextPage endCursor }
          nodes { ... on Repository { id nameWithOwner } }
        }
      }
    }
  }
}";

const LIST_ITEM_IDS_QUERY: &str = "\
query StarListItemIds($id: ID!, $after: String) {
  node(id: $id) {
    ... on UserList {
      items(first: 100, after: $after) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes { ... on Repository { id } }
      }
    }
  }
}";

const CREATE_LIST: &str = "\
mutation CreateUserList($input: CreateUserListInput!) {
  createUserList(input: $input) {
    list { id name slug description isPrivate updatedAt items(first: 1) { totalCount } }
  }
}";

const UPDATE_LIST: &str = "\
mutation UpdateUserList($input: UpdateUserListInput!) {
  updateUserList(input: $input) {
    list { id name slug description isPrivate updatedAt items(first: 1) { totalCount } }
  }
}";

const DELETE_LIST: &str = "\
mutation DeleteUserList($input: DeleteUserListInput!) {
  deleteUserList(input: $input) {
    user { login }
  }
}";

const UPDATE_LISTS_FOR_ITEM: &str = "\
mutation UpdateUserListsForItem($input: UpdateUserListsForItemInput!) {
  updateUserListsForItem(input: $input) {
    lists { id name }
  }
}";

fn graph(name: &str, query: String, variables: &Value) -> Want {
    Want::Graph { name: name.into(), query, variables: variables.to_string() }
}

/// All star lists of `login` (public lists work without the `user` scope).
pub fn lists(login: &str) -> Want {
    graph("StarLists", LISTS_QUERY.into(), &json!({ "login": login }))
}

/// One page of repositories inside star list `id`.
pub fn list_items(id: &str, after: Option<&str>) -> Want {
    graph("StarListItems", format!("{LIST_ITEMS_QUERY}\n{CARD}"), &json!({ "id": id, "after": after }))
}

/// The viewer's star lists together with whether `repo` is in each one.
pub fn for_repo(repo: &str) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    graph("RepoStarLists", REPO_LISTS_QUERY.into(), &json!({ "owner": owner, "name": name }))
}

/// A change to the signed-in user's star lists or a repository's membership in them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum StarListChange {
    Create {
        name: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_private: bool,
    },
    Update {
        list_id: String,
        name: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_private: bool,
    },
    Delete {
        list_id: String,
    },
    /// Adds and/or removes `repo` (`item_id`) from star lists.
    ///
    /// Stored as deltas so two quick ticks merge cleanly, and `send` reads the newest membership
    /// set from GitHub before calling `updateUserListsForItem`.
    SetRepo {
        repo: String,
        item_id: String,
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
        /// Also star `repo` if it is not yet starred when adding it to a list.
        #[serde(default)]
        star: bool,
    },
}

fn account_login(account: u64, store: &Store) -> Option<String> {
    store.accounts().ok()?.into_iter().find(|a| a.id == account).map(|a| a.login)
}

impl StarListChange {
    pub(crate) fn apply(&self, pages: &mut Pages) -> store::Result<()> {
        let login = account_login(pages.account, pages.store);
        match self {
            Self::Create { .. } => Ok(()),
            Self::Update { list_id, name, description, is_private } => {
                if let Some(login) = login {
                    pages.patch(&lists(&login), |doc| {
                        if let Some(nodes) = doc.pointer_mut("/user/lists/nodes").and_then(Value::as_array_mut) {
                            for node in nodes.iter_mut() {
                                if node.get("id").and_then(Value::as_str) == Some(list_id.as_str()) {
                                    node["name"] = json!(name);
                                    node["description"] = match description.as_deref().filter(|d| !d.is_empty()) {
                                        Some(d) => json!(d),
                                        None => Value::Null,
                                    };
                                    node["isPrivate"] = json!(is_private);
                                }
                            }
                        }
                    })?;
                }
                Ok(())
            }
            Self::Delete { list_id } => {
                if let Some(login) = login {
                    pages.patch(&lists(&login), |doc| {
                        let Some(nodes) = doc.pointer_mut("/user/lists/nodes").and_then(Value::as_array_mut) else {
                            return;
                        };
                        let before = nodes.len();
                        nodes.retain(|n| n.get("id").and_then(Value::as_str) != Some(list_id.as_str()));
                        if nodes.len() < before
                            && let Some(total) = doc.pointer_mut("/user/lists/totalCount")
                        {
                            *total = json!(total.as_u64().unwrap_or(0).saturating_sub(1));
                        }
                    })?;
                }
                Ok(())
            }
            Self::SetRepo { repo, item_id, add, remove, star } => {
                pages.patch(&for_repo(repo), |doc| {
                    if *star && let Some(r) = doc.get_mut("repository").filter(|v| v.is_object()) {
                        r["viewerHasStarred"] = json!(true);
                    }
                    let Some(nodes) = doc.pointer_mut("/viewer/lists/nodes").and_then(Value::as_array_mut) else {
                        return;
                    };
                    for list in nodes.iter_mut() {
                        let Some(id) = list.get("id").and_then(Value::as_str).map(str::to_string) else {
                            continue;
                        };
                        let want_in = if add.contains(&id) {
                            Some(true)
                        } else if remove.contains(&id) {
                            Some(false)
                        } else {
                            None
                        };
                        let Some(want_in) = want_in else { continue };
                        if !list["items"].is_object() {
                            list["items"] = json!({ "totalCount": 0, "nodes": [] });
                        }
                        let Some(items) = list.pointer_mut("/items/nodes").and_then(Value::as_array_mut) else {
                            continue;
                        };
                        let has = items.iter().any(|n| n.get("id").and_then(Value::as_str) == Some(item_id.as_str()));
                        if want_in && !has {
                            items.push(json!({ "id": item_id, "nameWithOwner": repo }));
                            let c = list["items"]["totalCount"].as_u64().unwrap_or(0);
                            list["items"]["totalCount"] = json!(c + 1);
                        } else if !want_in && has {
                            items.retain(|n| n.get("id").and_then(Value::as_str) != Some(item_id.as_str()));
                            let c = list["items"]["totalCount"].as_u64().unwrap_or(0);
                            list["items"]["totalCount"] = json!(c.saturating_sub(1));
                        }
                    }
                })?;
                if *star {
                    let show_star = |doc: &mut Value| {
                        let head = &mut doc["repository"];
                        if head.is_object() && head["viewerHasStarred"].as_bool() != Some(true) {
                            let count = head["stargazerCount"].as_u64().unwrap_or(0);
                            head["stargazerCount"] = json!(count + 1);
                            head["viewerHasStarred"] = json!(true);
                        }
                    };
                    pages.patch(&profile::repo_head(repo), show_star)?;
                    pages.patch(&cards::card(&cards::Subject::Repo { repo: repo.clone() }), show_star)?;
                }
                Ok(())
            }
        }
    }

    pub(crate) fn send(&self, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::Create { name, description, is_private } => {
                let mut input = serde_json::Map::new();
                input.insert("name".into(), json!(name));
                if let Some(desc) = description.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    input.insert("description".into(), json!(desc));
                }
                input.insert("isPrivate".into(), json!(is_private));
                client.graphql::<Value>(CREATE_LIST, json!({ "input": Value::Object(input) })).map(drop)
            }
            Self::Update { list_id, name, description, is_private } => {
                let mut input = serde_json::Map::new();
                input.insert("listId".into(), json!(list_id));
                input.insert("name".into(), json!(name));
                input.insert("description".into(), json!(description.as_deref().unwrap_or_default().trim()));
                input.insert("isPrivate".into(), json!(is_private));
                client.graphql::<Value>(UPDATE_LIST, json!({ "input": Value::Object(input) })).map(drop)
            }
            Self::Delete { list_id } => {
                client.graphql::<Value>(DELETE_LIST, json!({ "input": { "listId": list_id } })).map(drop)
            }
            Self::SetRepo { repo, item_id, add, remove, star } => {
                let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
                // Read the newest membership set from GitHub so concurrent or earlier changes are never lost.
                let latest: RepoStarListsAnswer =
                    client.graphql(REPO_LISTS_QUERY, json!({ "owner": owner, "name": name }))?;
                let Some(repo_meta) = &latest.repository else {
                    return Err(ApiError::NotFound);
                };
                if repo_meta.id.is_empty() {
                    return Err(ApiError::NotFound);
                }
                let Some(viewer) = &latest.viewer else {
                    return Err(ApiError::Status { status: 500, message: "Could not read your star lists.".into() });
                };
                let loaded_lists = viewer.lists.nodes.iter().flatten().count() as u64;
                if viewer.lists.page_info.has_next_page || viewer.lists.total_count > loaded_lists {
                    return Err(ApiError::Status {
                        status: 422,
                        message: "You have more than 100 star lists; update lists on github.com.".into(),
                    });
                }

                let mut list_ids = latest.current_list_ids();
                // For any untouched list with >100 items where the repo wasn't in the first 100,
                // page through its item ids so we never silently drop the repo from that list.
                for list in viewer.lists.nodes.iter().flatten() {
                    if list.id.is_empty()
                        || list_ids.contains(&list.id)
                        || add.contains(&list.id)
                        || remove.contains(&list.id)
                        || !latest.is_truncated(list)
                    {
                        continue;
                    }
                    let mut cursor = list.items.page_info.end_cursor.clone();
                    loop {
                        let Some(after) = cursor else {
                            return Err(ApiError::Status {
                                status: 500,
                                message: "Could not verify membership in all star lists.".into(),
                            });
                        };
                        let page: StarListItemIdsAnswer =
                            client.graphql(LIST_ITEM_IDS_QUERY, json!({ "id": list.id, "after": after }))?;
                        let Some(node) = page.node else {
                            return Err(ApiError::NotFound);
                        };
                        if node.items.nodes.iter().flatten().any(|n| n.id == repo_meta.id) {
                            list_ids.push(list.id.clone());
                            break;
                        }
                        if !node.items.page_info.has_next_page {
                            break;
                        }
                        cursor = node.items.page_info.end_cursor;
                    }
                }

                list_ids.retain(|id| !remove.contains(id));
                for id in add {
                    if !list_ids.contains(id) {
                        list_ids.push(id.clone());
                    }
                }
                let we_starred = *star && !repo_meta.viewer_has_starred && !list_ids.is_empty();
                if we_starred {
                    client.write(Method::PUT, &format!("/user/starred/{repo}"), None)?;
                }
                let res = client
                    .graphql::<Value>(
                        UPDATE_LISTS_FOR_ITEM,
                        json!({ "input": { "itemId": item_id, "listIds": list_ids } }),
                    )
                    .map(drop);
                if let Err(refused) = res {
                    if we_starred {
                        // Best-effort rollback: do not leave the repo starred if adding to the list was refused.
                        let _ = client.write(Method::DELETE, &format!("/user/starred/{repo}"), None);
                    }
                    return Err(refused);
                }
                Ok(())
            }
        }
    }

    pub(crate) fn touches_in(&self, account: u64, store: &Store) -> Vec<Want> {
        let login = account_login(account, store);
        let mut wants = Vec::new();
        if let Some(login) = &login {
            wants.push(lists(login));
        }
        match self {
            Self::Create { .. } | Self::Update { .. } | Self::Delete { .. } => {
                // Any cached RepoStarLists pages may now have stale list names or membership.
                if let Ok(saved) = store.pages_under(account, "graphql:RepoStarLists:") {
                    for entry in saved {
                        if let Some(vars) = entry.key.strip_prefix("graphql:RepoStarLists:")
                            && let Ok(v) = serde_json::from_str::<Value>(vars)
                            && let (Some(o), Some(n)) = (v["owner"].as_str(), v["name"].as_str())
                        {
                            wants.push(for_repo(&format!("{o}/{n}")));
                        }
                    }
                }
            }
            Self::SetRepo { repo, add, remove, star, .. } => {
                wants.push(for_repo(repo));
                if *star {
                    wants.push(profile::repo_head(repo));
                    wants.push(cards::card(&cards::Subject::Repo { repo: repo.clone() }));
                }
                for id in add.iter().chain(remove.iter()) {
                    wants.push(list_items(id, None));
                }
            }
        }
        wants
    }

    /// Creating a list twice would make two lists; updating, deleting, and setting membership are repeatable.
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::Create { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::Delete { .. })
    }

    /// Merges two waiting `SetRepo` changes for the same repository so two quick ticks combine cleanly.
    pub(crate) fn merge_into(&self, older: &Self) -> Option<Self> {
        match (self, older) {
            (
                Self::SetRepo { repo, item_id, add: new_add, remove: new_rem, star: new_star },
                Self::SetRepo { repo: old_repo, add: old_add, remove: old_rem, star: old_star, .. },
            ) if repo.eq_ignore_ascii_case(old_repo) => {
                let mut add = old_add.clone();
                let mut remove = old_rem.clone();
                for id in new_rem {
                    if let Some(pos) = add.iter().position(|x| x == id) {
                        add.remove(pos);
                    } else if !remove.contains(id) {
                        remove.push(id.clone());
                    }
                }
                for id in new_add {
                    if let Some(pos) = remove.iter().position(|x| x == id) {
                        remove.remove(pos);
                    } else if !add.contains(id) {
                        add.push(id.clone());
                    }
                }
                Some(Self::SetRepo {
                    repo: repo.clone(),
                    item_id: item_id.clone(),
                    add,
                    remove,
                    star: *old_star || *new_star,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging_two_ticks_combines_both_lists() {
        let first = StarListChange::SetRepo {
            repo: "acme/rocket".into(),
            item_id: "R_1".into(),
            add: vec!["UL_1".into()],
            remove: vec![],
            star: true,
        };
        let second = StarListChange::SetRepo {
            repo: "acme/rocket".into(),
            item_id: "R_1".into(),
            add: vec!["UL_2".into()],
            remove: vec![],
            star: false,
        };
        let merged = second.merge_into(&first).unwrap();
        let StarListChange::SetRepo { add, remove, star, .. } = merged else { panic!() };
        assert_eq!(add, vec!["UL_1", "UL_2"]);
        assert!(remove.is_empty());
        assert!(star);
    }

    #[test]
    fn create_is_not_repeatable_and_delete_is_fine_if_gone() {
        let create = StarListChange::Create { name: "Rust".into(), description: None, is_private: false };
        let delete = StarListChange::Delete { list_id: "UL_1".into() };
        assert!(!create.repeatable());
        assert!(delete.repeatable());
        assert!(delete.fine_if_gone());
    }
}
