//! API wants and pure grouping for the Home activity feed.

pub mod group;

pub use group::{FeedFilter, Group, card_repos, group_events};

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::{Want, wants::encode};

/// Ask GitHub for the feed at most once every 5 minutes.
pub const MAX_AGE: u64 = 300;
/// Cap one batched GraphQL repo-card query so it stays small and fast.
const MAX_CARD_REPOS: usize = 100;

/// First page (100 events) of the user's received events feed.
pub fn received_events(login: &str) -> Want {
    Want::One(format!("/users/{}/received_events?per_page=100", encode(login)))
}

/// Fetches repository card fields for all visible feed repos in ONE GraphQL request.
/// With aliases `r0`, `r1`, … a repository that is gone doesn't cost the others: see `is_in_a_list` in `http.rs`.
pub fn repo_cards(repos: &[String]) -> Option<Want> {
    let mut unique: BTreeSet<(String, String)> = BTreeSet::new();
    for full in repos {
        if let Some((owner, name)) = full.split_once('/')
            && !owner.is_empty()
            && !name.is_empty()
            && !name.contains('/')
        {
            unique.insert((owner.to_ascii_lowercase(), name.to_ascii_lowercase()));
        }
    }
    if unique.is_empty() {
        return None;
    }

    let mut decls = Vec::new();
    let mut fields = Vec::new();
    let mut vars = Map::new();
    for (i, (owner, name)) in unique.into_iter().take(MAX_CARD_REPOS).enumerate() {
        decls.push(format!("$o{i}: String!, $n{i}: String!"));
        fields.push(format!(
            "r{i}: repository(owner: $o{i}, name: $n{i}) {{ \
             nameWithOwner description primaryLanguage {{ name color }} \
             stargazerCount viewerHasStarred isPrivate isArchived isFork }}"
        ));
        vars.insert(format!("o{i}"), json!(owner));
        vars.insert(format!("n{i}"), json!(name));
    }
    let query = format!("query FeedRepos({}) {{ {} }}", decls.join(", "), fields.join(" "));
    Some(Want::Graph { name: "FeedRepos".into(), query, variables: Value::Object(vars).to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_cards_batches_and_deduplicates_deterministically() {
        let a = repo_cards(&["moonbase/api".into(), "Acme/Rocket".into(), "acme/rocket".into()]).unwrap();
        let b = repo_cards(&["acme/rocket".into(), "moonbase/api".into()]).unwrap();
        assert_eq!(a.key(), b.key());
        let Want::Graph { name, query, variables } = a else { panic!() };
        assert_eq!(name, "FeedRepos");
        assert!(query.contains("r0: repository(owner: $o0, name: $n0)"));
        assert!(query.contains("r1: repository(owner: $o1, name: $n1)"));
        let vars: Value = serde_json::from_str(&variables).unwrap();
        assert_eq!(vars["o0"], "acme");
        assert_eq!(vars["n0"], "rocket");
        assert_eq!(vars["o1"], "moonbase");
        assert_eq!(vars["n1"], "api");
        assert!(repo_cards(&[]).is_none());
    }
}
