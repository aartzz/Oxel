//! Invented gists, with revisions, forks and comments.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value, json};

use super::{DemoState, data};

struct Version {
    sha: String,
    at: String,
    files: BTreeMap<String, String>,
}

struct Gist {
    id: String,
    owner: Value,
    description: String,
    public: bool,
    /// Oldest first.
    versions: Vec<Version>,
    comments: Vec<Value>,
    fork_of: Option<String>,
}

pub struct DemoGists {
    all: Vec<Gist>,
    starred: HashSet<String>,
    made: u64,
}

fn language(name: &str) -> (&'static str, Option<&'static str>) {
    match name.rsplit('.').next().unwrap_or_default() {
        "rs" => ("application/rls-services+xml", Some("Rust")),
        "py" => ("application/x-python", Some("Python")),
        "sh" => ("application/x-sh", Some("Shell")),
        "md" => ("text/markdown", Some("Markdown")),
        "toml" => ("text/plain", Some("TOML")),
        "png" => ("image/png", None),
        _ => ("text/plain", Some("Text")),
    }
}

/// How many lines came and went, as `(added, removed)`.
fn changed(old: Option<&Version>, new: &Version) -> (usize, usize) {
    let empty = BTreeMap::new();
    let old = old.map_or(&empty, |v| &v.files);
    let names: HashSet<&String> = old.keys().chain(new.files.keys()).collect();
    names.into_iter().fold((0, 0), |sum, name| {
        let text = |files: &BTreeMap<String, String>| files.get(name).cloned().unwrap_or_default();
        let (before, after) = (text(old), text(&new.files));
        let diff = similar::TextDiff::from_lines(&before, &after);
        diff.iter_all_changes().fold(sum, |(added, removed), change| match change.tag() {
            similar::ChangeTag::Insert => (added + 1, removed),
            similar::ChangeTag::Delete => (added, removed + 1),
            similar::ChangeTag::Equal => (added, removed),
        })
    })
}

impl DemoGists {
    pub(super) fn first_id(&self) -> &str {
        self.all.first().map_or("", |g| &g.id)
    }
}

impl Gist {
    fn login(&self) -> &str {
        self.owner["login"].as_str().unwrap_or_default()
    }

    fn last(&self) -> &Version {
        self.versions.last().unwrap()
    }

    /// As in a list, or whole as it was at `at`.
    fn show(&self, at: Option<&Version>) -> Value {
        let (id, login) = (&self.id, self.login());
        let shown = at.unwrap_or(self.last());
        let files: Map<_, _> = shown
            .files
            .iter()
            .map(|(name, text)| {
                let (kind, language) = language(name);
                let mut file = json!({
                    "filename": name, "type": kind, "language": language, "size": text.len(),
                    "raw_url": format!("https://gist.githubusercontent.com/{login}/{id}/raw/{}/{name}", shown.sha),
                });
                if at.is_some() {
                    file["content"] = json!(text);
                    file["truncated"] = json!(false);
                    file["encoding"] = json!(if kind == "image/png" { "base64" } else { "utf-8" });
                }
                (name.clone(), file)
            })
            .collect();
        let mut gist = json!({
            "id": id, "node_id": format!("G_{id}"), "description": self.description, "public": self.public,
            "owner": self.owner, "files": files, "comments": self.comments.len(), "truncated": false,
            "html_url": format!("https://gist.github.com/{login}/{id}"),
            "git_pull_url": format!("https://gist.github.com/{id}.git"),
            "created_at": self.versions[0].at, "updated_at": self.last().at,
        });
        if at.is_some() {
            let mut before = None;
            let mut history = vec![];
            for version in &self.versions {
                let (added, removed) = changed(before, version);
                before = Some(version);
                history.push(json!({
                    "user": self.owner, "version": version.sha, "committed_at": version.at,
                    "change_status": {"total": added + removed, "additions": added, "deletions": removed},
                }));
            }
            history.reverse();
            gist["history"] = json!(history);
        }
        gist
    }
}

fn sha(n: u64) -> String {
    let mixed = (u128::from(n) + 11).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835);
    format!("{mixed:032x}{:08x}", mixed >> 96)
}

pub fn build_gists() -> DemoGists {
    let mona = data::user(1, "mona-dev", "Mona Dev", "User");
    let sam = data::user(2, "sam-work", "Sam Work", "User");
    let ada = data::user(3, "ada", "Ada Lin", "User");
    let mut all = vec![];
    let mut made = 0;
    let mut gist = |owner: &Value, about: &str, public: bool, versions: Vec<(u64, Vec<(&str, String)>)>| {
        made += 100;
        let versions = versions.into_iter().enumerate().map(|(n, (minutes, files))| Version {
            sha: sha(made + n as u64),
            at: data::mins_ago(minutes),
            files: files.into_iter().map(|(name, text)| (name.to_string(), text)).collect(),
        });
        all.push(Gist {
            id: sha(made + 50)[..32].into(),
            owner: owner.clone(),
            description: about.into(),
            public,
            versions: versions.collect(),
            comments: vec![],
            fork_of: None,
        });
    };
    let first = "use std::time::Duration;\n\n/// Waits longer after each failure, up to a minute.\npub fn wait(tries: u32) -> Duration {\n    Duration::from_secs(1 << tries)\n}\n";
    let second = "use std::time::Duration;\n\nconst LONGEST: Duration = Duration::from_secs(60);\n\n/// Waits longer after each failure, up to a minute.\npub fn wait(tries: u32) -> Duration {\n    Duration::from_secs(1 << tries.min(6)).min(LONGEST)\n}\n\n#[test]\nfn never_waits_long() {\n    assert_eq!(wait(0), Duration::from_secs(1));\n    assert_eq!(wait(99), LONGEST);\n}\n";
    let notes = "# Backing off\n\nWhen a server says no, ask *later* each time.\n\n- The first wait is a second\n- The longest is a minute\n";
    gist(
        &mona,
        "Retry with a growing wait",
        true,
        vec![
            (9000, vec![("backoff.rs", first.into())]),
            (300, vec![("backoff.rs", second.into()), ("notes.md", notes.into())]),
        ],
    );
    let script = "#!/bin/sh\n# Clears build folders that nobody touched for a month.\nset -eu\n\nfind \"${1:-$HOME/code}\" -type d -name target -mtime +30 -prune -print |\n    while read -r folder; do\n        rm -rf \"$folder\"\n    done\n";
    gist(&mona, "", false, vec![(5000, vec![("clean-targets.sh", script.into())])]);
    let many = |n: usize| -> String {
        (0..60).map(|line| format!("def step_{line}(x):\n    return x * {n} + {line}\n\n")).collect()
    };
    let names: Vec<String> = (1..=20).map(|n| format!("part-{n:02}.py")).collect();
    let files = names.iter().enumerate().map(|(n, name)| (name.as_str(), many(n))).collect();
    gist(&mona, "Twenty steps of the burn simulation", true, vec![(20000, files)]);
    gist(
        &sam,
        "My terminal settings",
        true,
        vec![(800, vec![("alacritty.toml", "[font]\nsize = 13.0\n\n[window]\npadding = { x = 8, y = 8 }\n".into())])],
    );
    gist(
        &ada,
        "Orbit plot and the numbers behind it",
        true,
        vec![(1500, vec![
            ("orbit.png", "iVBORw0KGgoAAAANSUhEUg==".into()),
            ("orbit.py", "import math\n\n\ndef period(a, mu=398600.4418):\n    \"\"\"Seconds for one turn, `a` in kilometres.\"\"\"\n    return 2 * math.pi * math.sqrt(a ** 3 / mu)\n".into()),
        ])],
    );
    gist(
        &ada,
        "Meeting notes template",
        true,
        vec![(
            40000,
            vec![(
                "meeting.md",
                format!("# Meeting\n\n## Decided\n\n- Nothing yet\n\n{}", super::rich::with_footnotes("The pad stays")),
            )],
        )],
    );
    let comment = |id: u64, who: &Value, minutes: u64, body: &str| json!({"id": id, "user": who, "body": body, "created_at": data::mins_ago(minutes), "updated_at": data::mins_ago(minutes), "author_association": "NONE"});
    all[0].comments = vec![
        comment(
            9001,
            &ada,
            280,
            "Nice. Would you add some **jitter**? Many clients that wait equally long all come back at once.",
        ),
        comment(9002, &mona, 120, "Good idea, I'll do that next."),
    ];
    let long = super::rich::with_footnotes("What we said last time");
    all[5].comments = vec![comment(9003, &sam, 60, &long)];
    let starred = HashSet::from([all[3].id.clone(), all[4].id.clone()]);
    DemoGists { all, starred, made: 1000 }
}

fn refused(why: &str) -> Option<(u16, Value)> {
    Some((422, json!({"message": why})))
}

pub(super) fn handle(st: &mut DemoState, method: &str, segs: &[&str], body: &str, who: &Value) -> Option<(u16, Value)> {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let me = who["login"].as_str()?;
    let missing = Some((404, json!({"message": "Not Found"})));
    let gists = &mut st.gists;
    let list = |fits: &dyn Fn(&Gist) -> bool| {
        let mut shown: Vec<_> = gists.all.iter().filter(|gist| fits(gist)).collect();
        shown.sort_by(|a, b| b.last().at.cmp(&a.last().at));
        Some((200, shown.into_iter().map(|gist| gist.show(None)).collect()))
    };
    match (method, segs) {
        ("GET", ["gists"]) => list(&|g| g.login() == me),
        ("GET", ["gists", "public"]) => list(&|g| g.public),
        ("GET", ["gists", "starred"]) => list(&|g| gists.starred.contains(&g.id)),
        ("GET", ["users", login, "gists"]) => list(&|g| g.login() == *login && (g.public || g.login() == me)),
        ("POST", ["graphql"]) if body["query"].as_str()?.contains("query GistStars") => {
            let id = body["variables"]["name"].as_str()?;
            let on = gists.starred.contains(id);
            let gist = gists
                .all
                .iter()
                .any(|g| g.id == id)
                .then(|| json!({"stargazerCount": 3 + u64::from(on), "viewerHasStarred": on}));
            Some((200, json!({"data": {"user": {"gist": gist}}})))
        }
        ("POST", ["gists"]) => {
            let mut files = BTreeMap::new();
            for (name, file) in body["files"].as_object()? {
                match file["content"].as_str().filter(|text| !text.trim().is_empty()) {
                    Some(text) => files.insert(name.clone(), text.to_string()),
                    None => return refused("Validation Failed: contents can't be blank"),
                };
            }
            if files.is_empty() {
                return refused("Validation Failed: files can't be blank");
            }
            gists.made += 100;
            let version = Version { sha: sha(gists.made), at: data::now_iso(), files };
            let gist = Gist {
                id: sha(gists.made + 50)[..32].into(),
                owner: who.clone(),
                description: body["description"].as_str().unwrap_or_default().into(),
                public: body["public"] == true,
                versions: vec![version],
                comments: vec![],
                fork_of: None,
            };
            let answer = gist.show(Some(gist.last()));
            gists.all.push(gist);
            Some((201, answer))
        }
        (_, ["gists", id, rest @ ..]) => {
            let Some(at) = gists.all.iter().position(|g| g.id == *id) else { return missing };
            let mine = gists.all[at].login() == me;
            match (method, rest) {
                ("GET", []) => {
                    let gist = &gists.all[at];
                    let mut answer = gist.show(Some(gist.last()));
                    let from = gist.fork_of.as_ref().and_then(|from| gists.all.iter().find(|g| g.id == *from));
                    answer["fork_of"] = json!(from.map(|g| g.show(None)));
                    Some((200, answer))
                }
                ("PATCH" | "DELETE", []) if !mine => missing,
                ("DELETE", []) => {
                    gists.all.remove(at);
                    Some((204, json!({})))
                }
                ("PATCH", []) => {
                    gists.made += 1;
                    let mut files = gists.all[at].last().files.clone();
                    let changes = body["files"].as_object().cloned().unwrap_or_default();
                    let old: BTreeMap<_, _> = changes.keys().map(|name| (name, files.remove(name))).collect();
                    for (name, change) in changes.iter().filter(|(_, change)| !change.is_null()) {
                        let text = change["content"].as_str().map(String::from).or(old[name].clone());
                        match text.filter(|text| !text.trim().is_empty()) {
                            Some(text) => files.insert(change["filename"].as_str().unwrap_or(name).into(), text),
                            None => return refused("Validation Failed: contents can't be blank"),
                        };
                    }
                    let gist = &mut gists.all[at];
                    if let Some(about) = body["description"].as_str() {
                        gist.description = about.into();
                    }
                    if gist.last().files != files {
                        gist.versions.push(Version { sha: sha(gists.made), at: data::now_iso(), files });
                    }
                    let answer = gist.show(Some(gist.last()));
                    // GitHub deletes a gist without files.
                    if gist.last().files.is_empty() {
                        gists.all.remove(at);
                    }
                    Some((200, answer))
                }
                ("PUT", ["star"]) => {
                    gists.starred.insert((*id).into());
                    Some((204, json!({})))
                }
                ("DELETE", ["star"]) => {
                    gists.starred.remove(*id);
                    Some((204, json!({})))
                }
                ("GET", ["forks"]) => list(&|g| g.fork_of.as_deref() == Some(*id)),
                ("POST", ["forks"]) if mine => refused("Validation Failed: You can't fork your own gist"),
                ("POST", ["forks"]) => {
                    gists.made += 100;
                    let from = &gists.all[at];
                    let fork = Gist {
                        id: sha(gists.made + 50)[..32].into(),
                        owner: who.clone(),
                        description: from.description.clone(),
                        public: from.public,
                        versions: vec![Version {
                            sha: from.last().sha.clone(),
                            at: data::now_iso(),
                            files: from.last().files.clone(),
                        }],
                        comments: vec![],
                        fork_of: Some((*id).into()),
                    };
                    let answer = fork.show(None);
                    gists.all.push(fork);
                    Some((201, answer))
                }
                ("GET", ["comments"]) => Some((200, json!(gists.all[at].comments))),
                ("POST", ["comments"]) => {
                    gists.made += 1;
                    let now = data::now_iso();
                    let comment = json!({
                        "id": 90_000 + gists.made, "user": who, "body": body["body"], "created_at": now,
                        "updated_at": now, "author_association": if mine { "OWNER" } else { "NONE" },
                    });
                    gists.all[at].comments.push(comment.clone());
                    Some((201, comment))
                }
                ("DELETE", ["comments", comment]) => {
                    gists.all[at].comments.retain(|c| c["id"].as_u64() != comment.parse().ok());
                    Some((204, json!({})))
                }
                ("GET", [version]) => {
                    let gist = &gists.all[at];
                    match gist.versions.iter().find(|v| v.sha == *version) {
                        Some(version) => Some((200, gist.show(Some(version)))),
                        None => missing,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}
