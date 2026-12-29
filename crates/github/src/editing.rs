//! Models for creating and editing issues and pull requests.

use serde::{Deserialize, Deserializer, Serialize};

use crate::models::{CommitItem, PullFile};

fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OrgIssueType {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub description: Option<String>,
    pub color: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub is_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoTemplatesAnswer {
    pub repository: Option<RepoTemplates>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoTemplates {
    /// `READ`, `TRIAGE`, `WRITE`, `MAINTAIN` or `ADMIN`.
    pub viewer_permission: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub has_issues_enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_archived: bool,
    pub default_branch_ref: Option<DefaultBranchRef>,
    #[serde(deserialize_with = "null_default")]
    pub issue_templates: Vec<IssueTemplate>,
    #[serde(deserialize_with = "null_default")]
    pub pull_request_templates: Vec<PullRequestTemplate>,
}

impl RepoTemplates {
    pub fn can_push(&self) -> bool {
        matches!(self.viewer_permission.as_deref(), Some("WRITE" | "MAINTAIN" | "ADMIN"))
    }

    pub fn can_triage(&self) -> bool {
        matches!(self.viewer_permission.as_deref(), Some("TRIAGE" | "WRITE" | "MAINTAIN" | "ADMIN"))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultBranchRef {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IssueTemplate {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub about: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub filename: Option<String>,
}

impl IssueTemplate {
    /// Reads an issue form from `.github/ISSUE_TEMPLATE`: its heading fields become a
    /// Markdown skeleton, since Oxel edits issues as text rather than as a web form.
    pub fn from_yaml(filename: &str, text: &str) -> Option<Self> {
        let form: serde_json::Value = serde_saphyr::from_str(text).ok()?;
        let name = form.get("name")?.as_str()?.trim();
        if name.is_empty() {
            return None;
        }
        let field = |key: &str| {
            form.get(key).and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
        };
        let mut sections = Vec::new();
        for field in form.get("body").and_then(serde_json::Value::as_array).into_iter().flatten() {
            let kind = field.get("type").and_then(serde_json::Value::as_str).unwrap_or_default();
            let attrs = field.get("attributes");
            let label = attrs
                .and_then(|a| a.get("label"))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            match kind {
                "markdown" => {
                    if let Some(value) = attrs
                        .and_then(|a| a.get("value"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        sections.push(value.to_string());
                    }
                }
                "checkboxes" => {
                    let boxes: Vec<String> = attrs
                        .and_then(|a| a.get("options"))
                        .and_then(serde_json::Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|option| option.get("label").and_then(serde_json::Value::as_str))
                        .map(|label| format!("- [ ] {}", label.trim()))
                        .collect();
                    if !label.is_empty() {
                        let mut section = format!("### {label}");
                        if !boxes.is_empty() {
                            section.push_str("\n\n");
                            section.push_str(&boxes.join("\n"));
                        }
                        sections.push(section);
                    } else if !boxes.is_empty() {
                        sections.push(boxes.join("\n"));
                    }
                }
                "input" | "textarea" | "dropdown" if !label.is_empty() => sections.push(format!("### {label}")),
                _ => {}
            }
        }
        Some(Self {
            name: name.to_string(),
            about: field("description"),
            title: field("title"),
            body: (!sections.is_empty()).then(|| sections.join("\n\n")),
            filename: Some(filename.to_string()),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRequestTemplate {
    #[serde(deserialize_with = "null_default")]
    pub filename: String,
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchComparison {
    /// `"ahead"`, `"behind"`, `"diverged"`, or `"identical"`.
    #[serde(deserialize_with = "null_default")]
    pub status: String,
    #[serde(deserialize_with = "null_default")]
    pub ahead_by: u64,
    #[serde(deserialize_with = "null_default")]
    pub behind_by: u64,
    #[serde(deserialize_with = "null_default")]
    pub total_commits: u64,
    #[serde(deserialize_with = "null_default")]
    pub commits: Vec<CommitItem>,
    #[serde(deserialize_with = "null_default")]
    pub files: Vec<PullFile>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Branch {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub commit: BranchCommit,
    #[serde(deserialize_with = "null_default")]
    pub protected: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchCommit {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitRef {
    #[serde(rename = "ref", deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub object: GitObject,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitObject {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_issue_form_becomes_a_markdown_skeleton() {
        let form = r#"
name: Bug report
description: Describe a reproducible problem in Oxel.
title: "[Bug]: "
body:
  - type: markdown
    attributes:
      value: |
        Remove tokens and private details.
  - type: input
    attributes:
      label: Oxel version
  - type: textarea
    attributes:
      label: Steps to reproduce
  - type: checkboxes
    attributes:
      label: Checks
      options:
        - label: I searched existing issues
        - label: I attached logs
"#;
        let template = IssueTemplate::from_yaml("bug.yml", form).unwrap();
        assert_eq!(template.name, "Bug report");
        assert_eq!(template.about.as_deref(), Some("Describe a reproducible problem in Oxel."));
        assert_eq!(template.title.as_deref(), Some("[Bug]: "));
        assert_eq!(template.filename.as_deref(), Some("bug.yml"));
        assert_eq!(
            template.body.as_deref(),
            Some(
                "Remove tokens and private details.\n\n### Oxel version\n\n### Steps to reproduce\n\n### Checks\n\n- [ ] I searched existing issues\n- [ ] I attached logs"
            )
        );
    }

    #[test]
    fn issue_template_config_is_not_a_form() {
        assert_eq!(IssueTemplate::from_yaml("config.yml", "blank_issues_enabled: false\n"), None);
    }
}
