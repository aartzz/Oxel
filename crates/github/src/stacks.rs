//! GitHub's answers for stacked pull requests and asynchronous merges.

use serde::{Deserialize, Deserializer, Serialize};

fn null_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// REST answer from `GET /repos/{owner}/{repo}/stacks`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RestStack {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub open: bool,
    #[serde(deserialize_with = "null_default")]
    pub base: RestStackRef,
    #[serde(deserialize_with = "null_default")]
    pub pull_requests: Vec<RestStackPull>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RestStackRef {
    #[serde(rename = "ref", deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RestStackPull {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub draft: bool,
    pub merged_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub head: RestStackRef,
}

/// Answer from `PUT /repos/{owner}/{repo}/pulls/{n}/merge-async` and
/// `GET /repos/{owner}/{repo}/pulls/{n}/merge-async/{uuid}`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MergeAsyncReply {
    /// Known values: `pending`, `merged`, `enqueued`, `failed`. Unknown values are kept as-is and
    /// never treated as merged.
    #[serde(deserialize_with = "null_default")]
    pub status: String,
    #[serde(deserialize_with = "null_default")]
    pub details: MergeAsyncDetails,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MergeAsyncDetails {
    #[serde(deserialize_with = "null_default")]
    pub message: String,
    pub uuid: Option<String>,
    pub sha: Option<String>,
}
