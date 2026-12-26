//! People and teams of the demo's organizations. Mona owns acme, Sam is a plain member there.

use serde_json::{Value, json};

use super::data::ago;

/// Login, name, owner, shows the membership, two-factor.
const MEMBERS: [(&str, &str, bool, bool, bool); 8] = [
    ("ada", "Ada Lin", true, true, true),
    ("bea-docs", "Bea Docs", false, false, true),
    ("linus-k", "Linus K", false, true, true),
    ("mona-dev", "Mona Dev", true, true, true),
    ("omar-ui", "Omar Ui", false, false, false),
    ("priya-ops", "Priya Ops", false, true, true),
    ("sam-work", "Sam Work", false, true, true),
    ("tess-qa", "Tess Qa", false, false, true),
];

struct Team {
    slug: &'static str,
    name: &'static str,
    about: &'static str,
    parent: Option<&'static str>,
    secret: bool,
    /// The first one maintains it.
    members: &'static [&'static str],
    repos: &'static [(&'static str, &'static str)],
}

const TEAMS: [Team; 4] = [
    Team {
        slug: "docs",
        name: "Docs",
        about: "Words, pictures and the website.",
        parent: None,
        secret: false,
        members: &["bea-docs", "omar-ui"],
        repos: &[("acme/website", "MAINTAIN")],
    },
    Team {
        slug: "flight-software",
        name: "Flight Software",
        about: "Everything that runs while something flies.",
        parent: Some("propulsion"),
        secret: false,
        members: &["ada", "linus-k", "mona-dev"],
        repos: &[("acme/rocket", "WRITE")],
    },
    Team {
        slug: "propulsion",
        name: "Propulsion",
        about: "Engines, valves and the people who love them.",
        parent: None,
        secret: false,
        members: &["mona-dev", "ada", "linus-k", "priya-ops", "sam-work"],
        repos: &[("acme/rocket", "ADMIN"), ("acme/website", "READ")],
    },
    Team {
        slug: "security-response",
        name: "Security Response",
        about: "",
        parent: None,
        secret: true,
        members: &["mona-dev", "priya-ops"],
        repos: &[("acme/rocket", "TRIAGE")],
    },
];

pub(super) fn member_count(org: &str) -> usize {
    if org.eq_ignore_ascii_case("acme") { MEMBERS.len() } else { MEMBERS.iter().filter(|m| m.3).count() }
}

fn face(login: &str) -> Value {
    let name = MEMBERS.iter().find(|m| m.0 == login).map(|m| m.1);
    json!({"login": login, "name": name, "avatarUrl": ""})
}

/// Pages of `size`, with the number of the next row as the cursor.
fn page(rows: Vec<Value>, key: &str, vars: &Value, size: usize) -> Value {
    let start = vars["after"].as_str().and_then(|a| a.parse::<usize>().ok()).unwrap_or(0);
    let (total, end) = (rows.len(), start + size);
    let shown: Vec<Value> = rows.into_iter().skip(start).take(size).collect();
    json!({"totalCount": total, "pageInfo": {"hasNextPage": end < total, "endCursor": end.to_string()}, key: shown})
}

fn parent(team: &Team) -> Value {
    let above = team.parent.and_then(|slug| TEAMS.iter().find(|t| t.slug == slug));
    above.map_or(Value::Null, |t| json!({"name": t.name, "slug": t.slug}))
}

fn card(team: &Team) -> Value {
    json!({
        "name": team.name, "slug": team.slug, "avatarUrl": "",
        "description": if team.about.is_empty() { Value::Null } else { json!(team.about) },
        "privacy": if team.secret { "SECRET" } else { "VISIBLE" },
        "parentTeam": parent(team),
        "members": {"totalCount": team.members.len()},
        "childTeams": {"totalCount": TEAMS.iter().filter(|t| t.parent == Some(team.slug)).count()},
        "repositories": {"totalCount": team.repos.len()},
    })
}

pub(super) fn graphql(query: &str, vars: &Value, user: &Value) -> Option<Value> {
    let op = query.strip_prefix("query ")?.split('(').next()?;
    if !matches!(op, "OrgMembers" | "OrgTeams" | "OrgTeam" | "TeamMembers" | "TeamRepositories" | "ChildTeams") {
        return None;
    }
    let me = user["login"].as_str().unwrap_or_default();
    let inside = vars["org"].as_str().is_some_and(|o| o.eq_ignore_ascii_case("acme"));
    let owner = inside && MEMBERS.iter().any(|m| m.0 == me && m.2);
    let sees = |team: &&Team| inside && (!team.secret || owner || team.members.contains(&me));
    let mut org = json!({"viewerCanAdminister": owner, "viewerIsAMember": inside});
    match op {
        "OrgMembers" => {
            let rows = MEMBERS.iter().filter(|m| inside || m.3);
            let rows = rows.map(|m| {
                let role = if m.2 { "ADMIN" } else { "MEMBER" };
                json!({"role": inside.then_some(role), "hasTwoFactorEnabled": owner.then_some(m.4), "node": face(m.0)})
            });
            // Small pages, so that the demo has a second one.
            org["membersWithRole"] = page(rows.collect(), "edges", vars, 5);
        }
        "OrgTeams" => {
            let words = vars["search"].as_str().unwrap_or_default().to_lowercase();
            let rows = TEAMS
                .iter()
                .filter(sees)
                .filter(|t| (vars["roots"] != true || t.parent.is_none()) && t.name.to_lowercase().contains(&words));
            org["teams"] = page(rows.map(card).collect(), "nodes", vars, 50);
        }
        _ => {
            let team = TEAMS.iter().filter(sees).find(|t| vars["slug"] == t.slug);
            org["team"] = team.map_or(Value::Null, |team| match op {
                "TeamMembers" => {
                    let role = |i| if i == 0 { "MAINTAINER" } else { "MEMBER" };
                    let rows = team.members.iter().enumerate();
                    let rows = rows.map(|(i, m)| json!({"role": role(i), "node": face(m)})).collect();
                    json!({"members": page(rows, "edges", vars, 50)})
                }
                "TeamRepositories" => {
                    let rows = team.repos.iter().map(|(repo, permission)| {
                        json!({"permission": permission, "node": {
                            "nameWithOwner": repo, "description": "Part of the demo", "isPrivate": false,
                            "isArchived": false, "updatedAt": ago(7200),
                        }})
                    });
                    json!({"repositories": page(rows.collect(), "edges", vars, 50)})
                }
                "ChildTeams" => {
                    let rows = TEAMS.iter().filter(sees).filter(|t| t.parent == Some(team.slug));
                    json!({"childTeams": page(rows.map(card).collect(), "nodes", vars, 50)})
                }
                _ => card(team),
            });
        }
    }
    Some(json!({"data": {"organization": org}}))
}

pub(super) fn rest(method: &str, segs: &[&str], user: &Value) -> Option<(u16, Value)> {
    let me = user["login"].as_str().unwrap_or_default();
    let rest_face = |login: &str| json!({"login": login, "id": 0, "avatar_url": ""});
    match (method, segs) {
        ("GET", ["user", "teams"]) => {
            let mine = TEAMS.iter().filter(|t| t.members.contains(&me));
            let mine = mine.map(|t| json!({"name": t.name, "slug": t.slug, "organization": {"login": "acme"}}));
            Some((200, mine.collect()))
        }
        ("GET", ["orgs", _, "public_members"]) => {
            Some((200, MEMBERS.iter().filter(|m| m.3).map(|m| rest_face(m.0)).collect()))
        }
        ("GET", ["orgs", org, what @ ("outside_collaborators" | "invitations")]) => {
            if *org != "acme" || !MEMBERS.iter().any(|m| m.0 == me && m.2) {
                return Some((403, json!({"message": "You must be an organization owner."})));
            }
            Some((
                200,
                match *what {
                    "invitations" => json!([
                        {"id": 41, "login": "nova-ml", "email": null, "role": "direct_member",
                         "created_at": ago(86_400), "inviter": rest_face("mona-dev")},
                        {"id": 42, "login": null, "email": "kit@launch.example", "role": "admin",
                         "created_at": ago(3 * 86_400), "inviter": rest_face("ada")},
                    ]),
                    _ => json!([rest_face("remy-contract")]),
                },
            ))
        }
        _ => None,
    }
}
