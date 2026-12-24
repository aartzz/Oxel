//! Changes to discussions. GitHub only takes them through GraphQL.

use github::{ApiError, Client, discussions::Comment};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use store::Store;

use super::{ABOUT, COMMENTS, LIST, ONE, Part, SEARCH, about, comments, discussion};
use crate::{
    Want,
    action::{Created, parse_iso_unix},
    patch::Pages,
};

/// What every saved answer about discussions starts with.
const PREFIX: &str = "graphql:Discussion";
/// Lists that are fetched again after a change. More were hardly looked at.
const LISTS: usize = 3;

/// `discussion`, `comment` and `on` are GraphQL ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscussionChange {
    /// The number of the action is 0 for these.
    New {
        repository: String,
        category: String,
        title: String,
        body: String,
    },
    /// `None` stays as it is.
    Edit {
        discussion: String,
        title: Option<String>,
        body: Option<String>,
        category: Option<String>,
    },
    Delete {
        discussion: String,
    },
    /// The reason is `RESOLVED`, `OUTDATED` or `DUPLICATE`.
    Close {
        discussion: String,
        reason: String,
    },
    Reopen {
        discussion: String,
    },
    Lock {
        discussion: String,
        on: bool,
    },
    /// `SUBSCRIBED`, `UNSUBSCRIBED` or `IGNORED`.
    Subscribe {
        discussion: String,
        state: String,
    },
    /// Labels in GitHub's shape. Those that are gone from `labels` are named in `removed`.
    Labels {
        discussion: String,
        labels: Vec<Value>,
        added: Vec<String>,
        removed: Vec<String>,
    },
    /// Answers a comment if there is a `reply_to`.
    Comment {
        discussion: String,
        reply_to: Option<String>,
        body: String,
    },
    ChangeComment {
        comment: String,
        body: String,
    },
    DeleteComment {
        comment: String,
    },
    /// The reason is `SPAM`, `OFF_TOPIC` and so on. `None` shows it again.
    Hide {
        comment: String,
        reason: Option<String>,
    },
    Answer {
        comment: String,
        on: bool,
    },
    Vote {
        option: String,
    },
    Upvote {
        on: String,
        up: bool,
    },
    /// `content` is GraphQL's name, such as `THUMBS_UP`.
    React {
        on: String,
        content: String,
        add: bool,
    },
}

/// Calls `f` with every object in an answer, the outer ones first.
fn visit(doc: &mut Value, f: &mut impl FnMut(&mut Map<String, Value>)) {
    match doc {
        Value::Array(all) => all.iter_mut().for_each(|v| visit(v, f)),
        Value::Object(map) => {
            f(map);
            map.values_mut().for_each(|v| visit(v, f));
        }
        _ => {}
    }
}

fn is(map: &Map<String, Value>, id: &str) -> bool {
    map.get("id").and_then(Value::as_str) == Some(id)
}

/// Changes the thing with this id wherever it is shown.
fn on_id(pages: &mut Pages, id: &str, mut f: impl FnMut(&mut Map<String, Value>)) -> store::Result<()> {
    pages.patch_only(PREFIX, id, |doc| {
        visit(doc, &mut |map| {
            if is(map, id) {
                f(map);
            }
        });
    })
}

/// Sets a flag of the user's and counts it. Says `false` if it was set already.
fn count(map: &mut Map<String, Value>, flag: &str, total: &str, on: bool) -> bool {
    if map.get(flag).and_then(Value::as_bool) == Some(on) {
        return false;
    }
    let old = map.get(total).and_then(Value::as_u64).unwrap_or(0);
    map.insert(flag.into(), json!(on));
    map.insert(total.into(), json!(if on { old + 1 } else { old.saturating_sub(1) }));
    true
}

fn add_to_total(list: &mut Value, by: i64) {
    let old = list["totalCount"].as_u64().unwrap_or(0);
    list["totalCount"] = json!(old.saturating_add_signed(by));
}

/// Adds a comment to a list if its end is there. A list without comments only counts.
fn push(list: &mut Value, new: &Value) {
    if !list.is_object() {
        return;
    }
    if list["nodes"].as_array().is_some_and(|all| all.iter().any(|c| c["id"] == new["id"])) {
        return;
    }
    add_to_total(list, 1);
    if list.pointer("/pageInfo/hasNextPage") != Some(&json!(true))
        && let Some(all) = list["nodes"].as_array_mut()
    {
        all.push(new.clone());
    }
}

/// Takes something out of every list in an answer. A comment with replies leaves its place behind.
fn remove(doc: &mut Value, id: &str) {
    visit(doc, &mut |map| {
        let Some(all) = map.get_mut("nodes").and_then(Value::as_array_mut) else { return };
        let Some(at) = all.iter().position(|n| n["id"] == id || n["discussion"]["id"] == id) else { return };
        if all[at].pointer("/replies/nodes").and_then(Value::as_array).is_some_and(|r| !r.is_empty()) {
            for (name, value) in [("deletedAt", json!("now")), ("author", Value::Null), ("bodyHTML", json!(""))] {
                all[at][name] = value;
            }
            all[at]["body"] = json!("");
            return;
        }
        all.remove(at);
        for total in ["totalCount", "discussionCount"] {
            if let Some(n) = map.get(total).and_then(Value::as_u64) {
                map.insert(total.into(), json!(n.saturating_sub(1)));
            }
        }
    });
}

/// The saved answers with comments of one discussion, besides the first.
fn is_part(key: &str, repo: &str, number: u64) -> bool {
    let Some(variables) = key.strip_prefix("graphql:DiscussionComments:") else { return false };
    let Ok(v) = serde_json::from_str::<Value>(variables) else { return false };
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    v["owner"] == owner && v["name"] == name && v["number"] == number
}

/// Changes every saved part of one discussion.
fn on_parts(pages: &mut Pages, repo: &str, number: u64, mut edit: impl FnMut(&mut Value)) -> store::Result<()> {
    pages.patch(&discussion(repo, number), &mut edit)?;
    if pages.is_arriving() {
        return pages.patch_under("graphql:DiscussionComments:", |key, doc| {
            if is_part(key, repo, number) {
                edit(doc);
            }
        });
    }
    for want in parts(pages.account, pages.store, repo, number) {
        pages.patch(&want, &mut edit)?;
    }
    Ok(())
}

fn want_from_key(key: &str) -> Option<Want> {
    let (name, variables) = key.strip_prefix("graphql:")?.split_once(':')?;
    let query = match name {
        "Discussion" => ONE,
        "DiscussionComments" => COMMENTS,
        "Discussions" => LIST,
        "DiscussionsSearch" => SEARCH,
        "DiscussionsAbout" => ABOUT,
        _ => return None,
    };
    Some(Want::Graph { name: name.into(), query: query.into(), variables: variables.into() })
}

fn parts(account: u64, store: &Store, repo: &str, number: u64) -> Vec<Want> {
    let saved = store.pages_under(account, "graphql:DiscussionComments:").unwrap_or_default();
    saved.iter().filter(|p| is_part(&p.key, repo, number)).filter_map(|p| want_from_key(&p.key)).collect()
}

/// The lists that were fetched last and name one of `ids`, or any of the repository.
fn lists(account: u64, store: &Store, repo: &str, id: Option<&str>) -> Vec<Want> {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let mut saved = store.pages_under(account, "graphql:Discussions").unwrap_or_default();
    saved.retain(|p| match id {
        Some(id) => p.page.body.contains(&format!("\"{id}\"")),
        None => {
            let variables = p.key.splitn(3, ':').nth(2).and_then(|v| serde_json::from_str::<Value>(v).ok());
            variables.is_some_and(|v| {
                v["owner"] == owner && v["name"] == name
                    || v["query"].as_str().is_some_and(|q| q.starts_with(&format!("repo:{repo} ")))
            })
        }
    });
    saved.sort_by_key(|p| std::cmp::Reverse(p.page.fetched_at));
    saved.iter().take(LISTS).filter_map(|p| want_from_key(&p.key)).collect()
}

fn mutation(client: &Client, name: &str, returns: &str, input: &Value) -> Result<Value, ApiError> {
    let kind = format!("{}{}Input", name[..1].to_ascii_uppercase(), &name[1..]);
    let query = format!("mutation($input: {kind}!) {{ {name}(input: $input) {{ {returns} }} }}");
    client.graphql::<Value>(&query, json!({ "input": input }))
}

impl DiscussionChange {
    /// What the user wrote. It may contain files.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::New { body, .. } | Self::Comment { body, .. } | Self::ChangeComment { body, .. } => Some(body),
            Self::Edit { body, .. } => body.as_deref(),
            _ => None,
        }
    }

    /// The discussion or comment it is about, to find the lists that show it.
    fn subject(&self) -> Option<&str> {
        match self {
            Self::New { .. } | Self::Vote { .. } => None,
            Self::Edit { discussion, .. }
            | Self::Delete { discussion }
            | Self::Close { discussion, .. }
            | Self::Reopen { discussion }
            | Self::Lock { discussion, .. }
            | Self::Subscribe { discussion, .. }
            | Self::Labels { discussion, .. }
            | Self::Comment { discussion, .. } => Some(discussion),
            Self::ChangeComment { comment, .. }
            | Self::DeleteComment { comment }
            | Self::Hide { comment, .. }
            | Self::Answer { comment, .. } => Some(comment),
            Self::Upvote { on, .. } | Self::React { on, .. } => Some(on),
        }
    }

    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str, number: u64) -> store::Result<()> {
        match self {
            // Only GitHub knows its number.
            Self::New { .. } => Ok(()),
            Self::Edit { discussion, title, body, category } => {
                let categories = match category {
                    Some(_) => pages.store.page_as::<Value>(pages.account, &about(repo).key())?,
                    None => None,
                };
                let all = categories.as_ref().and_then(|c| c.pointer("/repository/discussionCategories/nodes"));
                let new = all.and_then(Value::as_array).into_iter().flatten().find(|c| c["id"] == json!(category));
                on_id(pages, discussion, |d| {
                    if let Some(title) = title {
                        d.insert("title".into(), json!(title));
                    }
                    // Lists don't have the text.
                    if let Some(body) = body.as_ref().filter(|_| d.contains_key("body")) {
                        d.insert("body".into(), json!(body));
                        d.insert("bodyHTML".into(), json!(""));
                    }
                    if let Some(new) = new {
                        d.insert("category".into(), new.clone());
                    }
                })
            }
            Self::Delete { discussion } => {
                pages.patch_only("graphql:Discussions", discussion, |doc| remove(doc, discussion))
            }
            Self::Close { discussion, reason } => on_id(pages, discussion, |d| {
                d.insert("closed".into(), json!(true));
                d.insert("stateReason".into(), json!(reason));
            }),
            Self::Reopen { discussion } => on_id(pages, discussion, |d| {
                d.insert("closed".into(), json!(false));
                d.insert("stateReason".into(), json!("REOPENED"));
            }),
            Self::Lock { discussion, on } => on_id(pages, discussion, |d| drop(d.insert("locked".into(), json!(on)))),
            Self::Subscribe { discussion, state } => {
                on_id(pages, discussion, |d| drop(d.insert("viewerSubscription".into(), json!(state))))
            }
            Self::Labels { discussion, labels, .. } => {
                on_id(pages, discussion, |d| drop(d.insert("labels".into(), json!({ "nodes": labels }))))
            }
            Self::Comment { discussion, reply_to, body } => {
                let me = pages.store.accounts()?.into_iter().find(|a| a.id == pages.account);
                let login = me.map(|a| a.login).unwrap_or_default();
                // The same text gives the same id, so it can't be added twice. No text of GitHub's yet, and no time.
                let new = json!({
                    "id": format!("{PENDING}{body}"), "body": body, "bodyHTML": "", "createdAt": "",
                    "author": { "login": login, "avatarUrl": "" }, "reactionGroups": [], "upvoteCount": 0,
                    "replies": { "totalCount": 0, "nodes": [] },
                });
                if let Some(reply_to) = reply_to {
                    return on_id(pages, reply_to, |c| {
                        if let Some(replies) = c.get_mut("replies") {
                            push(replies, &new);
                        }
                    });
                }
                on_id(pages, discussion, |d| {
                    if let Some(comments) = d.get_mut("comments") {
                        push(comments, &new);
                    }
                })?;
                on_parts(pages, repo, number, |doc| {
                    // The first part has the discussion's id, so it was changed above.
                    if doc.pointer("/repository/discussion/id").is_none()
                        && let Some(comments) = doc.pointer_mut("/repository/discussion/comments")
                    {
                        push(comments, &new);
                    }
                })
            }
            Self::ChangeComment { comment, body } => on_id(pages, comment, |c| {
                c.insert("body".into(), json!(body));
                c.insert("bodyHTML".into(), json!(""));
            }),
            Self::DeleteComment { comment } => on_parts(pages, repo, number, |doc| {
                if let Some(d) = doc.pointer_mut("/repository/discussion")
                    && d["answer"]["id"] == json!(comment)
                {
                    (d["answer"], d["isAnswered"]) = (Value::Null, json!(false));
                }
                remove(doc, comment);
            }),
            Self::Hide { comment, reason } => on_id(pages, comment, |c| {
                c.insert("isMinimized".into(), json!(reason.is_some()));
                let reason = reason.as_ref().map(|r| r.to_lowercase().replace('_', "-"));
                c.insert("minimizedReason".into(), json!(reason));
            }),
            Self::Answer { comment, on } => {
                let me = pages.store.accounts()?.into_iter().find(|a| a.id == pages.account);
                let mut chosen = None;
                on_parts(pages, repo, number, |doc| {
                    visit(doc, &mut |map| {
                        if !map.contains_key("isAnswer") {
                            return;
                        }
                        let this = is(map, comment);
                        if this {
                            map.insert("viewerCanMarkAsAnswer".into(), json!(!on));
                            map.insert("viewerCanUnmarkAsAnswer".into(), json!(on));
                        }
                        if this || map["isAnswer"] == true {
                            map.insert("isAnswer".into(), json!(this && *on));
                        }
                        if this && *on {
                            chosen = Some(Value::Object(map.clone()));
                        }
                    });
                })?;
                pages.patch(&discussion(repo, number), |doc| {
                    let Some(d) = doc.pointer_mut("/repository/discussion").filter(|d| d.is_object()) else { return };
                    d["isAnswered"] = json!(on);
                    if !on {
                        d["answer"] = Value::Null;
                    } else if let Some(chosen) = chosen {
                        d["answer"] = chosen;
                        d["answerChosenBy"] = json!({ "login": me.map(|a| a.login) });
                    }
                })
            }
            Self::Vote { option } => pages.patch_only(PREFIX, option, |doc| {
                visit(doc, &mut |map| {
                    let options = map.get("options").and_then(|o| o["nodes"].as_array());
                    if !options.is_some_and(|all| all.iter().any(|o| o["id"] == json!(option)))
                        || !count(map, "viewerHasVoted", "totalVoteCount", true)
                    {
                        return;
                    }
                    map.insert("viewerCanVote".into(), json!(false));
                    let all = map.get_mut("options").and_then(|o| o["nodes"].as_array_mut());
                    for o in all.into_iter().flatten().filter_map(Value::as_object_mut).filter(|o| is(o, option)) {
                        count(o, "viewerHasVoted", "totalVoteCount", true);
                    }
                });
            }),
            Self::Upvote { on, up } => on_id(pages, on, |s| {
                count(s, "viewerHasUpvoted", "upvoteCount", *up);
            }),
            Self::React { on, content, add } => on_id(pages, on, |s| {
                // Rows of a list have no reactions.
                let Some(groups) = s.get_mut("reactionGroups").and_then(Value::as_array_mut) else { return };
                if !groups.iter().any(|g| g["content"] == json!(content)) {
                    let none = json!({ "totalCount": 0 });
                    groups.push(json!({ "content": content, "viewerHasReacted": false, "reactors": none }));
                }
                for g in groups.iter_mut().filter(|g| g["content"] == json!(content)) {
                    if g["viewerHasReacted"].as_bool() != Some(*add) {
                        g["viewerHasReacted"] = json!(add);
                        add_to_total(&mut g["reactors"], if *add { 1 } else { -1 });
                    }
                }
            }),
        }
    }

    pub(crate) fn send(&self, client: &Client, repo: &str) -> Result<Option<Created>, ApiError> {
        let (name, input) = match self {
            Self::New { repository, category, title, body } => {
                let input = json!({ "repositoryId": repository, "categoryId": category, "title": title, "body": body });
                let reply = mutation(client, "createDiscussion", "discussion { number }", &input)?;
                let number = reply.pointer("/createDiscussion/discussion/number").and_then(Value::as_u64);
                return Ok(Some(Created { number: number.unwrap_or(0), repo: repo.into(), is_pr: false }));
            }
            Self::Edit { discussion, title, body, category } => {
                let mut input = json!({ "discussionId": discussion });
                for (name, value) in [("title", title), ("body", body), ("categoryId", category)] {
                    if let Some(value) = value {
                        input[name] = json!(value);
                    }
                }
                ("updateDiscussion", input)
            }
            Self::Delete { discussion } => ("deleteDiscussion", json!({ "id": discussion })),
            Self::Close { discussion, reason } => {
                ("closeDiscussion", json!({ "discussionId": discussion, "reason": reason }))
            }
            Self::Reopen { discussion } => ("reopenDiscussion", json!({ "discussionId": discussion })),
            Self::Lock { discussion, on } => {
                (if *on { "lockLockable" } else { "unlockLockable" }, json!({ "lockableId": discussion }))
            }
            Self::Subscribe { discussion, state } => {
                ("updateSubscription", json!({ "subscribableId": discussion, "state": state }))
            }
            Self::Labels { discussion, added, removed, .. } => {
                for (name, ids) in [("addLabelsToLabelable", added), ("removeLabelsFromLabelable", removed)] {
                    if !ids.is_empty() {
                        let input = json!({ "labelableId": discussion, "labelIds": ids });
                        mutation(client, name, "clientMutationId", &input)?;
                    }
                }
                return Ok(None);
            }
            Self::Comment { discussion, reply_to, body } => {
                let mut input = json!({ "discussionId": discussion, "body": body });
                if let Some(reply_to) = reply_to {
                    input["replyToId"] = json!(reply_to);
                }
                ("addDiscussionComment", input)
            }
            Self::ChangeComment { comment, body } => {
                ("updateDiscussionComment", json!({ "commentId": comment, "body": body }))
            }
            Self::DeleteComment { comment } => ("deleteDiscussionComment", json!({ "id": comment })),
            Self::Hide { comment, reason: Some(reason) } => {
                ("minimizeComment", json!({ "subjectId": comment, "classifier": reason }))
            }
            Self::Hide { comment, reason: None } => ("unminimizeComment", json!({ "subjectId": comment })),
            Self::Answer { comment, on } => {
                let name = if *on { "markDiscussionCommentAsAnswer" } else { "unmarkDiscussionCommentAsAnswer" };
                (name, json!({ "id": comment }))
            }
            Self::Vote { option } => ("addDiscussionPollVote", json!({ "pollOptionId": option })),
            Self::Upvote { on, up } => (if *up { "addUpvote" } else { "removeUpvote" }, json!({ "subjectId": on })),
            Self::React { on, content, add } => {
                (if *add { "addReaction" } else { "removeReaction" }, json!({ "subjectId": on, "content": content }))
            }
        };
        mutation(client, name, "clientMutationId", &input).map(|_| None)
    }

    pub(crate) fn touches(&self, account: u64, store: &Store, repo: &str, number: u64) -> Vec<Want> {
        let mut all = match self {
            // The page would only say that it's gone.
            Self::New { .. } | Self::Delete { .. } => vec![],
            _ => {
                let mut all = vec![discussion(repo, number)];
                all.extend(parts(account, store, repo, number));
                all
            }
        };
        match self {
            Self::New { .. } | Self::Delete { .. } => {
                all.push(about(repo));
                all.extend(lists(account, store, repo, None));
            }
            _ => all.extend(self.subject().into_iter().flat_map(|id| lists(account, store, repo, Some(id)))),
        }
        let mut seen = std::collections::HashSet::new();
        all.retain(|want| seen.insert(want.key()));
        all
    }

    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::New { .. } | Self::Comment { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::Delete { .. } | Self::DeleteComment { .. })
    }

    /// After an answer that never came: whether it is on GitHub.
    pub(crate) fn recover(&self, client: &Client, repo: &str, number: u64, login: &str, since: u64) -> Option<Created> {
        let ask = |want: Want| {
            let Want::Graph { query, variables, .. } = want else { return None };
            client.graphql::<Value>(&query, serde_json::from_str(&variables).ok()?).ok()
        };
        let mine = |author: Option<&str>, at: &str| {
            author.is_some_and(|a| a.eq_ignore_ascii_case(login)) && parse_iso_unix(at).is_some_and(|t| t >= since)
        };
        match self {
            Self::New { title, .. } => {
                let newest = super::Filter { sort: super::Sort::Newest, ..Default::default() };
                let list = github::discussions::List::read(&ask(super::list(repo, &newest, None))?)?;
                let found = list.rows.iter().find(|row| {
                    row.title.trim() == title.trim()
                        && mine(row.author.as_ref().map(|a| a.login.as_str()), &row.created_at)
                })?;
                Some(Created { number: found.number, repo: repo.into(), is_pr: false })
            }
            Self::Comment { reply_to, body, .. } => {
                let same = |c: &Comment| {
                    c.body.trim() == body.trim() && mine(c.author.as_ref().map(|a| a.login.as_str()), &c.created_at)
                };
                let within = |list: github::discussions::Comments| {
                    list.nodes.into_iter().flatten().any(|c| match reply_to {
                        Some(id) => c.id == *id && c.replies.nodes.iter().flatten().any(same),
                        None => same(&c),
                    })
                };
                let last =
                    ask(comments(repo, number, &Part::Last)).and_then(|v| github::discussions::Comments::read(&v));
                // A reply may be far from the end.
                let found = last.is_some_and(within)
                    || reply_to.is_some()
                        && ask(discussion(repo, number))
                            .and_then(|v| github::discussions::Comments::read(&v))
                            .is_some_and(within);
                found.then(|| Created { number: 0, repo: repo.into(), is_pr: false })
            }
            _ => None,
        }
    }
}

/// What the id of a comment starts with that GitHub doesn't have yet.
pub const PENDING: &str = "pending:";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_lead_back_to_their_wants() {
        let part = comments("acme/rocket", 86, &Part::After("c49".into()));
        assert_eq!(want_from_key(&part.key()), Some(part.clone()));
        assert!(is_part(&part.key(), "acme/rocket", 86) && !is_part(&part.key(), "acme/rocket", 8));
        assert_eq!(want_from_key(&about("acme/rocket").key()), Some(about("acme/rocket")));
    }

    #[test]
    fn a_comment_with_replies_leaves_its_place() {
        let reply = json!({ "id": "b", "replies": { "nodes": [] } });
        let mut doc = json!({ "comments": { "totalCount": 1, "nodes": [
            { "id": "a", "body": "x", "author": {}, "replies": { "totalCount": 1, "nodes": [reply] } },
        ] } });
        remove(&mut doc, "a");
        assert_eq!((&doc["comments"]["totalCount"], &doc["comments"]["nodes"][0]["body"]), (&json!(1), &json!("")));
        assert!(doc["comments"]["nodes"][0]["deletedAt"].is_string());
        remove(&mut doc, "b");
        assert_eq!(doc["comments"]["nodes"][0]["replies"]["totalCount"], 0);
    }
}
