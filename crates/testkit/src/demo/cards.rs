//! Hover card GraphQL answers for the demo GitHub.

use serde_json::{Value, json};

use super::DemoState;

/// People known to the demo: login, name, bio, company, location.
const PEOPLE: [(&str, &str, &str, &str, &str); 5] = [
    ("mona-dev", "Mona Dev", "Making things fly. Mostly on purpose.", "@acme", "Lisbon, Portugal"),
    ("sam-work", "Sam Work", "Telemetry by day, synthesizers by night.", "@moonbase", "Kyiv, Ukraine"),
    ("ada", "Ada Lin", "Compilers, control loops and very small fonts.", "@acme", "Taipei, Taiwan"),
    ("linus-k", "Linus K", "", "", ""),
    ("priya-ops", "Priya Ops", "Keeping the lights on since 2016.", "Acme Propulsion", "Pune, India"),
];

pub(super) fn handle_graphql(st: &DemoState, query: &str, vars: &Value, me: &Value) -> Option<Value> {
    let op = query.trim_start().strip_prefix("query ")?.split(['(', ' ', '{']).next()?;
    let answer = match op {
        "CardPerson" => person(st, vars, me),
        "CardRepo" => repo(st, vars),
        "CardThread" => thread(st, vars),
        "CardCommit" => commit(st, vars),
        "CardTeam" => team(st, vars),
        "CardLabel" => label(st, vars),
        "CardMilestone" => milestone(st, vars),
        _ => return None,
    };
    Some(answer)
}

fn not_found(data: Value, path: &[&str], message: impl Into<String>) -> Value {
    json!({
        "data": data,
        "errors": [{
            "type": "NOT_FOUND",
            "path": path,
            "message": message.into(),
        }]
    })
}

fn find_repo<'a>(st: &'a DemoState, vars: &Value) -> Option<(&'a String, &'a Value)> {
    let owner = vars["owner"].as_str()?;
    let name = vars["name"].as_str()?;
    let wanted = format!("{owner}/{name}");
    st.repos.iter().find(|(full, _)| full.eq_ignore_ascii_case(&wanted))
}

fn language_color(lang: &str) -> &'static str {
    match lang {
        "Rust" => "#dea584",
        "TypeScript" => "#3178c6",
        "JavaScript" => "#f1e05a",
        "Python" => "#3572A5",
        "Shell" => "#89e051",
        "Swift" => "#F05138",
        "HTML" => "#e34c26",
        _ => "#8b949e",
    }
}

fn person(st: &DemoState, vars: &Value, me: &Value) -> Value {
    let asked = vars["login"].as_str().unwrap_or_default();
    if let Some(&(login, name, bio, company, location)) = PEOPLE.iter().find(|p| p.0.eq_ignore_ascii_case(asked)) {
        let is_viewer = me["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(login));
        let following = st.following.iter().any(|l| l.eq_ignore_ascii_case(login));
        let text = |t: &str| if t.is_empty() { Value::Null } else { json!(t) };
        let status = if login == "linus-k" {
            Value::Null
        } else if login == "ada" {
            json!({
                "emoji": ":rocket:",
                "emojiHTML": "<div><g-emoji>🚀</g-emoji></div>",
                "message": "Preparing the next launch",
                "indicatesLimitedAvailability": true,
            })
        } else {
            json!({
                "emoji": ":octocat:",
                "emojiHTML": "<div><img alt=\":octocat:\" src=\"https://example.com/octocat.png\"></div>",
                "message": "Preparing the next launch",
                "indicatesLimitedAvailability": false,
            })
        };
        let mut contexts = Vec::new();
        if !company.is_empty() {
            contexts.push(json!({ "message": format!("Member of {company}") }));
        }
        contexts.push(json!({ "message": "Committed to this repository" }));
        return json!({
            "data": {
                "repositoryOwner": {
                    "__typename": "User",
                    "login": login,
                    "name": name,
                    "avatarUrl": "",
                    "bio": text(bio),
                    "company": text(company),
                    "location": text(location),
                    "isViewer": is_viewer,
                    "viewerIsFollowing": following,
                    "viewerCanFollow": !is_viewer,
                    "followers": { "totalCount": 1284 + u64::from(following) },
                    "status": status,
                    "hovercard": { "contexts": contexts },
                }
            }
        });
    }

    if let Some(org_login) =
        st.repos.keys().filter_map(|full| full.split('/').next()).find(|owner| owner.eq_ignore_ascii_case(asked))
    {
        let following = st.following.iter().any(|l| l.eq_ignore_ascii_case(org_login));
        let (name, description) = match org_login {
            "acme" => ("Acme Propulsion", "Engines that start on the first try."),
            "moonbase" => ("Moonbase", "Software for living on the Moon."),
            _ => (org_login, ""),
        };
        return json!({
            "data": {
                "repositoryOwner": {
                    "__typename": "Organization",
                    "login": org_login,
                    "name": name,
                    "avatarUrl": "",
                    "description": if description.is_empty() { Value::Null } else { json!(description) },
                    "location": "Low Earth Orbit",
                    "viewerIsFollowing": following,
                }
            }
        });
    }

    not_found(
        json!({ "repositoryOwner": null }),
        &["repositoryOwner"],
        format!("Could not resolve to a User or Organization with the login of '{asked}'."),
    )
}

fn repo(st: &DemoState, vars: &Value) -> Value {
    let Some((full, info)) = find_repo(st, vars) else {
        return not_found(json!({ "repository": null }), &["repository"], "Could not resolve to a Repository.");
    };
    let starred = st.starred.iter().any(|r| r.eq_ignore_ascii_case(full));
    let lang = info["language"].as_str().unwrap_or_default();
    let primary_language =
        if lang.is_empty() { Value::Null } else { json!({ "name": lang, "color": language_color(lang) }) };
    json!({
        "data": {
            "repository": {
                "nameWithOwner": full,
                "description": info["description"],
                "primaryLanguage": primary_language,
                "stargazerCount": info["stargazers_count"].as_u64().unwrap_or(0) + u64::from(starred),
                "forkCount": info["forks_count"].as_u64().unwrap_or(0),
                "isPrivate": info["private"] == true,
                "isArchived": info["archived"] == true,
                "isFork": info["fork"] == true,
                "viewerHasStarred": starred,
            }
        }
    })
}

fn thread(st: &DemoState, vars: &Value) -> Value {
    let Some((full, _)) = find_repo(st, vars) else {
        return not_found(json!({ "repository": null }), &["repository"], "Could not resolve to a Repository.");
    };
    let number = vars["number"].as_u64().unwrap_or(0);
    let Some((_, data)) = st.issues.iter().find(|((r, n), _)| r.eq_ignore_ascii_case(full) && *n == number) else {
        return not_found(
            json!({ "repository": { "nameWithOwner": full, "issueOrPullRequest": null } }),
            &["repository", "issueOrPullRequest"],
            format!("Could not resolve to an issue or pull request with the number of {number}."),
        );
    };

    let item = if let Some(pr) = &data.pr {
        let state = if pr["merged"] == true {
            "MERGED".to_string()
        } else {
            pr["state"].as_str().unwrap_or("open").to_ascii_uppercase()
        };
        let labels = pr["labels"]
            .as_array()
            .map(|list| list.iter().map(|l| json!({ "name": l["name"], "color": l["color"] })).collect::<Vec<_>>())
            .unwrap_or_default();
        json!({
            "__typename": "PullRequest",
            "number": number,
            "title": pr["title"],
            "state": state,
            "isDraft": pr["draft"] == true,
            "author": {
                "login": pr["user"]["login"],
                "avatarUrl": pr["user"]["avatar_url"],
            },
            "createdAt": pr["created_at"],
            "bodyText": pr["body"].as_str().unwrap_or_default(),
            "labels": { "nodes": labels },
            "comments": { "totalCount": pr["comments"].as_u64().unwrap_or(0) },
            "baseRefName": pr["base"]["ref"],
            "headRefName": pr["head"]["ref"],
        })
    } else {
        let issue = &data.issue;
        let labels = issue["labels"]
            .as_array()
            .map(|list| list.iter().map(|l| json!({ "name": l["name"], "color": l["color"] })).collect::<Vec<_>>())
            .unwrap_or_default();
        let state_reason = issue["state_reason"].as_str().map(|s| s.to_ascii_uppercase());
        json!({
            "__typename": "Issue",
            "number": number,
            "title": issue["title"],
            "state": issue["state"].as_str().unwrap_or("open").to_ascii_uppercase(),
            "stateReason": state_reason,
            "author": {
                "login": issue["user"]["login"],
                "avatarUrl": issue["user"]["avatar_url"],
            },
            "createdAt": issue["created_at"],
            "bodyText": issue["body"].as_str().unwrap_or_default(),
            "labels": { "nodes": labels },
            "comments": { "totalCount": issue["comments"].as_u64().unwrap_or(0) },
        })
    };

    json!({
        "data": {
            "repository": {
                "nameWithOwner": full,
                "issueOrPullRequest": item,
            }
        }
    })
}

fn resolve_commit<'a>(st: &'a DemoState, repo: &str, rev: &str) -> Option<&'a Value> {
    if rev.is_empty() {
        return None;
    }
    let resolved = if rev == "HEAD" {
        st.code
            .branches
            .get(repo)
            .and_then(|list| list.first())
            .map(|b| b.sha.as_str())
            .unwrap_or(super::code::SHA_HEAD)
    } else if let Some(branch) = st.code.branches.get(repo).and_then(|list| list.iter().find(|b| b.name == rev)) {
        branch.sha.as_str()
    } else if let Some((_, sha)) = st.code.tags.iter().find(|(tag, _)| tag == rev) {
        sha.as_str()
    } else {
        rev
    };

    if let Some((_, detail)) = st.code.commit_details.iter().find(|(sha, _)| sha.starts_with(resolved)) {
        return Some(detail);
    }
    if let Some(c) = st.code.commits.iter().find(|c| c["sha"].as_str().is_some_and(|s| s.starts_with(resolved))) {
        return Some(c);
    }
    st.issues
        .iter()
        .filter(|((r, _), _)| r.eq_ignore_ascii_case(repo))
        .flat_map(|(_, d)| d.commits.iter())
        .find(|c| c["sha"].as_str().is_some_and(|s| s.starts_with(resolved)))
}

fn commit(st: &DemoState, vars: &Value) -> Value {
    let Some((full, _)) = find_repo(st, vars) else {
        return not_found(json!({ "repository": null }), &["repository"], "Could not resolve to a Repository.");
    };
    let rev = vars["rev"].as_str().unwrap_or_default();
    let Some(c) = resolve_commit(st, full, rev) else {
        return not_found(
            json!({ "repository": { "nameWithOwner": full, "object": null } }),
            &["repository", "object"],
            format!("Could not resolve to a Commit with expression '{rev}'."),
        );
    };

    let message = c["commit"]["message"].as_str().unwrap_or_default();
    let (headline, body) = match message.split_once('\n') {
        Some((head, rest)) => (head, rest.trim_start_matches(['\r', '\n'])),
        None => (message, ""),
    };
    let author_name = c["commit"]["author"]["name"].as_str().unwrap_or_default();
    let user = c["author"].as_object().map(|u| {
        json!({
            "login": u.get("login").and_then(Value::as_str).unwrap_or_default(),
            "avatarUrl": u.get("avatar_url").and_then(Value::as_str).unwrap_or_default(),
        })
    });
    let committed_date = c["commit"]["committer"]["date"]
        .as_str()
        .or_else(|| c["commit"]["author"]["date"].as_str())
        .unwrap_or_default();
    let additions = c["stats"]["additions"].as_u64().unwrap_or(0);
    let deletions = c["stats"]["deletions"].as_u64().unwrap_or(0);
    let changed_files = c["files"].as_array().map_or(0, Vec::len);
    let verified = c["commit"]["verification"]["verified"] == true;

    json!({
        "data": {
            "repository": {
                "nameWithOwner": full,
                "object": {
                    "__typename": "Commit",
                    "oid": c["sha"],
                    "messageHeadline": headline,
                    "messageBody": body,
                    "committedDate": committed_date,
                    "additions": additions,
                    "deletions": deletions,
                    "changedFilesIfAvailable": changed_files,
                    "author": {
                        "name": author_name,
                        "avatarUrl": "",
                        "user": user,
                    },
                    "statusCheckRollup": { "state": "SUCCESS" },
                    "signature": { "isValid": verified },
                }
            }
        }
    })
}

fn team(st: &DemoState, vars: &Value) -> Value {
    let asked_org = vars["org"].as_str().unwrap_or_default();
    let asked_slug = vars["slug"].as_str().unwrap_or_default();
    let Some(org_login) =
        st.repos.keys().filter_map(|full| full.split('/').next()).find(|owner| owner.eq_ignore_ascii_case(asked_org))
    else {
        return not_found(
            json!({ "organization": null }),
            &["organization"],
            format!("Could not resolve to an Organization with the login of '{asked_org}'."),
        );
    };

    let from_completions =
        super::completions::teams(org_login).and_then(|(_, v)| v.as_array().cloned()).unwrap_or_default();
    let found = from_completions
        .into_iter()
        .find(|t| t["slug"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(asked_slug)))
        .or_else(|| {
            st.teams
                .iter()
                .filter(|(repo, _)| repo.split('/').next().is_some_and(|o| o.eq_ignore_ascii_case(org_login)))
                .flat_map(|(_, list)| list.iter())
                .find(|t| t["slug"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(asked_slug)))
                .cloned()
        });

    let Some(team) = found else {
        return not_found(
            json!({ "organization": { "login": org_login, "team": null } }),
            &["organization", "team"],
            format!("Could not resolve to a Team with the slug of '{asked_slug}'."),
        );
    };

    let slug = team["slug"].as_str().unwrap_or(asked_slug);
    let repo_count = st
        .teams
        .iter()
        .filter(|(repo, list)| {
            repo.split('/').next().is_some_and(|o| o.eq_ignore_ascii_case(org_login))
                && list.iter().any(|t| t["slug"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(slug)))
        })
        .count()
        .max(1);
    let parent_team =
        if slug == "flight-software" { json!({ "name": "Propulsion", "slug": "propulsion" }) } else { Value::Null };

    json!({
        "data": {
            "organization": {
                "login": org_login,
                "team": {
                    "slug": slug,
                    "name": team["name"],
                    "description": team.get("description").cloned().unwrap_or(Value::Null),
                    "avatarUrl": "",
                    "members": { "totalCount": PEOPLE.len() },
                    "repositories": { "totalCount": repo_count },
                    "parentTeam": parent_team,
                }
            }
        }
    })
}

fn label(st: &DemoState, vars: &Value) -> Value {
    let Some((full, _)) = find_repo(st, vars) else {
        return not_found(json!({ "repository": null }), &["repository"], "Could not resolve to a Repository.");
    };
    let asked = vars["label"].as_str().unwrap_or_default();
    let Some(found) = st
        .labels
        .get(full)
        .and_then(|list| list.iter().find(|l| l["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(asked))))
    else {
        return not_found(
            json!({ "repository": { "nameWithOwner": full, "label": null } }),
            &["repository", "label"],
            format!("Could not resolve to a Label with the name of '{asked}'."),
        );
    };

    let name = found["name"].as_str().unwrap_or_default();
    let mut open_issues = 0u64;
    let mut open_pulls = 0u64;
    for ((r, _), data) in &st.issues {
        if !r.eq_ignore_ascii_case(full) || data.issue["state"] != "open" {
            continue;
        }
        let has = data.issue["labels"]
            .as_array()
            .is_some_and(|list| list.iter().any(|l| l["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))));
        if has {
            if data.pr.is_some() {
                open_pulls += 1;
            } else {
                open_issues += 1;
            }
        }
    }

    json!({
        "data": {
            "repository": {
                "nameWithOwner": full,
                "label": {
                    "name": name,
                    "color": found["color"],
                    "description": found["description"],
                    "issues": { "totalCount": open_issues },
                    "pullRequests": { "totalCount": open_pulls },
                }
            }
        }
    })
}

fn milestone(st: &DemoState, vars: &Value) -> Value {
    let Some((full, _)) = find_repo(st, vars) else {
        return not_found(json!({ "repository": null }), &["repository"], "Could not resolve to a Repository.");
    };
    let number = vars["number"].as_u64().unwrap_or(0);
    let Some(found) =
        st.milestones.get(full).and_then(|list| list.iter().find(|m| m["number"].as_u64() == Some(number)))
    else {
        return not_found(
            json!({ "repository": { "nameWithOwner": full, "milestone": null } }),
            &["repository", "milestone"],
            format!("Could not resolve to a Milestone with the number of {number}."),
        );
    };

    let open_issues = found["open_issues"].as_u64().unwrap_or(0);
    let closed_issues = found["closed_issues"].as_u64().unwrap_or(0);
    let total = open_issues + closed_issues;
    let progress = if total == 0 { 0.0 } else { (closed_issues as f64 / total as f64) * 100.0 };

    json!({
        "data": {
            "repository": {
                "nameWithOwner": full,
                "milestone": {
                    "number": number,
                    "title": found["title"],
                    "description": found["description"],
                    "dueOn": found["due_on"],
                    "state": found["state"].as_str().unwrap_or("open").to_ascii_uppercase(),
                    "openIssues": { "totalCount": open_issues },
                    "closedIssues": { "totalCount": closed_issues },
                    "progressPercentage": progress,
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::{Recorded, activity, data, handle_request, labels, repos};
    use super::*;

    fn demo() -> impl Fn(&str, &str, Value) -> (u16, Value) {
        let mut st = data::build_state();
        repos::add_repos(&mut st);
        labels::seed(&mut st);
        let (st, act) = (Mutex::new(st), Mutex::new(activity::build_activity()));
        move |method, path, body| {
            handle_request(
                &st,
                &act,
                &Recorded {
                    method: method.into(),
                    path: path.into(),
                    body: body.to_string(),
                    authorization: Some("Bearer demo-1".into()),
                    accept: None,
                    if_none_match: None,
                    status: 0,
                },
            )
            .unwrap()
        }
    }

    fn gql(send: &impl Fn(&str, &str, Value) -> (u16, Value), op: &str, vars: Value) -> Value {
        let (status, body) =
            send("POST", "/graphql", json!({ "query": format!("query {op}() {{}}"), "variables": vars }));
        assert_eq!(status, 200);
        body
    }

    #[test]
    fn answers_all_seven_cards_and_not_found() {
        let send = demo();

        let person = gql(&send, "CardPerson", json!({ "login": "ada" }));
        assert_eq!(person["data"]["repositoryOwner"]["login"], "ada");
        assert_eq!(person["data"]["repositoryOwner"]["viewerIsFollowing"], false);

        let org = gql(&send, "CardPerson", json!({ "login": "acme" }));
        assert_eq!(org["data"]["repositoryOwner"]["__typename"], "Organization");

        let repo = gql(&send, "CardRepo", json!({ "owner": "acme", "name": "rocket" }));
        assert_eq!(repo["data"]["repository"]["nameWithOwner"], "acme/rocket");
        assert_eq!(repo["data"]["repository"]["viewerHasStarred"], true);

        let thread = gql(&send, "CardThread", json!({ "owner": "acme", "name": "rocket", "number": 42 }));
        assert_eq!(thread["data"]["repository"]["issueOrPullRequest"]["__typename"], "PullRequest");

        let commit = gql(&send, "CardCommit", json!({ "owner": "acme", "name": "rocket", "rev": "a1b2c3d" }));
        assert_eq!(commit["data"]["repository"]["object"]["signature"]["isValid"], true);

        let team = gql(&send, "CardTeam", json!({ "org": "acme", "slug": "flight-software" }));
        assert_eq!(team["data"]["organization"]["team"]["parentTeam"]["name"], "Propulsion");

        let label = gql(&send, "CardLabel", json!({ "owner": "acme", "name": "rocket", "label": "bug" }));
        assert_eq!(label["data"]["repository"]["label"]["name"], "bug");

        let milestone = gql(&send, "CardMilestone", json!({ "owner": "acme", "name": "rocket", "number": 5 }));
        assert_eq!(milestone["data"]["repository"]["milestone"]["title"], "v2.5");

        let missing = gql(&send, "CardPerson", json!({ "login": "nope" }));
        assert!(missing["data"]["repositoryOwner"].is_null());
        assert_eq!(missing["errors"][0]["type"], "NOT_FOUND");
    }

    #[test]
    fn star_and_follow_mutations_show_up_in_cards() {
        let send = demo();

        assert_eq!(send("PUT", "/user/following/ada", Value::Null).0, 204);
        let person = gql(&send, "CardPerson", json!({ "login": "ada" }));
        assert_eq!(person["data"]["repositoryOwner"]["viewerIsFollowing"], true);

        assert_eq!(send("DELETE", "/user/starred/acme/rocket", Value::Null).0, 204);
        let unstarred = gql(&send, "CardRepo", json!({ "owner": "acme", "name": "rocket" }));
        assert_eq!(unstarred["data"]["repository"]["viewerHasStarred"], false);

        assert_eq!(send("PUT", "/user/starred/acme/rocket", Value::Null).0, 204);
        let repo = gql(&send, "CardRepo", json!({ "owner": "acme", "name": "rocket" }));
        assert_eq!(repo["data"]["repository"]["viewerHasStarred"], true);
    }
}
