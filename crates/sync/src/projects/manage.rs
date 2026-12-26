//! Creating, copying, configuring, linking, deleting projects, and reading project workflows.

use github::{ApiError, Client};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{graph, of_owner, project};
use crate::{Want, action::Created, patch::Pages};

const WORKFLOWS: &str = "\
query ProjectWorkflows($owner: String!, $number: Int!, $after: String) {
  repositoryOwner(login: $owner) {
    ... on ProjectV2Owner {
      projectV2(number: $number) {
        workflows(first: 50, after: $after) {
          pageInfo { hasNextPage endCursor }
          nodes { name enabled }
        }
      }
    }
  }
}";

const OWNER_ID: &str = "\
query ProjectOwnerId($login: String!) {
  repositoryOwner(login: $login) {
    ... on User { id }
    ... on Organization { id }
  }
}";

pub fn more_repositories(owner: &str, number: u64, after: &str) -> Want {
    let query = "query ProjectRepositories($owner: String!, $number: Int!, $after: String!) {
        repositoryOwner(login: $owner) {
            ... on ProjectV2Owner {
                projectV2(number: $number) {
                    repositories(first: 50, after: $after) {
                        pageInfo { hasNextPage endCursor }
                        nodes { nameWithOwner }
                    }
                }
            }
        }
    }";
    graph("ProjectRepositories", query.into(), &json!({"owner":owner,"number":number,"after":after}))
}

pub fn workflows(owner: &str, number: u64, after: Option<&str>) -> Want {
    let name = format!("ProjectWorkflows:{}/{number}", owner.to_ascii_lowercase());
    graph(name, WORKFLOWS.into(), &json!({ "owner": owner, "number": number,"after":after }))
}

/// Creating a blank project or copying an existing one. Never repeated after an uncertain answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewProject {
    pub owner: String,
    pub title: String,
    /// When `Some`, copies this project's node id instead of starting blank.
    #[serde(default)]
    pub copy_from: Option<String>,
    #[serde(default)]
    pub include_drafts: bool,
}

impl NewProject {
    pub(crate) fn send(&self, client: &Client) -> Result<Option<Created>, ApiError> {
        let owner_reply: Value = client.graphql(OWNER_ID, json!({ "login": self.owner }))?;
        let owner_id = owner_reply
            .pointer("/repositoryOwner/id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or(ApiError::NotFound)?;

        let (reply, root) = match &self.copy_from {
            Some(source_id) => {
                let query = "mutation($input: CopyProjectV2Input!) { \
                             copyProjectV2(input: $input) { \
                               projectV2 { number } \
                             } }";
                let input = json!({
                    "projectId": source_id,
                    "ownerId": owner_id,
                    "title": self.title,
                    "includeDraftIssues": self.include_drafts,
                });
                (client.graphql::<Value>(query, json!({ "input": input }))?, "copyProjectV2")
            }
            None => {
                let query = "mutation($input: CreateProjectV2Input!) { \
                             createProjectV2(input: $input) { \
                               projectV2 { number } \
                             } }";
                let input = json!({ "ownerId": owner_id, "title": self.title });
                (client.graphql::<Value>(query, json!({ "input": input }))?, "createProjectV2")
            }
        };

        let number =
            reply[root]["projectV2"]["number"].as_u64().filter(|n| *n > 0).ok_or_else(|| ApiError::Status {
                status: 0,
                message: "GitHub returned no project number. Check the list before trying again.".into(),
            })?;
        Ok(Some(Created { number, repo: self.owner.clone(), is_pr: false }))
    }
    pub(crate) fn touches(&self) -> Vec<Want> {
        vec![of_owner(&self.owner, false, "", None)]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsChange {
    Update { title: Option<String>, short_description: Option<String>, readme: Option<String>, public: Option<bool> },
    Closed(bool),
    Template(bool),
    LinkRepo { repo: String },
    UnlinkRepo { repo: String },
    DeleteProject,
}

impl SettingsChange {
    pub(crate) fn repeatable(&self) -> bool {
        true
    }
    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::DeleteProject)
    }

    fn fields(&self) -> Value {
        let mut out = json!({});
        match self {
            Self::Update { title, short_description, readme, public } => {
                if let Some(t) = title {
                    out["title"] = json!(t);
                }
                if let Some(d) = short_description {
                    out["shortDescription"] = json!(d);
                }
                if let Some(r) = readme {
                    out["readme"] = json!(r);
                }
                if let Some(p) = public {
                    out["public"] = json!(p);
                }
            }
            Self::Closed(c) => out["closed"] = json!(c),
            Self::Template(on) => out["template"] = json!(on),
            _ => {}
        }
        out
    }

    pub(crate) fn apply(&self, pages: &mut Pages, owner: &str, number: u64, id: &str) -> store::Result<()> {
        let fields = self.fields();
        pages.patch(&project(owner, number), |doc| {
            let Some(p) = doc.pointer_mut("/repositoryOwner/projectV2").filter(|p| p.is_object()) else { return };
            match self {
                Self::DeleteProject => *p = Value::Null,
                Self::LinkRepo { repo } => {
                    if let Some(nodes) = p.pointer_mut("/repositories/nodes").and_then(Value::as_array_mut)
                        && !nodes
                            .iter()
                            .any(|n| n["nameWithOwner"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(repo)))
                    {
                        nodes.push(json!({"nameWithOwner":repo}));
                    }
                }
                Self::UnlinkRepo { repo } => {
                    if let Some(nodes) = p.pointer_mut("/repositories/nodes").and_then(Value::as_array_mut) {
                        nodes.retain(|n| !n["nameWithOwner"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(repo)));
                    }
                }
                _ => {
                    if let (Some(target), Some(src)) = (p.as_object_mut(), fields.as_object()) {
                        target.extend(src.clone());
                    }
                }
            }
        })?;
        if let Self::UnlinkRepo { repo } = self {
            for closed in [false, true] {
                pages.patch(&super::of_repo(repo, closed, "", None), |doc| {
                    let Some(nodes) = doc.pointer_mut("/repository/projectsV2/nodes").and_then(Value::as_array_mut)
                    else {
                        return;
                    };
                    let before = nodes.len();
                    nodes.retain(|n| n["id"] != id);
                    if nodes.len() < before {
                        bump(doc, "repository", closed, -1);
                    }
                })?;
            }
            return Ok(());
        }
        if let Self::LinkRepo { repo } = self {
            // Only the unfiltered first page has a known insertion point.
            let open = super::of_repo(repo, false, "", None);
            let closed = super::of_repo(repo, true, "", None);
            if (pages.may_patch(&open) || pages.may_patch(&closed))
                && let Some(p) = super::saved_project(pages.account, pages.store, owner, number)
            {
                let kind = if p.url.contains("/orgs/") { "Organization" } else { "User" };
                let card = json!({"id":id,"number":number,"owner":{"login":owner,"__typename":kind},
                    "title":p.title,"shortDescription":p.short_description,"public":p.public,
                    "closed":p.closed,"updatedAt":p.updated_at});
                pages.patch(if p.closed { &closed } else { &open }, |doc| {
                    if let Some(nodes) = doc.pointer_mut("/repository/projectsV2/nodes").and_then(Value::as_array_mut)
                        && !nodes.iter().any(|n| n["id"] == id)
                    {
                        nodes.insert(0, card);
                        bump(doc, "repository", p.closed, 1);
                    }
                })?;
            }
            return Ok(());
        }
        if matches!(self, Self::Template(_)) {
            return Ok(());
        }
        for (prefix, path) in LISTS {
            pages.patch_only(prefix, id, |doc| {
                let Some(nodes) = doc.pointer_mut(path).and_then(Value::as_array_mut) else { return };
                let mut previous = None;
                nodes.retain_mut(|node| {
                    let thread = node.get("project").is_some();
                    let p = if thread { &mut node["project"] } else { &mut *node };
                    if p["id"] != id {
                        return true;
                    }
                    if !thread {
                        previous = p["closed"].as_bool();
                    }
                    if matches!(self, Self::DeleteProject) {
                        if thread {
                            node["removed"] = json!(true);
                            return true;
                        }
                        return false;
                    }
                    for key in ["title", "shortDescription", "public", "closed"] {
                        if !fields[key].is_null() {
                            p[key] = fields[key].clone();
                        }
                    }
                    true
                });
                if let Some(old) = previous {
                    let root = if doc.get("repository").is_some() { "repository" } else { "repositoryOwner" };
                    match self {
                        Self::DeleteProject => {
                            // Keep the id until refetch so a refusal can find this list.
                            doc["removedProjects"][id] = json!(true);
                            bump(doc, root, old, -1);
                        }
                        Self::Closed(new) if *new != old => {
                            bump(doc, root, old, -1);
                            bump(doc, root, *new, 1);
                        }
                        _ => {}
                    }
                }
            })?;
        }
        Ok(())
    }

    pub(crate) fn send(&self, project_id: &str, client: &Client) -> Result<(), ApiError> {
        let mut input = json!({"projectId":project_id});
        let name = match self {
            Self::Update { .. } | Self::Closed(_) => {
                input = self.fields();
                input["projectId"] = json!(project_id);
                "updateProjectV2"
            }
            Self::Template(true) => "markProjectV2AsTemplate",
            Self::Template(false) => "unmarkProjectV2AsTemplate",
            Self::DeleteProject => "deleteProjectV2",
            Self::LinkRepo { repo } | Self::UnlinkRepo { repo } => {
                let info: Value = client.get(&format!("/repos/{repo}"))?;
                input["repositoryId"] =
                    json!(info["node_id"].as_str().filter(|s| !s.is_empty()).ok_or(ApiError::NotFound)?);
                if matches!(self, Self::LinkRepo { .. }) {
                    "linkProjectV2ToRepository"
                } else {
                    "unlinkProjectV2FromRepository"
                }
            }
        };
        let ty = format!("{}{}Input", name[..1].to_uppercase(), &name[1..]);
        let query = format!("mutation($input: {ty}!) {{ {name}(input: $input) {{ clientMutationId }} }}");
        client.graphql::<Value>(&query, json!({"input":input})).map(drop)
    }

    pub(crate) fn touches(&self, account: u64, store: &store::Store, owner: &str, number: u64, id: &str) -> Vec<Want> {
        let mut out = vec![project(owner, number)];
        if matches!(self, Self::Template(_)) {
            return out;
        }
        if let Self::LinkRepo { repo } | Self::UnlinkRepo { repo } = self {
            out.push(super::of_repo(repo, false, "", None));
            out.push(super::of_repo(repo, true, "", None));
            return out;
        }
        let linked =
            if matches!(self, Self::Closed(_)) { super::saved_project(account, store, owner, number) } else { None };
        for (prefix, _) in &LISTS[..2] {
            for saved in store.pages_under(account, prefix).unwrap_or_default() {
                let Some(vars) = saved.key.strip_prefix(*prefix) else { continue };
                let Ok(v) = serde_json::from_str::<Value>(vars) else { continue };
                let query = v["query"].as_str().unwrap_or_default();
                let (state, words) = query.split_once(' ').unwrap_or((query, ""));
                let after = v["after"].as_str();
                let closed = state == "is:closed";
                if let Some(login) = v["login"].as_str() {
                    if login.eq_ignore_ascii_case(owner) {
                        out.push(of_owner(login, closed, words, after));
                    }
                } else if let (Some(o), Some(r)) = (v["owner"].as_str(), v["name"].as_str())
                    && (saved.page.body.contains(id)
                        || linked.as_ref().is_some_and(|p| {
                            p.repositories
                                .iter()
                                .any(|repo| repo.name_with_owner.eq_ignore_ascii_case(&format!("{o}/{r}")))
                        }))
                {
                    out.push(super::of_repo(&format!("{o}/{r}"), closed, words, after));
                }
            }
        }
        out.extend(super::thread::holding(account, store, id));
        out
    }
}
const LISTS: [(&str, &str); 3] = [
    ("graphql:OwnerProjects:", "/repositoryOwner/projectsV2/nodes"),
    ("graphql:RepoProjects:", "/repository/projectsV2/nodes"),
    ("graphql:ThreadProjects:", "/repository/issueOrPullRequest/projectItems/nodes"),
];

fn bump(doc: &mut Value, root: &str, closed: bool, delta: i64) {
    let name = if closed { "closedProjects" } else { "openProjects" };
    if let Some(count) = doc.pointer_mut(&format!("/{root}/{name}/totalCount"))
        && let Some(n) = count.as_u64()
    {
        *count = json!(n.saturating_add_signed(delta));
    }
}
