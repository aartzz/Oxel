//! Demo stacked pull requests (`acme/rocket` #51, #52, #53 + unstacked #54) and async merge.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::{DemoState, IssueData, PullExtraState, data};

pub(crate) struct DemoStack {
    pub repo: String,
    pub number: u64,
    pub base: String,
    /// Bottom-to-top pull request numbers.
    pub pull_requests: Vec<u64>,
    /// Pull request numbers that remain if unstacked while queued.
    pub queued: Vec<u64>,
}

pub(crate) struct DemoAsyncMerge {
    pub repo: String,
    pub number: u64,
    pub polls: u32,
    pub below: Vec<u64>,
}

pub(crate) struct DemoStacks {
    pub stacks: Vec<DemoStack>,
    pub next_stack: u64,
    pub merges: HashMap<String, DemoAsyncMerge>,
    pub next_uuid: u64,
}

impl DemoStacks {
    pub fn build() -> Self {
        Self {
            stacks: vec![DemoStack {
                repo: "acme/rocket".into(),
                number: 1,
                base: "main".into(),
                pull_requests: vec![51, 52, 53],
                queued: vec![],
            }],
            next_stack: 2,
            merges: HashMap::new(),
            next_uuid: 1,
        }
    }
}

/// Adds the demo stack pull requests (#51, #52, #53) and unstacked #54 to `acme/rocket`.
pub(crate) fn seed_pulls(repo: &Value, issues: &mut HashMap<(String, u64), IssueData>) {
    let specs = [
        (
            51,
            "Add stack framing header",
            "stack/framing",
            "main",
            "5151515151515151515151515151515151515151",
            "0011223344556677889900112233445566778899",
        ),
        (
            52,
            "Stream stack packets over telemetry",
            "stack/packets",
            "stack/framing",
            "5252525252525252525252525252525252525252",
            "5151515151515151515151515151515151515151",
        ),
        (
            53,
            "Expose stack metrics in CLI",
            "stack/metrics",
            "stack/packets",
            "5353535353535353535353535353535353535353",
            "5252525252525252525252525252525252525252",
        ),
        (
            54,
            "Document stack metrics",
            "stack/docs",
            "stack/metrics",
            "5454545454545454545454545454545454545454",
            "5353535353535353535353535353535353535353",
        ),
    ];
    let now = "2026-10-01T12:00:00Z";
    let author = json!({
        "id": 1,
        "login": "mona-dev",
        "name": "Mona Dev",
        "avatar_url": "",
        "type": "User"
    });
    for (num, title, head, base, head_sha, base_sha) in specs {
        let node_id = format!("PR_acme_rocket_{num}");
        let pr = json!({
            "id": num * 100, "node_id": node_id, "number": num,
            "title": title, "state": "open", "draft": false, "merged": false,
            "merged_at": null, "merged_by": null, "merge_commit_sha": null,
            "mergeable": true, "mergeable_state": "clean", "rebaseable": true,
            "html_url": format!("https://github.com/acme/rocket/pull/{num}"),
            "user": author, "body": format!("Part of the stack: {title}."),
            "body_html": format!("<p>Part of the stack: {title}.</p>"),
            "author_association": "MEMBER", "labels": [], "assignees": [],
            "requested_reviewers": [], "requested_teams": [],
            "milestone": null, "created_at": now, "updated_at": now, "closed_at": null,
            "comments": 0, "review_comments": 0, "commits": 1, "additions": 10, "deletions": 2, "changed_files": 1,
            "head": {"label": format!("acme:{head}"), "ref": head, "sha": head_sha, "user": author, "repo": repo},
            "base": {"label": format!("acme:{base}"), "ref": base, "sha": base_sha, "user": repo["owner"], "repo": repo},
            "auto_merge": null, "locked": false, "maintainer_can_modify": true,
        });
        let issue = json!({
            "id": num * 100, "node_id": node_id, "number": num,
            "title": title, "state": "open", "state_reason": null,
            "html_url": format!("https://github.com/acme/rocket/pull/{num}"),
            "user": author, "labels": [], "assignees": [],
            "milestone": null, "comments": 0,
            "created_at": now, "updated_at": now, "closed_at": null,
            "body": format!("Part of the stack: {title}."),
            "body_html": format!("<p>Part of the stack: {title}.</p>"),
            "author_association": "MEMBER", "draft": false, "locked": false, "pinned": false,
            "pull_request": {"html_url": format!("https://github.com/acme/rocket/pull/{num}"), "merged_at": null},
            "repository_url": "https://api.github.com/repos/acme/rocket",
            "reactions": {"total_count": 0, "+1": 0, "-1": 0, "laugh": 0, "hooray": 0, "confused": 0, "heart": 0, "rocket": 0, "eyes": 0},
            "closed_by": null,
        });
        let extra = PullExtraState {
            node_id,
            review_decision: "APPROVED".into(),
            subscription: "SUBSCRIBED".into(),
            latest_reviews: vec![],
            latest_opinionated_reviews: vec![],
            code_owners: vec![],
            suggested_reviewers: vec![],
            threads: vec![],
            viewed: HashMap::new(),
            closing_issues: vec![],
            queued: false,
            auto_merge: None,
            archived: false,
        };
        issues.insert(
            ("acme/rocket".into(), num),
            IssueData {
                issue,
                pr: Some(pr),
                timeline: vec![],
                review_comments: vec![],
                files: vec![],
                commits: vec![],
                check_runs: json!({"total_count": 0, "check_runs": []}),
                status: json!({"state": "success", "total_count": 0, "statuses": []}),
                extra: Some(extra),
            },
        );
    }
}

/// GraphQL `pullRequest.stack` value for `pull_extra_reply`.
pub(crate) fn graphql_stack(st: &DemoState, repo: &str, num: u64) -> Value {
    let Some(stack) = st.stacks.stacks.iter().find(|s| s.repo == repo && s.pull_requests.contains(&num)) else {
        return Value::Null;
    };
    let nodes: Vec<Value> = stack
        .pull_requests
        .iter()
        .enumerate()
        .filter_map(|(i, &n)| {
            let pr = st.issues.get(&(repo.into(), n))?.pr.as_ref()?;
            let state = if pr["merged"].as_bool() == Some(true) {
                "MERGED"
            } else if pr["state"].as_str() == Some("closed") {
                "CLOSED"
            } else {
                "OPEN"
            };
            let mergeable = match pr["mergeable"].as_bool() {
                Some(true) => "MERGEABLE",
                Some(false) => "CONFLICTING",
                None => "UNKNOWN",
            };
            Some(json!({
                "position": (i + 1) as u64,
                "pullRequest": {
                    "number": n,
                    "title": pr["title"],
                    "state": state,
                    "isDraft": pr["draft"],
                    "mergeable": mergeable,
                    "headRefName": pr["head"]["ref"],
                    "baseRefName": pr["base"]["ref"],
                }
            }))
        })
        .collect();
    json!({
        "id": format!("STACK_{}_{}", repo, stack.number),
        "number": stack.number,
        "size": nodes.len(),
        "baseRefName": stack.base,
        "entries": { "nodes": nodes }
    })
}

fn stack_json(st: &DemoState, stack: &DemoStack) -> Value {
    let prs: Vec<Value> = stack
        .pull_requests
        .iter()
        .filter_map(|&n| {
            let pr = st.issues.get(&(stack.repo.clone(), n))?.pr.as_ref()?;
            Some(json!({
                "number": n,
                "state": pr["state"],
                "draft": pr["draft"],
                "merged_at": pr["merged_at"],
                "head": { "ref": pr["head"]["ref"], "sha": pr["head"]["sha"] }
            }))
        })
        .collect();
    json!({
        "number": stack.number,
        "open": prs.iter().any(|p| p["state"] == "open"),
        "base": { "ref": stack.base, "sha": "0011223344556677889900112233445566778899" },
        "pull_requests": prs,
    })
}

fn validate_chain(
    st: &DemoState,
    repo: &str,
    expected_first_base: Option<&str>,
    prs: &[u64],
) -> Result<String, String> {
    if prs.is_empty() {
        return Err("pull_requests must not be empty".into());
    }
    let mut prev_head: Option<String> = expected_first_base.map(str::to_string);
    let mut base_ref = String::new();
    for (i, &n) in prs.iter().enumerate() {
        let Some(pr) = st.issues.get(&(repo.into(), n)).and_then(|d| d.pr.as_ref()) else {
            return Err(format!("Pull request #{n} not found"));
        };
        let base = pr["base"]["ref"].as_str().unwrap_or_default().to_string();
        let head = pr["head"]["ref"].as_str().unwrap_or_default().to_string();
        if i == 0 {
            base_ref = base.clone();
        }
        if let Some(expected) = &prev_head
            && base != *expected
        {
            return Err(format!("Pull request #{n} base '{base}' does not match '{expected}'"));
        }
        prev_head = Some(head);
    }
    Ok(base_ref)
}

pub(crate) fn handle(st: &mut DemoState, method: &str, segs: &[&str], query: &str, body: &str) -> Option<(u16, Value)> {
    match (method, segs) {
        ("GET", ["repos", owner, name, "stacks"]) => {
            let repo = format!("{owner}/{name}");
            let filter_pr =
                query.split('&').find_map(|p| p.strip_prefix("pull_request=")).and_then(|v| v.parse::<u64>().ok());
            let list: Vec<Value> = st
                .stacks
                .stacks
                .iter()
                .filter(|s| s.repo == repo && filter_pr.is_none_or(|n| s.pull_requests.contains(&n)))
                .map(|s| stack_json(st, s))
                .collect();
            Some((200, Value::Array(list)))
        }
        ("POST", ["repos", owner, name, "stacks"]) => {
            let repo = format!("{owner}/{name}");
            let payload: Value = serde_json::from_str(body).ok()?;
            let prs: Vec<u64> = payload["pull_requests"].as_array()?.iter().filter_map(Value::as_u64).collect();
            let base = match validate_chain(st, &repo, None, &prs) {
                Ok(b) => b,
                Err(msg) => return Some((422, json!({ "message": msg }))),
            };
            let number = st.stacks.next_stack;
            st.stacks.next_stack += 1;
            let stack = DemoStack { repo, number, base, pull_requests: prs, queued: vec![] };
            let reply = stack_json(st, &stack);
            st.stacks.stacks.push(stack);
            Some((201, reply))
        }
        ("POST", ["repos", owner, name, "stacks", stack_num, "add"]) => {
            let repo = format!("{owner}/{name}");
            let stack_num: u64 = stack_num.parse().ok()?;
            let payload: Value = serde_json::from_str(body).ok()?;
            let prs: Vec<u64> = payload["pull_requests"].as_array()?.iter().filter_map(Value::as_u64).collect();
            let idx = st.stacks.stacks.iter().position(|s| s.repo == repo && s.number == stack_num)?;
            let top = *st.stacks.stacks[idx].pull_requests.last()?;
            let top_head = st
                .issues
                .get(&(repo.clone(), top))
                .and_then(|d| d.pr.as_ref())
                .and_then(|pr| pr["head"]["ref"].as_str())
                .map(str::to_string)?;
            if let Err(msg) = validate_chain(st, &repo, Some(&top_head), &prs) {
                return Some((422, json!({ "message": msg })));
            }
            st.stacks.stacks[idx].pull_requests.extend(prs);
            let reply = stack_json(st, &st.stacks.stacks[idx]);
            Some((200, reply))
        }
        ("POST", ["repos", owner, name, "stacks", stack_num, "unstack"]) => {
            let repo = format!("{owner}/{name}");
            let stack_num: u64 = stack_num.parse().ok()?;
            let idx = st.stacks.stacks.iter().position(|s| s.repo == repo && s.number == stack_num)?;
            if st.stacks.stacks[idx].queued.is_empty() {
                st.stacks.stacks.remove(idx);
                Some((204, json!({})))
            } else {
                let queued = st.stacks.stacks[idx].queued.clone();
                st.stacks.stacks[idx].pull_requests.retain(|n| queued.contains(n));
                let reply = stack_json(st, &st.stacks.stacks[idx]);
                Some((200, reply))
            }
        }
        ("PUT", ["repos", owner, name, "pulls", num, "merge-async"]) => {
            let repo = format!("{owner}/{name}");
            let num: u64 = num.parse().ok()?;
            let Some(pr) = st.issues.get(&(repo.clone(), num)).and_then(|d| d.pr.as_ref()) else {
                return Some((404, json!({ "message": "Not Found" })));
            };
            if pr["state"] != "open" || pr["draft"] == true {
                return Some((400, json!({ "message": "Pull request is not ready to merge" })));
            }
            if let Some((existing_uuid, _)) = st.stacks.merges.iter().find(|(_, m)| m.repo == repo && m.number == num) {
                return Some((
                    409,
                    json!({
                        "status": "pending",
                        "details": { "message": "A merge is already in progress", "uuid": existing_uuid }
                    }),
                ));
            }
            let below: Vec<u64> = st
                .stacks
                .stacks
                .iter()
                .find(|s| s.repo == repo && s.pull_requests.contains(&num))
                .map(|s| s.pull_requests.iter().copied().take_while(|&n| n != num).collect())
                .unwrap_or_default();
            let uuid = format!("merge-uuid-{}", st.stacks.next_uuid);
            st.stacks.next_uuid += 1;
            st.stacks.merges.insert(uuid.clone(), DemoAsyncMerge { repo, number: num, polls: 0, below });
            Some((
                202,
                json!({
                    "status": "pending",
                    "details": { "message": "Merge in progress", "uuid": uuid }
                }),
            ))
        }
        ("GET", ["repos", owner, name, "pulls", num, "merge-async", uuid]) => {
            let repo = format!("{owner}/{name}");
            let num: u64 = num.parse().ok()?;
            let Some(entry) = st.stacks.merges.get_mut(*uuid) else {
                return Some((404, json!({ "message": "Not Found" })));
            };
            if entry.repo != repo || entry.number != num {
                return Some((404, json!({ "message": "Not Found" })));
            }
            if entry.polls == 0 {
                entry.polls = 1;
                return Some((
                    200,
                    json!({
                        "status": "pending",
                        "details": { "message": "Merge in progress", "uuid": uuid }
                    }),
                ));
            }
            let entry = st.stacks.merges.remove(*uuid)?;
            let now = data::now_iso();
            let mut merged_nums = entry.below;
            merged_nums.push(num);
            let mut final_sha = String::new();
            for n in &merged_nums {
                if let Some(d) = st.issues.get_mut(&(repo.clone(), *n)) {
                    if let Some(pr) = &mut d.pr
                        && pr["state"] == "open"
                    {
                        pr["state"] = json!("closed");
                        pr["merged"] = json!(true);
                        pr["merged_at"] = json!(now);
                        if *n == num {
                            final_sha = pr["head"]["sha"].as_str().unwrap_or_default().to_string();
                        }
                    }
                    if d.issue["state"] == "open" {
                        d.issue["state"] = json!("closed");
                        d.issue["pull_request"]["merged_at"] = json!(now);
                    }
                }
            }
            Some((
                200,
                json!({
                    "status": "merged",
                    "details": { "message": "Pull request successfully merged", "uuid": uuid, "sha": final_sha }
                }),
            ))
        }
        _ => None,
    }
}
