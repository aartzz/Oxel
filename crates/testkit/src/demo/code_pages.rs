//! What the pages about code ask beside the code itself: renaming branches, the About box, people who
//! starred or watch, and filtered lists of commits.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{DemoState, data};

pub fn add_files(files: &mut BTreeMap<String, String>) {
    for (path, text) in [
        (
            "CITATION.cff",
            "cff-version: 1.2.0\nmessage: Please cite it like this.\ntitle: Acme Rocket\nversion: 1.4.0\ndate-released: \
             2026-03-01\ndoi: 10.5281/zenodo.1234\nauthors:\n  - family-names: Dev\n    given-names: Mona\n  - name: Acme \
             Spaceworks\n",
        ),
        ("CODE_OF_CONDUCT.md", "# Code of conduct\n\nBe kind. Rockets are hard enough.\n"),
        ("SECURITY.md", "# Security\n\nWrite to security@acme.example, and don't open an issue.\n"),
        ("docs/README.md", "# Documentation\n\nStart with the flight plan.\n"),
    ] {
        files.insert(path.into(), text.into());
    }
}

/// `None` leaves it to the pages that were there before.
pub fn handle(st: &mut DemoState, (method, segs, query, body): (&str, &[&str], &str, &str)) -> Option<(u16, Value)> {
    if let ("GET", ["search", "topics"]) = (method, segs) {
        let typed = query.split('&').find_map(|part| part.strip_prefix("q=")).unwrap_or_default();
        let known = ["rocket", "rocket-science", "rust", "rust-lang", "robotics", "telemetry", "simulation"];
        let items: Vec<Value> =
            known.iter().filter(|topic| topic.starts_with(typed)).map(|topic| json!({ "name": topic })).collect();
        return Some((200, json!({ "total_count": items.len(), "items": items })));
    }
    let ["repos", owner, name, rest @ ..] = segs else { return None };
    let repo = format!("{owner}/{name}");
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    match (method, rest) {
        ("POST", ["branches", from @ .., "rename"]) => {
            let (from, to) = (super::pct_decode_lossy(&from.join("/")), body["new_name"].as_str()?);
            if st.code.branch(&repo, to).is_some() {
                return Some((422, json!({ "message": "New branch already exists" })));
            }
            let list = st.code.branches.get_mut(&repo)?;
            let Some(branch) = list.iter_mut().find(|b| b.name == from) else {
                return Some((404, json!({ "message": "Branch not found" })));
            };
            if branch.protected {
                return Some((403, json!({ "message": "This branch is protected." })));
            }
            branch.name = to.into();
            Some((201, json!({ "name": to, "protected": false, "commit": { "sha": branch.sha } })))
        }
        ("PATCH", []) => {
            let about = st.repos.get_mut(&repo)?;
            for key in ["description", "homepage"] {
                if let Some(text) = body[key].as_str() {
                    if text.chars().count() > 350 {
                        return Some((
                            422,
                            json!({ "message": "description is too long (maximum is 350 characters)" }),
                        ));
                    }
                    about[key] = json!(text);
                }
            }
            Some((200, about.clone()))
        }
        ("PUT", ["topics"]) => {
            let about = st.repos.get_mut(&repo)?;
            about["topics"] = body["names"].clone();
            Some((200, json!({ "names": body["names"] })))
        }
        ("GET", ["stargazers" | "subscribers"]) => {
            let about = st.repos.get(&repo)?;
            let key = if rest[0] == "stargazers" { "stargazers_count" } else { "subscribers_count" };
            let all = about[key].as_u64().unwrap_or(0);
            let param = |name: &str| query.split('&').find_map(|part| part.strip_prefix(name)?.parse::<u64>().ok());
            let (per, page) = (param("per_page=").unwrap_or(30), param("page=").unwrap_or(1).max(1));
            let known = ["ada", "priya-ops", "linus-k", "mona-dev"];
            let person = |i: u64| {
                let login = known.get(i as usize).map_or_else(|| format!("pilot-{i}"), |login| login.to_string());
                data::user(700 + i, &login, &login, "User")
            };
            let from = (page - 1) * per;
            Some((200, (from..(from + per).min(all)).map(person).collect()))
        }
        _ => None,
    }
}
