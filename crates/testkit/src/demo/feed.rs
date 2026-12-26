//! Invented activity feed events and batched repository cards for the Home feed.

use serde_json::{Map, Value, json};

use super::{DemoState, data::ago};

const HOUR: u64 = 3600;
const DAY: u64 = 86_400;

fn event(id: &str, kind: &str, actor: &str, repo: &str, secs_ago: u64, payload: Value) -> Value {
    json!({
        "id": id,
        "type": kind,
        "actor": { "login": actor, "avatar_url": "" },
        "repo": { "name": repo },
        "public": true,
        "created_at": ago(secs_ago),
        "payload": payload,
    })
}

/// 40 invented events covering all 10 kinds, two repeated ids, one unknown type, one non-release bot,
/// one release bot, and events with omitted titles / minimal push payloads.
fn demo_events() -> Vec<Value> {
    let mut out = vec![
        // 1-4: Four people starring acme/rocket within 24h -> grouped ("mona-dev and 3 others starred acme/rocket")
        event("ev-01", "WatchEvent", "mona-dev", "acme/rocket", 2 * HOUR, json!({ "action": "started" })),
        event("ev-02", "WatchEvent", "ada", "acme/rocket", 4 * HOUR, json!({ "action": "started" })),
        event("ev-03", "WatchEvent", "linus-k", "acme/rocket", 7 * HOUR, json!({ "action": "started" })),
        event("ev-04", "WatchEvent", "priya-ops", "acme/rocket", 11 * HOUR, json!({ "action": "started" })),
        // 5-8: One person (ada) starring 4 different repos within 24h -> grouped ("ada starred 4 repositories")
        event("ev-05", "WatchEvent", "ada", "moonbase/api", 3 * HOUR, json!({ "action": "started" })),
        event("ev-06", "WatchEvent", "ada", "moonbase/cli", 5 * HOUR, json!({ "action": "started" })),
        event("ev-07", "WatchEvent", "ada", "acme/rocket-sim", 6 * HOUR, json!({ "action": "started" })),
        event("ev-08", "WatchEvent", "ada", "acme/telemetry-kit", 8 * HOUR, json!({ "action": "started" })),
        // 9: ReleaseEvent by a human
        event(
            "ev-09",
            "ReleaseEvent",
            "priya-ops",
            "acme/rocket",
            9 * HOUR,
            json!({ "action": "published", "release": { "tag_name": "v2.4.0", "name": "v2.4.0 — Cold Start" } }),
        ),
        // 10: ReleaseEvent by a bot (kept because it's a release!)
        event(
            "ev-10",
            "ReleaseEvent",
            "release-bot[bot]",
            "moonbase/cli",
            14 * HOUR,
            json!({ "action": "published", "release": { "tag_name": "v0.9.1", "name": null } }),
        ),
        // 11: PullRequestEvent WITHOUT title (only number and url)
        event(
            "ev-11",
            "PullRequestEvent",
            "linus-k",
            "acme/rocket",
            16 * HOUR,
            json!({ "action": "opened", "number": 42, "pull_request": { "number": 42, "url": "https://api.github.com/repos/acme/rocket/pulls/42" } }),
        ),
        // 12: PullRequestEvent merged WITH title
        event(
            "ev-12",
            "PullRequestEvent",
            "ada",
            "moonbase/api",
            18 * HOUR,
            json!({ "action": "closed", "number": 11, "pull_request": { "number": 11, "title": "Add launch window pagination", "merged": true } }),
        ),
        // 13: IssuesEvent WITHOUT title
        event(
            "ev-13",
            "IssuesEvent",
            "mina-sol",
            "acme/rocket",
            20 * HOUR,
            json!({ "action": "opened", "issue": { "number": 38 } }),
        ),
        // 14: IssuesEvent closed WITH title
        event(
            "ev-14",
            "IssuesEvent",
            "mona-dev",
            "acme/website",
            22 * HOUR,
            json!({ "action": "closed", "issue": { "number": 3, "title": "Fix countdown layout on narrow screens" } }),
        ),
        // 15: PushEvent with minimal payload (only ref, head, before, push_id; no commits, no size)
        event(
            "ev-15",
            "PushEvent",
            "ada",
            "acme/rocket",
            23 * HOUR,
            json!({ "ref": "refs/heads/main", "head": "a1b2c3d4", "before": "00112233", "push_id": 9001 }),
        ),
        // 16: ForkEvent
        event(
            "ev-16",
            "ForkEvent",
            "mina-sol",
            "acme/rocket",
            26 * HOUR,
            json!({ "forkee": { "full_name": "mina-sol/rocket" } }),
        ),
        // 17: CreateEvent (repository)
        event(
            "ev-17",
            "CreateEvent",
            "linus-k",
            "linus-k/nozzle-bench",
            28 * HOUR,
            json!({ "ref_type": "repository", "ref": null }),
        ),
        // 18: CreateEvent (branch — should be skipped!)
        event(
            "ev-18",
            "CreateEvent",
            "linus-k",
            "acme/rocket",
            29 * HOUR,
            json!({ "ref_type": "branch", "ref": "stage-2" }),
        ),
        // 19: PublicEvent
        event("ev-19", "PublicEvent", "priya-ops", "acme/ground-station", 30 * HOUR, json!({})),
        // 20: MemberEvent
        event(
            "ev-20",
            "MemberEvent",
            "mona-dev",
            "acme/rocket",
            32 * HOUR,
            json!({ "action": "added", "member": { "login": "mina-sol", "avatar_url": "" } }),
        ),
        // 21: DiscussionEvent with title
        event(
            "ev-21",
            "DiscussionEvent",
            "ada",
            "acme/rocket",
            34 * HOUR,
            json!({ "action": "created", "discussion": { "number": 101, "title": "Telemetry v3 framing" } }),
        ),
        // 22: DiscussionEvent without title
        event(
            "ev-22",
            "DiscussionEvent",
            "priya-ops",
            "moonbase/api",
            36 * HOUR,
            json!({ "action": "created", "discussion": { "number": 44 } }),
        ),
        // 23: Unknown event type (must be skipped cleanly)
        event("ev-23", "SponsorEvent", "ada", "acme/rocket", 37 * HOUR, json!({ "action": "created" })),
        // 24: Non-release bot event (must be skipped cleanly)
        event(
            "ev-24",
            "PushEvent",
            "dependabot[bot]",
            "acme/rocket",
            38 * HOUR,
            json!({ "ref": "refs/heads/deps/bump", "head": "111", "before": "000", "push_id": 9002 }),
        ),
        // 25-26: Two repeated event ids (must count only once)
        event("ev-01", "WatchEvent", "mona-dev", "acme/rocket", 2 * HOUR, json!({ "action": "started" })),
        event(
            "ev-15",
            "PushEvent",
            "ada",
            "acme/rocket",
            23 * HOUR,
            json!({ "ref": "refs/heads/main", "push_id": 9001 }),
        ),
        // 27-40: Older distinct groups across days so total groups > 15 ("Show more" is exercised)
        event("ev-27", "WatchEvent", "linus-k", "acme/star-tracker", 2 * DAY, json!({ "action": "started" })),
        event(
            "ev-28",
            "ForkEvent",
            "priya-ops",
            "moonbase/cli",
            2 * DAY + 2 * HOUR,
            json!({ "forkee": { "full_name": "priya-ops/cli" } }),
        ),
        event("ev-29", "CreateEvent", "mina-sol", "mina-sol/gimbal-sim", 3 * DAY, json!({ "ref_type": "repository" })),
        event("ev-30", "PublicEvent", "ada", "ada/orbit-notes", 3 * DAY + 4 * HOUR, json!({})),
        event(
            "ev-31",
            "ReleaseEvent",
            "mona-dev",
            "acme/website",
            4 * DAY,
            json!({ "action": "published", "release": { "tag_name": "v1.3.0", "name": "v1.3.0" } }),
        ),
        event(
            "ev-32",
            "PushEvent",
            "priya-ops",
            "moonbase/api",
            4 * DAY + 3 * HOUR,
            json!({ "ref": "refs/heads/release", "head": "bb22cc33", "before": "aa11bb22", "push_id": 9003 }),
        ),
        event(
            "ev-33",
            "PullRequestEvent",
            "mina-sol",
            "acme/website",
            5 * DAY,
            json!({ "action": "closed", "number": 7, "pull_request": { "number": 7, "title": "Update launch schedule", "merged": false } }),
        ),
        event(
            "ev-34",
            "IssuesEvent",
            "linus-k",
            "moonbase/cli",
            5 * DAY + 5 * HOUR,
            json!({ "action": "opened", "issue": { "number": 12, "title": "Support offline telemetry replay" } }),
        ),
        event(
            "ev-35",
            "MemberEvent",
            "ada",
            "moonbase/api",
            6 * DAY,
            json!({ "action": "added", "member": { "login": "linus-k", "avatar_url": "" } }),
        ),
        event(
            "ev-36",
            "WatchEvent",
            "mina-sol",
            "acme/flight-rules",
            6 * DAY + 3 * HOUR,
            json!({ "action": "started" }),
        ),
        event(
            "ev-37",
            "PushEvent",
            "mona-dev",
            "moonbase/cli",
            7 * DAY,
            json!({ "ref": "refs/heads/main", "head": "dd44ee55", "before": "cc33dd44", "push_id": 9004 }),
        ),
        event(
            "ev-38",
            "ReleaseEvent",
            "ada",
            "moonbase/api",
            8 * DAY,
            json!({ "action": "published", "release": { "tag_name": "v3.0.0", "name": "v3.0.0" } }),
        ),
        event(
            "ev-39",
            "CreateEvent",
            "priya-ops",
            "priya-ops/launch-alerts",
            9 * DAY,
            json!({ "ref_type": "repository" }),
        ),
        event("ev-40", "PublicEvent", "linus-k", "linus-k/propellant-calc", 10 * DAY, json!({})),
    ];
    debug_assert_eq!(out.len(), 40);
    // Keep exact count of 40.
    out.truncate(40);
    out
}

/// REST `GET /users/{login}/received_events`.
pub(crate) fn handle_rest(method: &str, segs: &[&str]) -> Option<(u16, Value)> {
    if method != "GET" {
        return None;
    }
    let ["users", _login, "received_events"] = segs else { return None };
    Some((200, Value::Array(demo_events())))
}

/// GraphQL `query FeedRepos(...)` returning batched repo cards by alias `r0`, `r1`, …
pub(crate) fn handle_graphql(st: &DemoState, query: &str, vars: &Value) -> Option<Value> {
    if !query.contains("query FeedRepos") {
        return None;
    }
    let mut data = Map::new();
    let mut errors = vec![];
    let mut i = 0usize;
    while let (Some(owner), Some(name)) =
        (vars.get(format!("o{i}")).and_then(Value::as_str), vars.get(format!("n{i}")).and_then(Value::as_str))
    {
        let full = format!("{owner}/{name}");
        if name.eq_ignore_ascii_case("gone") {
            let message = format!("Could not resolve to a Repository with the name '{full}'.");
            errors.push(json!({ "type": "NOT_FOUND", "path": [format!("r{i}")], "message": message }));
            data.insert(format!("r{i}"), Value::Null);
            i += 1;
            continue;
        }
        let starred = st.starred.iter().any(|s| s.eq_ignore_ascii_case(&full));
        let card = if let Some(repo) = st.repos.iter().find(|(k, _)| k.eq_ignore_ascii_case(&full)).map(|(_, v)| v) {
            let lang = repo["language"].as_str().unwrap_or("Rust");
            let color = match lang {
                "TypeScript" => "#3178c6",
                "Python" => "#3572a5",
                _ => "#dea584",
            };
            json!({
                "nameWithOwner": repo["full_name"],
                "description": repo["description"],
                "primaryLanguage": { "name": lang, "color": color },
                "stargazerCount": repo["stargazers_count"].as_u64().unwrap_or(0) + u64::from(starred),
                "viewerHasStarred": starred,
                "isPrivate": repo["private"],
                "isArchived": repo["archived"],
                "isFork": repo["fork"],
            })
        } else {
            let (desc, lang, color, stars) = match full.to_ascii_lowercase().as_str() {
                "acme/rocket-sim" => ("Trajectory and wind-tunnel simulation toolkit.", "Python", "#3572a5", 2610u64),
                "acme/telemetry-kit" => ("Low-latency telemetry decoder and visualizer.", "Rust", "#dea584", 890),
                "acme/ground-station" => {
                    ("Mission control dashboards for small rockets.", "TypeScript", "#3178c6", 540)
                }
                "acme/star-tracker" => ("Optical attitude determination firmware.", "Rust", "#dea584", 710),
                "acme/flight-rules" => ("Checklists and abort criteria for test flights.", "Markdown", "#083fa1", 320),
                _ => ("Invented demo repository for the activity feed.", "Rust", "#dea584", 120),
            };
            json!({
                "nameWithOwner": full,
                "description": desc,
                "primaryLanguage": { "name": lang, "color": color },
                "stargazerCount": stars + u64::from(starred),
                "viewerHasStarred": starred,
                "isPrivate": false,
                "isArchived": false,
                "isFork": false,
            })
        };
        data.insert(format!("r{i}"), card);
        i += 1;
    }
    match errors.is_empty() {
        true => Some(json!({ "data": data })),
        false => Some(json!({ "data": data, "errors": errors })),
    }
}
