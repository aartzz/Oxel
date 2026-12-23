//! The projects that an issue or pull request is in, for its sidebar.

use github::projects::ProjectsAnswer;
use serde_json::{Value, json};
use store::Store;

use super::graph;
use crate::{Want, patch::Pages};

const QUERY: &str = "\
query ThreadProjects($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    issueOrPullRequest(number: $number) {
      ... on Issue { projectItems(first: 20, includeArchived: false) { nodes { ...InProject } } }
      ... on PullRequest { projectItems(first: 20, includeArchived: false) { nodes { ...InProject } } }
    }
  }
}
fragment InProject on ProjectV2Item {
  id type isArchived
  project {
    id number title url closed viewerCanUpdate
    owner { __typename ... on User { login } ... on Organization { login } }
  }
  fieldValues(first: 30) {
    nodes {
      __typename
      ... on ProjectV2ItemFieldTextValue { field { ...FieldName } text }
      ... on ProjectV2ItemFieldNumberValue { field { ...FieldName } number }
      ... on ProjectV2ItemFieldDateValue { field { ...FieldName } date }
      ... on ProjectV2ItemFieldSingleSelectValue { field { ...FieldName } optionId name color }
      ... on ProjectV2ItemFieldMultiSelectValue { field { ...FieldName } options { id name color } }
      ... on ProjectV2ItemFieldIterationValue { field { ...FieldName } iterationId title startDate duration }
    }
  }
}
fragment FieldName on ProjectV2FieldCommon { id name }";

const PREFIX: &str = "graphql:ThreadProjects:";
const NODES: &str = "/repository/issueOrPullRequest/projectItems/nodes";

/// The projects an issue or pull request is in, with its values there. Fails as a whole without
/// the `project` scope, so ask only when it is there.
pub fn thread_projects(repo: &str, number: u64) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    graph(
        // No "#": in a saved key it stands before the number of a further page.
        format!("ThreadProjects:{}/{number}", repo.to_ascii_lowercase()),
        QUERY.into(),
        &json!({ "owner": owner, "name": name, "number": number }),
    )
}

/// Rebuilds the want of a saved answer.
fn from_key(key: &str) -> Option<Want> {
    let (thread, variables) = key.strip_prefix(PREFIX)?.split_once(":{")?;
    Some(Want::Graph {
        name: format!("ThreadProjects:{thread}"),
        query: QUERY.into(),
        variables: format!("{{{variables}"),
    })
}

fn nodes_mut(doc: &mut Value) -> Option<&mut Vec<Value>> {
    doc.pointer_mut(NODES)?.as_array_mut()
}

/// Changes an item in the answer of the thread it belongs to.
pub(super) fn patch_item(pages: &mut Pages, item: &str, edit: impl Fn(&mut Value)) -> store::Result<()> {
    pages.patch_only(PREFIX, item, |doc| {
        if let Some(node) = nodes_mut(doc).and_then(|n| n.iter_mut().find(|n| n["id"] == item)) {
            edit(node);
        }
    })
}

/// Hides it. It stays in the answer, so that [`holding`] still finds it if GitHub refuses.
pub(super) fn remove_item(pages: &mut Pages, item: &str) -> store::Result<()> {
    patch_item(pages, item, |node| node["removed"] = json!(true))
}

/// Shows a thread in a project that it was just added to.
pub(super) fn add_item(
    pages: &mut Pages,
    (owner, number): (&str, u64),
    (repo, thread): (&str, u64),
    values: &[Value],
) -> store::Result<()> {
    let want = thread_projects(repo, thread);
    if !pages.may_patch(&want) {
        return Ok(());
    }
    let title = title_of(pages.account, pages.store, owner, number).unwrap_or_else(|| format!("{owner}/{number}"));
    let item = json!({
        "id": format!("pending:{repo}#{thread}"),
        "project": { "id": format!("pending:{owner}/{number}"), "number": number, "title": title, "owner": { "login": owner } },
        "fieldValues": { "nodes": values },
    });
    pages.patch(&want, |doc| {
        let Some(nodes) = nodes_mut(doc) else { return };
        let same = |n: &Value| {
            n["project"]["number"] == number
                && n["project"]["owner"]["login"].as_str().is_some_and(|o| o.eq_ignore_ascii_case(owner))
        };
        if !nodes.iter().any(|n| same(n) && n["removed"] != true) {
            nodes.push(item);
        }
    })
}

/// A project's title, from its own page or from a list that had it.
fn title_of(account: u64, store: &Store, owner: &str, number: u64) -> Option<String> {
    if let Some(project) = super::saved_project(account, store, owner, number) {
        return Some(project.title);
    }
    ["graphql:RepoProjects:", "graphql:OwnerProjects:"].iter().find_map(|prefix| {
        store.pages_under(account, prefix).ok()?.iter().find_map(|saved| {
            let list: ProjectsAnswer = serde_json::from_str(&saved.page.body).ok()?;
            let mut cards = list.owner.as_ref()?.projects.nodes.iter().flatten();
            let card = cards.find(|c| c.number == number && c.owner.login.eq_ignore_ascii_case(owner))?;
            Some(card.title.clone())
        })
    })
}

/// The answers that hold an item, to ask for again.
pub(super) fn holding(account: u64, store: &Store, item: &str) -> Vec<Want> {
    let saved = store.pages_under(account, PREFIX).unwrap_or_default();
    saved.iter().filter(|page| page.page.body.contains(item)).filter_map(|page| from_key(&page.key)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_answer_can_be_asked_for_again() {
        let want = thread_projects("Acme/website", 7);
        assert!(want.key().starts_with("graphql:ThreadProjects:acme/website/7:"));
        assert!(!want.key().contains('#'), "it would be announced under another name");
        assert_eq!(from_key(&want.key()), Some(want));
    }
}
