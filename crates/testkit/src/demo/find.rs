//! Invented search answers for repositories, people, commits, topics, discussions and counts.

use serde_json::{Value, json};

use super::{DemoState, data::ago, pct_decode_lossy, query_map};

const DAY: u64 = 86_400;

struct RepoRow {
    name: String,
    description: String,
    language: &'static str,
    color: &'static str,
    license: &'static str,
    topics: Vec<&'static str>,
    stars: u64,
    forks: u64,
    created_at: String,
    pushed_at: String,
    is_fork: bool,
    is_archived: bool,
    is_template: bool,
    is_private: bool,
}

struct PersonRow {
    kind: &'static str,
    login: &'static str,
    name: &'static str,
    bio: &'static str,
    location: &'static str,
    followers: u64,
    repos: u64,
    joined: &'static str,
}

struct DiscussionRow {
    repo: &'static str,
    number: u64,
    title: &'static str,
    category: &'static str,
    answered: bool,
    comments: u64,
    author: &'static str,
    updated_at: &'static str,
}

struct CommitRow {
    sha: &'static str,
    repo: &'static str,
    message: &'static str,
    author_login: &'static str,
    author_name: &'static str,
    authored: &'static str,
    committed: &'static str,
}

struct TopicRow {
    name: &'static str,
    display_name: &'static str,
    short_description: &'static str,
    featured: bool,
    curated: bool,
    stars: u64,
    related: &'static [&'static str],
}

const PEOPLE: &[PersonRow] = &[
    PersonRow {
        kind: "User",
        login: "mona-dev",
        name: "Mona Lind",
        bio: "Flight software and Rust tooling for rocket telemetry.",
        location: "Gothenburg",
        followers: 312,
        repos: 48,
        joined: "2018-03-14T00:00:00Z",
    },
    PersonRow {
        kind: "User",
        login: "ada",
        name: "Ada Lindqvist",
        bio: "Propulsion simulation and embedded Rust.",
        location: "Stockholm",
        followers: 840,
        repos: 62,
        joined: "2016-09-02T00:00:00Z",
    },
    PersonRow {
        kind: "User",
        login: "priya-ops",
        name: "Priya Nair",
        bio: "Launch telemetry, observability and ground stations.",
        location: "Bengaluru",
        followers: 520,
        repos: 35,
        joined: "2019-01-20T00:00:00Z",
    },
    PersonRow {
        kind: "User",
        login: "linus-k",
        name: "Linus Koskinen",
        bio: "Systems engineering, compilers and rocket guidance.",
        location: "Helsinki",
        followers: 195,
        repos: 27,
        joined: "2020-07-11T00:00:00Z",
    },
    PersonRow {
        kind: "User",
        login: "mina-sol",
        name: "Mina Solberg",
        bio: "Hardware-in-the-loop testing for small rockets.",
        location: "Oslo",
        followers: 410,
        repos: 19,
        joined: "2021-04-05T00:00:00Z",
    },
    PersonRow {
        kind: "Organization",
        login: "acme",
        name: "Acme Propulsion",
        bio: "Open rocket avionics and telemetry libraries.",
        location: "Zurich",
        followers: 1200,
        repos: 94,
        joined: "2015-05-01T00:00:00Z",
    },
    PersonRow {
        kind: "Organization",
        login: "moonbase",
        name: "Moonbase Labs",
        bio: "Orbital APIs and mission planning tools.",
        location: "Reykjavik",
        followers: 680,
        repos: 41,
        joined: "2017-11-18T00:00:00Z",
    },
];

const DISCUSSIONS: &[DiscussionRow] = &[
    DiscussionRow {
        repo: "acme/rocket",
        number: 101,
        title: "Roadmap for rocket telemetry v3",
        category: "Ideas",
        answered: false,
        comments: 14,
        author: "mona-dev",
        updated_at: "2026-12-22T15:00:00Z",
    },
    DiscussionRow {
        repo: "acme/rocket",
        number: 102,
        title: "How to calibrate rocket altitude sensors offline?",
        category: "Q&A",
        answered: true,
        comments: 8,
        author: "ada",
        updated_at: "2026-12-20T11:30:00Z",
    },
    DiscussionRow {
        repo: "acme/rocket-sim",
        number: 19,
        title: "Rust SIMD layout for rocket trajectory batches",
        category: "Q&A",
        answered: true,
        comments: 5,
        author: "linus-k",
        updated_at: "2026-12-18T09:15:00Z",
    },
    DiscussionRow {
        repo: "moonbase/api",
        number: 44,
        title: "Webhook payload changes for launch windows",
        category: "Announcements",
        answered: false,
        comments: 11,
        author: "priya-ops",
        updated_at: "2026-12-15T18:45:00Z",
    },
];

const COMMITS: &[CommitRow] = &[
    CommitRow {
        sha: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
        repo: "acme/rocket",
        message: "Fix rocket nozzle pressure clamp during staging\n\nAvoids overflow on cold sensors.",
        author_login: "ada",
        author_name: "Ada Lindqvist",
        authored: "2026-12-24T14:20:00Z",
        committed: "2026-12-24T14:25:00Z",
    },
    CommitRow {
        sha: "b2c3d4e5f60718293a4b5c6d7e8f90123456789a",
        repo: "acme/rocket",
        message: "Stream rocket telemetry frames without extra allocations",
        author_login: "mona-dev",
        author_name: "Mona Lind",
        authored: "2026-12-21T09:10:00Z",
        committed: "2026-12-21T09:30:00Z",
    },
    CommitRow {
        sha: "c3d4e5f60718293a4b5c6d7e8f90123456789ab1",
        repo: "acme/rocket-cli",
        message: "Add rocket dry-run flag for launch checklists",
        author_login: "priya-ops",
        author_name: "Priya Nair",
        authored: "2026-12-19T16:40:00Z",
        committed: "2026-12-19T17:00:00Z",
    },
    CommitRow {
        sha: "d4e5f60718293a4b5c6d7e8f90123456789ab1c2",
        repo: "moonbase/api",
        message: "Throttle bursty telemetry webhooks per station",
        author_login: "linus-k",
        author_name: "Linus Koskinen",
        authored: "2026-12-12T10:00:00Z",
        committed: "2026-12-12T10:05:00Z",
    },
];

const TOPICS: &[TopicRow] = &[
    TopicRow {
        name: "rocket",
        display_name: "Rocket",
        short_description: "Flight software, propulsion models and launch telemetry.",
        featured: true,
        curated: true,
        stars: 14_200,
        related: &["rocket-science", "propulsion", "telemetry", "rust", "simulation"],
    },
    TopicRow {
        name: "rocket-science",
        display_name: "Rocket Science",
        short_description: "Orbital mechanics, guidance and trajectory solvers.",
        featured: false,
        curated: true,
        stars: 6_400,
        related: &["rocket", "simulation", "propulsion"],
    },
    TopicRow {
        name: "rust",
        display_name: "Rust",
        short_description: "Systems programming language focused on safety and speed.",
        featured: true,
        curated: true,
        stars: 98_400,
        related: &["rust-lang", "embedded", "cli", "webassembly", "compilers"],
    },
    TopicRow {
        name: "rust-lang",
        display_name: "Rust Language",
        short_description: "Tools, crates and compilers for the Rust ecosystem.",
        featured: false,
        curated: true,
        stars: 12_100,
        related: &["rust", "compilers", "cli"],
    },
    TopicRow {
        name: "robotics",
        display_name: "Robotics",
        short_description: "Autonomous control, actuators and sensor fusion.",
        featured: true,
        curated: true,
        stars: 34_800,
        related: &["embedded", "simulation", "telemetry", "rocket"],
    },
    TopicRow {
        name: "telemetry",
        display_name: "Telemetry",
        short_description: "Streaming metrics, traces and ground station decoders.",
        featured: true,
        curated: true,
        stars: 9_800,
        related: &["rocket", "observability", "distributed-systems"],
    },
    TopicRow {
        name: "simulation",
        display_name: "Simulation",
        short_description: "Physics engines and numerical solvers for flight tests.",
        featured: true,
        curated: false,
        stars: 11_300,
        related: &["rocket", "rocket-science", "graphics"],
    },
    TopicRow {
        name: "propulsion",
        display_name: "Propulsion",
        short_description: "Nozzle flow, thrust curves and stage separation models.",
        featured: true,
        curated: true,
        stars: 4_700,
        related: &["rocket", "rocket-science", "embedded"],
    },
    TopicRow {
        name: "embedded",
        display_name: "Embedded",
        short_description: "Firmware, real-time kernels and bare-metal drivers.",
        featured: true,
        curated: true,
        stars: 41_500,
        related: &["rust", "robotics", "propulsion"],
    },
    TopicRow {
        name: "cli",
        display_name: "Command Line",
        short_description: "Terminal utilities, shells and developer workflows.",
        featured: true,
        curated: true,
        stars: 52_300,
        related: &["rust", "dev-tools", "compilers"],
    },
    TopicRow {
        name: "webassembly",
        display_name: "WebAssembly",
        short_description: "Portable binary instruction format for web and edge runtimes.",
        featured: true,
        curated: true,
        stars: 28_900,
        related: &["rust", "compilers", "distributed-systems"],
    },
    TopicRow {
        name: "compilers",
        display_name: "Compilers",
        short_description: "Parsers, type checkers and code generation toolchains.",
        featured: true,
        curated: true,
        stars: 31_200,
        related: &["rust", "webassembly", "dev-tools"],
    },
    TopicRow {
        name: "distributed-systems",
        display_name: "Distributed Systems",
        short_description: "Consensus protocols, replication and fault-tolerant storage.",
        featured: true,
        curated: true,
        stars: 44_600,
        related: &["telemetry", "observability", "rust"],
    },
    TopicRow {
        name: "graphics",
        display_name: "Graphics",
        short_description: "GPU shaders, rendering pipelines and visualization tools.",
        featured: true,
        curated: true,
        stars: 27_400,
        related: &["simulation", "rust", "dev-tools"],
    },
    TopicRow {
        name: "observability",
        display_name: "Observability",
        short_description: "Logs, metrics and traces for reliable production systems.",
        featured: true,
        curated: true,
        stars: 19_500,
        related: &["telemetry", "distributed-systems", "dev-tools"],
    },
    TopicRow {
        name: "dev-tools",
        display_name: "Developer Tools",
        short_description: "Editors, debuggers and build systems that speed up work.",
        featured: true,
        curated: true,
        stars: 36_100,
        related: &["cli", "compilers", "rust"],
    },
];

fn all_repos() -> Vec<RepoRow> {
    let mut out = vec![
        RepoRow {
            name: "acme/rocket".into(),
            description: "Core flight controller and telemetry pipeline for small rockets.".into(),
            language: "Rust",
            color: "#dea584",
            license: "mit",
            topics: vec!["rocket", "rust", "telemetry"],
            stars: 4_280,
            forks: 312,
            created_at: ago(3 * DAY),
            pushed_at: "2026-12-25T18:00:00Z".into(),
            is_fork: false,
            is_archived: false,
            is_template: false,
            is_private: false,
        },
        RepoRow {
            name: "acme/rocket-cli".into(),
            description: "Command-line ground station for rocket launches and logs.".into(),
            language: "Rust",
            color: "#dea584",
            license: "apache-2.0",
            topics: vec!["rocket", "rust", "cli"],
            stars: 1_940,
            forks: 145,
            created_at: ago(5 * DAY),
            pushed_at: "2026-12-24T12:00:00Z".into(),
            is_fork: false,
            is_archived: false,
            is_template: false,
            is_private: false,
        },
        RepoRow {
            name: "acme/rocket-sim".into(),
            description: "Trajectory and wind-tunnel simulation toolkit for rocket stages.".into(),
            language: "Python",
            color: "#3572a5",
            license: "gpl-3.0",
            topics: vec!["rocket", "simulation", "rocket-science"],
            stars: 2_610,
            forks: 228,
            created_at: ago(4 * DAY),
            pushed_at: "2026-12-23T09:30:00Z".into(),
            is_fork: false,
            is_archived: false,
            is_template: true,
            is_private: false,
        },
        RepoRow {
            name: "moonbase/api".into(),
            description: "Mission planning API and ground station webhooks.".into(),
            language: "TypeScript",
            color: "#3178c6",
            license: "bsd-3-clause",
            topics: vec!["telemetry", "api"],
            stars: 870,
            forks: 64,
            created_at: ago(14 * DAY),
            pushed_at: "2026-12-22T15:00:00Z".into(),
            is_fork: false,
            is_archived: false,
            is_template: false,
            is_private: false,
        },
        RepoRow {
            name: "moonbase/rocket-ui".into(),
            description: "Live rocket dashboard and launch countdown components.".into(),
            language: "TypeScript",
            color: "#3178c6",
            license: "mpl-2.0",
            topics: vec!["rocket", "telemetry"],
            stars: 1_120,
            forks: 88,
            created_at: ago(2 * DAY),
            pushed_at: "2026-12-20T14:00:00Z".into(),
            is_fork: false,
            is_archived: false,
            is_template: false,
            is_private: false,
        },
    ];
    let langs = [
        ("Rust", "#dea584", "rust"),
        ("TypeScript", "#3178c6", "telemetry"),
        ("Python", "#3572a5", "simulation"),
        ("Go", "#00add8", "robotics"),
    ];
    let licenses = ["mit", "apache-2.0", "gpl-3.0", "bsd-3-clause", "mpl-2.0"];
    let owners = ["acme", "moonbase", "ada", "mona-dev", "priya-ops"];
    // 45 more rocket repositories so paging has at least two full pages.
    for i in 1..=45u64 {
        let (lang, color, extra) = langs[(i as usize) % langs.len()];
        let license = licenses[(i as usize) % licenses.len()];
        let owner = owners[(i as usize) % owners.len()];
        let day = (i % 25) + 1;
        let created_days = match i {
            1..=8 => (i % 6) + 1,
            9..=22 => 10 + (i % 18),
            _ => 35 + (i % 50),
        };
        out.push(RepoRow {
            name: format!("{owner}/rocket-part-{i:02}"),
            description: format!("Invented rocket module #{i} written in {lang}."),
            language: lang,
            color,
            license,
            topics: vec!["rocket", extra],
            stars: 500u64.saturating_sub(i * 9) + 15,
            forks: 90u64.saturating_sub(i) + 2,
            created_at: ago(created_days * DAY),
            pushed_at: format!("2026-11-{day:02}T10:00:00Z"),
            is_fork: i % 11 == 0,
            is_archived: i % 17 == 0,
            is_template: i % 13 == 0,
            is_private: i % 19 == 0,
        });
    }
    out
}

#[derive(Default)]
struct Parsed {
    words: Vec<String>,
    topics: Vec<String>,
    languages: Vec<String>,
    licenses: Vec<String>,
    stars: Vec<String>,
    created: Vec<String>,
    pushed: Vec<String>,
    archived: Option<bool>,
    fork: Option<String>,
    template: Option<bool>,
    private: Option<bool>,
    users: Vec<String>,
    repos: Vec<String>,
    sort: Option<String>,
}

fn split_tokens(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in q.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if c.is_whitespace() && !quoted {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_query(q: &str) -> Parsed {
    let mut parsed = Parsed::default();
    for raw in split_tokens(q) {
        let lower = raw.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("topic:") {
            parsed.topics.push(v.to_string());
        } else if let Some(v) = lower.strip_prefix("language:") {
            parsed.languages.push(v.to_string());
        } else if let Some(v) = lower.strip_prefix("license:") {
            parsed.licenses.push(v.to_string());
        } else if let Some(v) = lower.strip_prefix("stars:") {
            parsed.stars.push(v.to_string());
        } else if let Some(v) = lower.strip_prefix("created:") {
            parsed.created.push(v.to_string());
        } else if let Some(v) = lower.strip_prefix("pushed:") {
            parsed.pushed.push(v.to_string());
        } else if let Some(v) = lower.strip_prefix("archived:") {
            parsed.archived = Some(v == "true");
        } else if let Some(v) = lower.strip_prefix("fork:") {
            parsed.fork = Some(v.to_string());
        } else if let Some(v) = lower.strip_prefix("template:") {
            parsed.template = Some(v == "true");
        } else if lower == "is:private" {
            parsed.private = Some(true);
        } else if lower == "is:public" {
            parsed.private = Some(false);
        } else if let Some(v) = lower.strip_prefix("user:").or_else(|| lower.strip_prefix("org:")) {
            parsed.users.push(v.to_string());
        } else if let Some(v) = lower.strip_prefix("repo:") {
            parsed.repos.push(v.to_string());
        } else if let Some(v) = lower.strip_prefix("sort:") {
            parsed.sort = Some(v.to_string());
        } else if !lower.starts_with("is:") {
            parsed.words.push(lower);
        }
    }
    parsed
}

fn matches_range(val: u64, expr: &str) -> bool {
    if let Some(n) = expr.strip_prefix(">=").and_then(|s| s.parse::<u64>().ok()) {
        val >= n
    } else if let Some(n) = expr.strip_prefix("<=").and_then(|s| s.parse::<u64>().ok()) {
        val <= n
    } else if let Some(n) = expr.strip_prefix('>').and_then(|s| s.parse::<u64>().ok()) {
        val > n
    } else if let Some(n) = expr.strip_prefix('<').and_then(|s| s.parse::<u64>().ok()) {
        val < n
    } else if let Some((lo, hi)) = expr.split_once("..") {
        let lo = lo.parse::<u64>().unwrap_or(0);
        let hi = hi.parse::<u64>().unwrap_or(u64::MAX);
        val >= lo && val <= hi
    } else if let Ok(n) = expr.parse::<u64>() {
        val == n
    } else {
        true
    }
}

fn matches_date(iso: &str, expr: &str) -> bool {
    let day = iso.get(..10).unwrap_or(iso);
    if let Some(d) = expr.strip_prefix(">=") {
        day >= d
    } else if let Some(d) = expr.strip_prefix("<=") {
        day <= d
    } else if let Some(d) = expr.strip_prefix('>') {
        day > d
    } else if let Some(d) = expr.strip_prefix('<') {
        day < d
    } else {
        day == expr
    }
}

fn filter_repos(q: &str) -> Vec<RepoRow> {
    let p = parse_query(q);
    let mut list: Vec<RepoRow> = all_repos()
        .into_iter()
        .filter(|r| {
            let owner = r.name.split('/').next().unwrap_or_default().to_ascii_lowercase();
            let hay =
                format!("{} {} {} {}", r.name, r.description, r.language, r.topics.join(" ")).to_ascii_lowercase();
            let fork_ok = match p.fork.as_deref() {
                None | Some("true") => true,
                Some("only") => r.is_fork,
                Some("false") => !r.is_fork,
                Some(_) => true,
            };
            p.topics.iter().all(|t| r.topics.iter().any(|rt| rt.eq_ignore_ascii_case(t)))
                && p.languages.iter().all(|l| r.language.eq_ignore_ascii_case(l))
                && p.licenses.iter().all(|l| r.license.eq_ignore_ascii_case(l))
                && p.stars.iter().all(|expr| matches_range(r.stars, expr))
                && p.created.iter().all(|expr| matches_date(&r.created_at, expr))
                && p.pushed.iter().all(|expr| matches_date(&r.pushed_at, expr))
                && p.archived.is_none_or(|a| r.is_archived == a)
                && p.template.is_none_or(|t| r.is_template == t)
                && p.private.is_none_or(|priv_only| r.is_private == priv_only)
                && fork_ok
                && p.users.iter().all(|u| owner == *u)
                && p.repos.iter().all(|repo| r.name.eq_ignore_ascii_case(repo))
                && p.words.iter().all(|w| hay.contains(w))
        })
        .collect();
    if let Some(sort) = p.sort.as_deref() {
        let asc = sort.ends_with("-asc");
        let base = sort.trim_end_matches("-asc").trim_end_matches("-desc");
        list.sort_by(|a, b| {
            let ord = match base {
                "stars" => a.stars.cmp(&b.stars),
                "forks" => a.forks.cmp(&b.forks),
                "updated" => a.pushed_at.cmp(&b.pushed_at),
                _ => std::cmp::Ordering::Equal,
            };
            if asc { ord } else { ord.reverse() }
        });
    }
    list
}

fn filter_people(q: &str) -> Vec<&'static PersonRow> {
    let p = parse_query(q);
    let mut list: Vec<&PersonRow> = PEOPLE
        .iter()
        .filter(|u| {
            let hay = format!("{} {} {} {}", u.login, u.name, u.bio, u.location).to_ascii_lowercase();
            p.users.iter().all(|want| u.login.eq_ignore_ascii_case(want)) && p.words.iter().all(|w| hay.contains(w))
        })
        .collect();
    if let Some(sort) = p.sort.as_deref() {
        let asc = sort.ends_with("-asc");
        let base = sort.trim_end_matches("-asc").trim_end_matches("-desc");
        list.sort_by(|a, b| {
            let ord = match base {
                "followers" => a.followers.cmp(&b.followers),
                "repositories" => a.repos.cmp(&b.repos),
                "joined" => a.joined.cmp(b.joined),
                _ => std::cmp::Ordering::Equal,
            };
            if asc { ord } else { ord.reverse() }
        });
    }
    list
}

fn filter_discussions(q: &str) -> Vec<&'static DiscussionRow> {
    let p = parse_query(q);
    DISCUSSIONS
        .iter()
        .filter(|d| {
            let owner = d.repo.split('/').next().unwrap_or_default().to_ascii_lowercase();
            let hay = format!("{} {} {} {}", d.repo, d.title, d.category, d.author).to_ascii_lowercase();
            p.users.iter().all(|u| owner == *u || d.author.eq_ignore_ascii_case(u))
                && p.repos.iter().all(|r| d.repo.eq_ignore_ascii_case(r))
                && p.words.iter().all(|w| hay.contains(w))
        })
        .collect()
}

fn filter_commits(q: &str, sort: Option<&str>, asc: bool) -> Vec<&'static CommitRow> {
    let p = parse_query(q);
    let mut list: Vec<&CommitRow> = COMMITS
        .iter()
        .filter(|c| {
            let owner = c.repo.split('/').next().unwrap_or_default().to_ascii_lowercase();
            let hay = format!("{} {} {} {}", c.repo, c.message, c.author_login, c.author_name).to_ascii_lowercase();
            p.users.iter().all(|u| owner == *u || c.author_login.eq_ignore_ascii_case(u))
                && p.repos.iter().all(|r| c.repo.eq_ignore_ascii_case(r))
                && p.words.iter().all(|w| hay.contains(w))
        })
        .collect();
    let effective = sort.or(p.sort.as_deref());
    if let Some(sort) = effective {
        let up = asc || sort.ends_with("-asc");
        let base = sort.trim_end_matches("-asc").trim_end_matches("-desc");
        list.sort_by(|a, b| {
            let ord = match base {
                "author-date" => a.authored.cmp(b.authored),
                "committer-date" => a.committed.cmp(b.committed),
                _ => std::cmp::Ordering::Equal,
            };
            if up { ord } else { ord.reverse() }
        });
    }
    list
}

fn cursor_offset(vars: &Value) -> usize {
    vars.get("after")
        .and_then(Value::as_str)
        .and_then(|s| s.strip_prefix("cursor:"))
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0)
}

/// REST `/search/commits`.
pub(crate) fn handle_rest(method: &str, segs: &[&str], query: &str) -> Option<(u16, Value)> {
    if method != "GET" || segs != ["search", "commits"] {
        return None;
    }
    let params = query_map(query);
    let q = params.get("q").map(String::as_str).unwrap_or_default();
    let sort = params.get("sort").map(String::as_str);
    let asc = params.get("order").map(String::as_str) == Some("asc");
    let per_page = params.get("per_page").and_then(|s| s.parse::<usize>().ok()).unwrap_or(30).clamp(1, 100);
    let page = params.get("page").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).max(1);
    let all = filter_commits(q, sort, asc);
    let total = all.len();
    let start = (page - 1).saturating_mul(per_page).min(total);
    let end = (start + per_page).min(total);
    let items: Vec<Value> = all[start..end]
        .iter()
        .map(|c| {
            json!({
                "sha": c.sha,
                "commit": {
                    "message": c.message,
                    "author": { "name": c.author_name, "date": c.authored },
                    "committer": { "name": c.author_name, "date": c.committed },
                },
                "author": { "id": 10, "login": c.author_login, "avatar_url": "" },
                "repository": { "full_name": c.repo, "private": false },
            })
        })
        .collect();
    Some((200, json!({ "total_count": total, "incomplete_results": false, "items": items })))
}

/// Extended REST `/search/topics`, shared with repository topic autocomplete in `code_pages.rs`.
pub(crate) fn topics(query: &str) -> (u16, Value) {
    let params = query_map(query);
    let q = params.get("q").map(|s| pct_decode_lossy(s)).unwrap_or_default().trim().to_ascii_lowercase();
    let per_page = params.get("per_page").and_then(|s| s.parse::<usize>().ok()).unwrap_or(30).clamp(1, 100);
    let page = params.get("page").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).max(1);
    let mut need_featured = false;
    let mut need_curated = false;
    let mut words = Vec::new();
    for token in split_tokens(&q) {
        match token.as_str() {
            "is:featured" => need_featured = true,
            "is:curated" => need_curated = true,
            _ => words.push(token),
        }
    }
    let needle = words.join(" ");
    let mut matched: Vec<&TopicRow> = TOPICS
        .iter()
        .filter(|t| {
            (!need_featured || t.featured)
                && (!need_curated || t.curated)
                && (needle.is_empty()
                    || t.name.contains(&needle)
                    || t.display_name.to_ascii_lowercase().contains(&needle)
                    || t.short_description.to_ascii_lowercase().contains(&needle))
        })
        .collect();
    // Keep exact and prefix matches first so topic autocomplete and TopicPage lookup find the right item.
    matched.sort_by_key(|t| (t.name != needle, !t.name.starts_with(&needle)));
    let total = matched.len();
    let start = (page - 1).saturating_mul(per_page).min(total);
    let end = (start + per_page).min(total);
    let items: Vec<Value> = matched[start..end]
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "display_name": t.display_name,
                "short_description": t.short_description,
                "description": t.short_description,
                "featured": t.featured,
                "curated": t.curated,
            })
        })
        .collect();
    (200, json!({ "total_count": total, "incomplete_results": false, "items": items }))
}

/// GraphQL `TopicInfo`, `FindRepositories`, `FindPeople`, `FindDiscussions`, and `FindCounts`.
pub(crate) fn handle_graphql(st: &DemoState, query: &str, vars: &Value) -> Option<Value> {
    if query.contains("query TopicInfo") {
        let name = vars["name"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
        let topic = TOPICS.iter().find(|t| t.name == name).map(|t| {
            let related: Vec<Value> = t
                .related
                .iter()
                .filter_map(|rel| TOPICS.iter().find(|other| other.name == *rel))
                .map(|other| json!({ "name": other.name, "stargazerCount": other.stars }))
                .collect();
            json!({
                "name": t.name,
                "stargazerCount": t.stars,
                "viewerHasStarred": false,
                "relatedTopics": related,
            })
        });
        return Some(json!({ "data": { "topic": topic } }));
    }
    if query.contains("query FindCounts") {
        let q = vars["query"].as_str().unwrap_or_default();
        let issues_q = vars["issues"].as_str().unwrap_or("is:issue");
        let pulls_q = vars["pulls"].as_str().unwrap_or("is:pr");
        let repos = filter_repos(q).len();
        let users = filter_people(q).len();
        let discussions = filter_discussions(q).len();
        let issues = super::simple_search(st, issues_q, "updated", false).len();
        let pulls = super::simple_search(st, pulls_q, "updated", false).len();
        return Some(json!({
            "data": {
                "repositories": { "repositoryCount": repos },
                "users": { "userCount": users },
                "discussions": { "discussionCount": discussions },
                "issues": { "issueCount": issues },
                "pulls": { "issueCount": pulls },
            }
        }));
    }

    if query.contains("query FindRepositories") {
        let q = vars["query"].as_str().unwrap_or_default();
        let list = filter_repos(q);
        let total = list.len();
        let start = cursor_offset(vars).min(total);
        let end = (start + 30).min(total);
        let has_next = end < total;
        let nodes: Vec<Value> = list[start..end]
            .iter()
            .map(|r| {
                let starred = st.starred.contains(&r.name);
                json!({
                    "nameWithOwner": r.name,
                    "description": r.description,
                    "isPrivate": false,
                    "isArchived": r.is_archived,
                    "isFork": r.is_fork,
                    "isTemplate": false,
                    "stargazerCount": r.stars,
                    "forkCount": r.forks,
                    "viewerHasStarred": starred,
                    "primaryLanguage": { "name": r.language, "color": r.color },
                    "pushedAt": r.pushed_at,
                    "updatedAt": r.pushed_at,
                    "repositoryTopics": {
                        "nodes": r.topics.iter().map(|t| json!({ "topic": { "name": t } })).collect::<Vec<_>>()
                    }
                })
            })
            .collect();
        return Some(json!({
            "data": {
                "search": {
                    "repositoryCount": total,
                    "pageInfo": {
                        "hasNextPage": has_next,
                        "endCursor": has_next.then(|| format!("cursor:{end}")),
                    },
                    "nodes": nodes,
                }
            }
        }));
    }

    if query.contains("query FindPeople") {
        let q = vars["query"].as_str().unwrap_or_default();
        let list = filter_people(q);
        let total = list.len();
        let start = cursor_offset(vars).min(total);
        let end = (start + 30).min(total);
        let has_next = end < total;
        let nodes: Vec<Value> = list[start..end]
            .iter()
            .map(|u| {
                if u.kind == "Organization" {
                    json!({
                        "__typename": "Organization",
                        "login": u.login,
                        "name": u.name,
                        "avatarUrl": "",
                        "description": u.bio,
                        "location": u.location,
                    })
                } else {
                    json!({
                        "__typename": "User",
                        "login": u.login,
                        "name": u.name,
                        "avatarUrl": "",
                        "bio": u.bio,
                        "location": u.location,
                        "isViewer": u.login == "mona-dev",
                        "viewerIsFollowing": st.following.contains(u.login),
                    })
                }
            })
            .collect();
        return Some(json!({
            "data": {
                "search": {
                    "userCount": total,
                    "pageInfo": {
                        "hasNextPage": has_next,
                        "endCursor": has_next.then(|| format!("cursor:{end}")),
                    },
                    "nodes": nodes,
                }
            }
        }));
    }

    if query.contains("query FindDiscussions") {
        let q = vars["query"].as_str().unwrap_or_default();
        let list = filter_discussions(q);
        let total = list.len();
        let start = cursor_offset(vars).min(total);
        let end = (start + 30).min(total);
        let has_next = end < total;
        let nodes: Vec<Value> = list[start..end]
            .iter()
            .map(|d| {
                json!({
                    "number": d.number,
                    "title": d.title,
                    "createdAt": d.updated_at,
                    "updatedAt": d.updated_at,
                    "isAnswered": d.answered,
                    "author": { "login": d.author, "avatarUrl": "" },
                    "repository": { "nameWithOwner": d.repo },
                    "category": { "name": d.category, "emojiHTML": "" },
                    "comments": { "totalCount": d.comments },
                })
            })
            .collect();
        return Some(json!({
            "data": {
                "search": {
                    "discussionCount": total,
                    "pageInfo": {
                        "hasNextPage": has_next,
                        "endCursor": has_next.then(|| format!("cursor:{end}")),
                    },
                    "nodes": nodes,
                }
            }
        }));
    }

    None
}
