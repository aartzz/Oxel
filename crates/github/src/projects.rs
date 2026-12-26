//! GitHub Projects (v2) answers from GraphQL.

use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    graph::{Actor, Nodes, RepoName},
    profile::{PageInfo, Total},
};

mod connections;
pub use connections::{Repositories, Workflow, WorkflowsAnswer};

/// GitHub answers null where a list or text is empty.
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(from: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(from)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectOwner {
    /// `User` or `Organization`.
    #[serde(rename = "__typename", deserialize_with = "or_default")]
    pub kind: String,
    #[serde(deserialize_with = "or_default")]
    pub login: String,
}

impl ProjectOwner {
    pub fn is_org(&self) -> bool {
        self.kind == "Organization"
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StatusUpdate {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    /// `ON_TRACK`, `AT_RISK`, `OFF_TRACK`, `INACTIVE` or `COMPLETE`.
    pub status: Option<String>,
    pub body: Option<String>,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
    pub start_date: Option<String>,
    pub target_date: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub created_at: String,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
    pub creator: Option<Actor>,
}

/// One page of a project's status updates, newest first.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StatusUpdatesAnswer {
    #[serde(rename = "repositoryOwner")]
    pub owner: Option<StatusUpdatesHolder>,
}

impl StatusUpdatesAnswer {
    pub fn updates(&self) -> Option<&StatusUpdatesPage> {
        Some(&self.owner.as_ref()?.project_v2.as_ref()?.status_updates)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StatusUpdatesHolder {
    pub project_v2: Option<StatusUpdatesNode>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StatusUpdatesNode {
    #[serde(deserialize_with = "or_default")]
    pub status_updates: StatusUpdatesPage,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StatusUpdatesPage {
    #[serde(deserialize_with = "or_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<StatusUpdate>>,
}

/// What a list of projects shows for one project.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectCard {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub number: u64,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    pub short_description: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub closed: bool,
    #[serde(deserialize_with = "or_default")]
    pub public: bool,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "or_default")]
    pub owner: ProjectOwner,
    #[serde(deserialize_with = "or_default")]
    pub status_updates: Nodes<StatusUpdate>,
}

impl ProjectCard {
    /// Latest status update, if any.
    pub fn status(&self) -> Option<&str> {
        self.status_updates.iter().next().and_then(|s| s.status.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectCards {
    #[serde(deserialize_with = "or_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<ProjectCard>>,
}

/// One page of projects, for either a repository or an owner, with open and closed totals.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ProjectsAnswer {
    #[serde(alias = "repository", alias = "repositoryOwner")]
    pub owner: Option<ProjectList>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectList {
    #[serde(rename = "projectsV2", deserialize_with = "or_default")]
    pub projects: ProjectCards,
    #[serde(deserialize_with = "or_default")]
    pub open_projects: Total,
    #[serde(deserialize_with = "or_default")]
    pub closed_projects: Total,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ProjectAnswer {
    #[serde(rename = "repositoryOwner")]
    pub owner: Option<ProjectHolder>,
}

impl ProjectAnswer {
    pub fn project(&self) -> Option<&Project> {
        self.owner.as_ref()?.project_v2.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectHolder {
    pub project_v2: Option<Project>,
}

/// Metadata, fields and views of a single project.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Project {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub number: u64,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    pub short_description: Option<String>,
    pub readme: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub closed: bool,
    #[serde(deserialize_with = "or_default")]
    pub public: bool,
    #[serde(deserialize_with = "or_default")]
    pub template: bool,
    #[serde(deserialize_with = "or_default")]
    pub viewer_can_update: bool,
    #[serde(deserialize_with = "or_default")]
    pub url: String,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "deserialize_fields")]
    pub fields: Vec<Field>,
    #[serde(deserialize_with = "deserialize_views")]
    pub views: Vec<View>,
    #[serde(deserialize_with = "or_default")]
    pub status_updates: Nodes<StatusUpdate>,
    #[serde(deserialize_with = "or_default")]
    pub repositories: Repositories,
}

impl Project {
    /// Latest status update value, if any.
    pub fn status(&self) -> Option<&str> {
        self.status_updates.iter().next().and_then(|s| s.status.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    /// `GRAY`, `BLUE`, `GREEN`, `YELLOW`, `ORANGE`, `RED`, `PINK` or `PURPLE`.
    #[serde(deserialize_with = "or_default")]
    pub color: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Iteration {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    /// `YYYY-MM-DD`.
    #[serde(deserialize_with = "or_default")]
    pub start_date: String,
    /// Length in days.
    #[serde(deserialize_with = "or_default")]
    pub duration: u32,
}

/// One column/field of a project, flattened from GitHub's union of field types.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Field {
    pub id: String,
    pub name: String,
    /// e.g. `TITLE`, `TEXT`, `SINGLE_SELECT`, `MULTI_SELECT`, `NUMBER`, `DATE`, `ITERATION`.
    pub data_type: String,
    pub is_issue_field: bool,
    /// The issues' own field behind it, which is where its value is changed.
    pub issue_field: Option<String>,
    pub options: Vec<Choice>,
    pub iterations: Vec<Iteration>,
    pub completed: Vec<Iteration>,
}

impl Field {
    /// Whether its values can be changed. For a field of the issues it also depends on the item: see [`Item::takes`].
    pub fn editable(&self) -> bool {
        (!self.is_issue_field || self.issue_field.is_some())
            && matches!(
                self.data_type.as_str(),
                "TEXT" | "NUMBER" | "DATE" | "SINGLE_SELECT" | "MULTI_SELECT" | "ITERATION"
            )
    }

    /// A field that the project made itself, with values that only the project has.
    pub fn own(&self) -> bool {
        !self.is_issue_field && self.editable()
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawIterationConfig {
    #[serde(deserialize_with = "or_default")]
    iterations: Vec<Iteration>,
    #[serde(deserialize_with = "or_default")]
    completed_iterations: Vec<Iteration>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawField {
    #[serde(deserialize_with = "or_default")]
    id: String,
    #[serde(deserialize_with = "or_default")]
    name: String,
    #[serde(deserialize_with = "or_default")]
    data_type: String,
    #[serde(deserialize_with = "or_default")]
    is_issue_field: bool,
    #[serde(deserialize_with = "or_default")]
    options: Vec<Choice>,
    #[serde(deserialize_with = "or_default")]
    multi_select_options: Vec<Choice>,
    configuration: Option<RawIterationConfig>,
    issue_field: Option<RawIssueField>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawIssueField {
    #[serde(deserialize_with = "or_default")]
    id: String,
    #[serde(deserialize_with = "or_default")]
    options: Vec<Choice>,
}

fn deserialize_fields<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Field>, D::Error> {
    let raw: Option<Nodes<RawField>> = Option::deserialize(from)?;
    let Some(nodes) = raw else { return Ok(Vec::new()) };
    Ok(nodes
        .nodes
        .into_iter()
        .flatten()
        .filter(|f| !f.id.is_empty())
        .map(|f| {
            let mut options = if f.options.is_empty() { f.multi_select_options } else { f.options };
            let behind = f.issue_field.filter(|field| f.is_issue_field && !field.id.is_empty());
            let issue_field = behind.map(|field| {
                // Items name the options by the ids they have there.
                if !field.options.is_empty() {
                    options = field.options;
                }
                field.id
            });
            let (iterations, completed) = match f.configuration {
                Some(cfg) => (cfg.iterations, cfg.completed_iterations),
                None => (Vec::new(), Vec::new()),
            };
            Field {
                id: f.id,
                name: f.name,
                data_type: f.data_type,
                is_issue_field: f.is_issue_field,
                issue_field,
                options,
                iterations,
                completed,
            }
        })
        .collect())
}

/// One saved view of a project (table, board or roadmap).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct View {
    pub id: String,
    pub number: u64,
    pub name: String,
    /// `TABLE_LAYOUT`, `BOARD_LAYOUT` or `ROADMAP_LAYOUT`.
    pub layout: String,
    pub filter: Option<String>,
    /// Visible field ids in display order.
    pub fields: Vec<String>,
    pub group_by: Vec<String>,
    /// Board columns (`verticalGroupByFields`).
    pub columns_by: Vec<String>,
    /// `(field_id, descending)` pairs.
    pub sort_by: Vec<(String, bool)>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct FieldId {
    #[serde(deserialize_with = "or_default")]
    id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawSortBy {
    #[serde(deserialize_with = "or_default")]
    direction: String,
    field: Option<FieldId>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawView {
    #[serde(deserialize_with = "or_default")]
    id: String,
    #[serde(deserialize_with = "or_default")]
    number: u64,
    #[serde(deserialize_with = "or_default")]
    name: String,
    #[serde(deserialize_with = "or_default")]
    layout: String,
    filter: Option<String>,
    #[serde(deserialize_with = "or_default")]
    fields: Nodes<FieldId>,
    #[serde(deserialize_with = "or_default")]
    group_by_fields: Nodes<FieldId>,
    #[serde(deserialize_with = "or_default")]
    vertical_group_by_fields: Nodes<FieldId>,
    #[serde(deserialize_with = "or_default")]
    sort_by_fields: Nodes<RawSortBy>,
}

fn field_ids(nodes: Nodes<FieldId>) -> Vec<String> {
    nodes.nodes.into_iter().flatten().map(|f| f.id).filter(|id| !id.is_empty()).collect()
}

fn deserialize_views<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<View>, D::Error> {
    let raw: Option<Nodes<RawView>> = Option::deserialize(from)?;
    let Some(nodes) = raw else { return Ok(Vec::new()) };
    Ok(nodes
        .nodes
        .into_iter()
        .flatten()
        .filter(|v| !v.id.is_empty())
        .map(|v| {
            let sort_by = v
                .sort_by_fields
                .nodes
                .into_iter()
                .flatten()
                .filter_map(|s| {
                    let id = s.field?.id;
                    (!id.is_empty()).then_some((id, s.direction == "DESC"))
                })
                .collect();
            View {
                id: v.id,
                number: v.number,
                name: v.name,
                layout: v.layout,
                filter: v.filter,
                fields: field_ids(v.fields),
                group_by: field_ids(v.group_by_fields),
                columns_by: field_ids(v.vertical_group_by_fields),
                sort_by,
            }
        })
        .collect())
}

/// One page of project items.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ItemsAnswer {
    #[serde(rename = "repositoryOwner")]
    pub owner: Option<ProjectItemsHolder>,
}

impl ItemsAnswer {
    pub fn items(&self) -> Option<&ItemsPage> {
        Some(&self.owner.as_ref()?.project_v2.as_ref()?.items)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectItemsHolder {
    pub project_v2: Option<ProjectItemsNode>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectItemsNode {
    #[serde(deserialize_with = "or_default")]
    pub items: ItemsPage,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ItemsPage {
    #[serde(deserialize_with = "or_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<Item>>,
}

/// One row/card in a project.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    /// `ISSUE`, `PULL_REQUEST`, `DRAFT_ISSUE` or `REDACTED`.
    #[serde(rename = "type", deserialize_with = "or_default")]
    pub kind: String,
    #[serde(deserialize_with = "or_default")]
    pub is_archived: bool,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
    pub content: Option<Content>,
    #[serde(deserialize_with = "or_default")]
    pub field_values: Nodes<FieldValue>,
}

impl Item {
    /// Whether the user may give this item a value in `field`. Only issues have the issues' fields.
    pub fn takes(&self, field: &Field) -> bool {
        let issue = || self.content.as_ref().is_some_and(|c| c.kind == "Issue" && c.viewer_can_set_fields);
        self.kind != "REDACTED" && field.editable() && (!field.is_issue_field || issue())
    }

    /// Custom field value for `field_id`. Built-in columns come from `content`.
    pub fn value(&self, field_id: &str) -> Option<Value> {
        self.field_values
            .iter()
            .find(|v| v.field.as_ref().is_some_and(|f| f.id == field_id))
            .and_then(FieldValue::to_value)
    }
}

/// The projects that an issue or pull request is in.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ThreadProjectsAnswer {
    pub repository: Option<ThreadProjectsHolder>,
}

impl ThreadProjectsAnswer {
    pub fn items(&self) -> impl Iterator<Item = &InProject> {
        let thread = self.repository.as_ref().and_then(|r| r.thread.as_ref());
        thread
            .into_iter()
            .flat_map(|t| t.project_items.iter())
            .filter(|item| !item.project.id.is_empty() && !item.removed)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ThreadProjectsHolder {
    #[serde(rename = "issueOrPullRequest")]
    pub thread: Option<ThreadProjects>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ThreadProjects {
    #[serde(deserialize_with = "or_default")]
    pub project_items: Nodes<InProject>,
}

/// An issue or pull request in one project.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InProject {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    /// Oxel's own mark: it is on its way out of the project.
    #[serde(deserialize_with = "or_default")]
    pub removed: bool,
    #[serde(deserialize_with = "or_default")]
    pub project: ProjectName,
    #[serde(deserialize_with = "or_default")]
    pub field_values: Nodes<FieldValue>,
}

impl InProject {
    pub fn value(&self, field_id: &str) -> Option<Value> {
        self.field_values
            .iter()
            .find(|v| v.field.as_ref().is_some_and(|f| f.id == field_id))
            .and_then(FieldValue::to_value)
    }

    /// The value of the field called "Status".
    pub fn status(&self) -> Option<Value> {
        self.field_values
            .iter()
            .find(|v| v.field.as_ref().is_some_and(|f| f.name == "Status"))
            .and_then(FieldValue::to_value)
    }
}

/// What a sidebar says about a project.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectName {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub number: u64,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub url: String,
    #[serde(deserialize_with = "or_default")]
    pub closed: bool,
    #[serde(deserialize_with = "or_default")]
    pub viewer_can_update: bool,
    #[serde(deserialize_with = "or_default")]
    pub owner: ProjectOwner,
}

/// The issue, pull request or draft behind a project item.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Content {
    /// `Issue`, `PullRequest` or `DraftIssue`.
    #[serde(rename = "__typename", deserialize_with = "or_default")]
    pub kind: String,
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    pub number: Option<u64>,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    pub url: Option<String>,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: Option<String>,
    pub state_reason: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub is_draft: bool,
    #[serde(deserialize_with = "or_default")]
    pub viewer_can_set_fields: bool,
    #[serde(deserialize_with = "or_default")]
    pub created_at: String,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
    pub closed_at: Option<String>,
    #[serde(alias = "creator")]
    pub author: Option<Actor>,
    #[serde(deserialize_with = "or_default")]
    pub assignees: Nodes<Actor>,
    #[serde(deserialize_with = "or_default")]
    pub labels: Nodes<ProjectLabel>,
    pub milestone: Option<ProjectMilestone>,
    pub repository: Option<RepoName>,
    pub issue_type: Option<IssueType>,
    pub parent: Option<ParentIssue>,
    pub sub_issues_summary: Option<SubIssuesSummary>,
    #[serde(rename = "closedByPullRequestsReferences", deserialize_with = "or_default")]
    pub linked_prs: Nodes<LinkedPr>,
    #[serde(deserialize_with = "or_default")]
    pub review_requests: Nodes<ReviewRequest>,
    #[serde(deserialize_with = "or_default")]
    pub latest_reviews: Nodes<LatestReview>,
    #[serde(deserialize_with = "or_default")]
    pub comments: Total,
}

impl Content {
    /// Deduplicated list of requested reviewers and people who already reviewed.
    pub fn reviewers(&self) -> Vec<Reviewer> {
        let mut out: Vec<Reviewer> = Vec::new();
        let mut push = |name: &str, avatar_url: &str, is_team: bool| {
            if !name.is_empty() && !out.iter().any(|r| r.name == name && r.is_team == is_team) {
                out.push(Reviewer { name: name.into(), avatar_url: avatar_url.into(), is_team });
            }
        };
        for req in self.review_requests.iter() {
            if let Some(r) = &req.requested_reviewer {
                if let Some(login) = &r.login {
                    push(login, &r.avatar_url, false);
                } else if let Some(name) = &r.name {
                    push(name, &r.avatar_url, true);
                }
            }
        }
        for rev in self.latest_reviews.iter() {
            if let Some(author) = &rev.author {
                push(&author.login, &author.avatar_url, false);
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct ProjectLabel {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectMilestone {
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub number: u64,
    pub due_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct IssueType {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ParentIssue {
    #[serde(deserialize_with = "or_default")]
    pub number: u64,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub repository: RepoName,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SubIssuesSummary {
    #[serde(deserialize_with = "or_default")]
    pub total: u64,
    #[serde(deserialize_with = "or_default")]
    pub completed: u64,
    #[serde(deserialize_with = "or_default")]
    pub percent_completed: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkedPr {
    #[serde(deserialize_with = "or_default")]
    pub number: u64,
    #[serde(deserialize_with = "or_default")]
    pub state: String,
    #[serde(deserialize_with = "or_default")]
    pub is_draft: bool,
    #[serde(deserialize_with = "or_default")]
    pub repository: RepoName,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReviewRequest {
    pub requested_reviewer: Option<RequestedReviewer>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RequestedReviewer {
    pub login: Option<String>,
    pub name: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub avatar_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct LatestReview {
    pub author: Option<Actor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewer {
    pub name: String,
    pub avatar_url: String,
    pub is_team: bool,
}

/// Value of a custom field on a project item.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    Number(f64),
    Date(String),
    Choice { id: String, name: String, color: String },
    Choices(Vec<Choice>),
    Iteration { id: String, title: String, start: String, duration: u32 },
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FieldRef {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    /// Only asked for beside a thread.
    #[serde(deserialize_with = "or_default")]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FieldValue {
    #[serde(rename = "__typename", deserialize_with = "or_default")]
    pub kind: String,
    pub field: Option<FieldRef>,
    pub text: Option<String>,
    pub number: Option<f64>,
    pub date: Option<String>,
    pub option_id: Option<String>,
    pub name: Option<String>,
    pub color: Option<String>,
    pub options: Option<Vec<Choice>>,
    pub iteration_id: Option<String>,
    pub title: Option<String>,
    pub start_date: Option<String>,
    pub duration: Option<u32>,
    pub issue_field_value: Option<IssueFieldValue>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IssueFieldValue {
    #[serde(rename = "__typename", deserialize_with = "or_default")]
    pub kind: String,
    pub text_value: Option<String>,
    pub number_value: Option<f64>,
    pub date_value: Option<String>,
    pub option_id: Option<String>,
    pub name: Option<String>,
    pub color: Option<String>,
    pub options: Option<Vec<Choice>>,
}

impl FieldValue {
    fn to_value(&self) -> Option<Value> {
        match self.kind.as_str() {
            "ProjectV2ItemFieldTextValue" | "IssueFieldTextValue" => self.text.clone().map(Value::Text),
            "ProjectV2ItemFieldNumberValue" | "IssueFieldNumberValue" => self.number.map(Value::Number),
            "ProjectV2ItemFieldDateValue" | "IssueFieldDateValue" => self.date.clone().map(Value::Date),
            "ProjectV2ItemFieldSingleSelectValue" | "IssueFieldSingleSelectValue" => Some(Value::Choice {
                id: self.option_id.clone()?,
                name: self.name.clone().unwrap_or_default(),
                color: self.color.clone().unwrap_or_default(),
            }),
            "ProjectV2ItemFieldMultiSelectValue" | "IssueFieldMultiSelectValue" => {
                self.options.clone().map(Value::Choices)
            }
            "ProjectV2ItemFieldIterationValue" => Some(Value::Iteration {
                id: self.iteration_id.clone()?,
                title: self.title.clone().unwrap_or_default(),
                start: self.start_date.clone().unwrap_or_default(),
                duration: self.duration.unwrap_or(0),
            }),
            "ProjectV2ItemIssueFieldValue" => self.issue_field_value.as_ref()?.to_value(),
            _ => None,
        }
    }
}

impl IssueFieldValue {
    fn to_value(&self) -> Option<Value> {
        match self.kind.as_str() {
            "IssueFieldTextValue" => self.text_value.clone().map(Value::Text),
            "IssueFieldNumberValue" => self.number_value.map(Value::Number),
            "IssueFieldDateValue" => self.date_value.clone().map(Value::Date),
            "IssueFieldSingleSelectValue" => Some(Value::Choice {
                id: self.option_id.clone()?,
                name: self.name.clone().unwrap_or_default(),
                color: self.color.clone().unwrap_or_default(),
            }),
            "IssueFieldMultiSelectValue" => self.options.clone().map(Value::Choices),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct DraftAnswer {
    pub node: Option<DraftIssue>,
}

/// Full body of a draft issue, fetched when opening one.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DraftIssue {
    pub id: String,
    pub title: String,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: String,
    #[serde(deserialize_with = "or_default")]
    pub assignees: Nodes<Actor>,
    pub created_at: String,
    pub updated_at: String,
    pub creator: Option<Actor>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_project_lists_for_repo_and_owner() {
        let body = r#"{
            "openProjects": { "totalCount": 2 },
            "closedProjects": { "totalCount": 1 },
            "projectsV2": {
                "totalCount": 2,
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [null, {
                    "id": "PVT_1", "number": 1, "title": "Rocket launch plan",
                    "shortDescription": "Q1 milestones", "closed": false, "public": true,
                    "updatedAt": "2026-12-23T08:00:00Z",
                    "owner": { "__typename": "Organization", "login": "acme" },
                    "statusUpdates": { "nodes": [{ "status": "ON_TRACK" }] }
                }]
            }
        }"#;
        for root in ["repository", "repositoryOwner"] {
            let answer: ProjectsAnswer = serde_json::from_str(&format!(r#"{{"{root}": {body}}}"#)).unwrap();
            let list = answer.owner.unwrap();
            assert_eq!((list.open_projects.total_count, list.closed_projects.total_count), (2, 1));
            let cards: Vec<_> = list.projects.nodes.iter().flatten().collect();
            assert_eq!(cards.len(), 1);
            assert!(cards[0].owner.is_org());
            assert_eq!(cards[0].status(), Some("ON_TRACK"));
        }
    }

    #[test]
    fn flattens_fields_and_views_and_checks_editability() {
        let raw = r#"{
            "repositoryOwner": {
                "projectV2": {
                    "id": "PVT_1", "number": 1, "title": "Plan", "viewerCanUpdate": true,
                    "fields": { "nodes": [
                        { "__typename": "ProjectV2Field", "id": "F_TITLE", "name": "Title", "dataType": "TITLE" },
                        { "__typename": "ProjectV2Field", "id": "F_NOTES", "name": "Notes", "dataType": "TEXT" },
                        { "__typename": "ProjectV2SingleSelectField", "id": "F_STATUS", "name": "Status",
                          "dataType": "SINGLE_SELECT",
                          "options": [{ "id": "O1", "name": "Ready", "color": "BLUE", "description": "Next up" }] },
                        { "__typename": "ProjectV2MultiSelectField", "id": "F_TAGS", "name": "Tags",
                          "dataType": "MULTI_SELECT",
                          "multiSelectOptions": [{ "id": "M1", "name": "Core", "color": "GREEN" }] },
                        { "__typename": "ProjectV2IterationField", "id": "F_ITER", "name": "Sprint",
                          "dataType": "ITERATION",
                          "configuration": {
                              "iterations": [{ "id": "IT2", "title": "Sprint 2", "startDate": "2026-12-21", "duration": 14 }],
                              "completedIterations": [{ "id": "IT1", "title": "Sprint 1", "startDate": "2026-12-07", "duration": 14 }]
                          } },
                        { "__typename": "ProjectV2SingleSelectField", "id": "F_IF", "name": "Severity", "dataType": "SINGLE_SELECT",
                          "isIssueField": true },
                        { "__typename": "ProjectV2SingleSelectField", "id": "F_IF2", "name": "Effort", "dataType": "SINGLE_SELECT",
                          "isIssueField": true, "options": [{ "id": "a1", "name": "Low" }],
                          "issueField": { "id": "IF_2", "options": [{ "id": "IFO_1", "name": "Low", "color": "GRAY" }] } }
                    ]},
                    "views": { "nodes": [{
                        "id": "V1", "number": 1, "name": "Table", "layout": "TABLE_LAYOUT",
                        "filter": "is:open",
                        "fields": { "nodes": [{ "id": "F_TITLE" }, { "id": "F_STATUS" }] },
                        "groupByFields": { "nodes": [{ "id": "F_STATUS" }] },
                        "verticalGroupByFields": { "nodes": [] },
                        "sortByFields": { "nodes": [{ "direction": "DESC", "field": { "id": "F_NOTES" } }] }
                    }]}
                }
            }
        }"#;
        let answer: ProjectAnswer = serde_json::from_str(raw).unwrap();
        let project = answer.project().unwrap();
        assert_eq!(project.fields.len(), 7);
        assert!(!project.fields[0].editable());
        assert!(project.fields[1].editable());
        assert!(project.fields[2].editable());
        assert_eq!(project.fields[2].options[0].name, "Ready");
        assert!(project.fields[3].editable());
        assert_eq!(project.fields[3].options[0].name, "Core");
        assert!(project.fields[4].editable());
        assert_eq!((project.fields[4].iterations.len(), project.fields[4].completed.len()), (1, 1));
        assert!(project.fields[5].is_issue_field && !project.fields[5].editable());
        let effort = &project.fields[6];
        assert!(effort.editable() && !effort.own());
        assert_eq!((effort.issue_field.as_deref(), effort.options[0].id.as_str()), (Some("IF_2"), "IFO_1"));
        let content = |kind: &str, may| Content { kind: kind.into(), viewer_can_set_fields: may, ..Default::default() };
        let takes = |content| Item { content: Some(content), ..Default::default() }.takes(effort);
        assert!(
            takes(content("Issue", true)) && !takes(content("Issue", false)) && !takes(content("DraftIssue", true))
        );

        let view = &project.views[0];
        assert_eq!(view.fields, vec!["F_TITLE", "F_STATUS"]);
        assert_eq!(view.group_by, vec!["F_STATUS"]);
        assert_eq!(view.sort_by, vec![("F_NOTES".into(), true)]);
    }

    #[test]
    fn reads_item_custom_values_and_reviewers() {
        let raw = r#"{
            "id": "PVTI_1", "type": "PULL_REQUEST", "isArchived": false, "updatedAt": "2026-12-23T08:00:00Z",
            "content": {
                "__typename": "PullRequest", "id": "PR_1", "number": 42, "title": "Stream telemetry",
                "state": "OPEN", "isDraft": false,
                "reviewRequests": { "nodes": [
                    { "requestedReviewer": { "login": "ada", "avatarUrl": "u1" } },
                    { "requestedReviewer": { "name": "Flight ops", "avatarUrl": "t1" } }
                ]},
                "latestReviews": { "nodes": [
                    { "author": { "login": "ada", "avatarUrl": "u1" } },
                    { "author": { "login": "priya-ops", "avatarUrl": "u2" } }
                ]},
                "comments": { "totalCount": 5 }
            },
            "fieldValues": { "nodes": [
                { "__typename": "ProjectV2ItemFieldTextValue", "field": { "id": "F_TXT" }, "text": "hello" },
                { "__typename": "ProjectV2ItemFieldNumberValue", "field": { "id": "F_NUM" }, "number": 3.5 },
                { "__typename": "ProjectV2ItemFieldDateValue", "field": { "id": "F_DATE" }, "date": "2026-12-30" },
                { "__typename": "ProjectV2ItemFieldSingleSelectValue", "field": { "id": "F_SS" },
                  "optionId": "O1", "name": "Ready", "color": "BLUE" },
                { "__typename": "ProjectV2ItemFieldMultiSelectValue", "field": { "id": "F_MS" },
                  "options": [{ "id": "M1", "name": "Core", "color": "GREEN" }] },
                { "__typename": "ProjectV2ItemFieldIterationValue", "field": { "id": "F_IT" },
                  "iterationId": "IT1", "title": "Sprint 1", "startDate": "2026-12-21", "duration": 14 },
                { "__typename": "ProjectV2ItemIssueFieldValue", "field": { "id": "F_IF" },
                  "issueFieldValue": { "__typename": "IssueFieldTextValue", "textValue": "critical" } }
            ]}
        }"#;
        let item: Item = serde_json::from_str(raw).unwrap();
        assert_eq!(item.value("F_TXT"), Some(Value::Text("hello".into())));
        assert_eq!(item.value("F_NUM"), Some(Value::Number(3.5)));
        assert_eq!(item.value("F_DATE"), Some(Value::Date("2026-12-30".into())));
        assert_eq!(
            item.value("F_SS"),
            Some(Value::Choice { id: "O1".into(), name: "Ready".into(), color: "BLUE".into() })
        );
        assert_eq!(
            item.value("F_MS"),
            Some(Value::Choices(vec![Choice {
                id: "M1".into(),
                name: "Core".into(),
                color: "GREEN".into(),
                description: None,
            }]))
        );
        assert_eq!(
            item.value("F_IT"),
            Some(Value::Iteration {
                id: "IT1".into(),
                title: "Sprint 1".into(),
                start: "2026-12-21".into(),
                duration: 14
            })
        );
        assert_eq!(item.value("F_IF"), Some(Value::Text("critical".into())));
        assert_eq!(item.value("F_MISSING"), None);

        let reviewers = item.content.unwrap().reviewers();
        assert_eq!(reviewers.len(), 3);
        assert_eq!(reviewers[0].name, "ada");
        assert!(reviewers[1].is_team && reviewers[1].name == "Flight ops");
        assert_eq!(reviewers[2].name, "priya-ops");
    }

    #[test]
    fn nulls_default_in_projects() {
        let list: ProjectsAnswer = serde_json::from_str(
            r#"{"repository":{"openProjects":{"totalCount":null},"projectsV2":{"totalCount":null,"nodes":[{"id":null,"number":null,"closed":null}]}}}"#,
        )
        .unwrap();
        assert!(list.owner.is_some());

        let proj: ProjectAnswer = serde_json::from_str(
            r#"{"repositoryOwner":{"projectV2":{"id":null,"closed":null,"fields":{"nodes":null},"views":{"nodes":null}}}}"#,
        )
        .unwrap();
        assert!(proj.project().is_some());
    }
}
