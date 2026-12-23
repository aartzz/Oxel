//! Copilot's cloud agent: its tasks, starting one, and what it wrote while it worked.
//!
//! GitHub's API lists tasks for everyone, but starts them only for Copilot Business and
//! Enterprise. The user's `gh` can start one with any plan, and it alone can show the log.

use std::{sync::Arc, time::Duration};

use ::gh::{AGENTS, GhError, Heard};
use github::{
    ApiError, Client, Method,
    models::{Issue, User},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::Store;

use crate::{
    Engine, Inner, Want,
    action::{Action, Edit, resolve_node_id},
    automations::AutomationChange,
    gh::refusal,
    wants,
};

/// How many tasks a list has.
pub const TASKS: usize = 50;

/// What GitHub calls Copilot in lists of people.
pub const COPILOT: &str = "Copilot";
/// The name that assigns an issue to it.
const ASSIGNEE: &str = "copilot-swe-agent[bot]";
const REVIEWER: &str = "copilot-pull-request-reviewer[bot]";

/// How much a review by Copilot looks into, in GitHub's words and in Oxel's.
pub const EFFORTS: [(&str, &str); 4] = [
    ("LITE", "Light and fast"),
    ("BALANCED", "Balanced"),
    ("MAX", "As deep as it gets"),
    ("ADAPTIVE", "Copilot decides for each pull request"),
];

/// Tasks of the user, or of a repository. `state` is empty for all of them.
pub fn tasks(repo: Option<&str>, state: &str) -> Want {
    let at = repo.map_or("/agents/tasks".into(), |repo| format!("/agents/repos/{repo}/tasks"));
    let state = if state.is_empty() { String::new() } else { format!("&state={state}") };
    Want::One(format!("{at}?per_page={TASKS}&sort=updated_at{state}"))
}

/// A task with its sessions.
pub fn task(repo: &str, id: &str) -> Want {
    let id = wants::encode(id);
    // The addresses of a task name its repository, but GitHub doesn't promise to send them.
    Want::One(if repo.is_empty() { format!("/agents/tasks/{id}") } else { format!("/agents/repos/{repo}/tasks/{id}") })
}

/// The pull requests that tasks made. Tasks only name them by their node ID.
pub fn pulls(ids: &[&str]) -> Want {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let query = "query TaskPulls($ids: [ID!]!) { nodes(ids: $ids) { ... on PullRequest { \
                 id number title state isDraft repository { nameWithOwner } } } }";
    Want::Graph { name: "TaskPulls".into(), query: query.into(), variables: json!({ "ids": ids }).to_string() }
}

/// Whether the user can give Copilot work in a repository. GitHub documents that it comes first
/// in this list then.
pub fn copilot(repo: &str) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let query = "query RepoCopilot($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { \
                 viewerPermission suggestedActors(capabilities: [CAN_BE_ASSIGNED], first: 1) { nodes { login } } } }";
    let variables = json!({ "owner": owner, "name": name }).to_string();
    Want::Graph { name: "RepoCopilot".into(), query: query.into(), variables }
}

/// Reads the answer to [`copilot`].
pub fn has_copilot(answer: &Value) -> bool {
    let repo = &answer["repository"];
    // It works for people who may push.
    matches!(repo["viewerPermission"].as_str(), Some("WRITE" | "MAINTAIN" | "ADMIN"))
        && repo["suggestedActors"]["nodes"][0]["login"].as_str() == Some("copilot-swe-agent")
}

/// The files that describe a repository's own agents.
pub fn custom_agents(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/contents/.github/agents"))
}

/// The names in the answer to [`custom_agents`]: `perf.agent.md` and `perf.md` are both `perf`.
pub fn agent_names(files: &Value) -> Vec<String> {
    let names = files.as_array().into_iter().flatten().filter_map(|file| file["name"].as_str());
    let mut names: Vec<String> = names
        .filter_map(|name| name.strip_suffix(".md"))
        .map(|name| name.strip_suffix(".agent").unwrap_or(name).to_string())
        .filter(|name| !name.eq_ignore_ascii_case("readme"))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// What Copilot may do on a pull request that it watches, in GitHub's words and in Oxel's.
pub const FIXES: [(&str, &str); 2] =
    [("fix_ci", "Fix failed checks"), ("resolve_merge_conflicts", "Resolve conflicts")];

/// Whether Copilot watches a pull request: an `Option<AgentMerge>`.
pub fn agent_merge(repo: &str, number: u64) -> Want {
    Want::One(format!("/agents/repos/{repo}/pulls/{number}/agent-merge"))
}

/// Whether an error of a page means that there is no Copilot here, and not a bad connection.
pub fn no_copilot(error: &str) -> bool {
    error == ApiError::NotFound.to_string() || ["401", "402", "403"].iter().any(|s| error.starts_with(&status(s)))
}

fn status(code: &str) -> String {
    format!("GitHub answered {code}")
}

pub fn is_copilot(login: &str) -> bool {
    [COPILOT, ASSIGNEE, "copilot-swe-agent", "copilot-pull-request-reviewer"]
        .iter()
        .any(|name| name.eq_ignore_ascii_case(login.trim_end_matches("[bot]")) || name.eq_ignore_ascii_case(login))
}

/// The names to send for people, of whom one may be Copilot.
pub(crate) fn assignees(logins: &[String]) -> Vec<&str> {
    logins.iter().map(|login| if is_copilot(login) { ASSIGNEE } else { login }).collect()
}

/// The same for those who review.
pub(crate) fn reviewers(logins: &[String]) -> Vec<&str> {
    logins.iter().map(|login| if is_copilot(login) { REVIEWER } else { login }).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentChange {
    /// Hands a task to Copilot. This costs credits of the user's plan.
    Start {
        prompt: String,
        /// Empty for the default branch.
        #[serde(default)]
        base: String,
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        model: Option<String>,
    },
    Automation(AutomationChange),
}

/// Something a running log says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogNews {
    Lines(Vec<String>),
    /// It's complete, or why it isn't.
    End(Result<(), String>),
}

fn log_key(session: &str) -> String {
    format!("agent-log:{session}")
}

impl Engine {
    /// What Copilot wrote in a session. With `follow` it goes on until the session ends or the
    /// receiver is dropped. A log that is complete is kept.
    pub fn agent_log(&self, account: u64, session: &str, follow: bool) -> async_channel::Receiver<LogNews> {
        let (tell, news) = async_channel::unbounded();
        let (inner, session) = (self.inner.clone(), session.to_string());
        std::thread::spawn(move || {
            if let Ok(Some(saved)) = inner.store.page(account, &log_key(&session)) {
                let _ = tell.send_blocking(LogNews::Lines(saved.body.lines().map(String::from).collect()));
                let _ = tell.send_blocking(LogNews::End(Ok(())));
                return;
            }
            let end = inner.read_log(account, &session, follow, &tell).map_err(|e| e.to_string());
            let _ = tell.send_blocking(LogNews::End(end));
        });
        news
    }
}

/// A line without what would steer a terminal.
fn clean(line: &str) -> String {
    line.chars().filter(|c| !c.is_control() || *c == '\t').collect::<String>().trim_end().to_string()
}

impl Inner {
    fn read_log(
        &self,
        account: u64,
        session: &str,
        follow: bool,
        tell: &async_channel::Sender<LogNews>,
    ) -> Result<(), GhError> {
        // It ends up in a command's arguments.
        if session.is_empty() || session.starts_with('-') {
            return Err(GhError::Failed("this session has no number".into()));
        }
        let login = self.desk.login(account).ok_or_else(|| GhError::NotSignedIn("this account".into()))?;
        let gh = self.desk.find()?;
        gh.at_least(AGENTS)?;
        let mut args = vec!["agent-task", "view", session, "--log"];
        if follow {
            args.push("--follow");
        }
        let mut lines = gh.lines(&args, &login)?;
        let (mut all, mut fresh) = (String::new(), vec![]);
        loop {
            let heard = lines.next(Duration::from_millis(150));
            if let Heard::Line(line) = &heard {
                let line = clean(line);
                all.push_str(&line);
                all.push('\n');
                fresh.push(line);
                if fresh.len() < 500 {
                    continue;
                }
            }
            if !fresh.is_empty() && tell.send_blocking(LogNews::Lines(std::mem::take(&mut fresh))).is_err() {
                return Ok(());
            }
            // Nobody listens any more, which ends `gh` too.
            if tell.is_closed() || self.state().stop {
                return Ok(());
            }
            if let Heard::End(end) = heard {
                if !end.worked() {
                    return Err(end.why());
                }
                if !all.trim().is_empty() {
                    let _ = self.store.save_page(account, &log_key(session), &all, None, None);
                }
                return Ok(());
            }
        }
    }

    /// Sends a change that hands something to Copilot, with `gh` where the API refuses.
    pub(crate) fn send_to_copilot(
        self: &Arc<Self>,
        account: u64,
        action: &Action,
        client: &Client,
    ) -> Result<(), ApiError> {
        match action {
            Action::Agent { repo, change: AgentChange::Start { prompt, base, agent, model } } => {
                let mut body = json!({ "prompt": prompt, "create_pull_request": true });
                let given = [("base_ref", Some(base)), ("custom_agent", agent.as_ref()), ("model", model.as_ref())];
                for (name, value) in given {
                    if let Some(value) = value.filter(|v| !v.is_empty()) {
                        body[name] = value.as_str().into();
                    }
                }
                let answer = client.write(Method::POST, &format!("/agents/repos/{repo}/tasks"), Some(&body));
                let refused = match answer {
                    Err(e) if no_copilot(&e.to_string()) => e,
                    answer => return answer.map(drop),
                };
                // `gh` would take another model without a word, and it's the user's money.
                if model.as_ref().is_some_and(|m| !m.is_empty()) {
                    let refused = refused.to_string();
                    return Err(ApiError::Gh(format!(
                        "GitHub didn't let Oxel hand this to Copilot ({}). GitHub's own gh command may, but only \
                         without a choice of model",
                        refused.trim_end_matches('.')
                    )));
                }
                let from = [("--base", Some(base)), ("--custom-agent", agent.as_ref())];
                let mut args = vec!["agent-task".into(), "create".into(), format!("--repo={repo}")];
                args.extend(
                    from.iter().filter_map(|(flag, v)| Some(format!("{flag}={}", v.filter(|v| !v.is_empty())?))),
                );
                args.push("--from-file=-".into());
                self.through_gh(account, &args, Some(prompt), &refused)
            }
            Action::Edit { repo, number, edit: edit @ Edit::Assignees { add, .. } } => {
                edit.send(account, &self.store, repo, *number, client)?;
                // GitHub leaves out whom it can't assign, and says nothing about it.
                let issue: Issue = client.get(&format!("/repos/{repo}/issues/{number}"))?;
                if issue.assignees.iter().any(|u| is_copilot(&u.login)) || !add.iter().any(|login| is_copilot(login)) {
                    return Ok(());
                }
                let args = [
                    "issue".into(),
                    "edit".into(),
                    number.to_string(),
                    format!("--repo={repo}"),
                    "--add-assignee=@copilot".into(),
                ];
                self.through_gh(account, &args, None, &ApiError::NotFound)
            }
            Action::Edit { repo, number, edit: Edit::AskCopilot { effort } } => {
                ask_for_review(account, &self.store, repo, *number, effort.as_deref(), client)
            }
            _ => Ok(()),
        }
    }

    /// `refused` is what the API said before.
    fn through_gh(
        &self,
        account: u64,
        args: &[String],
        text: Option<&str>,
        refused: &ApiError,
    ) -> Result<(), ApiError> {
        let login = self.desk.login(account).ok_or(ApiError::SignedOut)?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let said = self.desk.find().and_then(|gh| {
            gh.at_least(AGENTS)?;
            gh.run_for(Duration::from_secs(90), &args, text.map(str::as_bytes), &login)
        });
        match said {
            Ok(said) if said.worked() => Ok(()),
            Ok(said) => Err(refusal(said.why())),
            Err(e @ (GhError::Offline { .. } | GhError::TimedOut(_))) => Err(refusal(e)),
            Err(e) => Err(ApiError::Gh(format!(
                "GitHub didn't let Oxel hand this to Copilot ({}). GitHub's own gh command may, but {e}",
                refused.to_string().trim_end_matches('.')
            ))),
        }
    }
}

fn ask_for_review(
    account: u64,
    store: &Store,
    repo: &str,
    number: u64,
    effort: Option<&str>,
    client: &Client,
) -> Result<(), ApiError> {
    let id = resolve_node_id(account, store, repo, number, client)?;
    let query = "mutation($input: RequestCopilotCodeReviewInput!) { requestCopilotCodeReview(input: $input) { \
                 success failureReason } }";
    let mut input = json!({ "pullRequestId": id });
    if let Some(effort) = effort {
        input["reviewEffort"] = effort.into();
    }
    let answer: Value = client.graphql(query, json!({ "input": input }))?;
    let result = &answer["requestCopilotCodeReview"];
    if result["success"].as_bool() == Some(false) {
        let why = result["failureReason"].as_str().unwrap_or("it didn't say why");
        return Err(ApiError::Gh(format!("Copilot can't review this: {}", why.to_lowercase().replace('_', " "))));
    }
    Ok(())
}

/// Copilot as one of the people on an issue, until GitHub has sent it.
pub(crate) fn as_user() -> User {
    User { login: COPILOT.into(), ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_tasks() {
        assert_eq!(tasks(None, ""), Want::One("/agents/tasks?per_page=50&sort=updated_at".into()));
        let busy = tasks(Some("o/r"), "queued,in_progress");
        assert_eq!(
            busy,
            Want::One("/agents/repos/o/r/tasks?per_page=50&sort=updated_at&state=queued,in_progress".into())
        );
        assert_eq!(task("", "a/b"), Want::One("/agents/tasks/a%2Fb".into()));
        assert_eq!(pulls(&["b", "a", "b"]), pulls(&["a", "b"]));
    }

    #[test]
    fn knows_copilot_by_all_its_names() {
        for name in ["Copilot", "copilot", "copilot-swe-agent[bot]", "copilot-pull-request-reviewer[bot]"] {
            assert!(is_copilot(name), "{name}");
        }
        assert!(!is_copilot("copilot-fan"));
        assert_eq!(assignees(&["ada".into(), "Copilot".into()]), ["ada", ASSIGNEE]);
    }

    #[test]
    fn tells_a_refusal_from_a_bad_connection() {
        assert!(no_copilot("not found, or you have no access"));
        assert!(no_copilot(&ApiError::Status { status: 403, message: "no".into() }.to_string()));
        assert!(!no_copilot("could not reach GitHub"));
        assert!(!no_copilot(&ApiError::Status { status: 500, message: "oops".into() }.to_string()));
    }

    #[test]
    fn finds_agents_among_files() {
        let files =
            json!([{ "name": "perf.agent.md" }, { "name": "docs.md" }, { "name": "README.md" }, { "name": "x.yml" }]);
        assert_eq!(agent_names(&files), ["docs", "perf"]);
        assert!(agent_names(&json!({ "message": "Not Found" })).is_empty());
    }

    #[test]
    fn a_log_cant_steer_anything() {
        assert_eq!(clean("\u{1b}[31mred\u{7}\tend  "), "[31mred\tend");
    }
}
