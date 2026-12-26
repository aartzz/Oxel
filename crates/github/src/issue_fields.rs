//! The fields and the status that an organization or repository gives its issues.

use serde::Deserialize;

use crate::{
    graph::Nodes,
    models::null_default,
    projects::{Choice, Field, FieldRef, FieldValue, InProject},
};

/// The status is no field of GitHub's. Here it is one with this id, so both are drawn the same way.
pub const STATUS: &str = "status";

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct IssueFieldsAnswer {
    pub repository: Option<FieldsRepo>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FieldsRepo {
    issue_fields: Option<Nodes<Definition>>,
    planning_statuses: Option<Nodes<Status>>,
    issue: Option<OfIssue>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
struct Definition {
    #[serde(rename = "__typename", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    id: String,
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    options: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
struct Status {
    #[serde(deserialize_with = "null_default")]
    id: String,
    #[serde(deserialize_with = "null_default")]
    name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct OfIssue {
    #[serde(deserialize_with = "null_default")]
    viewer_can_set_fields: bool,
    #[serde(deserialize_with = "null_default")]
    viewer_can_set_status: bool,
    status: Option<Status>,
    issue_field_values: Option<Nodes<FieldValue>>,
}

/// An issue's fields, in the same shape as those of a project.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IssueFields {
    /// With whether the user may change it.
    pub fields: Vec<(Field, bool)>,
    pub values: InProject,
}

impl IssueFieldsAnswer {
    /// `None` if the repository has neither fields nor statuses. `item` is what the values are filed under.
    pub fn read(self, item: &str) -> Option<IssueFields> {
        let repo = self.repository?;
        let issue = repo.issue?;
        let mut fields = vec![];
        let mut values = issue.issue_field_values.unwrap_or_default();
        let gray =
            |status: Status| Choice { id: status.id, name: status.name, color: "GRAY".into(), description: None };
        let statuses: Vec<_> = repo.planning_statuses.into_iter().flat_map(|s| s.nodes).flatten().map(gray).collect();
        if !statuses.is_empty() {
            let field = Field {
                id: STATUS.into(),
                name: "Status".into(),
                data_type: "SINGLE_SELECT".into(),
                options: statuses,
                ..Default::default()
            };
            fields.push((field, issue.viewer_can_set_status));
        }
        if let Some(status) = issue.status {
            values.nodes.push(Some(FieldValue {
                kind: "IssueFieldSingleSelectValue".into(),
                field: Some(FieldRef { id: STATUS.into(), ..Default::default() }),
                option_id: Some(status.id),
                name: Some(status.name),
                color: Some("GRAY".into()),
                ..Default::default()
            }));
        }
        for field in repo.issue_fields.into_iter().flat_map(|f| f.nodes).flatten() {
            let data_type = match field.kind.as_str() {
                "IssueFieldText" => "TEXT",
                "IssueFieldNumber" => "NUMBER",
                "IssueFieldDate" => "DATE",
                "IssueFieldSingleSelect" => "SINGLE_SELECT",
                "IssueFieldMultiSelect" => "MULTI_SELECT",
                // A kind that GitHub adds later.
                _ => continue,
            };
            let field = Field {
                id: field.id,
                name: field.name,
                data_type: data_type.into(),
                is_issue_field: true,
                options: field.options,
                ..Default::default()
            };
            fields.push((field, issue.viewer_can_set_fields));
        }
        let values = InProject { id: item.into(), field_values: values, ..Default::default() };
        (!fields.is_empty()).then_some(IssueFields { fields, values })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::Value;
    use serde_json::json;

    #[test]
    fn fields_and_status_read_alike_and_unknown_kinds_are_left_out() {
        let answer: IssueFieldsAnswer = serde_json::from_value(json!({ "repository": {
            "issueFields": { "nodes": [
                { "__typename": "IssueFieldNumber", "id": "F1", "name": "Effort" },
                { "__typename": "IssueFieldSmell", "id": "F2", "name": "Smell" },
                null,
            ] },
            "planningStatuses": { "nodes": [{ "id": "S1", "name": "Ready" }] },
            "issue": {
                "viewerCanSetFields": true,
                "status": { "id": "S1", "name": "Ready" },
                "issueFieldValues": { "nodes": [
                    { "__typename": "IssueFieldNumberValue", "number": 3.0, "field": { "id": "F1" } },
                ] },
            },
        } }))
        .unwrap();
        let fields = answer.read("issue").unwrap();
        let names: Vec<_> = fields.fields.iter().map(|(field, may)| (field.name.as_str(), *may)).collect();
        assert_eq!(names, [("Status", false), ("Effort", true)]);
        assert_eq!(fields.values.value("F1"), Some(Value::Number(3.0)));
        let status = Value::Choice { id: "S1".into(), name: "Ready".into(), color: "GRAY".into() };
        assert_eq!(fields.values.value(STATUS), Some(status));
    }

    #[test]
    fn a_repository_without_any_has_none() {
        let answer = json!({ "repository": { "issueFields": null, "planningStatuses": null, "issue": {} } });
        assert_eq!(serde_json::from_value::<IssueFieldsAnswer>(answer).unwrap().read("issue"), None);
    }

    #[test]
    fn nulls_default_in_issue_fields() {
        let answer = json!({ "repository": {
            "planningStatuses": { "nodes": [{ "id": null, "name": null }] },
            "issueFields": { "nodes": [{ "__typename": null, "id": null, "name": null, "options": null }] },
            "issue": { "viewerCanSetFields": null, "viewerCanSetStatus": null, "issueFieldValues": { "nodes": null } }
        } });
        let parsed: IssueFieldsAnswer = serde_json::from_value(answer).unwrap();
        assert!(parsed.read("issue").is_some());
    }
}
