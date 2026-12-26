//! Demo GitHub Projects (v2) data and GraphQL query/mutation handler.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::data::{ago, days_ago, now_iso};
use super::{DemoState, IssueData};

mod manage;
mod setup;
mod status;

use status::DemoStatusUpdate;

const DAY: u64 = 86_400;

pub struct DemoProjects {
    projects: Vec<DemoProject>,
    next_id: u64,
}

struct DemoProject {
    id: String,
    owner: String,
    owner_kind: String,
    number: u64,
    title: String,
    short_description: Option<String>,
    readme: Option<String>,
    closed: bool,
    public: bool,
    template: bool,
    updated_at: String,
    status_updates: Vec<DemoStatusUpdate>,
    linked_repos: Vec<String>,
    fields: Vec<DemoField>,
    views: Vec<DemoView>,
    items: Vec<DemoItem>,
}

#[derive(Clone)]
struct DemoField {
    id: String,
    name: String,
    data_type: String,
    options: Vec<DemoOption>,
    iterations: Vec<DemoIteration>,
    completed: Vec<DemoIteration>,
}

#[derive(Clone)]
struct DemoOption {
    id: String,
    name: String,
    color: String,
    description: Option<String>,
}

#[derive(Clone)]
struct DemoIteration {
    id: String,
    title: String,
    start_date: String,
    duration: u32,
}

#[derive(Clone)]
struct DemoView {
    id: String,
    number: u64,
    name: String,
    layout: String,
    filter: Option<String>,
    fields: Vec<String>,
    group_by: Vec<String>,
    columns_by: Vec<String>,
    sort_by: Vec<(String, bool)>,
}

#[derive(Clone)]
struct DemoItem {
    id: String,
    kind: String,
    is_archived: bool,
    updated_at: String,
    content: Option<DemoContent>,
    values: HashMap<String, DemoValue>,
}

#[derive(Clone)]
enum DemoContent {
    Ref {
        repo: String,
        number: u64,
    },
    ExtraIssue {
        id: String,
        repo: String,
        number: u64,
        title: String,
        state: String,
        is_pr: bool,
        is_draft: bool,
        author: String,
        assignees: Vec<String>,
        labels: Vec<(String, String)>,
        milestone: Option<(String, u64)>,
        comments: u64,
    },
    Draft {
        id: String,
        title: String,
        body: String,
        creator: String,
        assignees: Vec<String>,
        created_at: String,
        updated_at: String,
    },
}

#[derive(Clone)]
enum DemoValue {
    Text(String),
    Number(f64),
    Date(String),
    SingleSelect(String),
    MultiSelect(Vec<String>),
    Iteration(String),
}

fn date_offset(days_from_today: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let unix = (now + days_from_today * DAY as i64).max(0) as u64;
    let days = (unix / DAY) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn plain_field(id: &str, name: &str, data_type: &str) -> DemoField {
    DemoField {
        id: id.into(),
        name: name.into(),
        data_type: data_type.into(),
        options: vec![],
        iterations: vec![],
        completed: vec![],
    }
}

fn opt(id: &str, name: &str, color: &str, desc: Option<&str>) -> DemoOption {
    DemoOption { id: id.into(), name: name.into(), color: color.into(), description: desc.map(str::to_string) }
}

pub fn build_projects() -> DemoProjects {
    let status_opts = vec![
        opt("OPT_BACKLOG", "Backlog", "GRAY", Some("Not scheduled yet")),
        opt("OPT_READY", "Ready", "BLUE", Some("Ready to pick up")),
        opt("OPT_IN_PROGRESS", "In progress", "YELLOW", Some("Actively being worked on")),
        opt("OPT_IN_REVIEW", "In review", "PURPLE", Some("Waiting for review")),
        opt("OPT_DONE", "Done", "GREEN", Some("Completed")),
    ];
    let priority_opts = vec![
        opt("OPT_P0", "P0", "RED", Some("Launch blocker")),
        opt("OPT_P1", "P1", "ORANGE", Some("High priority")),
        opt("OPT_P2", "P2", "YELLOW", Some("Normal priority")),
    ];
    let completed_iters = vec![
        DemoIteration { id: "IT_1".into(), title: "Sprint 1".into(), start_date: date_offset(-32), duration: 14 },
        DemoIteration { id: "IT_2".into(), title: "Sprint 2".into(), start_date: date_offset(-18), duration: 14 },
    ];
    let active_iters = vec![
        DemoIteration { id: "IT_3".into(), title: "Sprint 3".into(), start_date: date_offset(-4), duration: 14 },
        DemoIteration { id: "IT_4".into(), title: "Sprint 4".into(), start_date: date_offset(10), duration: 14 },
        DemoIteration { id: "IT_5".into(), title: "Sprint 5".into(), start_date: date_offset(24), duration: 14 },
        DemoIteration { id: "IT_6".into(), title: "Sprint 6".into(), start_date: date_offset(38), duration: 14 },
    ];

    let fields = vec![
        plain_field("F_TITLE", "Title", "TITLE"),
        plain_field("F_ASSIGNEES", "Assignees", "ASSIGNEES"),
        DemoField {
            id: "F_STATUS".into(),
            name: "Status".into(),
            data_type: "SINGLE_SELECT".into(),
            options: status_opts,
            iterations: vec![],
            completed: vec![],
        },
        DemoField {
            id: "F_PRIORITY".into(),
            name: "Priority".into(),
            data_type: "SINGLE_SELECT".into(),
            options: priority_opts,
            iterations: vec![],
            completed: vec![],
        },
        // Belongs to the issues. The project shows it, and GitHub only changes it there.
        DemoField {
            id: "F_SEVERITY".into(),
            name: "Severity".into(),
            data_type: "SINGLE_SELECT".into(),
            options: vec![opt("OPT_SEV_HIGH", "High", "RED", None), opt("OPT_SEV_LOW", "Low", "GRAY", None)],
            iterations: vec![],
            completed: vec![],
        },
        plain_field("F_ESTIMATE", "Estimate", "NUMBER"),
        DemoField {
            id: "F_ITERATION".into(),
            name: "Iteration".into(),
            data_type: "ITERATION".into(),
            options: vec![],
            iterations: active_iters,
            completed: completed_iters,
        },
        plain_field("F_START", "Start date", "DATE"),
        plain_field("F_TARGET", "Target date", "DATE"),
        plain_field("F_NOTES", "Notes", "TEXT"),
        plain_field("F_LABELS", "Labels", "LABELS"),
        plain_field("F_MILESTONE", "Milestone", "MILESTONE"),
        plain_field("F_REPO", "Repository", "REPOSITORY"),
        plain_field("F_LINKED_PRS", "Linked pull requests", "LINKED_PULL_REQUESTS"),
        plain_field("F_REVIEWERS", "Reviewers", "REVIEWERS"),
        plain_field("F_PARENT", "Parent issue", "PARENT_ISSUE"),
        plain_field("F_SUB_ISSUES", "Sub-issues progress", "SUB_ISSUES_PROGRESS"),
    ];

    let default_cols: Vec<String> =
        vec!["F_TITLE", "F_ASSIGNEES", "F_STATUS", "F_PRIORITY", "F_ESTIMATE", "F_ITERATION", "F_LABELS", "F_REPO"]
            .into_iter()
            .map(str::to_string)
            .collect();

    let views = vec![
        DemoView {
            id: "PVV_BOARD".into(),
            number: 1,
            name: "Board".into(),
            layout: "BOARD_LAYOUT".into(),
            filter: None,
            fields: default_cols.clone(),
            group_by: vec![],
            columns_by: vec!["F_STATUS".into()],
            sort_by: vec![],
        },
        DemoView {
            id: "PVV_TABLE".into(),
            number: 2,
            name: "Table".into(),
            layout: "TABLE_LAYOUT".into(),
            filter: None,
            fields: default_cols.iter().cloned().chain(["F_SEVERITY".into()]).collect(),
            group_by: vec!["F_PRIORITY".into()],
            columns_by: vec![],
            sort_by: vec![("F_ESTIMATE".into(), true)],
        },
        DemoView {
            id: "PVV_ROADMAP".into(),
            number: 3,
            name: "Roadmap".into(),
            layout: "ROADMAP_LAYOUT".into(),
            filter: None,
            fields: vec!["F_TITLE".into(), "F_STATUS".into(), "F_START".into(), "F_TARGET".into()],
            group_by: vec!["F_STATUS".into()],
            columns_by: vec![],
            sort_by: vec![],
        },
        DemoView {
            id: "PVV_MINE".into(),
            number: 4,
            name: "Mine".into(),
            layout: "TABLE_LAYOUT".into(),
            filter: Some("assignee:@me".into()),
            fields: default_cols.clone(),
            group_by: vec![],
            columns_by: vec![],
            sort_by: vec![],
        },
        DemoView {
            id: "PVV_BY_PRIORITY".into(),
            number: 5,
            name: "By priority".into(),
            layout: "BOARD_LAYOUT".into(),
            filter: None,
            fields: default_cols,
            group_by: vec!["F_PRIORITY".into()],
            columns_by: vec!["F_STATUS".into()],
            sort_by: vec![],
        },
    ];

    let mut items = Vec::new();
    let statuses = [
        Some("OPT_BACKLOG"),
        Some("OPT_READY"),
        Some("OPT_IN_PROGRESS"),
        Some("OPT_IN_REVIEW"),
        Some("OPT_DONE"),
        None,
    ];
    let priorities = [Some("OPT_P0"), Some("OPT_P1"), Some("OPT_P2"), None];
    let iters = [Some("IT_3"), Some("IT_4"), Some("IT_5"), Some("IT_2"), None];

    let make_vals = |idx: usize, note: Option<&str>| -> HashMap<String, DemoValue> {
        let mut m = HashMap::new();
        if let Some(s) = statuses[idx % statuses.len()] {
            m.insert("F_STATUS".into(), DemoValue::SingleSelect(s.into()));
        }
        if let Some(p) = priorities[idx % priorities.len()] {
            m.insert("F_PRIORITY".into(), DemoValue::SingleSelect(p.into()));
            if p == "OPT_P0" {
                m.insert("F_SEVERITY".into(), DemoValue::SingleSelect("OPT_SEV_HIGH".into()));
            }
        }
        m.insert("F_ESTIMATE".into(), DemoValue::Number(((idx % 8) + 1) as f64));
        if let Some(it) = iters[idx % iters.len()] {
            m.insert("F_ITERATION".into(), DemoValue::Iteration(it.into()));
        }
        m.insert("F_START".into(), DemoValue::Date(date_offset((idx as i64 % 10) - 5)));
        m.insert("F_TARGET".into(), DemoValue::Date(date_offset((idx as i64 % 10) + 9)));
        if let Some(text) = note {
            m.insert("F_NOTES".into(), DemoValue::Text(text.into()));
        }
        m
    };

    // 6 existing demo issues and PRs.
    let linked = [
        ("PVTI_1", "acme/rocket", 42, Some("OPT_IN_REVIEW"), Some("OPT_P0"), 5.0, "Needs telemetry sign-off"),
        ("PVTI_2", "acme/rocket", 40, Some("OPT_IN_PROGRESS"), Some("OPT_P1"), 3.0, "Benchmark pending"),
        ("PVTI_3", "acme/rocket", 38, Some("OPT_READY"), Some("OPT_P0"), 8.0, "Parent tracking issue"),
        ("PVTI_4", "acme/rocket", 39, Some("OPT_IN_PROGRESS"), Some("OPT_P1"), 2.0, "Sub-issue of #38"),
        ("PVTI_5", "acme/website", 7, Some("OPT_IN_REVIEW"), Some("OPT_P2"), 3.0, "Merge queue enabled"),
        ("PVTI_6", "acme/website", 3, Some("OPT_BACKLOG"), Some("OPT_P2"), 1.0, "Docs refresh"),
    ];
    for (i, (id, repo, number, st, prio, est, note)) in linked.into_iter().enumerate() {
        let mut vals = make_vals(i, Some(note));
        if let Some(s) = st {
            vals.insert("F_STATUS".into(), DemoValue::SingleSelect(s.into()));
        }
        if let Some(p) = prio {
            vals.insert("F_PRIORITY".into(), DemoValue::SingleSelect(p.into()));
        }
        vals.insert("F_ESTIMATE".into(), DemoValue::Number(est));
        items.push(DemoItem {
            id: id.into(),
            kind: if number == 42 || number == 40 || number == 7 { "PULL_REQUEST".into() } else { "ISSUE".into() },
            is_archived: false,
            updated_at: ago((i as u64 + 1) * 1800),
            content: Some(DemoContent::Ref { repo: repo.into(), number }),
            values: vals,
        });
    }

    // 30 extra plausible issues.
    let extra_titles = [
        "Calibrate gimbal PID coefficients",
        "Add redundant pressure sensor readout",
        "Log valve latency histogram",
        "Harden telemetry frame checksums",
        "Simulate stage separation timing",
        "Reduce cold-start memory footprint",
        "Add dark mode for launch dashboard",
        "Document flight abort state machine",
        "Verify thermal throttling thresholds",
        "Automate nightly hardware-in-loop run",
        "Export CSV flight profiles",
        "Handle GPS dropouts gracefully",
        "Add battery voltage warning banner",
        "Benchmark ring buffer under load",
        "Split propulsion crate into core and sim",
        "Add replay scrubber to telemetry viewer",
        "Fix race in ground station reconnect",
        "Support custom launchpad coordinates",
        "Audit unsafe blocks in sensor driver",
        "Add integration test for ignition sequence",
        "Compress archived flight logs with zstd",
        "Verify watchdog reset recovery",
        "Add team rotation for launch ops",
        "Update CAD export scripts",
        "Pin firmware toolchain version",
        "Add smoke test for website deploy",
        "Improve error messages on bad config",
        "Track fuel margin per burn phase",
        "Add keyboard shortcuts to mission console",
        "Prepare launch readiness checklist",
    ];
    let people = ["mona-dev", "ada", "linus-k", "priya-ops", "sam-work"];
    let label_pool = [("bug", "d73a4a"), ("enhancement", "a2eeef"), ("telemetry", "0e8a16"), ("docs", "0075ca")];
    for (i, title) in extra_titles.iter().enumerate() {
        let n = 100 + i as u64;
        let repo = if i % 4 == 3 { "acme/website" } else { "acme/rocket" };
        let closed = i % 6 == 4;
        let is_pr = i % 5 == 2;
        let assignee = if i % 5 == 0 { vec![] } else { vec![people[i % people.len()].into()] };
        let lbl = label_pool[i % label_pool.len()];
        items.push(DemoItem {
            id: format!("PVTI_EX_{n}"),
            kind: if is_pr { "PULL_REQUEST".into() } else { "ISSUE".into() },
            is_archived: false,
            updated_at: days_ago((i as u64 % 14) + 1),
            content: Some(DemoContent::ExtraIssue {
                id: format!("I_EX_{n}"),
                repo: repo.into(),
                number: n,
                title: (*title).into(),
                state: if closed { "CLOSED".into() } else { "OPEN".into() },
                is_pr,
                is_draft: is_pr && i % 2 == 0,
                author: people[(i + 1) % people.len()].into(),
                assignees: assignee,
                labels: vec![(lbl.0.into(), lbl.1.into())],
                milestone: (i % 3 == 0).then(|| ("v2.0 Launch".into(), 1)),
                comments: (i % 7) as u64,
            }),
            values: make_vals(i + 6, (i % 4 == 0).then_some("Tracked for launch window")),
        });
    }

    // 8 draft issues.
    let drafts = [
        ("Draft flight readiness review agenda", "Cover propulsion, telemetry and range safety."),
        ("Investigate IMU drift at high G", "Observed 0.2 deg/s bias during vibration test."),
        ("Plan post-launch retrospective", "Collect timeline and telemetry snapshots."),
        ("Sketch new telemetry packet v3", "Consider variable-length frames."),
        ("Evaluate new ground antenna vendor", "Compare gain and tracking speed."),
        ("Draft onboarding guide for flight interns", "Include simulator setup instructions."),
        ("Brainstorm Q2 propulsion goals", "Focus on reusability and turnaround time."),
        ("Check FAA launch window paperwork", "Confirm submission deadline with ops."),
    ];
    for (i, (title, body)) in drafts.iter().enumerate() {
        let idx = i + 1;
        items.push(DemoItem {
            id: format!("PVTI_DRAFT_{idx}"),
            kind: "DRAFT_ISSUE".into(),
            is_archived: false,
            updated_at: days_ago(idx as u64),
            content: Some(DemoContent::Draft {
                id: format!("DI_{idx}"),
                title: (*title).into(),
                body: (*body).into(),
                creator: people[i % people.len()].into(),
                assignees: if i % 2 == 0 { vec!["mona-dev".into()] } else { vec![] },
                created_at: days_ago(idx as u64 + 3),
                updated_at: days_ago(idx as u64),
            }),
            values: make_vals(i + 36, None),
        });
    }

    // 1 REDACTED item (45 items total).
    items.push(DemoItem {
        id: "PVTI_REDACTED_1".into(),
        kind: "REDACTED".into(),
        is_archived: false,
        updated_at: days_ago(5),
        content: None,
        values: HashMap::new(),
    });

    let p1 = DemoProject {
        id: "PVT_acme_1".into(),
        owner: "acme".into(),
        owner_kind: "Organization".into(),
        number: 1,
        title: "Rocket launch plan".into(),
        short_description: Some("Coordinating propulsion, telemetry and launch ops.".into()),
        readme: Some("# Rocket launch plan\n\nAll tasks for the upcoming test flight.".into()),
        closed: false,
        template: false,
        public: true,
        updated_at: ago(600),
        status_updates: status::seed_p1(),
        linked_repos: vec!["acme/rocket".into()],
        fields,
        views,
        items: {
            let mut items = items;
            items.push(DemoItem {
                id: "PVTI_ARCH_1".into(),
                kind: "ISSUE".into(),
                is_archived: true,
                updated_at: days_ago(12),
                content: Some(DemoContent::ExtraIssue {
                    id: "I_ARCH_1".into(),
                    repo: "acme/rocket".into(),
                    number: 180,
                    title: "Legacy telemetry protocol cleanup".into(),
                    state: "CLOSED".into(),
                    is_pr: false,
                    is_draft: false,
                    author: "mona-dev".into(),
                    assignees: vec![],
                    labels: vec![],
                    milestone: None,
                    comments: 0,
                }),
                values: HashMap::new(),
            });
            items.push(DemoItem {
                id: "PVTI_ARCH_2".into(),
                kind: "DRAFT_ISSUE".into(),
                is_archived: true,
                updated_at: days_ago(20),
                content: Some(DemoContent::Draft {
                    id: "DI_ARCH_2".into(),
                    title: "Old pad checklist draft".into(),
                    body: "Superseded by the new launch runbook.".into(),
                    creator: "mona-dev".into(),
                    assignees: vec![],
                    created_at: days_ago(40),
                    updated_at: days_ago(20),
                }),
                values: HashMap::new(),
            });
            items
        },
    };

    let p2 = DemoProject {
        id: "PVT_acme_2".into(),
        owner: "acme".into(),
        owner_kind: "Organization".into(),
        number: 2,
        title: "Website refresh".into(),
        short_description: Some("Public site redesign and docs update.".into()),
        readme: None,
        closed: false,
        template: false,
        public: true,
        updated_at: days_ago(2),
        status_updates: status::seed_one("PVTSU_P2", "AT_RISK", "Waiting on final illustrations.", 2),
        linked_repos: vec!["acme/website".into()],
        fields: vec![
            plain_field("F2_TITLE", "Title", "TITLE"),
            DemoField {
                id: "F2_STATUS".into(),
                name: "Status".into(),
                data_type: "SINGLE_SELECT".into(),
                options: vec![
                    opt("OPT2_TODO", "Todo", "GRAY", None),
                    opt("OPT2_IN_PROGRESS", "In progress", "YELLOW", None),
                    opt("OPT2_DONE", "Done", "GREEN", None),
                ],
                iterations: vec![],
                completed: vec![],
            },
        ],
        views: vec![DemoView {
            id: "PVV2_TABLE".into(),
            number: 1,
            name: "All items".into(),
            layout: "TABLE_LAYOUT".into(),
            filter: None,
            fields: vec!["F2_TITLE".into(), "F2_STATUS".into()],
            group_by: vec![],
            columns_by: vec![],
            sort_by: vec![],
        }],
        items: vec![
            DemoItem {
                id: "PVTI_W_1".into(),
                kind: "PULL_REQUEST".into(),
                is_archived: false,
                updated_at: days_ago(1),
                content: Some(DemoContent::Ref { repo: "acme/website".into(), number: 7 }),
                values: HashMap::new(),
            },
            DemoItem {
                id: "PVTI_W_2".into(),
                kind: "ISSUE".into(),
                is_archived: false,
                updated_at: days_ago(1),
                content: Some(DemoContent::Ref { repo: "acme/website".into(), number: 10 }),
                values: HashMap::from([("F2_STATUS".into(), DemoValue::SingleSelect("OPT2_IN_PROGRESS".into()))]),
            },
        ],
    };

    let p3 = DemoProject {
        id: "PVT_acme_3".into(),
        owner: "acme".into(),
        owner_kind: "Organization".into(),
        number: 3,
        title: "2025 static fire campaign".into(),
        short_description: Some("Completed engine qualification tests.".into()),
        readme: None,
        closed: true,
        template: false,
        public: true,
        updated_at: days_ago(90),
        status_updates: status::seed_one("PVTSU_P3", "COMPLETE", "All static fire tests passed.", 90),
        linked_repos: vec!["acme/rocket".into()],
        fields: vec![plain_field("F3_TITLE", "Title", "TITLE")],
        views: vec![],
        items: vec![],
    };

    let p4 = DemoProject {
        id: "PVT_mona_1".into(),
        owner: "mona-dev".into(),
        owner_kind: "User".into(),
        number: 1,
        title: "Personal backlog".into(),
        short_description: None,
        readme: None,
        closed: false,
        template: false,
        public: false,
        updated_at: days_ago(3),
        status_updates: vec![],
        linked_repos: vec![],
        fields: vec![plain_field("F4_TITLE", "Title", "TITLE")],
        views: vec![DemoView {
            id: "PVV4_TABLE".into(),
            number: 1,
            name: "Backlog".into(),
            layout: "TABLE_LAYOUT".into(),
            filter: None,
            fields: vec!["F4_TITLE".into()],
            group_by: vec![],
            columns_by: vec![],
            sort_by: vec![],
        }],
        items: vec![],
    };

    DemoProjects { projects: vec![p1, p2, p3, p4], next_id: 5000 }
}

fn missing_project_scope() -> bool {
    let scopes = std::env::var("DEMO_SCOPES").or_else(|_| std::env::var("OXEL_FAKE_SCOPES"));
    let Ok(scopes) = scopes else { return false };
    !scopes.split([',', ' ']).any(|s| s == "project")
}

fn insufficient_scope_reply() -> (u16, Value) {
    (
        200,
        json!({
            "errors": [{
                "type": "INSUFFICIENT_SCOPES",
                "message": "Your token has not been granted the required scopes to execute this query. \
                            The 'projectsV2' field requires one of the following scopes: ['read:project'], \
                            but your token has only been granted the: [] scopes."
            }]
        }),
    )
}

pub fn handle_graphql(st: &mut DemoState, body: &str, me: &Value) -> Option<(u16, Value)> {
    let req: Value = serde_json::from_str(body).ok()?;
    let query = req.get("query")?.as_str()?;
    let vars = req.get("variables").cloned().unwrap_or_else(|| json!({}));

    let is_project_op = query.contains("query ThreadProjects(")
        || query.contains("ProjectOwnerId")
        || query.contains("RepoProjects")
        || query.contains("OwnerProjects")
        || query.contains("query Project(")
        || query.contains("ProjectStatusUpdates")
        || query.contains("ProjectArchivedItems")
        || query.contains("ProjectItems")
        || query.contains("ProjectDraft")
        || query.contains("ProjectV2");
    if !is_project_op {
        return None;
    }
    if missing_project_scope() {
        return Some(insufficient_scope_reply());
    }

    let viewer = me["login"].as_str().unwrap_or("mona-dev");

    if let Some(result) = manage::handle(st, query, &vars, viewer) {
        return Some(result);
    }
    if query.contains("query ThreadProjects(") {
        let owner = vars["owner"].as_str().unwrap_or("");
        let name = vars["name"].as_str().unwrap_or("");
        let number = vars["number"].as_u64().unwrap_or(0);
        let repo = format!("{owner}/{name}");
        let nodes: Vec<Value> = st
            .projects
            .projects
            .iter()
            .filter_map(|p| {
                let it = p.items.iter().find(|it| {
                    !it.is_archived && item_ref(it).is_some_and(|(r, n)| r.eq_ignore_ascii_case(&repo) && n == number)
                })?;
                Some(thread_item_json(p, it))
            })
            .collect();
        let exists = st.issues.keys().any(|(r, n)| r.eq_ignore_ascii_case(&repo) && *n == number);
        let subject =
            if !exists && nodes.is_empty() { Value::Null } else { json!({ "projectItems": { "nodes": nodes } }) };
        return Some((200, json!({ "data": { "repository": { "issueOrPullRequest": subject } } })));
    }

    if query.contains("RepoProjects") {
        let owner = vars["owner"].as_str().unwrap_or("");
        let name = vars["name"].as_str().unwrap_or("");
        let repo = format!("{owner}/{name}");
        let q = vars["query"].as_str().unwrap_or("");
        let first = extract_first(query, "projectsV2", 30);
        let after = vars["after"].as_str();
        let reply = list_projects(
            &st.projects,
            |p| p.linked_repos.iter().any(|r| r.eq_ignore_ascii_case(&repo)),
            q,
            first,
            after,
        );
        return Some((200, json!({ "data": { "repository": reply } })));
    }
    if query.contains("OwnerProjects") {
        let login = vars["login"].as_str().unwrap_or("");
        let q = vars["query"].as_str().unwrap_or("");
        let first = extract_first(query, "projectsV2", 30);
        let after = vars["after"].as_str();
        let reply = list_projects(&st.projects, |p| p.owner.eq_ignore_ascii_case(login), q, first, after);
        return Some((200, json!({ "data": { "repositoryOwner": reply } })));
    }
    if query.contains("query Project(") {
        let owner = vars["owner"].as_str().unwrap_or("");
        let number = vars["number"].as_u64().unwrap_or(0);
        let proj = st.projects.projects.iter().find(|p| p.owner.eq_ignore_ascii_case(owner) && p.number == number);
        let kind = if owner.eq_ignore_ascii_case("acme") { "Organization" } else { "User" };
        return Some((200, json!({"data":{"repositoryOwner":{"__typename":kind,"projectV2":proj.map(project_json)}}})));
    }
    if query.contains("ProjectFieldNow") {
        return Some(setup::field_now(&st.projects, vars["id"].as_str().unwrap_or("")));
    }
    if query.contains("ProjectStatusUpdates") {
        let owner = vars["owner"].as_str().unwrap_or("");
        let number = vars["number"].as_u64().unwrap_or(0);
        let first = extract_first(query, "statusUpdates", 20);
        let after = vars["after"].as_str();
        let Some(proj) =
            st.projects.projects.iter().find(|p| p.owner.eq_ignore_ascii_case(owner) && p.number == number)
        else {
            return Some((200, json!({ "data": { "repositoryOwner": { "projectV2": null } } })));
        };
        let page = status::page(proj, first, after);
        return Some((200, json!({ "data": { "repositoryOwner": { "projectV2": { "statusUpdates": page } } } })));
    }
    if query.contains("ProjectArchivedItems") {
        let owner = vars["owner"].as_str().unwrap_or("");
        let number = vars["number"].as_u64().unwrap_or(0);
        let q = vars["query"].as_str().unwrap_or("");
        let first = extract_first(query, "items", 50);
        let after = vars["after"].as_str();
        let Some(proj) =
            st.projects.projects.iter().find(|p| p.owner.eq_ignore_ascii_case(owner) && p.number == number)
        else {
            return Some((200, json!({ "data": { "repositoryOwner": { "projectV2": null } } })));
        };
        let page = items_page(proj, &st.issues, viewer, q, first, after, true);
        return Some((200, json!({ "data": { "repositoryOwner": { "projectV2": { "items": page } } } })));
    }
    if query.contains("ProjectItems") {
        let owner = vars["owner"].as_str().unwrap_or("");
        let number = vars["number"].as_u64().unwrap_or(0);
        let q = vars["query"].as_str().unwrap_or("");
        let first = extract_first(query, "items", 100);
        let after = vars["after"].as_str();
        let Some(proj) =
            st.projects.projects.iter().find(|p| p.owner.eq_ignore_ascii_case(owner) && p.number == number)
        else {
            return Some((200, json!({ "data": { "repositoryOwner": { "projectV2": null } } })));
        };
        let page = items_page(proj, &st.issues, viewer, q, first, after, false);
        return Some((200, json!({ "data": { "repositoryOwner": { "projectV2": { "items": page } } } })));
    }
    if query.contains("ProjectDraft") {
        let id = vars["id"].as_str().unwrap_or("");
        let found = st.projects.projects.iter().flat_map(|p| &p.items).find_map(|it| match &it.content {
            Some(DemoContent::Draft { id: did, title, body, creator, assignees, created_at, updated_at }) if did == id => {
                Some(json!({
                    "id": did,
                    "title": title,
                    "body": body,
                    "bodyHTML": format!("<p>{body}</p>"),
                    "createdAt": created_at,
                    "updatedAt": updated_at,
                    "creator": { "login": creator, "avatarUrl": "" },
                    "assignees": { "nodes": assignees.iter().map(|a| json!({"login": a, "avatarUrl": ""})).collect::<Vec<_>>() },
                }))
            }
            _ => None,
        });
        return Some((200, json!({ "data": { "node": found } })));
    }

    handle_mutation(st, query, &vars["input"], viewer)
}

fn handle_mutation(st: &mut DemoState, query: &str, input: &Value, viewer: &str) -> Option<(u16, Value)> {
    if let Some(reply) = setup::handle(&mut st.projects, query, input) {
        return Some(reply);
    }
    if let Some(reply) = status::handle_mutation(&mut st.projects, query, input, viewer) {
        return Some(reply);
    }
    let pid = input["projectId"].as_str().unwrap_or("");
    if query.contains("updateProjectV2ItemFieldValue") {
        let item_id = input["itemId"].as_str().unwrap_or("");
        let field_id = input["fieldId"].as_str().unwrap_or("");
        let val = parse_new_value(&input["value"])?;
        let proj = st.projects.projects.iter_mut().find(|p| p.id == pid)?;
        let item = proj.items.iter_mut().find(|i| i.id == item_id)?;
        item.values.insert(field_id.into(), val);
        item.updated_at = now_iso();
        return Some((200, json!({ "data": { "updateProjectV2ItemFieldValue": { "clientMutationId": null } } })));
    }
    if query.contains("clearProjectV2ItemFieldValue") {
        let item_id = input["itemId"].as_str().unwrap_or("");
        let field_id = input["fieldId"].as_str().unwrap_or("");
        let proj = st.projects.projects.iter_mut().find(|p| p.id == pid)?;
        let item = proj.items.iter_mut().find(|i| i.id == item_id)?;
        item.values.remove(field_id);
        item.updated_at = now_iso();
        return Some((200, json!({ "data": { "clearProjectV2ItemFieldValue": { "clientMutationId": null } } })));
    }
    if query.contains("updateProjectV2ItemPosition") {
        let item_id = input["itemId"].as_str().unwrap_or("");
        let after_id = input["afterId"].as_str();
        let proj = st.projects.projects.iter_mut().find(|p| p.id == pid)?;
        let src = proj.items.iter().position(|i| i.id == item_id)?;
        let moved = proj.items.remove(src);
        let dst = match after_id {
            None => 0,
            Some(aid) => proj.items.iter().position(|i| i.id == aid).map_or(proj.items.len(), |i| i + 1),
        };
        proj.items.insert(dst, moved);
        return Some((200, json!({ "data": { "updateProjectV2ItemPosition": { "clientMutationId": null } } })));
    }
    if query.contains("addProjectV2DraftIssue") {
        let title = input["title"].as_str().unwrap_or("").to_string();
        st.projects.next_id += 1;
        let nid = st.projects.next_id;
        let item_id = format!("PVTI_NEW_{nid}");
        let draft_id = format!("DI_NEW_{nid}");
        let now = now_iso();
        let proj = st.projects.projects.iter_mut().find(|p| p.id == pid)?;
        proj.items.push(DemoItem {
            id: item_id.clone(),
            kind: "DRAFT_ISSUE".into(),
            is_archived: false,
            updated_at: now.clone(),
            content: Some(DemoContent::Draft {
                id: draft_id,
                title,
                body: String::new(),
                creator: viewer.into(),
                assignees: vec![],
                created_at: now.clone(),
                updated_at: now,
            }),
            values: HashMap::new(),
        });
        return Some((200, json!({ "data": { "addProjectV2DraftIssue": { "projectItem": { "id": item_id } } } })));
    }
    if query.contains("addProjectV2ItemById") {
        let content_id = input["contentId"].as_str().unwrap_or("");
        let found_ref = st.issues.iter().find_map(|((repo, num), d)| {
            let matches = d.issue["node_id"].as_str() == Some(content_id)
                || d.pr.as_ref().and_then(|p| p["node_id"].as_str()) == Some(content_id)
                || d.extra.as_ref().is_some_and(|e| e.node_id == content_id);
            matches.then(|| (repo.clone(), *num, d.pr.is_some()))
        });
        st.projects.next_id += 1;
        let item_id = format!("PVTI_ADD_{}", st.projects.next_id);
        let proj = st.projects.projects.iter_mut().find(|p| p.id == pid)?;
        let (kind, content) = match found_ref {
            Some((repo, number, is_pr)) => {
                (if is_pr { "PULL_REQUEST".into() } else { "ISSUE".into() }, DemoContent::Ref { repo, number })
            }
            None => (
                "ISSUE".into(),
                DemoContent::ExtraIssue {
                    id: content_id.into(),
                    repo: "acme/rocket".into(),
                    number: st.projects.next_id,
                    title: format!("Linked item {content_id}"),
                    state: "OPEN".into(),
                    is_pr: false,
                    is_draft: false,
                    author: viewer.into(),
                    assignees: vec![],
                    labels: vec![],
                    milestone: None,
                    comments: 0,
                },
            ),
        };
        proj.items.push(DemoItem {
            id: item_id.clone(),
            kind,
            is_archived: false,
            updated_at: now_iso(),
            content: Some(content),
            values: HashMap::new(),
        });
        return Some((200, json!({ "data": { "addProjectV2ItemById": { "item": { "id": item_id } } } })));
    }
    if query.contains("updateProjectV2DraftIssue") {
        let draft_id = input["draftIssueId"].as_str().unwrap_or("");
        let title = input["title"].as_str().unwrap_or("").to_string();
        let body = input["body"].as_str().unwrap_or("").to_string();
        let now = now_iso();
        for proj in &mut st.projects.projects {
            for item in &mut proj.items {
                if let Some(DemoContent::Draft { id, title: t, body: b, updated_at, .. }) = &mut item.content
                    && id == draft_id
                {
                    *t = title.clone();
                    *b = body.clone();
                    *updated_at = now.clone();
                    item.updated_at = now.clone();
                    return Some((
                        200,
                        json!({ "data": { "updateProjectV2DraftIssue": { "clientMutationId": null } } }),
                    ));
                }
            }
        }
        return Some((200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Draft issue not found" }] })));
    }
    if query.contains("convertProjectV2DraftIssueItemToIssue") {
        let item_id = input["itemId"].as_str().unwrap_or("");
        let repo_id = input["repositoryId"].as_str().unwrap_or("");
        let repo_name = st
            .repos
            .iter()
            .find(|(_, v)| v["node_id"].as_str() == Some(repo_id))
            .map(|(k, _)| k.clone())
            .unwrap_or_else(|| "acme/rocket".into());
        let num = st.next_number(&repo_name);
        for proj in &mut st.projects.projects {
            if let Some(item) = proj.items.iter_mut().find(|i| i.id == item_id) {
                let (title, assignees, author) = match &item.content {
                    Some(DemoContent::Draft { title, assignees, creator, .. }) => {
                        (title.clone(), assignees.clone(), creator.clone())
                    }
                    _ => ("Converted draft".into(), vec![], viewer.into()),
                };
                item.kind = "ISSUE".into();
                item.updated_at = now_iso();
                item.content = Some(DemoContent::ExtraIssue {
                    id: format!("I_CONV_{num}"),
                    repo: repo_name,
                    number: num,
                    title,
                    state: "OPEN".into(),
                    is_pr: false,
                    is_draft: false,
                    author,
                    assignees,
                    labels: vec![],
                    milestone: None,
                    comments: 0,
                });
                return Some((
                    200,
                    json!({ "data": { "convertProjectV2DraftIssueItemToIssue": { "clientMutationId": null } } }),
                ));
            }
        }
        return Some((200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Item not found" }] })));
    }
    if query.contains("unarchiveProjectV2Item") {
        let item_id = input["itemId"].as_str().unwrap_or("");
        let proj = st.projects.projects.iter_mut().find(|p| p.id == pid)?;
        let Some(item) = proj.items.iter_mut().find(|i| i.id == item_id) else {
            return Some((200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Item not found" }] })));
        };
        item.is_archived = false;
        item.updated_at = now_iso();
        return Some((200, json!({ "data": { "unarchiveProjectV2Item": { "clientMutationId": null } } })));
    }
    if query.contains("archiveProjectV2Item") {
        let item_id = input["itemId"].as_str().unwrap_or("");
        let proj = st.projects.projects.iter_mut().find(|p| p.id == pid)?;
        let Some(item) = proj.items.iter_mut().find(|i| i.id == item_id) else {
            return Some((200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Item not found" }] })));
        };
        item.is_archived = true;
        item.updated_at = now_iso();
        return Some((200, json!({ "data": { "archiveProjectV2Item": { "clientMutationId": null } } })));
    }
    if query.contains("deleteProjectV2Item") {
        let item_id = input["itemId"].as_str().unwrap_or("");
        let proj = st.projects.projects.iter_mut().find(|p| p.id == pid)?;
        let before = proj.items.len();
        proj.items.retain(|i| i.id != item_id);
        if proj.items.len() == before {
            return Some((200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Item not found" }] })));
        }
        return Some((200, json!({ "data": { "deleteProjectV2Item": { "clientMutationId": null } } })));
    }
    None
}

fn parse_new_value(v: &Value) -> Option<DemoValue> {
    if let Some(s) = v.get("text").and_then(Value::as_str) {
        Some(DemoValue::Text(s.into()))
    } else if let Some(n) = v.get("number").and_then(Value::as_f64) {
        Some(DemoValue::Number(n))
    } else if let Some(d) = v.get("date").and_then(Value::as_str) {
        Some(DemoValue::Date(d.into()))
    } else if let Some(id) = v.get("singleSelectOptionId").and_then(Value::as_str) {
        Some(DemoValue::SingleSelect(id.into()))
    } else if let Some(arr) = v.get("multiSelectOptionIds").and_then(Value::as_array) {
        Some(DemoValue::MultiSelect(arr.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()))
    } else {
        v.get("iterationId").and_then(Value::as_str).map(|id| DemoValue::Iteration(id.into()))
    }
}

fn extract_first(query: &str, field: &str, default: usize) -> usize {
    let needle = format!("{field}(first:");
    // Skip `first: 0` total-count aliases by reading the last occurrence.
    let Some(pos) = query.rfind(&needle) else { return default };
    let rest = query[pos + needle.len()..].trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(default)
}

fn cursor_offset(after: Option<&str>) -> usize {
    after.and_then(|c| c.strip_prefix("c:")?.parse().ok()).unwrap_or(0)
}

fn list_projects(
    projects: &DemoProjects,
    matches_scope: impl Fn(&DemoProject) -> bool,
    query: &str,
    first: usize,
    after: Option<&str>,
) -> Value {
    let scoped: Vec<&DemoProject> = projects.projects.iter().filter(|p| matches_scope(p)).collect();
    let open_count = scoped.iter().filter(|p| !p.closed).count();
    let closed_count = scoped.iter().filter(|p| p.closed).count();

    let tokens = tokenize_query(query);
    let mut filtered: Vec<&DemoProject> = scoped
        .into_iter()
        .filter(|p| {
            tokens.iter().all(|tok| match tok.to_ascii_lowercase().as_str() {
                "is:open" => !p.closed,
                "is:closed" => p.closed,
                word => {
                    p.title.to_ascii_lowercase().contains(word)
                        || p.short_description.as_deref().is_some_and(|d| d.to_ascii_lowercase().contains(word))
                }
            })
        })
        .collect();
    filtered.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

    let total = filtered.len();
    let start = cursor_offset(after).min(total);
    let end = (start + first).min(total);
    let has_next = end < total;
    let end_cursor = (end > start).then(|| format!("c:{end}"));
    let nodes: Vec<Value> = filtered[start..end].iter().map(|p| card_json(p)).collect();

    json!({
        "openProjects": { "totalCount": open_count },
        "closedProjects": { "totalCount": closed_count },
        "projectsV2": {
            "totalCount": total,
            "pageInfo": { "hasNextPage": has_next, "endCursor": end_cursor },
            "nodes": nodes,
        }
    })
}

impl DemoProjects {
    /// Projects (`owner/number`) that hold an unarchived item for this issue or pull request.
    pub(crate) fn projects_of(&self, repo: &str, number: u64) -> Vec<String> {
        self.projects
            .iter()
            .filter(|p| {
                p.items.iter().any(|it| {
                    !it.is_archived && item_ref(it).is_some_and(|(r, n)| r.eq_ignore_ascii_case(repo) && n == number)
                })
            })
            .map(|p| format!("{}/{}", p.owner, p.number))
            .collect()
    }
}

fn item_ref(item: &DemoItem) -> Option<(&str, u64)> {
    match &item.content {
        Some(DemoContent::Ref { repo, number } | DemoContent::ExtraIssue { repo, number, .. }) => {
            Some((repo.as_str(), *number))
        }
        _ => None,
    }
}

fn project_owner_json(p: &DemoProject) -> Value {
    json!({ "__typename": p.owner_kind, "login": p.owner })
}

fn project_url(p: &DemoProject) -> String {
    let url_owner =
        if p.owner_kind == "Organization" { format!("orgs/{}", p.owner) } else { format!("users/{}", p.owner) };
    format!("https://github.com/{url_owner}/projects/{}", p.number)
}

fn card_json(p: &DemoProject) -> Value {
    let status_nodes = match p.status_updates.first().and_then(|u| u.status.as_deref()) {
        Some(s) => json!([{ "status": s }]),
        None => json!([]),
    };
    json!({
        "id": p.id,
        "number": p.number,
        "title": p.title,
        "shortDescription": p.short_description,
        "closed": p.closed,
        "public": p.public,
        "updatedAt": p.updated_at,
        "owner": project_owner_json(p),
        "statusUpdates": { "nodes": status_nodes },
    })
}

fn project_json(p: &DemoProject) -> Value {
    let fields: Vec<Value> = p
        .fields
        .iter()
        .map(|f| match f.data_type.as_str() {
            "SINGLE_SELECT" => json!({
                "__typename": "ProjectV2SingleSelectField",
                "id": f.id, "name": f.name, "dataType": f.data_type, "isIssueField": f.id == "F_SEVERITY",
                "options": f.options.iter().map(|o| json!({
                    "id": o.id, "name": o.name, "color": o.color, "description": o.description
                })).collect::<Vec<_>>(),
                "issueField": (f.id == "F_SEVERITY").then(super::issue_links::severity),
            }),
            "MULTI_SELECT" => json!({
                "__typename": "ProjectV2MultiSelectField",
                "id": f.id, "name": f.name, "dataType": f.data_type, "isIssueField": false,
                "multiSelectOptions": f.options.iter().map(|o| json!({
                    "id": o.id, "name": o.name, "color": o.color, "description": o.description
                })).collect::<Vec<_>>(),
            }),
            "ITERATION" => json!({
                "__typename": "ProjectV2IterationField",
                "id": f.id, "name": f.name, "dataType": f.data_type, "isIssueField": f.id == "F_SEVERITY",
                "configuration": {
                    "iterations": f.iterations.iter().map(|i| json!({
                        "id": i.id, "title": i.title, "startDate": i.start_date, "duration": i.duration
                    })).collect::<Vec<_>>(),
                    "completedIterations": f.completed.iter().map(|i| json!({
                        "id": i.id, "title": i.title, "startDate": i.start_date, "duration": i.duration
                    })).collect::<Vec<_>>(),
                }
            }),
            _ => json!({
                "__typename": "ProjectV2Field",
                "id": f.id, "name": f.name, "dataType": f.data_type, "isIssueField": f.id == "F_SEVERITY",
            }),
        })
        .collect();
    let views: Vec<Value> = p
        .views
        .iter()
        .map(|v| {
            let ids = |list: &[String]| list.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>();
            let sorts: Vec<Value> = v
                .sort_by
                .iter()
                .map(|(id, desc)| json!({ "direction": if *desc { "DESC" } else { "ASC" }, "field": { "id": id } }))
                .collect();
            json!({
                "id": v.id, "number": v.number, "name": v.name, "layout": v.layout, "filter": v.filter,
                "fields": { "nodes": ids(&v.fields) },
                "groupByFields": { "nodes": ids(&v.group_by) },
                "verticalGroupByFields": { "nodes": ids(&v.columns_by) },
                "sortByFields": { "nodes": sorts },
            })
        })
        .collect();
    let status_nodes = match p.status_updates.first().and_then(|u| u.status.as_deref()) {
        Some(s) => json!([{ "status": s }]),
        None => json!([]),
    };
    json!({
        "id": p.id,
        "number": p.number,
        "title": p.title,
        "shortDescription": p.short_description,
        "readme": p.readme,
        "closed": p.closed,
        "public": p.public,
        "viewerCanUpdate": true,
        "template": p.template,
        "url": project_url(p),
        "updatedAt": p.updated_at,
        "statusUpdates": { "nodes": status_nodes },
        "repositories": manage::repositories(p,0),
        "fields": { "nodes": fields },
        "views": { "nodes": views },
    })
}

fn items_page(
    proj: &DemoProject,
    issues: &HashMap<(String, u64), IssueData>,
    viewer: &str,
    query: &str,
    first: usize,
    after: Option<&str>,
    archived: bool,
) -> Value {
    let tokens = tokenize_query(query);
    let matching: Vec<&DemoItem> = proj
        .items
        .iter()
        .filter(|it| it.is_archived == archived && item_matches(proj, it, issues, viewer, &tokens))
        .collect();
    let total = matching.len();
    let start = cursor_offset(after).min(total);
    let end = (start + first).min(total);
    let has_next = end < total;
    let end_cursor = (end > start).then(|| format!("c:{end}"));
    let nodes: Vec<Value> = matching[start..end].iter().map(|it| item_json(proj, it, issues)).collect();
    json!({
        "totalCount": total,
        "pageInfo": { "hasNextPage": has_next, "endCursor": end_cursor },
        "nodes": nodes,
    })
}

fn tokenize_query(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in q.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn item_matches(
    proj: &DemoProject,
    item: &DemoItem,
    issues: &HashMap<(String, u64), IssueData>,
    viewer: &str,
    tokens: &[String],
) -> bool {
    let meta = item_meta(item, issues);
    for raw in tokens {
        let (neg, tok) = match raw.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, raw.as_str()),
        };
        let matched = if let Some((k, v)) = tok.split_once(':') {
            let key = k.to_ascii_lowercase();
            let val = v.to_ascii_lowercase();
            match key.as_str() {
                "is" => match val.as_str() {
                    "open" => meta.state == "OPEN",
                    "closed" => meta.state == "CLOSED" || meta.state == "MERGED",
                    "issue" => item.kind == "ISSUE",
                    "pr" => item.kind == "PULL_REQUEST",
                    "draft" => item.kind == "DRAFT_ISSUE" || meta.is_draft,
                    _ => true,
                },
                "status" => single_select_name(proj, item, "F_STATUS").is_some_and(|n| n.eq_ignore_ascii_case(&val)),
                "priority" => {
                    single_select_name(proj, item, "F_PRIORITY").is_some_and(|n| n.eq_ignore_ascii_case(&val))
                }
                "assignee" => {
                    let want = if val == "@me" { viewer } else { val.as_str() };
                    meta.assignees.iter().any(|a| a.eq_ignore_ascii_case(want))
                }
                "label" => meta.labels.iter().any(|l| l.eq_ignore_ascii_case(&val)),
                "no" => match val.as_str() {
                    "status" => !item.values.contains_key("F_STATUS"),
                    "priority" => !item.values.contains_key("F_PRIORITY"),
                    "assignee" => meta.assignees.is_empty(),
                    "label" => meta.labels.is_empty(),
                    "iteration" => !item.values.contains_key("F_ITERATION"),
                    "estimate" => !item.values.contains_key("F_ESTIMATE"),
                    "milestone" => !meta.has_milestone,
                    _ => true,
                },
                _ => true,
            }
        } else {
            meta.title.to_ascii_lowercase().contains(&tok.to_ascii_lowercase())
        };
        if matched == neg {
            return false;
        }
    }
    true
}

struct ItemMeta {
    title: String,
    state: String,
    is_draft: bool,
    assignees: Vec<String>,
    labels: Vec<String>,
    has_milestone: bool,
}

fn item_meta(item: &DemoItem, issues: &HashMap<(String, u64), IssueData>) -> ItemMeta {
    match &item.content {
        None => ItemMeta {
            title: String::new(),
            state: String::new(),
            is_draft: false,
            assignees: vec![],
            labels: vec![],
            has_milestone: false,
        },
        Some(DemoContent::Draft { title, assignees, .. }) => ItemMeta {
            title: title.clone(),
            state: "OPEN".into(),
            is_draft: true,
            assignees: assignees.clone(),
            labels: vec![],
            has_milestone: false,
        },
        Some(DemoContent::ExtraIssue { title, state, is_draft, assignees, labels, milestone, .. }) => ItemMeta {
            title: title.clone(),
            state: state.clone(),
            is_draft: *is_draft,
            assignees: assignees.clone(),
            labels: labels.iter().map(|(n, _)| n.clone()).collect(),
            has_milestone: milestone.is_some(),
        },
        Some(DemoContent::Ref { repo, number }) => {
            let Some(d) = issues.get(&(repo.clone(), *number)) else {
                return ItemMeta {
                    title: String::new(),
                    state: "OPEN".into(),
                    is_draft: false,
                    assignees: vec![],
                    labels: vec![],
                    has_milestone: false,
                };
            };
            let state = if d.pr.as_ref().is_some_and(|p| p["merged"] == true) {
                "MERGED"
            } else if d.issue["state"] == "closed" {
                "CLOSED"
            } else {
                "OPEN"
            };
            let assignees = d.issue["assignees"]
                .as_array()
                .map(|a| a.iter().filter_map(|u| u["login"].as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let labels = d.issue["labels"]
                .as_array()
                .map(|a| a.iter().filter_map(|l| l["name"].as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            ItemMeta {
                title: d.issue["title"].as_str().unwrap_or("").into(),
                state: state.into(),
                is_draft: d.pr.as_ref().is_some_and(|p| p["draft"] == true),
                assignees,
                labels,
                has_milestone: !d.issue["milestone"].is_null(),
            }
        }
    }
}

fn single_select_name<'a>(proj: &'a DemoProject, item: &DemoItem, field_id: &str) -> Option<&'a str> {
    let DemoValue::SingleSelect(opt_id) = item.values.get(field_id)? else { return None };
    let field = proj.fields.iter().find(|f| f.id == field_id)?;
    field.options.iter().find(|o| o.id == *opt_id).map(|o| o.name.as_str())
}

/// Shows an issue's severity in the projects it is in, or none.
pub fn set_severity(st: &mut DemoState, issue_id: &str, option: Option<&str>) {
    let DemoState { projects, issues, .. } = st;
    for item in projects.projects.iter_mut().flat_map(|p| &mut p.items) {
        let id = match &item.content {
            Some(DemoContent::Ref { repo, number }) => {
                issues.get(&(repo.clone(), *number)).and_then(|d| d.issue["node_id"].as_str())
            }
            Some(DemoContent::ExtraIssue { id, .. }) => Some(id.as_str()),
            _ => None,
        };
        if id != Some(issue_id) {
            continue;
        }
        match option.and_then(|o| o.strip_prefix("IFO_")) {
            Some(option) => item.values.insert("F_SEVERITY".into(), DemoValue::SingleSelect(option.into())),
            None => item.values.remove("F_SEVERITY"),
        };
    }
}

fn item_json(proj: &DemoProject, item: &DemoItem, issues: &HashMap<(String, u64), IssueData>) -> Value {
    let content = match &item.content {
        None => Value::Null,
        Some(DemoContent::Draft { id, title, creator, assignees, created_at, updated_at, .. }) => json!({
            "__typename": "DraftIssue",
            "id": id,
            "title": title,
            "createdAt": created_at,
            "updatedAt": updated_at,
            "creator": { "login": creator, "avatarUrl": "" },
            "assignees": { "nodes": assignees.iter().map(|a| json!({"login": a, "avatarUrl": ""})).collect::<Vec<_>>() },
        }),
        Some(DemoContent::ExtraIssue {
            id,
            repo,
            number,
            title,
            state,
            is_pr,
            is_draft,
            author,
            assignees,
            labels,
            milestone,
            comments,
        }) => {
            let kind = if *is_pr { "PullRequest" } else { "Issue" };
            let path = if *is_pr { "pull" } else { "issues" };
            json!({
                "__typename": kind,
                "id": id,
                "number": number,
                "title": title,
                "viewerCanSetFields": !is_pr,
                "url": format!("https://github.com/{repo}/{path}/{number}"),
                "state": state,
                "stateReason": null,
                "isDraft": is_draft,
                "createdAt": days_ago(10),
                "updatedAt": item.updated_at,
                "closedAt": (state == "CLOSED").then(|| days_ago(2)),
                "author": { "login": author, "avatarUrl": "" },
                "assignees": { "nodes": assignees.iter().map(|a| json!({"login": a, "avatarUrl": ""})).collect::<Vec<_>>() },
                "labels": { "nodes": labels.iter().map(|(n, c)| json!({"name": n, "color": c})).collect::<Vec<_>>() },
                "milestone": milestone.as_ref().map(|(t, n)| json!({"title": t, "number": n, "dueOn": null})),
                "repository": { "nameWithOwner": repo },
                "comments": { "totalCount": comments },
            })
        }
        Some(DemoContent::Ref { repo, number }) => ref_content_json(repo, *number, issues),
    };

    json!({
        "id": item.id,
        "type": item.kind,
        "isArchived": item.is_archived,
        "updatedAt": item.updated_at,
        "content": content,
        "fieldValues": { "nodes": field_values_json(proj, item, false) },
    })
}

fn thread_item_json(proj: &DemoProject, item: &DemoItem) -> Value {
    json!({
        "id": item.id,
        "type": item.kind,
        "isArchived": item.is_archived,
        "project": {
            "id": proj.id,
            "number": proj.number,
            "title": proj.title,
            "url": project_url(proj),
            "closed": proj.closed,
            "viewerCanUpdate": true,
            "owner": project_owner_json(proj),
        },
        "fieldValues": { "nodes": field_values_json(proj, item, true) },
    })
}

fn field_values_json(proj: &DemoProject, item: &DemoItem, with_name: bool) -> Vec<Value> {
    let mut fvs = Vec::new();
    for (fid, val) in &item.values {
        let field = proj.fields.iter().find(|f| f.id == *fid);
        let fref = if with_name {
            json!({ "id": fid, "name": field.map_or("", |f| f.name.as_str()) })
        } else {
            json!({ "id": fid })
        };
        let fv = match val {
            DemoValue::Text(t) => {
                json!({ "__typename": "ProjectV2ItemFieldTextValue", "field": fref, "text": t })
            }
            DemoValue::Number(n) => {
                json!({ "__typename": "ProjectV2ItemFieldNumberValue", "field": fref, "number": n })
            }
            DemoValue::Date(d) => {
                json!({ "__typename": "ProjectV2ItemFieldDateValue", "field": fref, "date": d })
            }
            DemoValue::SingleSelect(oid) => {
                let opt = field.and_then(|f| f.options.iter().find(|o| o.id == *oid));
                let (name, color) = opt.map_or(("", ""), |o| (o.name.as_str(), o.color.as_str()));
                if fid == "F_SEVERITY" {
                    json!({
                        "__typename": "ProjectV2ItemIssueFieldValue",
                        "field": fref,
                        "issueFieldValue": {
                            "__typename": "IssueFieldSingleSelectValue",
                            // Not the id that the project's own list of options has.
                            "optionId": format!("IFO_{oid}"), "name": name, "color": color,
                        },
                    })
                } else {
                    json!({
                        "__typename": "ProjectV2ItemFieldSingleSelectValue",
                        "field": fref,
                        "optionId": oid, "name": name, "color": color,
                    })
                }
            }
            DemoValue::MultiSelect(oids) => {
                let opts: Vec<Value> = oids
                    .iter()
                    .map(|oid| {
                        let opt = field.and_then(|f| f.options.iter().find(|o| o.id == *oid));
                        json!({ "id": oid, "name": opt.map_or("", |o| o.name.as_str()), "color": opt.map_or("", |o| o.color.as_str()) })
                    })
                    .collect();
                json!({ "__typename": "ProjectV2ItemFieldMultiSelectValue", "field": fref, "options": opts })
            }
            DemoValue::Iteration(iid) => {
                let it = field.and_then(|f| f.iterations.iter().chain(&f.completed).find(|i| i.id == *iid));
                json!({
                    "__typename": "ProjectV2ItemFieldIterationValue",
                    "field": fref,
                    "iterationId": iid,
                    "title": it.map_or("", |i| i.title.as_str()),
                    "startDate": it.map_or("", |i| i.start_date.as_str()),
                    "duration": it.map_or(14, |i| i.duration),
                })
            }
        };
        fvs.push(fv);
    }
    fvs
}

fn ref_content_json(repo: &str, number: u64, issues: &HashMap<(String, u64), IssueData>) -> Value {
    let Some(d) = issues.get(&(repo.into(), number)) else { return Value::Null };
    let assignees: Vec<Value> = d.issue["assignees"]
        .as_array()
        .map(|a| a.iter().map(|u| json!({"login": u["login"], "avatarUrl": ""})).collect())
        .unwrap_or_default();
    let labels: Vec<Value> = d.issue["labels"]
        .as_array()
        .map(|a| a.iter().map(|l| json!({"name": l["name"], "color": l["color"]})).collect())
        .unwrap_or_default();
    let milestone = d
        .issue
        .get("milestone")
        .filter(|m| m.is_object())
        .map(|m| json!({ "title": m["title"], "number": m["number"], "dueOn": m["due_on"] }));
    if let Some(pr) = &d.pr {
        let state = if pr["merged"] == true {
            "MERGED"
        } else if pr["state"] == "closed" {
            "CLOSED"
        } else {
            "OPEN"
        };
        let reqs: Vec<Value> = pr["requested_reviewers"]
            .as_array()
            .map(|a| a.iter().map(|u| json!({"requestedReviewer": {"login": u["login"], "avatarUrl": ""}})).collect())
            .unwrap_or_default();
        let reviews: Vec<Value> = d
            .extra
            .as_ref()
            .map(|ex| ex.latest_reviews.iter().map(|r| json!({"author": r["author"]})).collect())
            .unwrap_or_default();
        json!({
            "__typename": "PullRequest",
            "id": d.extra.as_ref().map_or(pr["node_id"].as_str().unwrap_or(""), |e| e.node_id.as_str()),
            "number": number,
            "title": pr["title"],
            "url": pr["html_url"],
            "state": state,
            "isDraft": pr["draft"],
            "createdAt": pr["created_at"],
            "updatedAt": pr["updated_at"],
            "closedAt": pr["closed_at"],
            "author": { "login": pr["user"]["login"], "avatarUrl": "" },
            "assignees": { "nodes": assignees },
            "labels": { "nodes": labels },
            "milestone": milestone,
            "repository": { "nameWithOwner": repo },
            "reviewRequests": { "nodes": reqs },
            "latestReviews": { "nodes": reviews },
            "comments": { "totalCount": pr["comments"] },
        })
    } else {
        let state = if d.issue["state"] == "closed" { "CLOSED" } else { "OPEN" };
        let sub = d.issue.get("sub_issues_summary").filter(|s| s.is_object()).map(|s| {
            json!({
                "total": s["total"],
                "completed": s["completed"],
                "percentCompleted": s["percent_completed"],
            })
        });
        json!({
            "__typename": "Issue",
            "id": d.issue["node_id"],
            "viewerCanSetFields": true,
            "number": number,
            "title": d.issue["title"],
            "url": d.issue["html_url"],
            "state": state,
            "stateReason": d.issue["state_reason"].as_str().map(|s| s.to_ascii_uppercase()),
            "createdAt": d.issue["created_at"],
            "updatedAt": d.issue["updated_at"],
            "closedAt": d.issue["closed_at"],
            "author": { "login": d.issue["user"]["login"], "avatarUrl": "" },
            "assignees": { "nodes": assignees },
            "labels": { "nodes": labels },
            "milestone": milestone,
            "repository": { "nameWithOwner": repo },
            "issueType": d.issue.get("type").filter(|t| t.is_object()).map(|t| json!({"name": t["name"], "color": t["color"]})),
            "parent": null,
            "subIssuesSummary": sub,
            "closedByPullRequestsReferences": { "nodes": [] },
            "comments": { "totalCount": d.issue["comments"] },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask_thread(owner: &str, name: &str, number: u64) -> Value {
        let mut st = super::super::data::build_state();
        let me = json!({ "login": "mona-dev" });
        let body = json!({
            "query": "query ThreadProjects($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { issueOrPullRequest(number: $number) { projectItems { nodes { id } } } } }",
            "variables": { "owner": owner, "name": name, "number": number },
        })
        .to_string();
        let (status, reply) = handle_graphql(&mut st, &body, &me).unwrap();
        assert_eq!(status, 200);
        reply
    }

    #[test]
    fn thread_projects_returns_projects_and_named_fields() {
        let reply = ask_thread("Acme", "Website", 10);
        let nodes = reply["data"]["repository"]["issueOrPullRequest"]["projectItems"]["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0]["id"], "PVTI_W_2");
        assert_eq!(nodes[0]["project"]["id"], "PVT_acme_2");
        assert_eq!(nodes[0]["project"]["number"], 2);
        assert_eq!(nodes[0]["project"]["url"], "https://github.com/orgs/acme/projects/2");
        assert_eq!(nodes[0]["project"]["viewerCanUpdate"], true);
        assert_eq!(nodes[0]["project"]["owner"], json!({ "__typename": "Organization", "login": "acme" }));
        let fvs = nodes[0]["fieldValues"]["nodes"].as_array().unwrap();
        assert_eq!(fvs.len(), 1);
        assert_eq!(fvs[0]["field"], json!({ "id": "F2_STATUS", "name": "Status" }));
        assert_eq!(fvs[0]["name"], "In progress");
    }

    #[test]
    fn thread_projects_empty_and_missing_issue() {
        let empty = ask_thread("acme", "website", 9);
        let nodes = empty["data"]["repository"]["issueOrPullRequest"]["projectItems"]["nodes"].as_array().unwrap();
        assert!(nodes.is_empty());

        let missing = ask_thread("acme", "website", 999);
        assert!(missing["data"]["repository"]["issueOrPullRequest"].is_null());
    }
}
