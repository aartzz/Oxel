//! Saved replies: texts that the user keeps on github.com to use again. They can only be read.

use serde_json::Value;

use crate::Want;

/// Where they are written and changed.
pub const MANAGE: &str = "https://github.com/settings/replies";

pub fn saved_replies() -> Want {
    let query = "query SavedReplies { viewer { savedReplies(first: 100) { nodes { id title body } } } }";
    Want::Graph { name: "SavedReplies".into(), query: query.into(), variables: "{}".into() }
}

/// Titles and texts in the answer to [`saved_replies`].
pub fn read(answer: &Value) -> Vec<(String, String)> {
    let nodes = answer["viewer"]["savedReplies"]["nodes"].as_array();
    let text = |node: &Value, key: &str| node[key].as_str().map(String::from);
    nodes.into_iter().flatten().filter_map(|node| Some((text(node, "title")?, text(node, "body")?))).collect()
}
