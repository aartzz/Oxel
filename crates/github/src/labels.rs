//! A repository's labels with how often they are used.

use serde::Deserialize;

use crate::{
    models::{Label, null_default},
    profile::{PageInfo, Total},
};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LabelsAnswer {
    pub repository: Option<LabelsOf>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LabelsOf {
    pub viewer_permission: Option<String>,
    pub is_archived: bool,
    pub labels: LabelPage,
}

impl LabelsOf {
    /// GitHub lets triage only put labels on issues.
    pub fn can_write(&self) -> bool {
        !self.is_archived && matches!(self.viewer_permission.as_deref(), Some("ADMIN" | "MAINTAIN" | "WRITE"))
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LabelPage {
    pub total_count: u64,
    pub page_info: PageInfo,
    pub nodes: Vec<UsedLabel>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UsedLabel {
    #[serde(flatten)]
    pub label: Label,
    /// Open ones.
    #[serde(deserialize_with = "null_default")]
    pub issues: Total,
    #[serde(deserialize_with = "null_default")]
    pub pull_requests: Total,
    /// Closed ones too: this is what loses the label when it's deleted.
    #[serde(deserialize_with = "null_default")]
    pub all_issues: Total,
    #[serde(deserialize_with = "null_default")]
    pub all_pulls: Total,
}

impl UsedLabel {
    pub fn open(&self) -> u64 {
        self.issues.total_count + self.pull_requests.total_count
    }

    pub fn everywhere(&self) -> u64 {
        self.all_issues.total_count + self.all_pulls.total_count
    }
}
