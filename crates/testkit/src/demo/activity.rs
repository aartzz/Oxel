//! Pushes, deployments and comments on commits of the demo.

use serde_json::{Value, json};

use super::{DemoState, code::SHA_HEAD, data, pct_decode_lossy, to_html};

const SHA_PREV: &str = "b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3";
const SHA_OLD: &str = "c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4";
const SHA_FEAT: &str = "d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5";
const SHA_STALE: &str = "e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6";
const SHA_E1: &str = "1122334455667788990011223344556677889900";
const SHA_E2: &str = "2233445566778899001122334455667788990011";
const SHA_E3: &str = "3344556677889900112233445566778899001122";
const SHA_E4: &str = "4455667788990011223344556677889900112233";
const ZERO: &str = "0000000000000000000000000000000000000000";

const ENVS: [&str; 3] = ["production", "staging", "Preview / web"];

struct PushEntry {
    secs_ago: u64,
    json: Value,
}

pub struct DemoActivity {
    pushes: Vec<PushEntry>,
    deployments: Vec<Value>,
    comments: Vec<(String, Value)>,
}

pub fn build_activity() -> DemoActivity {
    let mona = data::user(1, "mona-dev", "Mona Dev", "User");
    let sam = data::user(2, "sam-work", "Sam Work", "User");
    let ada = data::user(3, "ada", "Ada Lin", "User");
    let priya = data::user(5, "priya-ops", "Priya Ops", "User");

    let push = |id: u64, secs: u64, kind: &str, branch: &str, before: &str, after: &str, actor: &Value| PushEntry {
        secs_ago: secs,
        json: json!({
            "id": id,
            "before": before,
            "after": after,
            "ref": format!("refs/heads/{branch}"),
            "timestamp": data::ago(secs),
            "activity_type": kind,
            "actor": actor,
        }),
    };

    let d = 86_400;
    let pushes = vec![
        push(5014, 25 * 60, "push", "main", SHA_PREV, SHA_HEAD, &mona),
        push(5013, 2 * 3600, "force_push", "feat/gimbal-v2", SHA_PREV, SHA_FEAT, &ada),
        push(5012, 5 * 3600, "pr_merge", "main", SHA_OLD, SHA_PREV, &ada),
        push(5011, 18 * 3600, "push", "feat/telemetry-stream", SHA_PREV, SHA_HEAD, &sam),
        push(5010, 2 * d, "branch_creation", "feat/gimbal-v2", ZERO, SHA_PREV, &ada),
        push(5009, 4 * d, "force_push", "feat/telemetry-stream", SHA_OLD, SHA_PREV, &sam),
        push(5008, 6 * d, "branch_deletion", "experiment/nozzle-v3", SHA_STALE, ZERO, &priya),
        push(5007, 9 * d, "pr_merge", "main", SHA_E1, SHA_OLD, &mona),
        push(5006, 14 * d, "push", "main", SHA_E2, SHA_E1, &priya),
        push(5005, 19 * d, "branch_creation", "experiment/nozzle-v3", ZERO, SHA_STALE, &priya),
        push(5004, 25 * d, "push", "legacy/mk3-adapter", SHA_E3, SHA_STALE, &sam),
        push(5003, 32 * d, "pr_merge", "main", SHA_E3, SHA_E2, &mona),
        push(5002, 37 * d, "push", "main", SHA_E4, SHA_E3, &ada),
        push(5001, 41 * d, "branch_creation", "legacy/mk3-adapter", ZERO, SHA_E4, &priya),
    ];

    let deploy = |id: u64,
                  secs: u64,
                  env: &str,
                  state: &str,
                  branch: &str,
                  sha: &str,
                  headline: &str,
                  creator: &str,
                  run: u64,
                  url: Option<&str>,
                  desc: &str| {
        let status_state = if state == "ACTIVE" { "SUCCESS" } else { state };
        let at = data::ago(secs);
        json!({
            "databaseId": id,
            "createdAt": at,
            "environment": env,
            "state": state,
            "description": desc,
            "ref": { "name": branch },
            "commitOid": sha,
            "commit": { "messageHeadline": headline },
            "creator": { "login": creator, "avatarUrl": "" },
            "latestStatus": {
                "state": status_state,
                "environmentUrl": url,
                "logUrl": format!("https://github.com/acme/rocket/actions/runs/{run}"),
                "description": desc,
                "createdAt": at,
            },
        })
    };

    let deployments = vec![
        deploy(
            8008,
            15 * 60,
            "staging",
            "IN_PROGRESS",
            "main",
            SHA_HEAD,
            "Tighten PID derivative guard and refresh docs",
            "priya-ops",
            9005,
            Some("https://staging.rocket.acme.example"),
            "Deploying build to staging",
        ),
        deploy(
            8007,
            45 * 60,
            "Preview / web",
            "ACTIVE",
            "feat/gimbal-v2",
            SHA_FEAT,
            "Stream thruster telemetry from Engine::step",
            "ada",
            9004,
            Some("https://pr-42.preview.rocket.acme.example"),
            "Preview for PR #42",
        ),
        deploy(
            8006,
            2 * 3600,
            "production",
            "ACTIVE",
            "main",
            SHA_HEAD,
            "Tighten PID derivative guard and refresh docs",
            "mona-dev",
            9002,
            Some("https://rocket.acme.example"),
            "Release v1.5.0-rc.1",
        ),
        deploy(
            8005,
            6 * 3600,
            "staging",
            "FAILURE",
            "feat/telemetry-stream",
            SHA_HEAD,
            "Tighten PID derivative guard and refresh docs",
            "sam-work",
            8900,
            None,
            "Smoke test failed on staging",
        ),
        deploy(
            8004,
            d,
            "staging",
            "ACTIVE",
            "main",
            SHA_PREV,
            "Add 3,000-line atmospheric pressure lookup table",
            "priya-ops",
            8899,
            Some("https://staging.rocket.acme.example"),
            "Staging soak test",
        ),
        deploy(
            8003,
            3 * d,
            "production",
            "INACTIVE",
            "main",
            SHA_PREV,
            "Add 3,000-line atmospheric pressure lookup table",
            "mona-dev",
            8898,
            Some("https://rocket.acme.example"),
            "Release v1.4.0",
        ),
        deploy(
            8002,
            5 * d,
            "Preview / web",
            "INACTIVE",
            "feat/gimbal-v2",
            SHA_PREV,
            "Add 3,000-line atmospheric pressure lookup table",
            "ada",
            8897,
            Some("https://pr-42.preview.rocket.acme.example"),
            "Earlier preview for PR #42",
        ),
        deploy(
            8001,
            14 * d,
            "production",
            "INACTIVE",
            "main",
            SHA_OLD,
            "Initial propulsion, guidance, and telemetry scaffolding",
            "priya-ops",
            8896,
            Some("https://rocket.acme.example"),
            "Release v1.3.0",
        ),
    ];

    let comments = vec![
        (
            "acme/rocket".into(),
            make_comment(
                9501,
                "acme/rocket",
                SHA_HEAD,
                &ada,
                "Good catch on the zero `dt` guard — that bit us during dry-run replay last week.",
                None,
                None,
                None,
                data::mins_ago(18),
            ),
        ),
        (
            "acme/rocket".into(),
            make_comment(
                9502,
                "acme/rocket",
                SHA_HEAD,
                &priya,
                "Should we also clamp `dt` to a small positive floor or is `0.0` exact enough?",
                Some("src/guidance/pid.rs"),
                Some(5),
                Some(15),
                data::mins_ago(10),
            ),
        ),
    ];

    DemoActivity { pushes, deployments, comments }
}

#[allow(clippy::too_many_arguments)]
fn make_comment(
    id: u64,
    repo: &str,
    sha: &str,
    user: &Value,
    body: &str,
    path: Option<&str>,
    position: Option<u64>,
    line: Option<u64>,
    at: String,
) -> Value {
    json!({
        "id": id,
        "node_id": format!("CC_{id}"),
        "user": user,
        "body": body,
        "body_html": to_html(body),
        "path": path,
        "position": position,
        "line": line,
        "commit_id": sha,
        "created_at": at,
        "updated_at": at,
        "html_url": format!("https://github.com/{repo}/commit/{sha}#commitcomment-{id}"),
        "author_association": "MEMBER",
        "reactions": data::empty_reactions(),
    })
}

fn param(query: &str, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    query.split('&').find_map(|p| p.strip_prefix(&prefix)).map(pct_decode_lossy).filter(|v| !v.is_empty())
}

pub fn handle(
    st: &mut DemoState,
    act: &mut DemoActivity,
    (method, segs, query, body): (&str, &[&str], &str, &str),
    user: &Value,
) -> Option<(u16, Value)> {
    let ["repos", owner, name, rest @ ..] = segs else { return None };
    let repo = format!("{owner}/{name}");
    match (method, rest) {
        ("GET", ["activity"]) => Some(list_activity(st, act, &repo, query)),
        ("GET", ["commits", sha, "comments"]) => {
            if !st.repos.contains_key(&repo) {
                return None;
            }
            let list: Vec<Value> = act
                .comments
                .iter()
                .filter(|(r, c)| {
                    r == &repo && c["commit_id"].as_str().is_some_and(|s| s == *sha || s.starts_with(*sha))
                })
                .map(|(_, c)| c.clone())
                .collect();
            Some((200, Value::Array(list)))
        }
        ("POST", ["commits", sha, "comments"]) => {
            if !st.repos.contains_key(&repo) {
                return None;
            }
            let payload: Value = serde_json::from_str(body).ok()?;
            let text = payload["body"].as_str()?;
            let id = st.next_id();
            let comment = make_comment(
                id,
                &repo,
                sha,
                user,
                text,
                payload["path"].as_str(),
                payload["position"].as_u64(),
                payload["line"].as_u64(),
                data::now_iso(),
            );
            act.comments.push((repo, comment.clone()));
            Some((201, comment))
        }
        ("PATCH", ["comments", cid]) => {
            let cid: u64 = cid.parse().ok()?;
            let payload: Value = serde_json::from_str(body).ok()?;
            let text = payload["body"].as_str()?;
            let (_, comment) = act.comments.iter_mut().find(|(r, c)| r == &repo && c["id"].as_u64() == Some(cid))?;
            comment["body"] = json!(text);
            comment["body_html"] = json!(to_html(text));
            comment["updated_at"] = json!(data::now_iso());
            Some((200, comment.clone()))
        }
        ("DELETE", ["comments", cid]) => {
            let cid: u64 = cid.parse().ok()?;
            let before = act.comments.len();
            act.comments.retain(|(r, c)| !(r == &repo && c["id"].as_u64() == Some(cid)));
            if act.comments.len() < before {
                Some((204, json!({})))
            } else {
                Some((404, json!({ "message": "Not Found" })))
            }
        }
        ("POST", ["comments", cid, "reactions"]) => {
            let cid: u64 = cid.parse().ok()?;
            let content = serde_json::from_str::<Value>(body).ok()?["content"].as_str()?.to_string();
            let id = st.next_id();
            let (_, comment) = act.comments.iter_mut().find(|(r, c)| r == &repo && c["id"].as_u64() == Some(cid))?;
            if st.my_reactions.insert((comment["node_id"].as_str().unwrap_or_default().into(), content.clone())) {
                super::bump_reaction(&mut comment["reactions"], &content);
            }
            Some((201, json!({ "id": id, "content": content, "user": user })))
        }
        ("GET", ["commits", sha, "pulls"]) => {
            if !st.repos.contains_key(&repo) {
                return None;
            }
            let pulls = if repo == "acme/rocket" && SHA_HEAD.starts_with(*sha) {
                st.issues.get(&(repo, 42)).and_then(|d| d.pr.clone()).into_iter().collect()
            } else {
                vec![]
            };
            Some((200, Value::Array(pulls)))
        }
        ("GET", ["compare", spec @ ..]) if repo == "acme/rocket" => compare_contained(st, spec),
        _ => None,
    }
}

fn list_activity(st: &DemoState, act: &DemoActivity, repo: &str, query: &str) -> (u16, Value) {
    if repo == "mona-dev/website" {
        return (403, json!({ "message": "Must have push access to view repository activity." }));
    }
    if repo != "acme/rocket" {
        return if st.repos.contains_key(repo) { (200, json!([])) } else { (404, json!({ "message": "Not Found" })) };
    }
    let want_ref = param(query, "ref");
    let want_ref = want_ref.as_deref().map(|r| r.strip_prefix("refs/heads/").unwrap_or(r));
    let want_actor = param(query, "actor");
    let want_kind = param(query, "activity_type");
    let max_secs = match param(query, "time_period").as_deref() {
        Some("day") => 86_400,
        Some("week") => 7 * 86_400,
        Some("month") => 30 * 86_400,
        Some("quarter") => 90 * 86_400,
        Some("year") => 365 * 86_400,
        _ => u64::MAX,
    };
    let limit = param(query, "per_page").and_then(|n| n.parse::<usize>().ok()).unwrap_or(100);
    let items: Vec<Value> = act
        .pushes
        .iter()
        .filter(|e| e.secs_ago <= max_secs)
        .filter(|e| {
            want_ref.is_none_or(|want| {
                e.json["ref"].as_str().map(|r| r.strip_prefix("refs/heads/").unwrap_or(r)) == Some(want)
            })
        })
        .filter(|e| {
            want_actor
                .as_deref()
                .is_none_or(|want| e.json["actor"]["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(want)))
        })
        .filter(|e| want_kind.as_deref().is_none_or(|want| e.json["activity_type"].as_str() == Some(want)))
        .take(limit)
        .map(|e| e.json.clone())
        .collect();
    (200, Value::Array(items))
}

/// Only answers commits already on `main`; branch comparisons fall through to `code.rs`.
fn compare_contained(st: &DemoState, spec: &[&str]) -> Option<(u16, Value)> {
    let joined = spec.iter().map(|s| pct_decode_lossy(s)).collect::<Vec<_>>().join("/");
    let (base, head) = joined.split_once("...")?;
    if base != "main" && base != head {
        return None;
    }
    let idx = st.code.commits.iter().position(|c| c["sha"].as_str() == Some(head))?;
    let status = if idx == 0 { "identical" } else { "behind" };
    Some((
        200,
        json!({
            "status": status,
            "ahead_by": 0,
            "behind_by": idx,
            "total_commits": 0,
            "base_commit": st.code.commits[0],
            "merge_base_commit": st.code.commits[idx],
            "commits": [],
            "files": [],
        }),
    ))
}

pub fn handle_graphql(st: &DemoState, act: &DemoActivity, body: &str) -> Option<(u16, Value)> {
    let req: Value = serde_json::from_str(body).ok()?;
    let query = req["query"].as_str()?;
    let vars = &req["variables"];
    let repo = format!("{}/{}", vars["owner"].as_str().unwrap_or(""), vars["name"].as_str().unwrap_or(""));

    if query.contains("query Deployments") {
        if !st.repos.contains_key(&repo) {
            return Some((200, json!({ "data": { "repository": null } })));
        }
        if repo != "acme/rocket" {
            return Some((
                200,
                json!({
                    "data": {
                        "repository": {
                            "environments": { "totalCount": 0, "nodes": [] },
                            "deployments": {
                                "totalCount": 0,
                                "pageInfo": { "hasNextPage": false, "endCursor": null },
                                "nodes": [],
                            },
                        }
                    }
                }),
            ));
        }
        let envs: Vec<Value> = ENVS
            .iter()
            .map(|&name| {
                let latest = act.deployments.iter().find(|d| {
                    d["environment"] == name
                        && !matches!(d["state"].as_str(), Some("IN_PROGRESS" | "QUEUED" | "PENDING" | "WAITING"))
                });
                json!({ "name": name, "latestCompletedDeployment": latest })
            })
            .collect();
        let wanted: Vec<&str> =
            vars["environments"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let filtered: Vec<&Value> = act
            .deployments
            .iter()
            .filter(|d| wanted.is_empty() || d["environment"].as_str().is_some_and(|e| wanted.contains(&e)))
            .collect();
        let total = filtered.len();
        let start = vars["after"].as_str().and_then(|c| c.parse::<usize>().ok()).map_or(0, |n| n + 1);
        let page: Vec<Value> = filtered.iter().skip(start).take(30).map(|&d| d.clone()).collect();
        let end = start + page.len();
        let has_next = end < total;
        let end_cursor = (!page.is_empty()).then(|| (end - 1).to_string());
        return Some((
            200,
            json!({
                "data": {
                    "repository": {
                        "environments": { "totalCount": envs.len(), "nodes": envs },
                        "deployments": {
                            "totalCount": total,
                            "pageInfo": { "hasNextPage": has_next, "endCursor": end_cursor },
                            "nodes": page,
                        },
                    }
                }
            }),
        ));
    }

    if query.contains("query PullDeployments") {
        if !st.repos.contains_key(&repo) {
            return Some((200, json!({ "data": { "repository": null } })));
        }
        let nodes = if repo == "acme/rocket" && vars["number"].as_u64() == Some(42) {
            let preview = act.deployments.iter().find(|d| d["environment"] == "Preview / web").cloned();
            preview.map(|d| vec![json!({ "commit": { "deployments": { "nodes": [d] } } })]).unwrap_or_default()
        } else {
            vec![]
        };
        return Some((200, json!({ "data": { "repository": { "pullRequest": { "commits": { "nodes": nodes } } } } })));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::start_on;

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into()
    }

    fn get(a: &ureq::Agent, url: &str) -> (u16, Value) {
        let mut r = a.get(url).header("Authorization", "Bearer demo-1").call().unwrap();
        (r.status().as_u16(), serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap())
    }

    fn gql(a: &ureq::Agent, base: &str, query: &str, vars: Value) -> Value {
        let mut r = a
            .post(format!("{base}/graphql"))
            .header("Authorization", "Bearer demo-1")
            .send(json!({ "query": query, "variables": vars }).to_string())
            .unwrap();
        assert_eq!(r.status(), 200);
        serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap()
    }

    #[test]
    fn activity_filters_and_permissions() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        let (s, err) = get(&a, &format!("{base}/repos/mona-dev/website/activity"));
        assert_eq!(s, 403);
        assert_eq!(err["message"], "Must have push access to view repository activity.");

        let (s, empty) = get(&a, &format!("{base}/repos/acme/website/activity"));
        assert_eq!((s, empty.as_array().unwrap().len()), (200, 0));

        let (s, with_prefix) = get(&a, &format!("{base}/repos/acme/rocket/activity?ref=refs/heads/feat/gimbal-v2"));
        let (_, plain) = get(&a, &format!("{base}/repos/acme/rocket/activity?ref=feat/gimbal-v2"));
        assert_eq!(s, 200);
        assert_eq!(with_prefix, plain);
        assert_eq!(plain.as_array().unwrap().len(), 2);

        let (_, day) = get(&a, &format!("{base}/repos/acme/rocket/activity?time_period=day"));
        let (_, week) = get(&a, &format!("{base}/repos/acme/rocket/activity?time_period=week"));
        let (_, month) = get(&a, &format!("{base}/repos/acme/rocket/activity?time_period=month"));
        let (_, quarter) = get(&a, &format!("{base}/repos/acme/rocket/activity?time_period=quarter"));
        assert!(day.as_array().unwrap().len() < week.as_array().unwrap().len());
        assert!(week.as_array().unwrap().len() < month.as_array().unwrap().len());
        assert!(month.as_array().unwrap().len() < quarter.as_array().unwrap().len());

        let (_, ada) = get(&a, &format!("{base}/repos/acme/rocket/activity?actor=ada"));
        assert!(ada.as_array().unwrap().iter().all(|e| e["actor"]["login"] == "ada"));
    }

    #[test]
    fn deployments_pulls_and_compare() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        let all = gql(&a, &base, "query Deployments", json!({ "owner": "acme", "name": "rocket" }));
        let repo = &all["data"]["repository"];
        assert_eq!(repo["environments"]["totalCount"], 3);
        assert_eq!(repo["deployments"]["totalCount"], 8);

        let paged = gql(&a, &base, "query Deployments", json!({ "owner": "acme", "name": "rocket", "after": "5" }));
        assert_eq!(paged["data"]["repository"]["deployments"]["nodes"].as_array().unwrap().len(), 2);

        let prod = gql(
            &a,
            &base,
            "query Deployments",
            json!({ "owner": "acme", "name": "rocket", "environments": ["production"] }),
        );
        let nodes = prod["data"]["repository"]["deployments"]["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 3);
        assert!(nodes.iter().all(|d| d["environment"] == "production"));

        let pr42 = gql(&a, &base, "query PullDeployments", json!({ "owner": "acme", "name": "rocket", "number": 42 }));
        let pr42_nodes = pr42["data"]["repository"]["pullRequest"]["commits"]["nodes"].as_array().unwrap();
        assert_eq!(pr42_nodes.len(), 1);
        assert_eq!(pr42_nodes[0]["commit"]["deployments"]["nodes"][0]["environment"], "Preview / web");

        let pr40 = gql(&a, &base, "query PullDeployments", json!({ "owner": "acme", "name": "rocket", "number": 40 }));
        assert!(pr40["data"]["repository"]["pullRequest"]["commits"]["nodes"].as_array().unwrap().is_empty());

        let (s, pulls) = get(&a, &format!("{base}/repos/acme/rocket/commits/{SHA_HEAD}/pulls"));
        assert_eq!((s, pulls.as_array().unwrap().len(), pulls[0]["number"].as_u64()), (200, 1, Some(42)));
        let (_, none) = get(&a, &format!("{base}/repos/acme/rocket/commits/{SHA_PREV}/pulls"));
        assert!(none.as_array().unwrap().is_empty());

        let (_, same) = get(&a, &format!("{base}/repos/acme/rocket/compare/main...{SHA_HEAD}?per_page=1"));
        assert_eq!(
            (same["status"].as_str(), same["ahead_by"].as_u64(), same["behind_by"].as_u64()),
            (Some("identical"), Some(0), Some(0))
        );
        let (_, behind) = get(&a, &format!("{base}/repos/acme/rocket/compare/main...{SHA_PREV}?per_page=1"));
        assert_eq!(
            (behind["status"].as_str(), behind["ahead_by"].as_u64(), behind["behind_by"].as_u64()),
            (Some("behind"), Some(0), Some(1))
        );
    }
}
