//! Changes to how a project is set up: its views and its fields.

use github::{
    ApiError, Client,
    projects::{Choice, Iteration},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{items_nodes_mut, items_prefix, project};
use crate::patch::Pages;

/// What a new option, iteration, view or field is called until GitHub gives it an id.
pub const PENDING: &str = "pending:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewChange {
    /// Also a copy of another view. GitHub takes no sorting or grouping.
    New {
        name: String,
        layout: String,
        fields: Vec<String>,
        filter: Option<String>,
    },
    /// Only what is `Some` changes.
    Edit {
        view: String,
        name: Option<String>,
        layout: Option<String>,
        filter: Option<String>,
        fields: Option<Vec<String>>,
    },
    Delete {
        view: String,
        name: String,
    },
}

/// The choices of a field: what the user started with, and what they made of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Values {
    Options { before: Vec<Choice>, after: Vec<Choice> },
    Iterations { before: Vec<Iteration>, after: Vec<Iteration> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldChange {
    New {
        name: String,
        data_type: String,
        options: Vec<Choice>,
        iterations: Vec<Iteration>,
    },
    Edit {
        field: String,
        name: String,
        /// `TEXT`, `SINGLE_SELECT` and so on.
        data_type: String,
        values: Option<Values>,
    },
    Delete {
        field: String,
        name: String,
    },
}

fn views_mut(doc: &mut Value) -> Option<&mut Vec<Value>> {
    doc.pointer_mut("/repositoryOwner/projectV2/views/nodes")?.as_array_mut()
}

fn fields_mut(doc: &mut Value) -> Option<&mut Vec<Value>> {
    doc.pointer_mut("/repositoryOwner/projectV2/fields/nodes")?.as_array_mut()
}

fn by_id<'a>(nodes: &'a mut [Value], id: &str) -> Option<&'a mut Value> {
    nodes.iter_mut().find(|n| n["id"].as_str() == Some(id))
}

fn ids(list: &[String]) -> Value {
    json!({ "nodes": list.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() })
}

fn mutation(client: &Client, name: &str, returns: &str, input: &Value) -> Result<Value, ApiError> {
    let kind = format!("{}{}Input", name[..1].to_ascii_uppercase(), &name[1..]);
    let query = format!("mutation($input: {kind}!) {{ {name}(input: $input) {{ {returns} }} }}");
    client.graphql::<Value>(&query, json!({ "input": input }))
}

impl ViewChange {
    pub(super) fn repeatable(&self) -> bool {
        !matches!(self, Self::New { .. })
    }

    pub(super) fn apply(&self, pages: &mut Pages, owner: &str, number: u64) -> store::Result<()> {
        pages.patch(&project(owner, number), |doc| {
            let Some(views) = views_mut(doc) else { return };
            match self {
                Self::New { name, layout, fields, filter } => {
                    let id = format!("{PENDING}{name}");
                    if by_id(views, &id).is_some() {
                        return;
                    }
                    let last = views.iter().filter_map(|v| v["number"].as_u64()).max().unwrap_or(0);
                    views.push(json!({
                        "id": id, "number": last + 1, "name": name, "layout": layout, "filter": filter,
                        "fields": ids(fields),
                        "groupByFields": ids(&[]), "verticalGroupByFields": ids(&[]), "sortByFields": ids(&[]),
                    }));
                }
                Self::Edit { view, name, layout, filter, fields } => {
                    let Some(node) = by_id(views, view) else { return };
                    for (key, value) in [("name", name), ("layout", layout), ("filter", filter)] {
                        if let Some(value) = value {
                            node[key] = json!(value);
                        }
                    }
                    if let Some(fields) = fields {
                        node["fields"] = ids(fields);
                    }
                }
                Self::Delete { view, .. } => views.retain(|v| v["id"].as_str() != Some(view)),
            }
        })
    }

    pub(super) fn send(&self, project_id: &str, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::New { name, layout, fields, filter } => {
                let mut input = json!({ "projectId": project_id, "name": name, "layout": layout });
                if !fields.is_empty() {
                    input["configuration"] = json!({ "visibleFieldIds": fields });
                }
                let reply = mutation(client, "createProjectV2View", "projectV2View { id }", &input)?;
                let id = reply.pointer("/createProjectV2View/projectV2View/id").and_then(Value::as_str);
                if let (Some(id), Some(filter)) = (id, filter.as_ref().filter(|f| !f.trim().is_empty())) {
                    let input = json!({ "viewId": id, "filter": filter });
                    // The view is there by now. Failing here would offer to make it a second time.
                    let _ = mutation(client, "updateProjectV2View", "clientMutationId", &input);
                }
                Ok(())
            }
            Self::Edit { view, name, layout, filter, fields } => {
                let mut input = json!({ "viewId": view });
                for (key, value) in [("name", name), ("layout", layout), ("filter", filter)] {
                    if let Some(value) = value {
                        input[key] = json!(value);
                    }
                }
                if let Some(fields) = fields {
                    input["configuration"] = json!({ "visibleFieldIds": fields });
                }
                mutation(client, "updateProjectV2View", "clientMutationId", &input).map(drop)
            }
            Self::Delete { view, .. } => {
                mutation(client, "deleteProjectV2View", "clientMutationId", &json!({ "viewId": view })).map(drop)
            }
        }
    }
}

/// An id GitHub knows, or none for something new.
fn known(id: &str) -> Option<&str> {
    (!id.is_empty() && !id.starts_with(PENDING)).then_some(id)
}

/// Every option goes along with its id. One that is missing, or has lost its id, is deleted by GitHub
/// together with the values items had from it.
fn options_input(options: &[Choice]) -> Value {
    options
        .iter()
        .map(|o| {
            let mut one = json!({
                "name": o.name,
                "color": if o.color.is_empty() { "GRAY" } else { o.color.as_str() },
                "description": o.description.as_deref().unwrap_or_default(),
            });
            if let Some(id) = known(&o.id) {
                one["id"] = json!(id);
            }
            one
        })
        .collect()
}

fn iterations_input(iterations: &[Iteration]) -> Value {
    let mut sorted = iterations.to_vec();
    sorted.sort_by(|a, b| a.start_date.cmp(&b.start_date));
    let list: Vec<Value> = sorted
        .iter()
        .map(|i| {
            let mut one = json!({ "title": i.title, "startDate": i.start_date, "duration": i.duration });
            if let Some(id) = known(&i.id) {
                one["id"] = json!(id);
            }
            one
        })
        .collect();
    json!({
        "startDate": sorted.first().map_or("", |i| i.start_date.as_str()),
        "duration": sorted.last().map_or(14, |i| i.duration),
        "iterations": list,
    })
}

const FIELD_NOW: &str = "\
query ProjectFieldNow($id: ID!) {
  node(id: $id) {
    ... on ProjectV2SingleSelectField { options { id name color description } }
    ... on ProjectV2MultiSelectField { multiSelectOptions { id name color description } }
    ... on ProjectV2IterationField {
      configuration {
        iterations { id title startDate duration }
        completedIterations { id title startDate duration }
      }
    }
  }
}";

#[derive(PartialEq)]
enum Now {
    /// As the user saw it.
    Same,
    /// This very change went through before, only its answer got lost.
    Done,
    Differs(String, String),
}

fn compare<T>(now: &[T], before: &[T], after: &[T], same: impl Fn(&T, &T) -> bool, id: impl Fn(&T) -> &str) -> Now
where
    T: Named,
{
    let all = |a: &[T], b: &[T], ids: bool| {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| same(a, b) && (id(a) == id(b) || !ids && known(id(b)).is_none()))
    };
    if all(now, before, true) {
        Now::Same
    } else if all(now, after, false) {
        Now::Done
    } else {
        let names = |list: &[T]| list.iter().map(Named::name).collect::<Vec<_>>().join(", ");
        Now::Differs(names(now), names(after))
    }
}

trait Named {
    fn name(&self) -> String;
}

impl Named for Choice {
    fn name(&self) -> String {
        self.name.clone()
    }
}

impl Named for Iteration {
    fn name(&self) -> String {
        format!("{} from {}", self.title, self.start_date)
    }
}

fn by_start(list: &[Iteration]) -> Vec<Iteration> {
    let mut list = list.to_vec();
    list.sort_by(|a, b| a.start_date.cmp(&b.start_date));
    list
}

impl Values {
    /// Looks at the field once more. An update replaces all values, so what somebody else added since
    /// would be gone, and with it the values of their items.
    fn now(&self, field: &str, client: &Client) -> Result<Now, ApiError> {
        let answer: Value = client.graphql(FIELD_NOW, json!({ "id": field }))?;
        let node = answer.get("node").filter(|n| !n.is_null()).ok_or(ApiError::NotFound)?;
        Ok(match self {
            Self::Options { before, after } => {
                let list = if node["options"].is_array() { &node["options"] } else { &node["multiSelectOptions"] };
                let now: Vec<Choice> = serde_json::from_value(list.clone())?;
                let words = |o: &Choice| o.description.clone().unwrap_or_default();
                let same = |a: &Choice, b: &Choice| (&a.name, &a.color, words(a)) == (&b.name, &b.color, words(b));
                compare(&now, before, after, same, |o| &o.id)
            }
            Self::Iterations { before, after } => {
                let part = |name: &str| -> Result<Vec<Iteration>, ApiError> {
                    Ok(serde_json::from_value(node["configuration"][name].clone())?)
                };
                let now = by_start(&[part("completedIterations")?, part("iterations")?].concat());
                let same = |a: &Iteration, b: &Iteration| {
                    (&a.title, &a.start_date, a.duration) == (&b.title, &b.start_date, b.duration)
                };
                compare(&now, &by_start(before), &by_start(after), same, |i| &i.id)
            }
        })
    }

    fn write(&self, node: &mut Value, multi: bool) {
        match self {
            Self::Options { after, .. } => {
                node[if multi { "multiSelectOptions" } else { "options" }] = json!(named(after));
            }
            Self::Iterations { after, .. } => {
                // Which ones are over stays as it was. GitHub's answer sorts out the rest.
                let over: Vec<String> = node["configuration"]["completedIterations"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|i| i["id"].as_str().map(String::from))
                    .collect();
                let list = by_start(after).into_iter().map(|mut i| {
                    if i.id.is_empty() {
                        i.id = format!("{PENDING}{}", i.title);
                    }
                    i
                });
                let (done, open): (Vec<_>, Vec<_>) = list.partition(|i| over.contains(&i.id));
                node["configuration"] = json!({ "iterations": open, "completedIterations": done });
            }
        }
    }
}

/// Options that are new get an id to tell them apart by.
fn named(options: &[Choice]) -> Vec<Choice> {
    let mut options = options.to_vec();
    for option in options.iter_mut().filter(|o| o.id.is_empty()) {
        option.id = format!("{PENDING}{}", option.name);
    }
    options
}

fn drop_or_rename(item: &mut Value, field: &str, values: &Values) {
    let Some(nodes) = item.pointer_mut("/fieldValues/nodes").and_then(Value::as_array_mut) else { return };
    let of = |v: &Value| v["field"]["id"].as_str() == Some(field);
    match values {
        Values::Options { after, .. } => {
            let find = |id: &Value| after.iter().find(|o| Some(o.id.as_str()) == id.as_str());
            nodes.retain(|v| !of(v) || !v["optionId"].is_string() || find(&v["optionId"]).is_some());
            for value in nodes.iter_mut().filter(|v| of(v)) {
                if let Some(option) = find(&value["optionId"]) {
                    value["name"] = json!(option.name);
                    value["color"] = json!(option.color);
                }
                if let Some(chosen) = value["options"].as_array_mut() {
                    chosen.retain(|c| find(&c["id"]).is_some());
                    for one in chosen {
                        if let Some(option) = find(&one["id"]) {
                            one["name"] = json!(option.name);
                            one["color"] = json!(option.color);
                        }
                    }
                }
            }
        }
        Values::Iterations { after, .. } => {
            let find = |id: &Value| after.iter().find(|i| Some(i.id.as_str()) == id.as_str());
            nodes.retain(|v| !of(v) || find(&v["iterationId"]).is_some());
            for value in nodes.iter_mut().filter(|v| of(v)) {
                if let Some(iteration) = find(&value["iterationId"]) {
                    value["title"] = json!(iteration.title);
                    value["startDate"] = json!(iteration.start_date);
                    value["duration"] = json!(iteration.duration);
                }
            }
        }
    }
}

impl FieldChange {
    pub(super) fn repeatable(&self) -> bool {
        !matches!(self, Self::New { .. })
    }

    /// Whether items lose or change values by it.
    pub(super) fn changes_items(&self) -> bool {
        matches!(self, Self::Delete { .. } | Self::Edit { values: Some(_), .. })
    }

    pub(super) fn apply(&self, pages: &mut Pages, owner: &str, number: u64) -> store::Result<()> {
        pages.patch(&project(owner, number), |doc| {
            if let Self::Delete { field, .. } = self {
                for view in views_mut(doc).into_iter().flatten() {
                    for list in ["fields", "groupByFields", "verticalGroupByFields"] {
                        if let Some(nodes) = view[list]["nodes"].as_array_mut() {
                            nodes.retain(|f| f["id"].as_str() != Some(field));
                        }
                    }
                    if let Some(nodes) = view["sortByFields"]["nodes"].as_array_mut() {
                        nodes.retain(|s| s["field"]["id"].as_str() != Some(field));
                    }
                }
            }
            let Some(fields) = fields_mut(doc) else { return };
            match self {
                Self::New { name, data_type, options, iterations } => {
                    let id = format!("{PENDING}{name}");
                    if by_id(fields, &id).is_some() {
                        return;
                    }
                    let mut node = json!({ "id": id, "name": name, "dataType": data_type, "isIssueField": false });
                    match data_type.as_str() {
                        "SINGLE_SELECT" => node["options"] = json!(named(options)),
                        "MULTI_SELECT" => node["multiSelectOptions"] = json!(named(options)),
                        "ITERATION" => {
                            node["configuration"] = json!({ "iterations": iterations, "completedIterations": [] });
                        }
                        _ => {}
                    }
                    fields.push(node);
                }
                Self::Edit { field, name, data_type, values } => {
                    let Some(node) = by_id(fields, field) else { return };
                    node["name"] = json!(name);
                    if let Some(values) = values {
                        values.write(node, data_type == "MULTI_SELECT");
                    }
                }
                Self::Delete { field, .. } => fields.retain(|f| f["id"].as_str() != Some(field)),
            }
        })?;
        if !self.changes_items() {
            return Ok(());
        }
        pages.patch_under(&items_prefix(owner, number), |_key, doc| {
            for item in items_nodes_mut(doc).into_iter().flatten() {
                match self {
                    Self::Delete { field, .. } => super::clear_field_value(item, field),
                    Self::Edit { field, values: Some(values), .. } => drop_or_rename(item, field, values),
                    _ => {}
                }
            }
        })
    }

    pub(super) fn send(&self, project_id: &str, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::New { name, data_type, options, iterations } => {
                let mut input = json!({ "projectId": project_id, "name": name, "dataType": data_type });
                match data_type.as_str() {
                    "SINGLE_SELECT" => input["singleSelectOptions"] = options_input(options),
                    "MULTI_SELECT" => input["multiSelectOptions"] = options_input(options),
                    "ITERATION" => input["iterationConfiguration"] = iterations_input(iterations),
                    _ => {}
                }
                mutation(client, "createProjectV2Field", "clientMutationId", &input).map(drop)
            }
            Self::Edit { field, name, data_type, values } => {
                let mut input = json!({ "fieldId": field, "name": name });
                if let Some(values) = values {
                    match values.now(field, client)? {
                        Now::Same => match values {
                            Values::Options { after, .. } if data_type == "MULTI_SELECT" => {
                                input["multiSelectOptions"] = options_input(after);
                            }
                            Values::Options { after, .. } => input["singleSelectOptions"] = options_input(after),
                            Values::Iterations { after, .. } => {
                                input["iterationConfiguration"] = iterations_input(after);
                            }
                        },
                        Now::Done => {}
                        Now::Differs(theirs, yours) => {
                            return Err(ApiError::Status {
                                status: 409,
                                message: format!(
                                    "somebody else changed it meanwhile, so nothing was sent. \
                                     On GitHub: {theirs}. Yours: {yours}"
                                ),
                            });
                        }
                    }
                }
                mutation(client, "updateProjectV2Field", "clientMutationId", &input).map(drop)
            }
            Self::Delete { field, .. } => {
                mutation(client, "deleteProjectV2Field", "clientMutationId", &json!({ "fieldId": field })).map(drop)
            }
        }
    }
}
