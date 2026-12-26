//! Star lists (GitHub `UserList`) models from GraphQL.

use serde::{Deserialize, Serialize};

use crate::profile::{PageInfo, RepoCard, Total, or_default};

/// Answer to `query StarLists($login: String!)`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StarListsAnswer {
    pub user: Option<StarListsUser>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StarListsUser {
    #[serde(deserialize_with = "or_default")]
    pub lists: StarListConnection,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StarListConnection {
    #[serde(deserialize_with = "or_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<StarList>>,
}

/// One star list of a user.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StarList {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub slug: String,
    pub description: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub is_private: bool,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "or_default")]
    pub items: Total,
}

/// Answer to `query StarListItems($id: ID!, $after: String)`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StarListItemsAnswer {
    pub node: Option<StarListItemsNode>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StarListItemsNode {
    #[serde(deserialize_with = "or_default")]
    pub items: StarListItems,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StarListItems {
    #[serde(deserialize_with = "or_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<RepoCard>>,
}

/// Answer to `query RepoStarLists($owner: String!, $name: String!)`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct RepoStarListsAnswer {
    pub repository: Option<RepoStarMeta>,
    pub viewer: Option<ViewerStarLists>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoStarMeta {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub viewer_has_starred: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ViewerStarLists {
    #[serde(deserialize_with = "or_default")]
    pub lists: RepoStarListConnection,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoStarListConnection {
    #[serde(deserialize_with = "or_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<RepoStarListNode>>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoStarListNode {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub slug: String,
    pub description: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub is_private: bool,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "or_default")]
    pub items: RepoStarListItems,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoStarListItems {
    #[serde(deserialize_with = "or_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<StarListRepoRef>>,
}

/// Answer to `query StarListItemIds($id: ID!, $after: String)`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StarListItemIdsAnswer {
    pub node: Option<StarListItemIdsNode>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StarListItemIdsNode {
    #[serde(deserialize_with = "or_default")]
    pub items: RepoStarListItems,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StarListRepoRef {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name_with_owner: String,
}

impl RepoStarListsAnswer {
    /// Whether `list` currently contains the queried repository.
    pub fn contains(&self, list: &RepoStarListNode) -> bool {
        let Some(repo) = &self.repository else {
            return false;
        };
        list.items.nodes.iter().flatten().any(|item| !repo.id.is_empty() && item.id == repo.id)
    }

    /// True when `list` has more items than were loaded and the repository was not in the first page,
    /// so membership cannot be assumed false without paging through the rest.
    pub fn is_truncated(&self, list: &RepoStarListNode) -> bool {
        if self.contains(list) {
            return false;
        }
        let loaded = list.items.nodes.iter().flatten().count() as u64;
        list.items.page_info.has_next_page || list.items.total_count > loaded
    }

    /// The ids of all lists currently containing this repository.
    pub fn current_list_ids(&self) -> Vec<String> {
        let Some(viewer) = &self.viewer else {
            return vec![];
        };
        viewer.lists.nodes.iter().flatten().filter(|list| self.contains(list)).map(|list| list.id.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lists_and_defaults_nulls() {
        let raw = r#"{
            "user": {
                "lists": {
                    "totalCount": 2,
                    "nodes": [
                        null,
                        {"id": "UL_1", "name": "Rust", "slug": "rust", "description": null, "isPrivate": null, "updatedAt": null, "items": {"totalCount": null}}
                    ]
                }
            }
        }"#;
        let parsed: StarListsAnswer = serde_json::from_str(raw).unwrap();
        let lists = parsed.user.unwrap().lists;
        assert_eq!(lists.total_count, 2);
        let first = lists.nodes[1].as_ref().unwrap();
        assert_eq!(
            (first.id.as_str(), first.name.as_str(), first.is_private, first.items.total_count),
            ("UL_1", "Rust", false, 0)
        );
    }
}
