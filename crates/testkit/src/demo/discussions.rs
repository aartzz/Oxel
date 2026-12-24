//! Invented discussions of `acme/rocket`: answers, polls, a locked one, a closed one and one with 120 comments.

use serde_json::{Value, json};

use super::{DemoState, files::markdown};

const REPO: &str = "acme/rocket";
/// Id, name, emoji, whether it takes answers, and what it's for.
const CATEGORIES: [(&str, &str, &str, bool, &str); 5] = [
    ("announcements", "Announcements", "📣", false, "Updates from maintainers"),
    ("general", "General", "💬", false, "Chat about anything and everything here"),
    ("ideas", "Ideas", "💡", false, "Share ideas for new features"),
    ("polls", "Polls", "🗳️", false, "Take a vote from the community"),
    ("q-a", "Q&A", "🙏", true, "Ask the community for help"),
];

pub(crate) struct DemoDiscussions {
    /// Whole discussions in GitHub's shape, with every comment.
    all: Vec<Value>,
}

fn category(slug: &str) -> Value {
    let (slug, name, emoji, answerable, about) =
        *CATEGORIES.iter().find(|c| c.0 == slug).expect("a category of the demo");
    json!({
        "id": format!("DIC_{slug}"), "name": name, "slug": slug, "emojiHTML": format!("<div>{emoji}</div>"),
        "description": about, "isAnswerable": answerable,
    })
}

/// Later ones are larger. The demo's days are in the past, so nothing says "in 3 hours".
fn day(n: usize) -> String {
    format!("2026-{:02}-{:02}T09:{:02}:00Z", 6 + n / 28, 1 + n % 28, n % 60)
}

fn reactions(up: u64) -> Value {
    json!([
        { "content": "THUMBS_UP", "viewerHasReacted": up > 2, "reactors": { "totalCount": up } },
        { "content": "HEART", "viewerHasReacted": false, "reactors": { "totalCount": up / 2 } },
    ])
}

fn person(login: &str) -> Value {
    json!({ "login": login, "avatarUrl": format!("https://avatars.githubusercontent.com/{login}") })
}

fn list(nodes: Vec<Value>) -> Value {
    json!({ "totalCount": nodes.len(), "nodes": nodes })
}

fn comment(id: &str, login: &str, text: &str, at: usize, replies: Vec<Value>) -> Value {
    let mine = login == "mona-dev";
    json!({
        "id": id, "databaseId": 7000 + at, "url": format!("https://github.com/{REPO}/discussions/#{id}"),
        "body": text, "bodyHTML": markdown(text), "createdAt": day(at), "lastEditedAt": null, "deletedAt": null,
        "author": person(login), "authorAssociation": if mine { "MEMBER" } else { "NONE" },
        "isAnswer": false, "isMinimized": false, "minimizedReason": null,
        "upvoteCount": at % 5, "viewerHasUpvoted": false, "viewerCanUpvote": true, "viewerCanUpdate": mine,
        "viewerCanDelete": true, "viewerCanReact": true, "viewerCanMinimize": true,
        "viewerCanMarkAsAnswer": false, "viewerCanUnmarkAsAnswer": false, "viewerDidAuthor": mine,
        "replyTo": null, "reactionGroups": reactions(at as u64 % 4), "replies": list(replies),
    })
}

fn discussion(number: u64, slug: &str, login: &str, title: &str, text: &str, comments: Vec<Value>) -> Value {
    let at = number as usize + 60;
    let mine = login == "mona-dev";
    json!({
        "id": format!("D_{number}"), "number": number, "title": title, "body": text, "bodyHTML": markdown(text),
        "url": format!("https://github.com/{REPO}/discussions/{number}"),
        "createdAt": day(at), "updatedAt": day(at + comments.len() % 40), "lastEditedAt": null,
        "closed": false, "closedAt": null, "stateReason": null, "locked": false, "activeLockReason": null,
        "author": person(login), "authorAssociation": if mine { "MEMBER" } else { "NONE" },
        "category": category(slug), "isAnswered": if slug == "q-a" { json!(false) } else { Value::Null },
        "answerChosenAt": null, "answerChosenBy": null, "answer": null, "poll": null,
        "upvoteCount": number % 9 + 1, "viewerHasUpvoted": mine, "viewerCanUpvote": true,
        "viewerCanUpdate": true, "viewerCanDelete": true, "viewerCanClose": true, "viewerCanReopen": true,
        "viewerCanLabel": true, "viewerCanReact": true, "viewerCanSubscribe": true, "viewerDidAuthor": mine,
        "viewerSubscription": if mine { "SUBSCRIBED" } else { "UNSUBSCRIBED" },
        "labels": { "nodes": [] }, "reactionGroups": reactions(number % 5), "comments": list(comments),
    })
}

fn poll(question: &str, options: &[(&str, u64)], voted: Option<usize>) -> Value {
    let nodes: Vec<Value> = options
        .iter()
        .enumerate()
        .map(|(i, (option, votes))| {
            json!({ "id": format!("PO_{question}_{i}"), "option": option, "totalVoteCount": votes, "viewerHasVoted": voted == Some(i) })
        })
        .collect();
    json!({
        "question": question, "totalVoteCount": options.iter().map(|o| o.1).sum::<u64>(),
        "viewerCanVote": voted.is_none(), "viewerHasVoted": voted.is_some(), "options": { "nodes": nodes },
    })
}

pub(crate) fn build() -> DemoDiscussions {
    let label = |name: &str, color: &str| json!({ "id": format!("L_{name}"), "name": name, "color": color, "description": null });

    let mut news = discussion(
        80,
        "announcements",
        "ada",
        "Rocket 1.4 is out",
        "Gimbal control and **telemetry frames v2**. Thanks to everyone who tested it.",
        vec![comment("DC_80_1", "priya-ops", "The upgrade took five minutes. 🚀", 141, vec![])],
    );
    news["locked"] = json!(true);

    let mut answer = comment(
        "DC_82_2",
        "linus-k",
        "Set `purge_ms` to at least 400:\n\n```toml\n[engine]\npurge_ms = 400\n```",
        144,
        vec![
            comment("DC_82_3", "mona-dev", "That fixed it, thank you!", 145, vec![]),
            comment("DC_82_4", "linus-k", "The default is changing in 1.5.", 146, vec![]),
        ],
    );
    answer["isAnswer"] = json!(true);
    answer["viewerCanUnmarkAsAnswer"] = json!(true);
    let mut asked = discussion(
        82,
        "q-a",
        "mona-dev",
        "How do I tune the purge before a cold start?",
        "The engine stalls below −20 °C. Which value should I change first?",
        vec![comment("DC_82_1", "priya-ops", "Which version is this?", 143, vec![]), answer.clone()],
    );
    asked["isAnswered"] = json!(true);
    asked["answer"] = answer;
    asked["answerChosenAt"] = json!(day(147));
    asked["answerChosenBy"] = person("mona-dev");

    let mut open = discussion(
        83,
        "polls",
        "ada",
        "Which unit should the dashboard show first?",
        "One vote each, until the end of the month.",
        vec![],
    );
    open["poll"] = poll("Thrust in", &[("Kilonewtons", 14), ("Pounds", 3), ("Both", 7)], None);
    let mut voted =
        discussion(84, "polls", "linus-k", "How often do you update?", "It helps us plan releases.", vec![]);
    voted["poll"] =
        poll("I update", &[("With every release", 21), ("Now and then", 9), ("When something breaks", 12)], Some(0));

    let mut done = discussion(85, "general", "priya-ops", "Meeting notes, June", "All points are done.", vec![]);
    (done["closed"], done["stateReason"], done["closedAt"]) = (json!(true), json!("RESOLVED"), json!(day(150)));

    let people = ["ada", "linus-k", "priya-ops", "mona-dev"];
    let long = (0..120)
        .map(|i| {
            comment(
                &format!("DC_86_{}", i + 1),
                people[i % 4],
                &format!("Launch story number {}.", i + 1),
                20 + i,
                vec![],
            )
        })
        .collect();
    let long = discussion(
        86,
        "general",
        "ada",
        "Tell us about your first launch",
        "Every story counts, also the ones that ended early.",
        long,
    );

    let mut gone = comment(
        "DC_87_1",
        "ada",
        "",
        150,
        vec![
            comment("DC_87_2", "linus-k", "I disagree, two sensors are enough.", 151, vec![]),
            comment("DC_87_3", "priya-ops", "Same here.", 152, vec![]),
        ],
    );
    (gone["deletedAt"], gone["author"], gone["bodyHTML"]) = (json!(day(153)), Value::Null, json!(""));
    let mut hidden = comment("DC_87_4", "spam-bot", "Buy cheap fuel!", 153, vec![]);
    (hidden["isMinimized"], hidden["minimizedReason"]) = (json!(true), json!("spam"));
    let mut sensors = discussion(
        87,
        "ideas",
        "linus-k",
        "A third temperature sensor",
        "Would it be worth the weight?",
        vec![gone, hidden],
    );
    sensors["labels"] = json!({ "nodes": [label("telemetry", "1f6feb"), label("hardware", "d4a72c")] });

    let all = vec![
        news,
        asked,
        open,
        voted,
        done,
        long,
        sensors,
        discussion(
            88,
            "q-a",
            "priya-ops",
            "Can I run two engines on one controller?",
            "The docs only show one.",
            vec![],
        ),
        discussion(89, "general", "linus-k", "Стартове вікно в липні", "Хто буде на місці?", vec![]),
        discussion(
            90,
            "ideas",
            "ada",
            "Which themes do you miss?",
            "Name one, with a picture if you can.",
            vec![comment("DC_90_1", "mona-dev", "A dim one for the control room.", 151, vec![])],
        ),
        discussion(91, "ideas", "mona-dev", "Ideas for the next release", "- Faster start\n- Smaller logs", vec![]),
        discussion(92, "q-a", "ada", "What does error 0x1F mean?", "It shows up right after ignition.", vec![]),
    ];
    DemoDiscussions { all }
}

/// How many are open in a repository.
pub(crate) fn open(st: &DemoState, repo: &str) -> usize {
    if repo == REPO { st.discussions.all.iter().filter(|d| d["closed"] == false).count() } else { 0 }
}

fn info(from: usize, to: usize, total: usize) -> Value {
    json!({
        "hasPreviousPage": from > 0, "hasNextPage": to < total,
        "startCursor": (from < to).then(|| format!("c{from}")), "endCursor": (from < to).then(|| format!("c{}", to - 1)),
    })
}

/// The part of a list that `first`, `after`, `last` and `before` ask for. Cursors are places in it.
fn part(all: &[Value], vars: &Value, usual: u64) -> (Vec<Value>, Value) {
    let place = |name: &str| vars[name].as_str().and_then(|c| c.strip_prefix('c')?.parse::<usize>().ok());
    let start = place("after").map_or(0, |n| n + 1).min(all.len());
    let end = place("before").unwrap_or(all.len()).clamp(start, all.len());
    let (from, to) = match vars["last"].as_u64() {
        Some(last) => (end.saturating_sub(last as usize).max(start), end),
        None => (start, (start + vars["first"].as_u64().unwrap_or(usual) as usize).min(end)),
    };
    (all[from..to].to_vec(), info(from, to, all.len()))
}

fn comments_part(discussion: &Value, vars: &Value) -> Value {
    let all = discussion["comments"]["nodes"].as_array().map(Vec::as_slice).unwrap_or_default();
    let (nodes, page) = part(all, vars, 50);
    json!({ "totalCount": all.len(), "pageInfo": page, "nodes": nodes })
}

/// Whether a discussion fits the words of GitHub's search, as far as the demo knows them.
fn fits(d: &Value, text: &str) -> bool {
    let mut rest = text.to_string();
    // A category's name may have spaces.
    if let Some((before, after)) = text.split_once("category:\"")
        && let Some((name, after)) = after.split_once('"')
    {
        if d["category"]["name"] != name {
            return false;
        }
        rest = format!("{before}{after}");
    }
    rest.split_whitespace().all(|word| match word.split_once(':') {
        Some(("repo", repo)) => repo == REPO,
        Some(("sort", _)) => true,
        Some(("is", "answered")) => d["isAnswered"] == true,
        Some(("is", "unanswered")) => d["isAnswered"] == false,
        Some(("is", "open")) => d["closed"] == false,
        Some(("is", "closed")) => d["closed"] == true,
        Some(("author", login)) => d["author"]["login"] == login,
        Some(("label", name)) => {
            let name = name.trim_matches('"');
            d["labels"]["nodes"].as_array().is_some_and(|all| all.iter().any(|l| l["name"] == name))
        }
        _ => format!("{} {}", d["title"], d["body"]).to_lowercase().contains(&word.to_lowercase()),
    })
}

fn sorted(mut rows: Vec<Value>, by: &str) -> Vec<Value> {
    rows.sort_by(|a, b| match by {
        "upvoteCount" => b[by].as_u64().cmp(&a[by].as_u64()),
        _ => b[by].as_str().cmp(&a[by].as_str()),
    });
    rows
}

pub(crate) fn handle_graphql(st: &DemoState, query: &str, vars: &Value) -> Option<Value> {
    let name = query.trim_start().strip_prefix("query ")?.split('(').next()?;
    let all = &st.discussions.all;
    let here = format!("{}/{}", vars["owner"].as_str().unwrap_or_default(), vars["name"].as_str().unwrap_or_default());
    let here = here == REPO;
    let data = match name {
        "DiscussionsAbout" => {
            let pinned: Vec<Value> = all
                .iter()
                .filter(|d| here && [80, 86].contains(&d["number"].as_u64().unwrap_or(0)))
                .map(|d| json!({ "gradientStopColors": ["F778BA", "58A6FF"], "pinnedBy": person("ada"), "discussion": d }))
                .collect();
            let categories: Vec<Value> = CATEGORIES.iter().filter(|_| here).map(|c| category(c.0)).collect();
            json!({ "repository": {
                "id": "R_rocket", "hasDiscussionsEnabled": here, "viewerPermission": "WRITE",
                "discussions": { "totalCount": if here { all.len() } else { 0 } },
                "discussionCategories": { "nodes": categories }, "pinnedDiscussions": { "nodes": pinned },
            } })
        }
        "Discussions" => {
            let states = vars["states"].as_array();
            let rows = all.iter().filter(|d| {
                let state = if d["closed"] == true { "CLOSED" } else { "OPEN" };
                here && (vars["category"].is_null() || d["category"]["id"] == vars["category"])
                    && (vars["answered"].is_null() || d["isAnswered"] == vars["answered"])
                    && states.is_none_or(|all| all.iter().any(|s| s == state))
            });
            let by = if vars["order"]["field"] == "CREATED_AT" { "createdAt" } else { "updatedAt" };
            let rows = sorted(rows.cloned().collect(), by);
            let (nodes, page) = part(&rows, vars, 25);
            json!({ "repository": { "discussions": { "totalCount": rows.len(), "pageInfo": page, "nodes": nodes } } })
        }
        "DiscussionsSearch" => {
            let text = vars["query"].as_str()?;
            let by = match text {
                _ if text.contains("sort:top") => "upvoteCount",
                _ if text.contains("sort:created") => "createdAt",
                _ => "updatedAt",
            };
            let rows = sorted(all.iter().filter(|d| fits(d, text)).cloned().collect(), by);
            let (nodes, page) = part(&rows, vars, 25);
            json!({ "search": { "discussionCount": rows.len(), "pageInfo": page, "nodes": nodes } })
        }
        "Discussion" | "DiscussionComments" => {
            let Some(found) = all.iter().find(|d| here && d["number"] == vars["number"]) else {
                let message = format!("Could not resolve to a Discussion with the number of {}.", vars["number"]);
                return Some(json!({
                    "data": { "repository": { "discussion": null } },
                    "errors": [{ "type": "NOT_FOUND", "path": ["repository", "discussion"], "message": message }],
                }));
            };
            let comments = comments_part(found, vars);
            let mut found = if name == "Discussion" { found.clone() } else { json!({}) };
            found["comments"] = comments;
            json!({ "repository": { "viewerPermission": "WRITE", "discussion": found } })
        }
        _ => return None,
    };
    Some(json!({ "data": data }))
}
