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
        ("docs/latest.md", "architecture.md"),
        (
            ".gitmodules",
            "[submodule \"vendor/telemetry\"]\n\tpath = vendor/telemetry\n\turl = https://github.com/acme/website.git\n\
             [submodule \"vendor/orbit-math\"]\n\tpath = vendor/orbit-math\n\turl = https://codeberg.org/orbit/math.git\n",
        ),
        (".git-blame-ignore-revs", "# Formatting-only revision\na1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2\n"),
    ] {
        files.insert(path.into(), text.into());
    }
    let packed: String = (0..3_000).map(|n| format!("var stage{n}=ignite({n});")).collect();
    files.insert("samples/packed.js".into(), format!("// Packed by hand\n{packed}\nlaunch(stage2999);\n"));
}

/// `None` leaves it to the pages that were there before.
pub fn handle(st: &mut DemoState, (method, segs, query, body): (&str, &[&str], &str, &str)) -> Option<(u16, Value)> {
    if let ("GET", ["licenses", key]) = (method, segs) {
        let info = match *key {
            "mit" => json!({
                "key": "mit",
                "name": "MIT License",
                "spdx_id": "MIT",
                "description": "A short and simple permissive license with conditions only requiring preservation of copyright and license notices. Licensed works, modifications, and larger works may be distributed under different terms and without source code.",
                "permissions": ["commercial-use", "modifications", "distribution", "private-use"],
                "conditions": ["include-copyright"],
                "limitations": ["liability", "warranty"],
            }),
            "apache-2.0" => json!({
                "key": "apache-2.0",
                "name": "Apache License 2.0",
                "spdx_id": "Apache-2.0",
                "description": "A permissive license whose main conditions require preservation of copyright and license notices. Contributors provide an express grant of patent rights. Licensed works, modifications, and larger works may be distributed under different terms and without source code.",
                "permissions": ["commercial-use", "modifications", "distribution", "patent-use", "private-use"],
                "conditions": ["include-copyright", "document-changes"],
                "limitations": ["trademark-use", "liability", "warranty"],
            }),
            _ => return Some((404, json!({ "message": "Not Found" }))),
        };
        return Some((200, info));
    }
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
            let default = st.repos.get(&repo).is_some_and(|about| about["default_branch"] == from.as_str());
            if branch.protected && !default {
                return Some((403, json!({ "message": "This branch is protected." })));
            }
            branch.name = to.into();
            if let Some(about) = st.repos.get_mut(&repo).filter(|_| default) {
                about["default_branch"] = json!(to);
            }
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
        ("GET", ["contributors"]) => {
            let list: &[(&str, &str, u64)] = match repo.as_str() {
                "acme/rocket" => &[
                    ("mona-dev", "User", 142),
                    ("ada", "User", 98),
                    ("linus-k", "User", 64),
                    ("priya-ops", "User", 41),
                    ("sam-work", "User", 27),
                    ("tomas-v", "User", 19),
                    ("nina-g", "User", 12),
                    ("omar-r", "User", 7),
                    ("elena-m", "User", 3),
                ],
                "acme/website" => &[("mona-dev", "User", 34), ("sam-work", "User", 18), ("ada", "User", 9)],
                _ => &[],
            };
            if list.is_empty() {
                return Some((204, Value::Null));
            }
            let items: Vec<Value> = list
                .iter()
                .enumerate()
                .map(|(i, (login, kind, contributions))| {
                    let mut u = data::user(800 + i as u64, login, login, kind);
                    u["contributions"] = json!(contributions);
                    u
                })
                .collect();
            Some((200, Value::Array(items)))
        }
        _ => None,
    }
}
