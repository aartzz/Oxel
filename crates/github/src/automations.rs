//! Models for Copilot's automations: tasks that start by themselves. The API is in preview, so
//! every field may be missing, and a trigger may be one that nobody has heard of.

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{agents::Numbered, models::null_default};

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Automations {
    #[serde(deserialize_with = "null_default")]
    pub automations: Vec<Automation>,
    #[serde(deserialize_with = "null_default")]
    pub total_count: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Automation {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub enabled: Option<bool>,
    /// `personal` or `shared`.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    /// What starts it, as GitHub has it, because Oxel doesn't know every setting of it.
    #[serde(deserialize_with = "null_default")]
    pub triggers: Map<String, Value>,
    /// Only in the answer about one automation.
    #[serde(deserialize_with = "null_default")]
    pub prompt: String,
    #[serde(deserialize_with = "null_default")]
    pub tools: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub model: String,
    #[serde(deserialize_with = "null_default")]
    pub reasoning_effort: String,
    pub created_by: Option<Numbered>,
    pub updated_at: Option<String>,
}

impl Automation {
    pub fn is_on(&self) -> bool {
        self.enabled != Some(false)
    }

    pub fn is_shared(&self) -> bool {
        self.kind == "shared"
    }

    pub fn title(&self) -> &str {
        if self.name.trim().is_empty() { "Untitled automation" } else { &self.name }
    }
}

/// A kind of trigger, with a description of its settings.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TriggerKind {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    #[serde(deserialize_with = "null_default")]
    pub fields: Vec<TriggerField>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TriggerField {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub label: String,
    #[serde(deserialize_with = "null_default")]
    pub required: bool,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    #[serde(deserialize_with = "null_default")]
    pub schema: Schema,
}

/// The part of a JSON schema that GitHub uses here.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Schema {
    /// `string`, `integer` or `array`.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(rename = "enum", deserialize_with = "null_default")]
    pub options: Vec<Value>,
    pub items: Option<Box<Schema>>,
    pub minimum: Option<i64>,
    pub maximum: Option<i64>,
}

/// The tools that an automation can have.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ToolCatalog {
    #[serde(deserialize_with = "null_default")]
    pub tool_groups: Vec<ToolGroup>,
    #[serde(deserialize_with = "null_default")]
    pub mcp_servers: Vec<McpServer>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ToolGroup {
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub tools: Vec<Tool>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Tool {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    /// `read` or `write`.
    pub scope: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct McpServer {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub tools: Vec<Tool>,
    /// Everything the server has can be allowed at once.
    #[serde(deserialize_with = "null_default")]
    pub supports_wildcard: bool,
}

/// What the repository allows.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Configuration {
    pub automations_enabled: Option<bool>,
    pub can_manage_automations: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Revisions {
    #[serde(deserialize_with = "null_default")]
    pub revisions: Vec<Revision>,
}

/// An automation as it was after one change.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Revision {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub revision_number: u64,
    /// `created`, `edited`, `enabled`, `disabled`, `deleted`, `rolled_back` or `unknown`.
    #[serde(deserialize_with = "null_default")]
    pub change_type: String,
    pub editor: Option<Numbered>,
    #[serde(deserialize_with = "null_default")]
    pub changed_at: String,
    pub snapshot: Option<Automation>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_github_documents_and_less() {
        let one: Automation = serde_json::from_str(
            r#"{"id":"a1","name":"Issue triage","enabled":false,"type":"shared","triggers":{"issue_opened":{"query":
                "is:open"},"moon_rises":{}},"prompt":"Look","tools":["github/issue_read"],"model":"gpt-6-sol",
                "created_by":{"id":1},"updated_at":"2026-12-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert!(!one.is_on() && one.is_shared());
        assert_eq!((one.triggers.len(), one.created_by.as_ref().unwrap().id), (2, 1));

        let bare: Automation = serde_json::from_str(r#"{"id":"b2","name":null,"triggers":null,"tools":null}"#).unwrap();
        assert_eq!((bare.title(), bare.is_on(), bare.is_shared()), ("Untitled automation", true, false));

        let field: TriggerField = serde_json::from_str(
            r#"{"id":"cadence","label":"Runs","required":true,"schema":{"type":"array","items":{"type":"string",
                "enum":["hourly","daily"]},"minItems":1}}"#,
        )
        .unwrap();
        assert_eq!(field.schema.items.unwrap().options.len(), 2);
    }
}
