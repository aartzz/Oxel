//! Pending changes and documents attached to an issue.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::models::User;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub id: u64,
    pub html_url: Option<String>,
    pub number: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub body: String,
    pub body_html: Option<String>,
    pub description: Option<String>,
    pub creator: Option<User>,
    pub updated_by_actor: Option<User>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    pub actor_id: String,
    pub actor_login: String,
    pub avatar: String,
    pub rationale: Option<String>,
    pub change: Suggested,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Suggested {
    Assignee { id: String, login: String },
    Close { reason: String, duplicate_of: Option<(String, u64)> },
    Field { id: String, name: String, value: String },
    Label { id: String, name: String, color: String },
    Type { id: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(transparent)]
pub struct IssueSuggestionsAnswer(Value);

impl IssueSuggestionsAnswer {
    pub fn read(self) -> Vec<Suggestion> {
        self.0["repository"]["issue"]["pendingSuggestions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Suggestion::read)
            .collect()
    }
}

impl Suggestion {
    fn read(row: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        let actor = &row["actor"];
        let change = match row["__typename"].as_str()? {
            "PendingAssigneeSuggestion" => {
                Suggested::Assignee { id: text(&row["assignee"]["id"])?, login: text(&row["assignee"]["login"])? }
            }
            "PendingCloseSuggestion" => {
                let target = &row["duplicateOf"];
                let duplicate_of = if target.is_null() {
                    None
                } else {
                    Some((text(&target["repository"]["nameWithOwner"])?, target["number"].as_u64()?))
                };
                Suggested::Close { reason: row["stateReason"].as_str().unwrap_or_default().into(), duplicate_of }
            }
            "PendingFieldSuggestion" => Suggested::Field {
                id: text(&row["issueField"]["id"])?,
                name: text(&row["issueField"]["name"])?,
                value: row["suggestedValue"].as_str()?.into(),
            },
            "PendingLabelSuggestion" => Suggested::Label {
                id: text(&row["label"]["id"])?,
                name: text(&row["label"]["name"])?,
                color: text(&row["label"]["color"])?,
            },
            "PendingTypeSuggestion" => {
                Suggested::Type { id: text(&row["issueType"]["id"])?, name: text(&row["issueType"]["name"])? }
            }
            _ => return None,
        };
        Some(Self {
            id: text(&row["id"])?,
            actor_id: text(&actor["id"])?,
            actor_login: text(&actor["login"])?,
            avatar: actor["avatarUrl"].as_str().unwrap_or_default().into(),
            rationale: text(&row["rationale"]),
            change,
        })
    }

    pub fn input(&self) -> Value {
        match &self.change {
            Suggested::Assignee { id, .. } => json!({"kind":"ASSIGNEE","assigneeId":id}),
            Suggested::Close { .. } => json!({"kind":"CLOSE"}),
            Suggested::Field { id, .. } => json!({"kind":"FIELD","issueFieldId":id}),
            Suggested::Label { id, .. } => json!({"kind":"LABEL","labelId":id}),
            Suggested::Type { id, .. } => json!({"kind":"TYPE","issueTypeId":id}),
        }
    }

    pub fn words(&self) -> String {
        match &self.change {
            Suggested::Assignee { login, .. } => format!("Assign {login}"),
            Suggested::Close { duplicate_of: Some((repo, number)), .. } => {
                format!("Close as a duplicate of {repo}#{number}")
            }
            Suggested::Close { reason, .. } => match reason.as_str() {
                "COMPLETED" => "Close as completed",
                "NOT_PLANNED" => "Close as not planned",
                "DUPLICATE" => "Close as a duplicate",
                _ => "Close",
            }
            .into(),
            Suggested::Field { name, value, .. } => format!("Set {name} to {value}"),
            Suggested::Label { name, .. } => format!("Add the label {name}"),
            Suggested::Type { name, .. } => format!("Set the type to {name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_known_changes_and_builds_refs() {
        let cases = [
            (
                json!({"__typename":"PendingAssigneeSuggestion","assignee":{"id":"A","login":"ada"}}),
                json!({"kind":"ASSIGNEE","assigneeId":"A"}),
                "Assign ada",
            ),
            (
                json!({"__typename":"PendingCloseSuggestion","stateReason":"COMPLETED"}),
                json!({"kind":"CLOSE"}),
                "Close as completed",
            ),
            (
                json!({"__typename":"PendingCloseSuggestion","duplicateOf":{"repository":{"nameWithOwner":"acme/api"},"number":3}}),
                json!({"kind":"CLOSE"}),
                "Close as a duplicate of acme/api#3",
            ),
            (
                json!({"__typename":"PendingFieldSuggestion","issueField":{"id":"F","name":"Priority"},"suggestedValue":"High"}),
                json!({"kind":"FIELD","issueFieldId":"F"}),
                "Set Priority to High",
            ),
            (
                json!({"__typename":"PendingLabelSuggestion","label":{"id":"L","name":"bug","color":"abc123"}}),
                json!({"kind":"LABEL","labelId":"L"}),
                "Add the label bug",
            ),
            (
                json!({"__typename":"PendingTypeSuggestion","issueType":{"id":"T","name":"Bug"}}),
                json!({"kind":"TYPE","issueTypeId":"T"}),
                "Set the type to Bug",
            ),
        ];
        let mut rows =
            vec![json!({"__typename":"FutureSuggestion"}), json!({"__typename":"PendingLabelSuggestion","label":null})];
        rows.extend(cases.iter().map(|(row, _, _)| row.clone()));
        for row in &mut rows {
            row["id"] = json!("S");
            row["actor"] = json!({"id":"B","login":"bot"});
        }
        let answer: IssueSuggestionsAnswer =
            serde_json::from_value(json!({"repository":{"issue":{"pendingSuggestions":rows}}})).unwrap();
        let changes = answer.read();
        assert_eq!(changes.len(), cases.len());
        for (change, (_, input, words)) in changes.iter().zip(cases) {
            assert_eq!(change.input(), input);
            assert_eq!(change.words(), words);
        }
    }
}
