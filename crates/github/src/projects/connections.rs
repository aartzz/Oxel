//! A missing list is different from a list with no entries.
use super::{Deserialize, PageInfo, RepoName, or_default};

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Repositories {
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    pub nodes: Option<Vec<Option<RepoName>>>,
}

impl Repositories {
    pub fn iter(&self) -> impl Iterator<Item = &RepoName> {
        self.nodes.iter().flatten().flatten()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct WorkflowsAnswer {
    #[serde(rename = "repositoryOwner")]
    owner: Option<WorkflowsHolder>,
}

impl WorkflowsAnswer {
    pub fn next(&self) -> Option<&str> {
        let info = &self.owner.as_ref()?.project_v2.as_ref()?.workflows.as_ref()?.page_info;
        info.end_cursor.as_deref().filter(|_| info.has_next_page)
    }

    pub fn workflows(&self) -> Option<&[Option<Workflow>]> {
        self.owner.as_ref()?.project_v2.as_ref()?.workflows.as_ref()?.nodes.as_deref()
    }
}
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct WorkflowsHolder {
    project_v2: Option<WorkflowsNode>,
}
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WorkflowsNode {
    workflows: Option<WorkflowList>,
}
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WorkflowList {
    #[serde(rename = "pageInfo", deserialize_with = "or_default")]
    page_info: PageInfo,
    nodes: Option<Vec<Option<Workflow>>>,
}
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Workflow {
    pub name: Option<String>,
    pub enabled: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    #[test]
    fn missing_workflows_are_not_empty_or_off() {
        for data in [
            json!({}),
            json!({"repositoryOwner":null}),
            json!({"repositoryOwner":{"projectV2":{"workflows":{"nodes":null}}}}),
        ] {
            assert!(from_value::<WorkflowsAnswer>(data).unwrap().workflows().is_none());
        }
        let workflows =
            json!({"nodes":[null,{"enabled":null,"name":null}],"pageInfo":{"hasNextPage":true,"endCursor":"next"}});
        let data = json!({"repositoryOwner":{"projectV2":{"workflows":workflows}}});
        let a = from_value::<WorkflowsAnswer>(data).unwrap();
        assert_eq!(a.next(), Some("next"));
        assert!(a.workflows().unwrap()[1].as_ref().unwrap().enabled.is_none());
    }
}
