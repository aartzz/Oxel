//! Invented work of Copilot's agent. A task that somebody starts makes progress while you watch.

use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use super::{DemoState, automations, create_pull, data, edit_assignees, edit_reviewers, spaces};
use crate::Recorded;

/// The user's plan, which decides what GitHub lets Oxel do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// Nothing at all.
    None,
    /// The API lists tasks, but only `gh` starts them.
    Personal,
    Business,
}

/// How Copilot is on the demo GitHub.
#[derive(Debug, Clone, Copy)]
pub struct Copilot {
    pub plan: Plan,
    /// How long it works on a task that somebody starts. It waits a tenth of that before.
    pub seconds: u64,
}

impl Default for Copilot {
    fn default() -> Self {
        Self { plan: Plan::Business, seconds: 40 }
    }
}

impl Copilot {
    /// `DEMO_COPILOT` is `none`, `personal` or `business`.
    pub fn from_env() -> Self {
        let plan = match std::env::var("DEMO_COPILOT").unwrap_or_default().as_str() {
            "none" => Plan::None,
            "personal" => Plan::Personal,
            _ => Plan::Business,
        };
        Self { plan, ..Default::default() }
    }
}

struct Task {
    id: String,
    repo: String,
    name: String,
    prompt: String,
    base: String,
    agent: Option<String>,
    model: Option<String>,
    /// Unix seconds.
    created: u64,
    /// How it ends, or its state for good if `seconds` is 0.
    end: &'static str,
    seconds: u64,
    branch: String,
    pull: Option<String>,
    trouble: Option<&'static str>,
    /// What started it, if nobody did.
    automation: Option<String>,
}

pub struct DemoAgents {
    pub copilot: Copilot,
    tasks: Vec<Task>,
    /// What Copilot may do on the pull requests that it watches, and who turned that on.
    watched: HashMap<(String, u64), (Value, u64)>,
    pub(super) automations: automations::DemoAutomations,
    pub(super) spaces: spaces::DemoSpaces,
}

const REPO: &str = "acme/rocket";
const REVIEWER: &str = "copilot-pull-request-reviewer[bot]";

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub fn build_agents() -> DemoAgents {
    let task = |n: u64, repo: &str, name: &str, prompt: &str, hours: u64, end| Task {
        id: format!("5f0c{n:04}-41d2-4c8e-9b7a-1c2d3e4f5a6b"),
        repo: repo.into(),
        name: name.into(),
        prompt: prompt.into(),
        base: "main".into(),
        agent: None,
        model: Some("claude-sonnet-4.6".into()),
        created: now() - hours * 3600,
        end,
        seconds: 0,
        branch: format!("copilot/task-{n}"),
        pull: None,
        trouble: None,
        automation: None,
    };
    let tasks = vec![
        Task {
            created: now(),
            seconds: 600,
            pull: Some("PR_acme_rocket_40".into()),
            ..task(
                1,
                REPO,
                "Tests for the staging sequence",
                "Write tests for `stage::separate`.\n\n- both boosters out\n- one booster out\n- a stuck clamp\n\n\
                 Don't change the behaviour. If a test fails, say so in the pull request.",
                0,
                "completed",
            )
        },
        Task {
            agent: Some("performance".into()),
            pull: Some("PR_acme_rocket_42".into()),
            ..task(
                2,
                REPO,
                "Make the gimbal loop faster",
                "The gimbal loop allocates on every step. Stop that.",
                5,
                "completed",
            )
        },
        task(
            3,
            "acme/website",
            "Which font should the docs use?",
            "Compare our two docs fonts and pick one.",
            7,
            "waiting_for_user",
        ),
        Task {
            trouble: Some("The setup steps failed: `cargo fetch` couldn't reach the registry."),
            ..task(4, REPO, "Update every dependency", "Update every dependency and fix what breaks.", 30, "failed")
        },
        // GitHub may invent states.
        task(5, REPO, "Rename the telemetry channel", "Rename `tlm` to `telemetry` everywhere.", 52, "held_for_policy"),
        Task {
            automation: Some("a017e-11aa".into()),
            ..task(7, REPO, "Issue triage", "Read the new issue.", 60, "completed")
        },
        task(6, "acme/website", "", "Translate the landing page into German.\nKeep the slogan.", 80, "timed_out"),
    ];
    let watched = HashMap::from([(("acme/website".into(), 7), (json!(["fix_ci"]), 2))]);
    DemoAgents {
        copilot: Copilot::default(),
        tasks,
        watched,
        automations: automations::build(),
        spaces: spaces::build(),
    }
}

impl Task {
    fn state(&self) -> &'static str {
        let gone = now().saturating_sub(self.created);
        match gone {
            _ if self.seconds == 0 => self.end,
            _ if gone * 10 < self.seconds => "queued",
            _ if gone < self.seconds => "in_progress",
            _ => self.end,
        }
    }

    fn show(&self, whole: bool) -> Value {
        let (id, repo, state) = (&self.id, &self.repo, self.state());
        let busy = matches!(state, "queued" | "in_progress");
        let end = if self.seconds == 0 { self.created + 1260 } else { self.created + self.seconds };
        let at = |unix: u64| data::ago(now().saturating_sub(unix));
        let mut artifacts = vec![];
        if state != "queued" && self.trouble.is_none() {
            if let Some(pull) = &self.pull {
                artifacts.push(json!({"provider": "github", "type": "pull", "data": {"id": 1, "global_id": pull}}));
            }
            let branch = json!({"head_ref": self.branch, "base_ref": self.base});
            artifacts.push(json!({"provider": "github", "type": "branch", "data": branch}));
        }
        let mut task = json!({
            "id": id, "name": self.name, "state": state, "session_count": 1,
            "url": format!("https://api.github.com/agents/repos/{repo}/tasks/{id}"),
            "html_url": format!("https://github.com/{repo}/copilot/tasks/{id}"),
            "creator": {"id": 1}, "creator_type": "user", "repository": {"id": 101},
            "artifacts": artifacts, "archived_at": null,
            "created_at": at(self.created), "updated_at": at(if busy { now() } else { end }),
        });
        if let Some(agent) = &self.agent {
            task["custom_agent"] = json!({"id": agent});
        }
        if whole {
            task["sessions"] = json!([{
                "id": format!("{}-session", self.id), "task_id": id, "name": self.name, "state": state,
                "created_at": at(self.created), "updated_at": at(if busy { now() } else { end }),
                "completed_at": (!busy).then(|| at(end)), "prompt": self.prompt,
                "head_ref": self.branch, "base_ref": self.base, "model": self.model,
                "usage": (!busy).then(|| json!({"type": "premium_requests", "amount": 1.33})),
                "error": self.trouble.map(|message| json!({"message": message})),
            }]);
        }
        task
    }

    /// What `gh` prints about it, with a last line that says whether more will come.
    fn log(&self) -> String {
        // The indentation is `gh`'s: it takes away what is in front of the first line only.
        let all = [
            "I'll start by looking at how the repository is laid out.",
            "",
            "Bash: List the files that matter",
            "$ git ls-files | head -40",
            "    Cargo.toml",
            "    src/main.rs",
            "    src/guidance.rs",
            "    tests/guidance.rs",
            "",
            "View src/guidance.rs",
            "use crate::state::State;",
            "",
            "    impl Guidance {",
            "        pub fn step(&self) -> Angle {",
            "            let pitch = self.state.lock().pitch;",
            "            let yaw = self.state.lock().yaw;",
            "            self.pid.step(pitch, yaw)",
            "        }",
            "    }",
            "",
            "Thought",
            "",
            "The loop takes its lock twice. I can hold it once around both reads, which",
            "  also stops the allocation.",
            "",
            "Edit: src/guidance.rs",
            "-    let pitch = self.state.lock().pitch;",
            "    -    let yaw = self.state.lock().yaw;",
            "    +    let State { pitch, yaw, .. } = *self.state.lock();",
            "",
            "Bash: Run the tests",
            "$ cargo test",
            "    running 38 tests",
            "    test result: ok. 38 passed; 0 failed",
            "",
            "All tests pass. I'm pushing the change and describing it in the pull request.",
            "  See https://example.com/not-a-link-to-follow for the background.",
        ];
        let running = matches!(self.state(), "queued" | "in_progress");
        let done = now().saturating_sub(self.created) * all.len() as u64 / self.seconds.max(1);
        let shown = if running { (done as usize).clamp(1, all.len()) } else { all.len() };
        let end = if running { "running" } else { "end" };
        format!("{}\n{end}", all[..shown].join("\n"))
    }
}

/// Copilot has a draft up as soon as it begins, and finishes it at the end.
fn catch_up(st: &mut DemoState, who: &Value) {
    let ready: Vec<usize> = (0..st.agents.tasks.len())
        .filter(|&i| {
            let task = &st.agents.tasks[i];
            task.seconds > 0 && task.pull.is_none() && task.state() != "queued"
        })
        .collect();
    for i in ready {
        let task = &st.agents.tasks[i];
        let pull = json!({
            "title": format!("[WIP] {}", task.name), "head": task.branch, "base": task.base, "draft": true,
            "body": format!("Copilot is working on this:\n\n> {}", task.prompt.replace('\n', "\n> ")),
        });
        let repo = task.repo.clone();
        let made = create_pull(st, &repo, who, &pull.to_string());
        st.agents.tasks[i].pull = made.and_then(|(_, pull)| pull["node_id"].as_str().map(String::from));
    }
}

fn start(st: &mut DemoState, repo: &str, prompt: &str, ask: &Value) -> Value {
    let id = st.next_id();
    let name: String = prompt.lines().next().unwrap_or_default().chars().take(72).collect();
    let text = |key: &str| ask[key].as_str().filter(|v| !v.is_empty()).map(String::from);
    let task = Task {
        id: format!("7a1b{id:04}-0000-4000-8000-000000000000"),
        repo: repo.into(),
        name,
        prompt: prompt.into(),
        base: text("base_ref").unwrap_or_else(|| "main".into()),
        agent: text("custom_agent"),
        model: text("model"),
        created: now(),
        end: "completed",
        seconds: st.agents.copilot.seconds,
        branch: format!("copilot/task-{id}"),
        pull: None,
        trouble: None,
        automation: None,
    };
    let shown = task.show(true);
    st.agents.tasks.insert(0, task);
    shown
}

/// The tasks of an automation.
pub(super) fn started_by(st: &DemoState, automation: &str) -> Vec<Value> {
    let ours = st.agents.tasks.iter().filter(|t| t.automation.as_deref() == Some(automation));
    ours.map(|t| t.show(false)).collect()
}

/// Starts a task for an automation, and gives its number.
pub(super) fn start_for(st: &mut DemoState, repo: &str, name: &str, prompt: &str, automation: &str) -> Value {
    let task = start(st, repo, prompt, &json!({}));
    st.agents.tasks[0].name = name.into();
    st.agents.tasks[0].automation = Some(automation.into());
    task["id"].clone()
}

pub(super) fn handle(
    st: &mut DemoState,
    rec: &Recorded,
    segs: &[&str],
    query: &str,
    who: &Value,
) -> Option<(u16, Value)> {
    let plan = st.agents.copilot.plan;
    let refused = |why: &str| Some((403, json!({"message": why})));
    let through_gh = rec.authorization.as_deref().is_some_and(|a| a.starts_with("Bearer fake-gh-"));
    let body: Value = serde_json::from_str(&rec.body).unwrap_or_default();
    if matches!(segs, ["agents" | "agent-log", ..] | ["graphql"] | ["repos", _, _, "pulls", ..]) {
        catch_up(st, who);
    }
    let param = |name: &str| {
        let value = query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
        value.unwrap_or_default().replace("%2C", ",")
    };
    let all = |st: &DemoState, repo: Option<&str>| {
        let state = param("state");
        let mine = st.agents.tasks.iter().filter(|t| repo.is_none_or(|repo| t.repo == repo));
        let shown: Vec<_> = mine
            .filter(|t| state.is_empty() || state.split(',').any(|s| s == t.state()))
            .map(|t| t.show(false))
            .collect();
        Some((200, json!({"tasks": shown, "total_active_count": 1, "total_archived_count": 0})))
    };
    let one = |st: &DemoState, id: &str| Some((200, st.agents.tasks.iter().find(|t| t.id == id)?.show(true)));
    match (rec.method.as_str(), segs) {
        (_, ["agents", ..]) if plan == Plan::None => refused("Copilot is not enabled for this account."),
        (method, ["agents", "repos", owner, name, "automations", rest @ ..]) => {
            automations::handle(st, method, &format!("{owner}/{name}"), rest, &body, who)
        }
        (method, [kind @ ("users" | "orgs"), login, "copilot-spaces", rest @ ..]) => {
            spaces::handle(st, method, (kind, login), rest, &body, who)
        }
        ("GET", ["repositories", id]) => spaces::repository(st, id),
        ("GET", ["agents", "tasks"]) => all(st, None),
        ("GET", ["agents", "tasks", id]) => one(st, id),
        ("GET", ["agents", "repos", owner, name, "tasks"]) => all(st, Some(&format!("{owner}/{name}"))),
        ("GET", ["agents", "repos", _, _, "tasks", id]) => one(st, id),
        ("POST", ["agents", "repos", owner, name, "tasks"]) => {
            if plan == Plan::Personal && !through_gh {
                return refused("Starting tasks requires Copilot Business or Copilot Enterprise.");
            }
            let prompt = body["prompt"].as_str().filter(|p| !p.trim().is_empty())?.to_string();
            Some((201, start(st, &format!("{owner}/{name}"), &prompt, &body)))
        }
        (method, ["agents", "repos", owner, name, "pulls", number, "agent-merge"]) => {
            let at = (format!("{owner}/{name}"), number.parse().ok()?);
            let show = |(actions, user): &(Value, u64)| json!({"allowed_actions": actions, "user": {"id": user}, "created_at": data::ago(60), "updated_at": null});
            let missing = Some((404, json!({"message": "Not Found"})));
            let me = who["id"].as_u64()?;
            match (method, st.agents.watched.get(&at).cloned()) {
                ("GET", Some(watched)) => Some((200, show(&watched))),
                ("DELETE", Some(_)) => {
                    st.agents.watched.remove(&at);
                    Some((204, json!({})))
                }
                ("PUT", Some((_, by))) if by != me => refused("Only the user who enabled Agent Merge can change it."),
                ("PUT", old) => {
                    let actions = body["allowed_actions"].as_array().filter(|a| !a.is_empty());
                    let Some(actions) = actions else {
                        return Some((422, json!({"message": "allowed_actions can't be empty"})));
                    };
                    let new = (json!(actions), me);
                    let answer = show(&new);
                    st.agents.watched.insert(at, new);
                    Some((if old.is_some() { 200 } else { 201 }, answer))
                }
                _ => missing,
            }
        }
        ("GET", ["user", id]) => {
            let (login, name) = match id.parse::<u64>().ok()? {
                1 => ("mona-dev", "Mona Dev"),
                2 => ("sam-work", "Sam Work"),
                _ => return Some((404, json!({"message": "Not Found"}))),
            };
            Some((200, data::user(id.parse().ok()?, login, name, "User")))
        }
        // Not GitHub's: `fake_gh.sh` prints this.
        ("GET", ["agent-log", session]) if through_gh => {
            let task = st.agents.tasks.iter().find(|t| session.strip_suffix("-session") == Some(&t.id))?;
            Some((200, Value::String(task.log())))
        }
        ("GET", ["repos", "acme", "rocket", "contents", ".github", "agents"]) => {
            let file = |name: &str| json!({"name": name, "path": format!(".github/agents/{name}"), "type": "file"});
            Some((200, json!([file("README.md"), file("docs-writer.md"), file("performance.agent.md")])))
        }
        ("POST" | "DELETE", ["repos", owner, name, "issues", number, "assignees"])
            if rec.body.contains("copilot-swe-agent[bot]") =>
        {
            let (repo, number) = (format!("{owner}/{name}"), number.parse().ok()?);
            let add = rec.method == "POST";
            // GitHub leaves out whom it can't assign, without a word.
            let allowed = !add || plan == Plan::Business || (plan == Plan::Personal && through_gh);
            let others = |v: &Value| v != "copilot-swe-agent[bot]";
            let mut names: Vec<Value> = body["assignees"].as_array()?.iter().filter(|v| others(v)).cloned().collect();
            if allowed {
                names.push(json!("Copilot"));
            }
            if allowed && add {
                let title = st.issues.get(&(repo.clone(), number))?.issue["title"].as_str()?.to_string();
                start(st, &repo, &format!("{title}\n\nFixes #{number}"), &json!({}));
            }
            edit_assignees(st, &repo, number, &json!({"assignees": names}).to_string(), add)
        }
        ("POST" | "DELETE", ["repos", owner, name, "pulls", number, "requested_reviewers"])
            if rec.body.contains(REVIEWER) =>
        {
            let named = rec.body.replace(REVIEWER, "Copilot");
            edit_reviewers(st, &format!("{owner}/{name}"), number.parse().ok()?, &named, rec.method == "POST")
        }
        ("POST", ["graphql"]) => {
            let (text, vars) = (body["query"].as_str()?, &body["variables"]);
            if text.contains("query TaskPulls") {
                let find = |id: &Value| {
                    let ((repo, _), issue) = st.issues.iter().find(|(_, i)| i.issue["node_id"] == *id)?;
                    let pull = issue.pr.as_ref()?;
                    let state = if pull["merged"] == true { "MERGED" } else { "OPEN" };
                    Some(json!({
                        "id": id, "number": pull["number"], "title": pull["title"], "isDraft": pull["draft"],
                        "state": if pull["state"] == "closed" && state == "OPEN" { "CLOSED" } else { state },
                        "repository": {"nameWithOwner": repo},
                    }))
                };
                let nodes: Vec<_> = vars["ids"].as_array()?.iter().map(find).collect();
                return Some((200, json!({"data": {"nodes": nodes}})));
            }
            if text.contains("query RepoCopilot") {
                let login = if plan == Plan::None { "mona-dev" } else { "copilot-swe-agent" };
                let nodes = json!([{ "login": login }]);
                let repo = json!({"viewerPermission": "ADMIN", "suggestedActors": {"nodes": nodes}});
                return Some((200, json!({"data": {"repository": repo}})));
            }
            if text.contains("requestCopilotCodeReview") {
                let id = &vars["input"]["pullRequestId"];
                let issue = st.issues.values_mut().find(|i| i.issue["node_id"] == *id)?;
                let answer = match (plan, &mut issue.pr) {
                    (Plan::None, _) | (_, None) => json!({"success": false, "failureReason": "NOT_ENABLED"}),
                    (_, Some(pull)) => {
                        let reviewer = data::user(198_982_749, "Copilot", "Copilot", "Bot");
                        pull["requested_reviewers"].as_array_mut()?.push(reviewer);
                        json!({"success": true, "failureReason": null})
                    }
                };
                return Some((200, json!({"data": {"requestCopilotCodeReview": answer}})));
            }
            None
        }
        _ => None,
    }
}
