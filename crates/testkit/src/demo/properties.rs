use super::{DemoState, settings::check_admin};
use serde_json::{Value, json};

fn schema() -> Vec<Value> {
    let edit = "org_and_repo_actors";
    vec![
        json!({"property_name":"team","value_type":"string","description":"Who looks after this repository.",
            "values_editable_by":edit}),
        json!({"property_name":"stage","value_type":"single_select","allowed_values":["preview","stable"],
            "required":true,"default_value":"preview","values_editable_by":edit}),
        json!({"property_name":"platforms","value_type":"multi_select","allowed_values":["Mac","Linux","Windows"],
            "values_editable_by":edit}),
        json!({"property_name":"internal","value_type":"true_false","values_editable_by":"org_actors"}),
        json!({"property_name":"docs","value_type":"url","values_editable_by":edit}),
    ]
}

fn allowed(p: &Value, value: &Value) -> bool {
    if value.is_null() {
        return p["required"] != true || !p["default_value"].is_null();
    }
    let listed = |v: &Value| p["allowed_values"].as_array().is_some_and(|list| list.contains(v));
    match p["value_type"].as_str() {
        Some("single_select") => listed(value),
        Some("multi_select") => value.as_array().is_some_and(|list| list.iter().all(listed)),
        Some("true_false") => matches!(value.as_str(), Some("true" | "false")),
        Some("url") => value.as_str().is_some_and(|s| s.starts_with("https://") || s.starts_with("http://")),
        _ => value.is_string(),
    }
}

pub fn handle(st: &mut DemoState, (method, segs, _, body): (&str, &[&str], &str, &str)) -> Option<(u16, Value)> {
    let missing = (404, json!({"message":"Not Found"}));
    if let ("GET", ["orgs", owner, "properties", "schema"]) = (method, segs) {
        let org = st.repos.values().any(|r| r["owner"]["login"] == *owner && r["owner"]["type"] == "Organization");
        return Some(if org { (200, json!(schema())) } else { missing });
    }
    let ["repos", owner, name, "properties", "values"] = segs else { return None };
    let repo = format!("{owner}/{name}");
    if method == "PATCH"
        && let Err(no) = check_admin(st, &repo)
    {
        return Some(no);
    }
    let Some(info) = st.repos.get(&repo) else { return Some(missing) };
    if info["owner"]["type"] != "Organization" {
        return Some(if method == "GET" { (200, json!([])) } else { missing });
    }
    let values = st.properties.entry(repo).or_insert_with(|| {
        json!({"team":"core","internal":"true",
        "platforms":["Mac","Linux"]})
    });
    if method == "GET" {
        let rows: Vec<_> =
            values.as_object()?.iter().map(|(name, v)| json!({"property_name":name,"value":v})).collect();
        return Some((200, json!(rows)));
    }
    if method != "PATCH" {
        return None;
    }
    let bad = || Some((422, json!({"message":"This property value is not allowed."})));
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let Some(changes) = body["properties"].as_array() else { return bad() };
    let definitions = schema();
    let mut next = values.clone();
    for change in changes {
        let (Some(name), Some(value)) = (change["property_name"].as_str(), change.get("value")) else { return bad() };
        let Some(p) = definitions.iter().find(|p| p["property_name"] == name) else { return bad() };
        if p["values_editable_by"] == "org_actors" {
            return Some((403, json!({"message":"Only the organization can change this."})));
        }
        if value.to_string().contains("forbidden") || !allowed(p, value) {
            return bad();
        }
        if value.is_null() {
            next.as_object_mut()?.remove(name);
        } else {
            next[name] = value.clone();
        }
    }
    *values = next;
    Some((204, Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn organization_properties() {
        let mut st = super::super::data::build_state();
        super::super::repos::add_repos(&mut st);
        let mut get = |path: &str| handle(&mut st, ("GET", &path.split('/').collect::<Vec<_>>(), "", "")).unwrap();
        assert_eq!(get("orgs/mona-dev/properties/schema").0, 404);
        assert_eq!(get("repos/mona-dev/website/properties/values").1, json!([]));
        assert_eq!(get("orgs/moonbase/properties/schema").1.as_array().unwrap().len(), 5);
        let mut patch = |owner, name, value| {
            let body = json!({"properties":[{"property_name":"stage","value":value}]});
            handle(&mut st, ("PATCH", &["repos", owner, name, "properties", "values"], "", &body.to_string()))
                .unwrap()
                .0
        };
        assert_eq!(patch("acme", "rocket", json!("stable")), 403);
        assert_eq!(patch("moonbase", "cli", json!("bad")), 422);
        assert_eq!(patch("moonbase", "cli", json!("stable")), 204);
        assert_eq!(patch("moonbase", "cli", Value::Null), 204);
    }
}
