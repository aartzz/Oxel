//! The views and fields of a project, as github.com changes them.

use serde_json::{Value, json};

use super::{DemoField, DemoIteration, DemoOption, DemoProject, DemoProjects, DemoValue, DemoView};

type Reply = (u16, Value);

fn done(name: &str, inner: Value) -> Reply {
    (200, json!({ "data": { name: inner } }))
}

fn refused(message: &str) -> Reply {
    (200, json!({ "errors": [{ "type": "UNPROCESSABLE", "message": message }] }))
}

fn missing() -> Reply {
    (200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Could not resolve to a node" }] }))
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

pub(super) fn field_now(all: &DemoProjects, id: &str) -> Reply {
    let field = all.projects.iter().find_map(|p| {
        let project = super::project_json(p);
        project["fields"]["nodes"].as_array()?.iter().find(|f| f["id"].as_str() == Some(id)).cloned()
    });
    (200, json!({ "data": { "node": field } }))
}

/// GitHub replaces the options. One that comes without its id is new, and the values of the old one go.
fn options(input: &Value, field: &str, old: &[DemoOption], next: &mut u64) -> Result<Vec<DemoOption>, Reply> {
    let mut out: Vec<DemoOption> = vec![];
    for one in input.as_array().into_iter().flatten() {
        let name = text(&one["name"]);
        if name.trim().is_empty() {
            return Err(refused("Option name can't be blank"));
        }
        if out.iter().any(|o| o.name.eq_ignore_ascii_case(&name)) {
            return Err(refused("Option names must be unique"));
        }
        if !one["description"].is_string() || !one["color"].is_string() {
            return Err(refused("Expected value to not be null"));
        }
        let id = match one["id"].as_str() {
            Some(id) if old.iter().any(|o| o.id == id) => id.to_string(),
            Some(_) => return Err(refused("The single select option Id does not belong to the field")),
            None => {
                *next += 1;
                format!("OPT_{field}_{next}")
            }
        };
        let description = Some(text(&one["description"]));
        out.push(DemoOption { id, name, color: text(&one["color"]), description });
    }
    if out.is_empty() { Err(refused("At least one option is required")) } else { Ok(out) }
}

fn iterations(input: &Value, field: &str, next: &mut u64) -> Vec<DemoIteration> {
    let list = input["iterations"].as_array().into_iter().flatten();
    list.map(|one| {
        let id = one["id"].as_str().map_or_else(
            || {
                *next += 1;
                format!("ITER_{field}_{next}")
            },
            String::from,
        );
        let duration = one["duration"].as_u64().unwrap_or(14) as u32;
        DemoIteration { id, title: text(&one["title"]), start_date: text(&one["startDate"]), duration }
    })
    .collect()
}

/// Splits off the iterations that are over.
fn by_end(all: Vec<DemoIteration>, completed: &[DemoIteration]) -> (Vec<DemoIteration>, Vec<DemoIteration>) {
    all.into_iter().partition(|i| completed.iter().any(|c| c.id == i.id))
}

fn forget(project: &mut DemoProject, field: &str) {
    let Some(at) = project.fields.iter().find(|f| f.id == field) else { return };
    let options: Vec<&str> = at.options.iter().map(|o| o.id.as_str()).collect();
    let iterations: Vec<&str> = at.iterations.iter().chain(&at.completed).map(|i| i.id.as_str()).collect();
    for item in &mut project.items {
        let gone = match item.values.get_mut(field) {
            Some(DemoValue::SingleSelect(id)) => !options.contains(&id.as_str()),
            Some(DemoValue::Iteration(id)) => !iterations.contains(&id.as_str()),
            Some(DemoValue::MultiSelect(ids)) => {
                ids.retain(|id| options.contains(&id.as_str()));
                ids.is_empty()
            }
            _ => false,
        };
        if gone {
            item.values.remove(field);
        }
    }
}

pub(super) fn handle(all: &mut DemoProjects, query: &str, input: &Value) -> Option<Reply> {
    let called = |name: &str| query.contains(&format!("{name}("));
    let name = input["name"].as_str();
    if called("createProjectV2View") {
        let project = all.projects.iter_mut().find(|p| Some(p.id.as_str()) == input["projectId"].as_str());
        let Some(project) = project else { return Some(missing()) };
        let name = name.unwrap_or_default();
        if name.trim().is_empty() {
            return Some(refused("Name can't be blank"));
        }
        all.next_id += 1;
        let id = format!("PVV_NEW_{}", all.next_id);
        let fields = &input["configuration"]["visibleFieldIds"];
        let fields = match fields.as_array() {
            Some(list) => list.iter().map(text).collect(),
            None => project.fields.iter().take(3).map(|f| f.id.clone()).collect(),
        };
        project.views.push(DemoView {
            id: id.clone(),
            number: project.views.iter().map(|v| v.number).max().unwrap_or(0) + 1,
            name: name.into(),
            layout: text(&input["layout"]),
            filter: None,
            fields,
            group_by: vec![],
            columns_by: vec![],
            sort_by: vec![],
        });
        return Some(done("createProjectV2View", json!({ "projectV2View": { "id": id } })));
    }
    if called("updateProjectV2View") || called("deleteProjectV2View") {
        let id = input["viewId"].as_str().unwrap_or_default();
        let Some(project) = all.projects.iter_mut().find(|p| p.views.iter().any(|v| v.id == id)) else {
            return Some(missing());
        };
        if called("deleteProjectV2View") {
            if project.views.len() == 1 {
                return Some(refused("Cannot delete the last view of a project"));
            }
            project.views.retain(|v| v.id != id);
            return Some(done("deleteProjectV2View", json!({ "clientMutationId": null })));
        }
        if name.is_some_and(|n| n.trim().is_empty()) {
            return Some(refused("Name can't be blank"));
        }
        let view = project.views.iter_mut().find(|v| v.id == id)?;
        if let Some(name) = name {
            view.name = name.into();
        }
        if let Some(layout) = input["layout"].as_str() {
            view.layout = layout.into();
        }
        if let Some(filter) = input["filter"].as_str() {
            view.filter = (!filter.is_empty()).then(|| filter.into());
        }
        if let Some(fields) = input["configuration"]["visibleFieldIds"].as_array() {
            view.fields = fields.iter().map(text).collect();
        }
        return Some(done("updateProjectV2View", json!({ "clientMutationId": null })));
    }
    if called("createProjectV2Field") {
        let project = all.projects.iter_mut().find(|p| Some(p.id.as_str()) == input["projectId"].as_str());
        let Some(project) = project else { return Some(missing()) };
        let name = name.unwrap_or_default().trim().to_string();
        if name.is_empty() || project.fields.iter().any(|f| f.name.eq_ignore_ascii_case(&name)) {
            return Some(refused("Name has already been taken"));
        }
        all.next_id += 1;
        let id = format!("F_NEW_{}", all.next_id);
        let data_type = text(&input["dataType"]);
        let given = match data_type.as_str() {
            "SINGLE_SELECT" => options(&input["singleSelectOptions"], &id, &[], &mut all.next_id),
            "MULTI_SELECT" => options(&input["multiSelectOptions"], &id, &[], &mut all.next_id),
            _ => Ok(vec![]),
        };
        let options = match given {
            Ok(options) => options,
            Err(reply) => return Some(reply),
        };
        let iterations = iterations(&input["iterationConfiguration"], &id, &mut all.next_id);
        project.fields.push(DemoField { id, name, data_type, options, iterations, completed: vec![] });
        return Some(done("createProjectV2Field", json!({ "clientMutationId": null })));
    }
    if called("updateProjectV2Field") || called("deleteProjectV2Field") {
        let id = input["fieldId"].as_str().unwrap_or_default();
        let Some(project) = all.projects.iter_mut().find(|p| p.fields.iter().any(|f| f.id == id)) else {
            return Some(missing());
        };
        if called("deleteProjectV2Field") {
            project.fields.retain(|f| f.id != id);
            for item in &mut project.items {
                item.values.remove(id);
            }
            for view in &mut project.views {
                view.sort_by.retain(|(f, _)| f != id);
                for list in [&mut view.fields, &mut view.group_by, &mut view.columns_by] {
                    list.retain(|f| f != id);
                }
            }
            return Some(done("deleteProjectV2Field", json!({ "clientMutationId": null })));
        }
        if let Some(name) = name
            && (name.trim().is_empty()
                || project.fields.iter().any(|f| f.id != id && f.name.eq_ignore_ascii_case(name)))
        {
            return Some(refused("Name has already been taken"));
        }
        let field = project.fields.iter_mut().find(|f| f.id == id)?;
        if let Some(name) = name {
            field.name = name.into();
        }
        let given = [&input["singleSelectOptions"], &input["multiSelectOptions"]].into_iter().find(|v| v.is_array());
        if let Some(given) = given {
            match options(given, id, &field.options, &mut all.next_id) {
                Ok(options) => field.options = options,
                Err(reply) => return Some(reply),
            }
        }
        if input["iterationConfiguration"].is_object() {
            let list = iterations(&input["iterationConfiguration"], id, &mut all.next_id);
            (field.completed, field.iterations) = by_end(list, &field.completed);
        }
        forget(project, id);
        return Some(done("updateProjectV2Field", json!({ "clientMutationId": null })));
    }
    None
}
