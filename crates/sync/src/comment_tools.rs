//! What the menu of a comment asks GitHub: which comments are hidden, how a text looked earlier and who reacted.

use github::{ApiError, Client};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Want, patch::Pages, wants};

/// GitHub's reasons to hide a comment, and how it names them.
pub const REASONS: [(&str, &str); 7] = [
    ("OFF_TOPIC", "Off-topic"),
    ("OUTDATED", "Outdated"),
    ("RESOLVED", "Resolved"),
    ("DUPLICATE", "Duplicate"),
    ("LOW_QUALITY", "Low quality"),
    ("SPAM", "Spam"),
    ("ABUSE", "Abuse"),
];

/// Starts the error of a change that would have replaced someone else's text.
pub const CHANGED_MEANWHILE: &str = "somebody changed this text since you saw it";

/// Whether a comment on code or a review is hidden. REST says it only of the others.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Minimized {
    pub id: String,
    pub is_minimized: bool,
    pub minimized_reason: Option<String>,
}

/// Asks which of these comments are hidden, by their GraphQL ids.
pub fn hidden(repo: &str, number: u64, nodes: &[String]) -> Want {
    let lists: String = nodes
        .chunks(100)
        .enumerate()
        .map(|(i, ids)| {
            let ids = json!(ids);
            format!("n{i}: nodes(ids: {ids}) {{ id ... on Minimizable {{ isMinimized minimizedReason }} }} ")
        })
        .collect();
    // One saved answer for each conversation, whatever the ids.
    let variables = json!({ "repo": repo, "number": number }).to_string();
    Want::Graph { name: "HiddenComments".into(), query: format!("query HiddenComments {{ {lists}}}"), variables }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Login {
    pub login: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Version {
    pub id: String,
    pub edited_at: String,
    pub editor: Option<Login>,
    /// The whole text of that version.
    pub diff: Option<String>,
    pub deleted_at: Option<String>,
}

/// The versions of a text, newest first. The last is the text as it was first written.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct VersionsAnswer {
    node: Option<VersionsNode>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct VersionsNode {
    user_content_edits: Option<Versions>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
struct Versions {
    nodes: Vec<Option<Version>>,
}

impl VersionsAnswer {
    pub fn read(self) -> Vec<Version> {
        let edits = self.node.and_then(|node| node.user_content_edits).unwrap_or_default();
        edits.nodes.into_iter().flatten().collect()
    }
}

pub fn versions(node: &str) -> Want {
    Want::Graph {
        name: "CommentVersions".into(),
        query: "query CommentVersions($id: ID!) { node(id: $id) { ... on Comment { userContentEdits(first: 50) { \
                nodes { id editedAt editor { login } diff deletedAt } } } } }"
            .into(),
        variables: json!({ "id": node }).to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ReactorsAnswer {
    node: Option<ReactorsNode>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ReactorsNode {
    reaction_groups: Vec<Group>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
struct Group {
    content: String,
    reactors: Reactors,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reactors {
    pub total_count: u64,
    nodes: Vec<Option<Login>>,
}

impl ReactorsAnswer {
    /// Who chose a reaction, by REST's name for it, and how many did.
    pub fn of(&self, content: &str) -> Option<(Vec<&str>, u64)> {
        let name = wants::reaction_enum(content)?;
        let group = self.node.as_ref()?.reaction_groups.iter().find(|group| group.content == name)?;
        let people = group.reactors.nodes.iter().flatten().map(|who| who.login.as_str());
        Some((people.filter(|login| !login.is_empty()).collect(), group.reactors.total_count))
    }
}

/// Who reacted to something, for all its reactions together.
pub fn reactors(node: &str) -> Want {
    Want::Graph {
        name: "Reactors".into(),
        query: "query Reactors($id: ID!) { node(id: $id) { ... on Reactable { reactionGroups { content \
                reactors(first: 20) { totalCount nodes { ... on Actor { login } } } } } } }"
            .into(),
        variables: json!({ "id": node }).to_string(),
    }
}

/// Hides a comment for a reason, or shows it again.
pub(crate) fn send_hide(client: &Client, node: &str, reason: Option<&str>) -> Result<(), ApiError> {
    let (mutation, input, variables) = match reason {
        Some(reason) => ("minimizeComment", "MinimizeCommentInput", json!({ "subjectId": node, "classifier": reason })),
        None => ("unminimizeComment", "UnminimizeCommentInput", json!({ "subjectId": node })),
    };
    let query = format!("mutation($input: {input}!) {{ {mutation}(input: $input) {{ clientMutationId }} }}");
    client.graphql::<Value>(&query, json!({ "input": variables })).map(drop)
}

/// The saved answer about comments on code changes only once GitHub said yes: it can't be asked for again without
/// the ids of all of them.
pub(crate) fn hide_landed(
    pages: &mut Pages,
    repo: &str,
    number: u64,
    node: &str,
    reason: Option<&str>,
) -> store::Result<()> {
    pages.patch(&hidden(repo, number, &[]), |doc| {
        let lists = doc.as_object_mut().into_iter().flat_map(|doc| doc.values_mut());
        for post in lists.filter_map(Value::as_array_mut).flatten().filter(|post| post["id"] == node) {
            (post["isMinimized"], post["minimizedReason"]) = (json!(reason.is_some()), json!(reason));
        }
    })
}

#[derive(Deserialize)]
struct Text {
    body: Option<String>,
}

fn same(a: &str, b: &str) -> bool {
    let plain = |text: &str| text.replace("\r\n", "\n").trim_end().to_string();
    plain(a) == plain(b)
}

/// Reads the text again right before it is replaced. `Ok(false)` means GitHub has the new one already.
///
/// It compares the texts and not `updated_at`, which on an issue also moves with every label.
pub(crate) fn may_replace(client: &Client, at: &str, before: &str, body: &str) -> Result<bool, ApiError> {
    let now = client.get::<Text>(at)?.body.unwrap_or_default();
    if same(&now, body) {
        return Ok(false);
    }
    if same(&now, before) {
        return Ok(true);
    }
    Err(ApiError::Status { status: 409, message: format!("{CHANGED_MEANWHILE}, so it stays as it was") })
}
