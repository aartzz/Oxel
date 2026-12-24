//! Agent suggestions and documents on the cold-start issue.

use std::sync::Mutex;

use serde_json::{Value, json};

use super::{DemoState, Recorded, data};

const ISSUE: &str = "I_acme_rocket_38";

pub fn documents(owner: &str, name: &str, number: &str) -> Value {
    if (owner, name, number) != ("acme", "rocket", "38") {
        return json!([]);
    }
    let docs = [
        ("plan", "Cold-start test plan", "## Rig 2\n\n- [x] Reproduce below -10°C\n- [ ] Repeat with the new stream"),
        (
            "generic",
            "Investigation notes",
            "The **flush** blocks polling for eight seconds. See #42 for the proposed fix.",
        ),
        (
            "embedded_html",
            "Rig results",
            "<table><tr><th>Stream</th><th>Stall</th></tr><tr><td>Polling</td><td>8 s</td></tr><tr><td>Async</td><td>None</td></tr></table>",
        ),
    ];
    Value::Array(
        docs.into_iter()
            .enumerate()
            .map(|(i, (kind, name, body))| {
                json!({
                    "id":3801+i, "number":i+1, "type":kind, "name":name, "body":body,
                    "description":"Cold-start telemetry", "creator":{"login":"ada","id":3},
                    "created_at":data::days_ago(3), "updated_at":data::days_ago(1),
                })
            })
            .collect(),
    )
}

pub struct Pending {
    row: Value,
    reference: Value,
}

pub fn pending() -> Vec<Pending> {
    let mut rows = vec![
        Pending {
            row: json!({"__typename":"PendingLabelSuggestion","rationale":"The stall affects the telemetry stream.",
                "label":{"id":"L_telemetry","name":"telemetry"}}),
            reference: json!({"kind":"LABEL","labelId":"L_telemetry"}),
        },
        Pending {
            row: json!({"__typename":"PendingTypeSuggestion","rationale":"Only the verification run remains.",
                "issueType":{"id":"IT_task","name":"Task"}}),
            reference: json!({"kind":"TYPE","issueTypeId":"IT_task"}),
        },
        Pending {
            row: json!({"__typename":"PendingCloseSuggestion","rationale":"The new smoothing path eliminated the stall on the rig.",
                "stateReason":"COMPLETED","duplicateOf":null}),
            reference: json!({"kind":"CLOSE"}),
        },
        Pending {
            row: json!({"__typename":"PendingAssigneeSuggestion","rationale":"Ada opened the streaming fix in #42.",
                "assignee":{"id":"U_3","login":"ada","avatarUrl":""}}),
            reference: json!({"kind":"ASSIGNEE","assigneeId":"U_3"}),
        },
    ];
    for (i, entry) in rows.iter_mut().enumerate() {
        entry.row["id"] = json!(format!("S_38_{i}"));
        entry.row["createdAt"] = json!(data::days_ago(1));
        entry.row["actor"] = if entry.reference["kind"] == "ASSIGNEE" {
            json!({"id":"B_99","login":"rocket-bot[bot]","avatarUrl":""})
        } else {
            json!({"id":"B_triage","login":"triage-bot","avatarUrl":""})
        };
    }
    rows
}

pub fn graphql(state: &Mutex<DemoState>, suggestions: &Mutex<Vec<Pending>>, rec: &Recorded) -> Option<Value> {
    if rec.method != "POST" || rec.path != "/graphql" || !rec.body.contains("Suggestions") {
        return None;
    }
    let request: Value = serde_json::from_str(&rec.body).ok()?;
    let mut st = state.lock().unwrap();
    st.user_for(rec.authorization.as_deref())?;
    handle(&mut st, &mut suggestions.lock().unwrap(), request["query"].as_str()?, &request["variables"])
}

fn handle(st: &mut DemoState, pending: &mut Vec<Pending>, query: &str, vars: &Value) -> Option<Value> {
    let label = st.labels["acme/rocket"].iter().find(|l| l["node_id"] == "L_telemetry")?;
    if query.contains("query IssueSuggestions") || query.contains("pendingSuggestions") {
        let rows = (vars["owner"] == "acme" && vars["name"] == "rocket" && vars["number"] == 38).then(|| {
            pending
                .iter()
                .map(|entry| {
                    let mut row = entry.row.clone();
                    if row["label"].is_object() {
                        row["label"]["color"] = label["color"].clone();
                    }
                    row
                })
                .collect::<Vec<_>>()
        });
        return Some(json!({"data":{"repository":{"issue":{"pendingSuggestions":rows}}}}));
    }
    let name = ["applyPendingIssueSuggestions", "rejectPendingIssueSuggestions"]
        .into_iter()
        .find(|name| query.contains(name))?;
    let input = &vars["input"];
    let refused = || Some(json!({"data":null,"errors":[{"message":"Unknown pending suggestion"}]}));
    let Some(refs) = input["suggestions"].as_array() else { return refused() };
    let matches = |entry: &Pending, reference: &Value| {
        entry.row["actor"]["id"] == input["actorId"] && entry.reference == *reference
    };
    if input["issueId"] != ISSUE || !refs.iter().all(|r| pending.iter().any(|p| matches(p, r))) {
        return refused();
    }
    if name == "applyPendingIssueSuggestions" {
        let data = st.issues.get_mut(&("acme/rocket".into(), 38))?;
        let mut issue = data.issue.clone();
        for reference in refs {
            match reference["kind"].as_str()? {
                "LABEL" => {
                    let labels = issue["labels"].as_array_mut()?;
                    if !labels.iter().any(|l| l["name"] == label["name"]) {
                        labels.push(label.clone());
                    }
                }
                "TYPE" => issue["type"] = st.issue_types["acme"].iter().find(|t| t["name"] == "Task")?.clone(),
                "ASSIGNEE" => {
                    let people = issue["assignees"].as_array_mut()?;
                    if !people.iter().any(|a| a["login"] == "ada") {
                        people.push(data::user(3, "ada", "Ada Lin", "User"));
                    }
                }
                "CLOSE" => {
                    issue["state"] = json!("closed");
                    issue["state_reason"] = json!("completed");
                    issue["closed_at"] = json!(data::now_iso());
                }
                _ => return refused(),
            }
        }
        data.issue = issue;
    }
    pending.retain(|p| !refs.iter().any(|r| matches(p, r)));
    Some(json!({"data":{name:{"issue":{"id":ISSUE},"clientMutationId":input["clientMutationId"]}}}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_applies_the_assignment() {
        let mut st = data::build_state();
        let mut rows = pending();
        let query = "query IssueSuggestions";
        let mut vars = json!({"owner":"acme","name":"rocket","number":39});
        let path = "/data/repository/issue/pendingSuggestions";
        assert!(handle(&mut st, &mut rows, query, &vars).unwrap().pointer(path).unwrap().is_null());
        assert_eq!(documents("acme", "rocket", "39"), json!([]));
        assert_eq!(documents("acme", "rocket", "38").as_array().unwrap().len(), 3);
        vars["number"] = json!(38);
        let reply = handle(&mut st, &mut rows, query, &vars).unwrap();
        let list = reply.pointer(path).unwrap().as_array().unwrap();
        assert_eq!(list.len(), 4);
        assert!(list[0]["label"]["color"].is_string());
        let input = json!({"input":{"issueId":ISSUE,"actorId":list[3]["actor"]["id"],
            "suggestions":[{"kind":"ASSIGNEE","assigneeId":list[3]["assignee"]["id"]}]}});
        handle(&mut st, &mut rows, "applyPendingIssueSuggestions", &input).unwrap();
        assert_eq!(st.issues[&("acme/rocket".into(), 38)].issue["assignees"][1]["login"], "ada");
        let reply = handle(&mut st, &mut rows, query, &vars).unwrap();
        assert_eq!(reply.pointer(path).unwrap().as_array().unwrap().len(), 3);
    }

    #[test]
    fn suggestions_are_scoped_to_the_actor_and_batch() {
        let mut st = data::build_state();
        let mut rows = pending();
        let key = ("acme/rocket".into(), 38);
        let before = st.issues[&key].issue.clone();
        let apply = "applyPendingIssueSuggestions";
        let reject = "rejectPendingIssueSuggestions";
        let mut vars = json!({"input":{"issueId":ISSUE,"actorId":"B_triage","suggestions":[rows[0].reference,rows[3].reference],"clientMutationId":"test"}});
        assert!(handle(&mut st, &mut rows, apply, &vars).unwrap()["errors"].is_array());
        assert_eq!(rows.len(), 4);
        assert_eq!(st.issues[&key].issue, before);
        vars["input"]["suggestions"] = json!([rows[0].reference, rows[1].reference, rows[2].reference]);
        let result = handle(&mut st, &mut rows, apply, &vars).unwrap();
        assert_eq!(result["data"][apply], json!({"issue":{"id":ISSUE},"clientMutationId":"test"}));
        let issue = st.issues[&key].issue.clone();
        assert_eq!(issue["state"], "closed");
        assert_eq!(issue["state_reason"], "completed");
        assert_eq!(issue["type"]["name"], "Task");
        assert_eq!(issue["labels"].as_array().unwrap().last().unwrap()["name"], "telemetry");
        assert_eq!(rows.len(), 1);
        vars["input"]["actorId"] = json!("B_99");
        vars["input"]["suggestions"] = json!([rows[0].reference]);
        assert_eq!(handle(&mut st, &mut rows, reject, &vars).unwrap()["data"][reject]["issue"]["id"], ISSUE);
        assert!(rows.is_empty());
        assert_eq!(st.issues[&key].issue, issue);
        assert!(handle(&mut st, &mut rows, apply, &vars).unwrap()["errors"].is_array());
    }
}
