//! Invented automations of Copilot, with a history that grows with every change.

use serde_json::{Value, json};

use super::{DemoState, agents, data};

const REPO: &str = "acme/rocket";

struct Automation {
    repo: String,
    /// As GitHub sends it, with its prompt.
    shown: Value,
    /// The newest first.
    revisions: Vec<Value>,
    /// GitHub doesn't run it any more for now.
    used_up: bool,
}

pub struct DemoAutomations(Vec<Automation>);

impl Automation {
    fn note(&mut self, change: &str, who: u64, when: String) {
        let number = self.revisions.len() + 1;
        self.revisions.insert(
            0,
            json!({
                "id": format!("{}-r{number}", self.shown["id"].as_str().unwrap_or_default()),
                "automation_id": self.shown["id"], "revision_number": number, "change_type": change,
                "creator": self.shown["created_by"], "editor": {"id": who}, "editor_type": "user",
                "changed_at": when, "snapshot": self.shown,
            }),
        );
    }
}

fn day(n: u64) -> String {
    data::ago(n * 24 * 3600)
}

pub fn build() -> DemoAutomations {
    let new = |n: u64, name: &str, kind: &str, triggers: Value, prompt: &str, tools: Value| {
        let shown = json!({
            "id": format!("a0{n}7e-11aa"), "name": name, "enabled": true, "type": kind, "triggers": triggers,
            "prompt": prompt, "tools": tools, "model": "", "reasoning_effort": "", "continuous_history": false,
            "require_actor_write_permission": false, "created_at": day(40), "updated_at": day(40),
            "created_by": {"id": if kind == "shared" { 2 } else { 1 }},
        });
        let mut new = Automation { repo: REPO.into(), shown, revisions: vec![], used_up: false };
        let by = new.shown["created_by"]["id"].as_u64().unwrap_or(1);
        new.note("created", by, day(40));
        new
    };
    let mut triage = new(
        1,
        "Issue triage",
        "shared",
        json!({"issue_opened": {"query": "-label:triaged", "write_scope": "trigger"}}),
        "Read the new issue and set labels.",
        json!(["github/issue_read", "github/issue_write"]),
    );
    let prompt = "Read the new issue.\n\n- Set the labels that fit, `bug` or `feature` at least.\n- Look for an older \
                  issue about the same and link it.\n- Never close anything.";
    triage.shown["prompt"] = prompt.into();
    triage.note("edited", 2, day(12));
    triage.shown["triggers"]["issue_reopened"] = json!({});
    triage.shown["model"] = "claude-sonnet-4.6".into();
    triage.shown["updated_at"] = day(3).into();
    triage.note("edited", 1, day(3));

    let mut weekly = new(
        2,
        "Weekly dependency report",
        "personal",
        json!({"interval": {"cadence": ["weekly"], "day_of_week": 1, "hour_utc": 6}}),
        "List the dependencies with a newer version, and open one issue with a table of them.",
        json!(["github/get_file_contents", "github/issue_write", "sentry/*"]),
    );
    weekly.used_up = true;

    let mut broken = new(
        3,
        "Explain failed builds",
        "shared",
        // GitHub may invent triggers, and settings of those that Oxel knows.
        json!({
            "workflow_run": {"workflows": ["CI"], "conclusions": ["failure"], "patience": 3},
            "moon_rises": {"phase": "full"},
        }),
        "Say in one comment why the build failed.",
        json!(["github/get_job_logs", "github/telepathy"]),
    );
    broken.shown["enabled"] = false.into();
    broken.note("disabled", 2, day(8));
    DemoAutomations(vec![triage, weekly, broken])
}

fn trigger_kinds() -> Value {
    let field = |id: &str, label: &str, required: bool, about: &str, schema: Value| json!({"id": id, "label": label, "required": required, "description": about, "schema": schema});
    let text = || json!({"type": "string", "minLength": 1});
    let texts = || json!({"type": "array", "items": {"type": "string", "minLength": 1}, "uniqueItems": true});
    let some = |options: Value| json!({"type": "array", "items": {"type": "string", "enum": options}, "minItems": 1});
    let query = || field("query", "Search query", false, "Only for issues or pull requests that match.", text());
    let paths = || field("paths", "Paths", false, "Only when a changed file matches one of these.", texts());
    let kind = |id: &str, title: &str, about: &str, fields: Value| json!({"id": id, "title": title, "description": about, "fields": fields});
    json!([
        kind(
            "interval",
            "Schedule",
            "Runs again and again at a set time.",
            json!([
                field("cadence", "Repeats", true, "", some(json!(["hourly", "daily", "weekly"]))),
                field(
                    "hour_utc",
                    "Hour (UTC)",
                    false,
                    "For daily and weekly schedules.",
                    json!({"type": "integer", "minimum": 0, "maximum": 23})
                ),
                field(
                    "minute_utc",
                    "Minute",
                    false,
                    "Not for hourly schedules.",
                    json!({"type": "integer", "enum": [0, 15, 30, 45]})
                ),
                field(
                    "day_of_week",
                    "Day of the week",
                    false,
                    "0 is Sunday, 6 is Saturday.",
                    json!({"type": "integer", "minimum": 0, "maximum": 6})
                ),
            ])
        ),
        kind("issue_opened", "Issue opened", "Runs when somebody opens an issue.", json!([query()])),
        kind("issue_reopened", "Issue reopened", "Runs when an issue is opened again.", json!([query()])),
        kind(
            "issue_labeled",
            "Issue labeled",
            "Runs when an issue gets a label.",
            json!([query(), field("labels", "Labels", false, "Any label if empty.", texts()),])
        ),
        kind(
            "pull_request_opened",
            "Pull request opened",
            "Runs when somebody opens a pull request.",
            json!([query(), paths()])
        ),
        kind(
            "pull_request_review_submitted",
            "Review submitted",
            "Runs when a review is sent.",
            json!([
                field("states", "Verdicts", true, "", some(json!(["approved", "changes_requested", "commented"]))),
                query(),
                paths(),
            ])
        ),
        kind(
            "workflow_run",
            "Workflow finished",
            "Runs when a workflow ends.",
            json!([
                field("workflows", "Workflows", true, "Names from the workflow files.", texts()),
                field("conclusions", "Results", true, "", some(json!(["failure"]))),
            ])
        ),
        kind(
            "discussion_opened",
            "Discussion opened",
            "Runs when somebody starts a discussion.",
            json!([
                field(
                    "write_scope",
                    "May change",
                    false,
                    "",
                    json!({"type": "string", "enum": ["trigger", "repository"]})
                ),
                field("body_substring", "Contains", false, "Only if the text has this in it.", text()),
            ])
        ),
        kind("dependabot_alert", "Dependabot alert", "Runs when Dependabot finds a weakness.", json!([])),
    ])
}

fn tools() -> Value {
    let tool = |id: &str, title: &str, about: &str, scope: &str| json!({"id": format!("github/{id}"), "title": title, "description": about, "scope": scope});
    json!({
        "tool_groups": [
            {"id": "repository", "title": "Repository", "tools": [
                tool("get_file_contents", "Read files", "Read files and folders of the repository.", "read"),
                tool("push_files", "Change files", "Commit changes to a branch.", "write"),
            ]},
            {"id": "issues", "title": "Issues", "tools": [
                tool("issue_read", "Read issues", "Read issues with their comments and labels.", "read"),
                tool("issue_write", "Change issues", "Open and edit issues, and set labels.", "write"),
            ]},
            {"id": "actions", "title": "Actions", "tools": [
                tool("get_job_logs", "Read logs", "Read what the jobs of a workflow wrote.", "read"),
            ]},
        ],
        "mcp_servers": [
            {"name": "sentry", "tools": [], "supports_wildcard": true},
            {"name": "linear", "tools": [{"id": "linear/list_issues"}], "supports_wildcard": false},
        ],
    })
}

/// What GitHub has against these triggers.
fn trouble(triggers: &Value) -> Option<String> {
    let kinds = trigger_kinds();
    for (id, set) in triggers.as_object()? {
        let kind = kinds.as_array()?.iter().find(|k| k["id"] == id.as_str());
        let fields = kind.and_then(|k| k["fields"].as_array()).into_iter().flatten();
        for field in fields.filter(|f| f["required"] == true) {
            let value = &set[field["id"].as_str()?];
            if value.is_null() || value.as_array().is_some_and(Vec::is_empty) {
                return Some(format!("{id}.{} is required", field["id"].as_str()?));
            }
        }
        if id == "interval" && set["cadence"].to_string().contains("hourly") && !set["minute_utc"].is_null() {
            return Some("interval.minute_utc must be omitted for hourly schedules".into());
        }
    }
    None
}

/// Answers `/agents/repos/{repo}/automations…`. `rest` is what comes after it.
pub(super) fn handle(
    st: &mut DemoState,
    method: &str,
    repo: &str,
    rest: &[&str],
    body: &Value,
    who: &Value,
) -> Option<(u16, Value)> {
    let me = who["id"].as_u64()?;
    let enabled = repo == REPO;
    let refused = |status: u16, why: &str| Some((status, json!({"message": why})));
    let missing = refused(404, "Not Found");
    match (method, rest) {
        ("GET", ["configuration"]) => {
            return Some((
                200,
                json!({"automations_enabled": enabled, "can_manage_automations": enabled,
                    "allow_read_access_triggers": false, "require_trigger_scoped_writes": false}),
            ));
        }
        ("GET", ["available-triggers"]) => return Some((200, trigger_kinds())),
        ("GET", ["available-tools"]) => return Some((200, tools())),
        ("GET", _) => {}
        _ if !enabled => return refused(403, "Automations are disabled for this repository."),
        _ => {}
    }
    if let Some(why) = trouble(&body["triggers"]) {
        return refused(422, &why);
    }
    match (method, rest) {
        ("GET", []) => {
            let mut all: Vec<Value> =
                st.agents.automations.0.iter().filter(|a| a.repo == repo).map(|a| a.shown.clone()).collect();
            for one in &mut all {
                one.as_object_mut()?.remove("prompt");
            }
            Some((200, json!({"total_count": all.len(), "automations": all})))
        }
        ("POST", []) => {
            let text = |key: &str| body[key].as_str().filter(|v| !v.trim().is_empty());
            if text("name").is_none() || text("prompt").is_none() {
                return refused(422, "name and prompt can't be blank");
            }
            let mut shown = json!({
                "id": format!("b{}-22bb", st.next_id()), "enabled": true, "type": "personal", "triggers": {},
                "tools": [], "model": "", "reasoning_effort": "", "created_by": {"id": me},
                "created_at": data::ago(0), "updated_at": data::ago(0),
            });
            for (key, value) in body.as_object()? {
                shown[key] = value.clone();
            }
            let mut new = Automation { repo: repo.into(), shown, revisions: vec![], used_up: false };
            new.note("created", me, data::ago(0));
            let shown = new.shown.clone();
            st.agents.automations.0.push(new);
            Some((201, shown))
        }
        (_, [id, rest @ ..]) => {
            let Some(i) = st.agents.automations.0.iter().position(|a| a.repo == repo && a.shown["id"] == *id) else {
                return missing;
            };
            let one = &mut st.agents.automations.0[i];
            match (method, rest) {
                ("GET", []) => Some((200, one.shown.clone())),
                ("GET", ["revisions"]) => Some((200, json!({"revisions": one.revisions}))),
                ("GET", ["tasks"]) => Some((200, json!({"tasks": agents::started_by(st, id)}))),
                ("PATCH", []) => {
                    for (key, value) in body.as_object()? {
                        one.shown[key] = value.clone();
                    }
                    one.shown["updated_at"] = data::ago(0).into();
                    let change = match (&body["enabled"], body.as_object()?.len()) {
                        (Value::Bool(true), 1) => "enabled",
                        (Value::Bool(false), 1) => "disabled",
                        _ => "edited",
                    };
                    one.note(change, me, data::ago(0));
                    Some((200, one.shown.clone()))
                }
                ("DELETE", []) => {
                    st.agents.automations.0.remove(i);
                    Some((204, json!({})))
                }
                ("POST", ["tasks"]) if body["event"] != "manual" => refused(422, "event must be manual"),
                ("POST", ["tasks"]) if one.used_up => refused(409, "Automation usage limit reached."),
                ("POST", ["tasks"]) => {
                    let context = body["context"].as_str().map(|c| format!("\n\n{c}")).unwrap_or_default();
                    let prompt = format!("{}{context}", one.shown["prompt"].as_str().unwrap_or_default());
                    let name = one.shown["name"].as_str().unwrap_or_default().to_string();
                    let task = agents::start_for(st, repo, &name, &prompt, id);
                    Some((202, json!({"task_id": task, "automation_id": id, "event": "manual"})))
                }
                _ => missing,
            }
        }
        _ => missing,
    }
}
