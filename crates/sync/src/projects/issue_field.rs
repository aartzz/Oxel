//! Fields that belong to the issues. A project only shows them: they are changed on the issue, and every
//! saved project that has the field and the issue shows the new value.

use github::projects::{Field, ProjectAnswer};
use serde_json::{Value, json};
use store::Store;

use super::{NewValue, clear_field_value, items_nodes_mut, items_prefix, recent_items, set_field_value};
use crate::{Want, patch::Pages};

/// Saved projects that show the issues' field `id`: owner, number and the project's name for the field.
fn showing(account: u64, store: &Store, id: &str) -> Vec<(String, u64, Field)> {
    let saved = store.pages_under(account, "graphql:Project:").unwrap_or_default();
    saved
        .iter()
        .filter(|page| page.page.body.contains(id))
        .filter_map(|page| {
            let vars: Value = serde_json::from_str(page.key.strip_prefix("graphql:Project:")?).ok()?;
            let project = serde_json::from_str::<ProjectAnswer>(&page.page.body).ok()?.owner?.project_v2?;
            let field = project.fields.into_iter().find(|f| f.issue_field.as_deref() == Some(id))?;
            Some((vars["owner"].as_str()?.to_string(), vars["number"].as_u64()?, field))
        })
        .collect()
}

pub(crate) fn set_on_issue(
    pages: &mut Pages,
    (repo, number): (&str, u64),
    id: &str,
    value: Option<&NewValue>,
) -> store::Result<()> {
    if !pages.may_patch_under("graphql:ProjectItems:") {
        return Ok(());
    }
    for (owner, project, field) in showing(pages.account, pages.store, id) {
        let value = value.and_then(|value| value_json(&field, value));
        pages.patch_under(&items_prefix(&owner, project), |_, doc| {
            for item in items_nodes_mut(doc).into_iter().flatten() {
                let content = &item["content"];
                let here = content["repository"]["nameWithOwner"].as_str();
                if content["number"] != number || !here.is_some_and(|here| here.eq_ignore_ascii_case(repo)) {
                    continue;
                }
                match &value {
                    Some(value) => set_field_value(item, &field.id, value.clone()),
                    None => clear_field_value(item, &field.id),
                }
            }
        })?;
    }
    Ok(())
}

/// Items of projects to ask for again once an issue's field was changed, or was refused.
pub(crate) fn touched_by_issue(account: u64, store: &Store, id: &str) -> Vec<Want> {
    let projects = showing(account, store, id);
    projects.iter().flat_map(|(owner, number, _)| recent_items(account, store, owner, *number)).collect()
}

/// The value as GitHub answers it among a project's items.
fn value_json(field: &Field, value: &NewValue) -> Option<Value> {
    let option = |id: &String| {
        let known = field.options.iter().find(|o| o.id == *id);
        let (name, color) = known.map_or(("", "GRAY"), |o| (o.name.as_str(), o.color.as_str()));
        json!({ "id": id, "name": name, "color": color })
    };
    let (kind, inner) = match value {
        NewValue::Text(text) => ("Text", json!({ "textValue": text })),
        NewValue::Number(text) => ("Number", json!({ "numberValue": text.trim().parse::<f64>().ok() })),
        NewValue::Date(date) => ("Date", json!({ "dateValue": date })),
        NewValue::Choice(id) => {
            let option = option(id);
            ("SingleSelect", json!({ "optionId": id, "name": option["name"], "color": option["color"] }))
        }
        NewValue::Choices(ids) => ("MultiSelect", json!({ "options": ids.iter().map(option).collect::<Vec<_>>() })),
        // Only projects have those.
        NewValue::Iteration(_) => return None,
    };
    let mut inner = inner;
    inner["__typename"] = json!(format!("IssueField{kind}Value"));
    Some(json!({ "__typename": "ProjectV2ItemIssueFieldValue", "field": { "id": field.id }, "issueFieldValue": inner }))
}
