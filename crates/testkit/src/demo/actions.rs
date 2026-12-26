//! Invented GitHub Actions data for `acme/rocket`. One run makes progress while you watch.

use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use super::data::{ago, user};
use crate::Recorded;

pub const CI: &str = r#"name: CI
on:
  push:
    branches: [main]
  pull_request:

jobs:
  test:
    runs-on: ${{ matrix.os }}
    strategy:
      matrix:
        os: [macos-latest, ubuntu-latest]
    steps:
      - uses: actions/checkout@v5
      - run: cargo test
"#;

pub const RELEASE: &str = r#"name: Release
on:
  workflow_dispatch:
    inputs:
      environment:
        description: Where to deploy
        type: choice
        options: [staging, production]
        required: true
      version:
        description: Version to release
        required: true
      dry_run:
        description: Only pretend
        type: boolean
        default: true
      retries:
        description: How often to try again
        type: number
        default: 2

jobs:
  deploy:
    runs-on: ubuntu-latest
    environment: ${{ inputs.environment }}
    steps:
      - run: ./deploy.sh
"#;

/// 12 jobs with a matrix and a workflow that another one calls.
pub const SHIP: &str = r#"name: Ship
on:
  push:
    branches: [main]
    tags: ["v*"]
  schedule:
    - cron: "30 4 * * 1-5"
  workflow_dispatch:

jobs:
  fmt:
    name: Formatting
    runs-on: ubuntu-latest
    steps:
      - run: cargo fmt --check
  clippy:
    runs-on: ubuntu-latest
    steps:
      - run: cargo clippy
  test:
    needs: [fmt, clippy]
    runs-on: ${{ matrix.os }}
    strategy:
      matrix:
        os: [macos-latest, ubuntu-latest]
        rust: [stable, beta]
    steps:
      - run: cargo test
  docs:
    runs-on: ubuntu-latest
    steps:
      - run: cargo doc
  package:
    needs: [clippy, test]
    uses: ./.github/workflows/package.yml
  smoke:
    name: Smoke test
    needs: package
    runs-on: macos-latest
    steps:
      - run: ./smoke.sh
  publish:
    needs: [package, smoke, docs]
    runs-on: ubuntu-latest
    steps:
      - run: ./publish.sh
"#;

struct Step {
    name: &'static str,
    seconds: u64,
    /// `success`, `failure` or `skipped`.
    end: &'static str,
}

struct Job {
    id: u64,
    run: u64,
    attempt: u64,
    name: String,
    /// Unix seconds. The steps follow one another from here.
    start: u64,
    steps: Vec<Step>,
    cancelled: Option<u64>,
}

pub struct DemoActions {
    workflows: Vec<Value>,
    runs: Vec<Value>,
    jobs: Vec<Job>,
    artifacts: HashMap<u64, Vec<Value>>,
    pending: HashMap<u64, Vec<Value>>,
    concurrency: HashMap<u64, Vec<Value>>,
    concurrency_groups: HashMap<String, Value>,
    caches: Vec<Value>,
    next: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn at(unix: u64) -> String {
    ago(now().saturating_sub(unix))
}

fn step(name: &'static str, seconds: u64, end: &'static str) -> Step {
    Step { name, seconds, end }
}

fn usual_steps(ok: bool) -> Vec<Step> {
    let (test, after) = if ok { ("success", "success") } else { ("failure", "skipped") };
    vec![
        step("Set up job", 2, "success"),
        step("Run actions/checkout@v5", 3, "success"),
        step("Build", 40, "success"),
        step("Test", 95, test),
        step("Upload results", 4, after),
        step("Post Run actions/checkout@v5", 1, "success"),
        step("Complete job", 0, "success"),
    ]
}

impl Job {
    fn end(&self) -> u64 {
        self.start + self.steps.iter().map(|s| s.seconds).sum::<u64>()
    }

    fn show(&self) -> Value {
        let clock = self.cancelled.unwrap_or(now());
        let mut from = self.start;
        let mut steps = vec![];
        for (i, s) in self.steps.iter().enumerate() {
            let to = from + s.seconds;
            let (status, conclusion) = if clock < from {
                (if self.cancelled.is_some() { "completed" } else { "pending" }, self.cancelled.map(|_| "skipped"))
            } else if clock < to {
                match self.cancelled {
                    Some(_) => ("completed", Some("cancelled")),
                    None => ("in_progress", None),
                }
            } else {
                ("completed", Some(s.end))
            };
            steps.push(json!({
                "number": i + 1, "name": s.name, "status": status, "conclusion": conclusion,
                "started_at": (clock >= from).then(|| at(from)),
                "completed_at": (status == "completed").then(|| at(to.min(clock))),
            }));
            from = to;
        }
        let failed = self.steps.iter().any(|s| s.end == "failure");
        let (status, conclusion) = match (self.cancelled, now()) {
            (Some(_), _) => ("completed", Some("cancelled")),
            (_, t) if t < self.start => ("queued", None),
            (_, t) if t < self.end() => ("in_progress", None),
            _ if failed => ("completed", Some("failure")),
            _ => ("completed", Some("success")),
        };
        json!({
            "id": self.id, "run_id": self.run, "run_attempt": self.attempt, "name": self.name,
            "status": status, "conclusion": conclusion,
            "started_at": at(self.start), "completed_at": conclusion.map(|_| at(self.end().min(clock))),
            "steps": steps, "labels": ["ubuntu-latest"], "runner_name": "GitHub Actions 12",
        })
    }

    fn log(&self) -> String {
        let steps = (1..=self.steps.len()).map(|n| self.step_log(n));
        std::iter::once("\u{feff}".to_string()).chain(steps).collect()
    }

    /// What GitHub answers for one step: nothing before it's done, and for a moment after.
    fn finished_step_log(&self, number: usize) -> Option<String> {
        let ended = self.start + self.steps.get(..number)?.iter().map(|s| s.seconds).sum::<u64>();
        let skipped = self.steps.get(number.checked_sub(1)?)?.end == "skipped";
        (!skipped && self.cancelled.unwrap_or(now()) > ended).then(|| format!("\u{feff}{}", self.step_log(number)))
    }

    /// `number` counts from 1.
    fn step_log(&self, number: usize) -> String {
        let mut out = String::new();
        let from = self.start + self.steps[..number - 1].iter().map(|s| s.seconds).sum::<u64>();
        for s in &self.steps[number - 1..number] {
            let mut line = |second: u64, text: &str| {
                let stamp = at(from + second.min(s.seconds));
                out.push_str(&format!("{}.1234567Z {text}\n", stamp.trim_end_matches('Z')));
            };
            match s.name {
                "Set up job" => {
                    line(0, "Current runner version: '2.338.2'");
                    line(0, "##[group]Operating System");
                    line(0, "Ubuntu");
                    line(0, "26.04.1");
                    line(0, "##[endgroup]");
                    line(1, "Prepare workflow directory");
                }
                "Run actions/checkout@v5" => {
                    line(0, "##[group]Run actions/checkout@v5");
                    line(0, "with:");
                    line(0, "  repository: acme/rocket");
                    line(0, "##[endgroup]");
                    line(0, "[command]/usr/bin/git version");
                    line(1, "git version 2.52.0");
                }
                "Build" => {
                    line(0, "##[group]Run cargo build --workspace");
                    line(0, "\u{1b}[36;1mcargo build --workspace\u{1b}[0m");
                    line(0, "shell: /usr/bin/bash -e {0}");
                    line(0, "##[endgroup]");
                    for i in 0..60 {
                        line(i * 40 / 60, &format!("\u{1b}[1m\u{1b}[92m   Compiling\u{1b}[0m part-{i} v0.{i}.0"));
                    }
                    line(
                        39,
                        "##[warning]unused variable: `thrust` in src/propulsion/valve.rs. This message is long on purpose, so that it needs more than one line on most windows and shows how the log wraps text that does not fit.",
                    );
                    line(
                        40,
                        "\u{1b}[1m\u{1b}[92m    Finished\u{1b}[0m `dev` profile [unoptimized + debuginfo] target(s) in 39.80s",
                    );
                }
                "Test" => {
                    line(0, "##[group]Run cargo test");
                    line(0, "\u{1b}[36;1mcargo test\u{1b}[0m");
                    line(0, "##[endgroup]");
                    for i in 0..2000 {
                        line(i * 90 / 2000, &format!("test guidance::case_{i:04} ... \u{1b}[32mok\u{1b}[0m"));
                    }
                    if s.end == "failure" {
                        line(91, "test burn_loop_backoff ... \u{1b}[31mFAILED\u{1b}[0m");
                        line(91, "");
                        line(91, "thread 'burn_loop_backoff' panicked at tests/thruster.rs:88:5:");
                        line(92, "\u{1b}[31massertion `left <= right` failed\u{1b}[0m");
                        line(92, "  left: 0.034");
                        line(92, " right: 0.02");
                        line(92, "see https://example.invalid/runbook/burn-loop for what this means");
                        line(94, "##[error]Process completed with exit code 101.");
                    } else {
                        line(94, "test result: \u{1b}[32mok\u{1b}[0m. 2000 passed; 0 failed");
                    }
                }
                "Upload results" if s.end == "success" => {
                    line(0, "##[group]Run actions/upload-artifact@v5");
                    line(0, "##[endgroup]");
                    line(1, "##[notice]Uploaded 1 file");
                }
                "Post Run actions/checkout@v5" => line(0, "Post job cleanup."),
                "Complete job" => line(0, "Cleaning up orphan processes"),
                name if name.starts_with("Fly") => {
                    line(0, &format!("##[group]Run ./simulate --leg \"{name}\""));
                    line(0, "shell: /usr/bin/bash -e {0}");
                    line(0, "##[endgroup]");
                    for i in 0..18 {
                        line(
                            i * s.seconds / 18,
                            &format!("\u{1b}[36mt+{i:02}\u{1b}[0m altitude {} m, all valves nominal", i * 120),
                        );
                    }
                    line(s.seconds, &format!("\u{1b}[32m✓\u{1b}[0m {name}"));
                }
                _ => {}
            }
        }
        out
    }
}

pub fn build_actions() -> DemoActions {
    let workflow = |id: u64, name: &str, file: &str, state: &str| json!({"id": id, "name": name, "path": format!(".github/workflows/{file}"), "state": state});
    let mut demo = DemoActions {
        workflows: vec![
            workflow(71, "CI", "ci.yml", "active"),
            workflow(72, "Release", "release.yml", "active"),
            workflow(74, "Ship", "ship.yml", "active"),
            workflow(73, "Nightly soak test", "nightly.yml", "disabled_manually"),
        ],
        runs: vec![],
        jobs: vec![],
        artifacts: HashMap::new(),
        pending: HashMap::new(),
        concurrency: HashMap::new(),
        concurrency_groups: HashMap::new(),
        caches: super::caches::build(),
        next: 20_000,
    };
    let t = now();
    let steps = usual_steps;
    // Pull request 42's checks.
    demo.add_run(
        9001,
        "ci.yml",
        "Stream thruster telemetry over websockets",
        "pull_request",
        "feat/streaming-thruster",
        42,
        "mona-dev",
    );
    demo.add_job(5001, 9001, "cargo test (macos)", t - 25 * 60, steps(true));
    demo.add_job(5002, 9001, "cargo clippy", t - 25 * 60, steps(true));
    demo.add_job(5003, 9001, "integration / thruster-sim", t - 24 * 60, steps(false));
    // Under way: its steps end while you look.
    let slow = vec![
        step("Set up job", 5, "success"),
        step("Run actions/checkout@v5", 10, "success"),
        step("Build", 60, "success"),
        step("Test", 300, "success"),
        step("Complete job", 0, "success"),
    ];
    demo.add_job(5004, 9001, "build / release-universal", t - 5, slow);
    // Its steps end every few seconds.
    demo.add_run(9003, "ci.yml", "Fly the whole route in the simulator", "push", "main", 0, "mona-dev");
    let mut legs = vec![step("Set up job", 4, "success"), step("Run actions/checkout@v5", 5, "success")];
    let names = [
        "Fly to the pad",
        "Fly past the tower",
        "Fly through max q",
        "Fly to stage one",
        "Fly to orbit",
        "Fly around once",
        "Fly back down",
    ];
    legs.extend(names.map(|leg| step(leg, 6, "success")));
    legs.push(step("Upload results", 0, "skipped"));
    legs.extend([step("Post Run actions/checkout@v5", 4, "success"), step("Complete job", 1, "success")]);
    demo.add_job(5020, 9003, "simulator / whole route", t, legs);
    demo.add_run(9002, "release.yml", "Release 1.5.0", "workflow_dispatch", "main", 0, "priya-ops");
    demo.add_job(5010, 9002, "build", t - 40 * 60, steps(true));
    demo.pending.insert(
        9002,
        vec![json!({
            "environment": {"id": 61, "name": "production"}, "wait_timer": 0, "current_user_can_approve": true,
            "reviewers": [{"type": "User", "reviewer": {"login": "mona-dev"}}, {"type": "Team", "reviewer": {"name": "Flight ops"}}],
        })],
    );
    demo.run_mut(9002).unwrap()["status"] = json!("waiting");
    demo.add_run(9005, "release.yml", "Release 1.5.2", "workflow_dispatch", "main", 0, "priya-ops");
    demo.add_job(5050, 9005, "deploy / production", t + 3600, steps(true));
    demo.concurrency.insert(
        9005,
        vec![json!({
            "group_name": "deploy-production",
            "group_url": "https://api.github.com/repos/acme/rocket/actions/concurrency_groups/deploy-production",
            "group_members": [
                {"run_id": 9005, "run_name": "Release 1.5.2", "status": "pending", "position": 1},
            ],
        })],
    );
    demo.concurrency_groups.insert(
        "deploy-production".into(),
        json!({
            "group_name": "deploy-production",
            "group_url": "https://api.github.com/repos/acme/rocket/actions/concurrency_groups/deploy-production",
            "group_members": [
                {"run_id": 9002, "run_name": "Release 1.5.0", "status": "in_progress", "position": 0},
                {"run_id": 9005, "run_name": "Release 1.5.2", "status": "pending", "position": 1},
            ],
        }),
    );
    for n in 0..64_u64 {
        let (id, start) = (8900 - n, t - (n + 2) * 5400);
        let ok = n % 5 != 0;
        let branch = ["main", "main", "feat/streaming-thruster", "fix/valve-timing"][n as usize % 4];
        let title =
            ["Tune PID gains", "Bump deps", "Fix valve timing", "Document the simulator", "Retry telemetry uploads"]
                [n as usize % 5];
        let (file, event) = if n % 9 == 4 { ("nightly.yml", "schedule") } else { ("ci.yml", "push") };
        demo.add_run(id, file, title, event, branch, 0, ["mona-dev", "linus-k", "priya-ops"][n as usize % 3]);
        demo.add_job(id * 10, id, "test (macos-latest)", start, steps(ok));
        demo.add_job(id * 10 + 1, id, "test (ubuntu-latest)", start, steps(true));
        demo.artifacts.insert(
            id,
            vec![
                json!({"id": id * 100, "name": "test-results", "size_in_bytes": 48_211, "expired": n > 40, "created_at": at(start + 140), "expires_at": "2027-03-23T04:00:00Z"}),
                json!({"id": id * 100 + 1, "name": "rocket-macos-dmg", "size_in_bytes": 19_619_124, "expired": n > 40, "created_at": at(start + 140), "expires_at": "2027-03-23T04:00:00Z"}),
            ],
        );
    }
    demo.add_run(9004, "ship.yml", "Ship 1.5.1", "push", "main", 0, "mona-dev");
    let ship = [
        ("Formatting", 60, true),
        ("clippy", 60, true),
        ("docs", 60, true),
        ("test (macos-latest, stable)", 57, true),
        ("test (macos-latest, beta)", 57, false),
        ("test (ubuntu-latest, stable)", 57, true),
        ("test (ubuntu-latest, beta)", 57, true),
        ("package / build / macos", 54, true),
        ("package / build / linux", 54, true),
        ("package / checksums", 51, true),
        ("Smoke test", 48, true),
        ("publish", 45, true),
    ];
    for (i, (name, minutes, ok)) in ship.into_iter().enumerate() {
        demo.add_job(5030 + i as u64, 9004, name, t - minutes * 60, steps(ok));
    }
    demo.runs.sort_by_key(|r| std::cmp::Reverse(r["id"].as_u64()));
    demo
}

impl DemoActions {
    #[allow(clippy::too_many_arguments)]
    fn add_run(&mut self, id: u64, file: &str, title: &str, event: &str, branch: &str, pull: u64, who: &str) {
        let flow = self.workflows.iter().find(|w| w["path"].as_str().is_some_and(|p| p.ends_with(file))).unwrap();
        let pulls = if pull > 0 { json!([{"number": pull}]) } else { json!([]) };
        let person = user(1, who, who, "User");
        let run = json!({
            "id": id, "name": flow["name"], "display_title": title, "path": flow["path"], "workflow_id": flow["id"],
            "run_number": id % 1000, "run_attempt": 1, "event": event, "status": "completed", "conclusion": null,
            "head_branch": branch, "head_sha": "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2",
            "actor": person, "triggering_actor": person, "pull_requests": pulls,
            "html_url": format!("https://github.com/acme/rocket/actions/runs/{id}"),
        });
        self.runs.insert(0, run);
    }

    fn add_job(&mut self, id: u64, run: u64, name: &str, start: u64, steps: Vec<Step>) {
        let attempt = self.run_mut(run).and_then(|r| r["run_attempt"].as_u64()).unwrap_or(1);
        self.jobs.push(Job { id, run, attempt, name: name.into(), start, steps, cancelled: None });
    }

    fn run_mut(&mut self, id: u64) -> Option<&mut Value> {
        self.runs.iter_mut().find(|r| r["id"] == id)
    }

    fn jobs_of(&self, run: u64, attempt: Option<u64>) -> Vec<Value> {
        let last = self.jobs.iter().filter(|j| j.run == run).map(|j| j.attempt).max().unwrap_or(1);
        let attempt = attempt.unwrap_or(last);
        self.jobs.iter().filter(|j| j.run == run && j.attempt == attempt).map(Job::show).collect()
    }

    fn show(&self, run: &Value, attempt: Option<u64>) -> Value {
        let mut run = run.clone();
        let jobs = self.jobs_of(run["id"].as_u64().unwrap_or(0), attempt);
        let any = |key: &str, what: &str| jobs.iter().any(|j| j[key] == what);
        let first = jobs.iter().filter_map(|j| j["started_at"].as_str()).min().unwrap_or_default().to_string();
        let last = jobs.iter().filter_map(|j| j["completed_at"].as_str()).max().map_or(at(now()), str::to_string);
        if run["status"] != "waiting" || attempt.is_some() {
            let (status, conclusion) = if any("status", "in_progress") {
                ("in_progress", None)
            } else if any("status", "queued") {
                ("queued", None)
            } else if any("conclusion", "failure") {
                ("completed", Some("failure"))
            } else if any("conclusion", "cancelled") {
                ("completed", Some("cancelled"))
            } else {
                ("completed", Some("success"))
            };
            run["status"] = json!(status);
            run["conclusion"] = json!(conclusion);
        }
        if let Some(n) = attempt {
            run["run_attempt"] = json!(n);
        }
        run["created_at"] = json!(first);
        run["run_started_at"] = json!(first);
        run["updated_at"] = json!(last);
        run
    }

    fn again(&mut self, run: u64, keep: impl Fn(&Value) -> bool) -> Option<()> {
        let old = self.jobs_of(run, None);
        let attempt = {
            let r = self.run_mut(run)?;
            let n = r["run_attempt"].as_u64().unwrap_or(1) + 1;
            r["run_attempt"] = json!(n);
            r["status"] = json!("queued");
            n
        };
        for job in old.iter().filter(|j| keep(j)) {
            self.next += 1;
            let mut steps = usual_steps(true);
            steps[2].seconds = 10;
            steps[3].seconds = 20;
            let (id, name) = (self.next, job["name"].as_str().unwrap_or_default().to_string());
            self.jobs.push(Job { id, run, attempt, name, start: now() + 4, steps, cancelled: None });
        }
        Some(())
    }

    /// When the last run of this workflow that failed ended.
    pub(super) fn last_failure(&self, workflow: &str, branch: &str) -> Option<String> {
        let runs = self.runs.iter().map(|r| self.show(r, None));
        let failed = |r: &Value| r["name"] == workflow && r["head_branch"] == branch && r["conclusion"] == "failure";
        runs.filter(failed).filter_map(|r| r["updated_at"].as_str().map(str::to_string)).max()
    }

    pub fn handle(&mut self, rec: &Recorded, segs: &[&str], query: &str, who: &Value) -> Option<(u16, Value)> {
        let ["repos", "acme", "rocket", rest @ ..] = segs else { return None };
        let param = |name: &str| {
            query
                .split('&')
                .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
                .unwrap_or_default()
                .replace("%2F", "/")
        };
        let body: Value = serde_json::from_str(&rec.body).unwrap_or_default();
        let id = |text: &str| text.parse::<u64>().ok();
        let done = || Some((201, json!({})));
        match (rec.method.as_str(), rest) {
            ("GET", ["actions", "workflows"]) => {
                Some((200, json!({"total_count": self.workflows.len(), "workflows": self.workflows})))
            }
            ("GET", ["actions", "runs"] | ["actions", "workflows", _, "runs"]) => {
                let file = if rest.len() == 4 { rest[2] } else { "" };
                let (branch, event, status, actor) = (param("branch"), param("event"), param("status"), param("actor"));
                let is = |want: &str, have: &Value| want.is_empty() || have == want;
                let runs: Vec<_> = self
                    .runs
                    .iter()
                    .map(|r| self.show(r, None))
                    .filter(|r| r["path"].as_str().is_some_and(|p| p.ends_with(file)))
                    .filter(|r| {
                        is(&branch, &r["head_branch"]) && is(&event, &r["event"]) && is(&actor, &r["actor"]["login"])
                    })
                    .filter(|r| is(&status, &r["status"]) || is(&status, &r["conclusion"]))
                    .collect();
                let page = param("page").parse::<usize>().unwrap_or(1).max(1);
                let shown: Vec<_> = runs.iter().skip((page - 1) * 30).take(30).collect();
                Some((200, json!({"total_count": runs.len(), "workflow_runs": shown})))
            }
            ("GET", ["actions", "runs", run]) => {
                Some((200, self.show(self.runs.iter().find(|r| r["id"] == id(run).unwrap_or(0))?, None)))
            }
            ("GET", ["actions", "runs", run, "attempts", n]) => {
                Some((200, self.show(self.runs.iter().find(|r| r["id"] == id(run).unwrap_or(0))?, id(n))))
            }
            ("GET", ["actions", "runs", run, "jobs"]) => {
                let jobs = self.jobs_of(id(run)?, None);
                Some((200, json!({"total_count": jobs.len(), "jobs": jobs})))
            }
            ("GET", ["actions", "runs", run, "attempts", n, "jobs"]) => {
                let jobs = self.jobs_of(id(run)?, id(n));
                Some((200, json!({"total_count": jobs.len(), "jobs": jobs})))
            }
            ("GET", ["actions", "jobs", job, "logs"]) => {
                let job = self.jobs.iter().find(|j| Some(j.id) == id(job))?;
                // For measuring: a log as long as the largest that GitHub shows.
                let more = std::env::var("DEMO_LONG_LOG").ok().and_then(|lines| lines.parse().ok()).unwrap_or(0);
                let more: String =
                    (0..more).map(|i| format!("2026-01-02T03:04:05.1234567Z burn {i}: thrust nominal\n")).collect();
                (job.show()["status"] == "completed").then(|| (200, Value::String(job.log() + &more)))
            }
            ("GET", ["actions", "jobs", job, "steps", step, "logs"]) => {
                let job = self.jobs.iter().find(|j| Some(j.id) == id(job))?;
                Some((200, Value::String(job.finished_step_log(id(step)? as usize)?)))
            }
            ("GET", ["check-runs", job, "annotations"]) => {
                let job = self.jobs.iter().find(|j| Some(j.id) == id(job))?;
                let warning = json!({"path": "src/propulsion/valve.rs", "start_line": 14, "annotation_level": "warning", "title": null, "message": "unused variable: `thrust`"});
                let failure = json!({"path": ".github", "start_line": 1, "annotation_level": "failure", "title": null, "message": "Process completed with exit code 101."});
                let failed = job.steps.iter().any(|s| s.end == "failure");
                Some((200, if failed { json!([failure, warning]) } else { json!([]) }))
            }
            ("GET", ["actions", "runs", run, "artifacts"]) => {
                let list = self.artifacts.get(&id(run)?).cloned().unwrap_or_default();
                Some((200, json!({"total_count": list.len(), "artifacts": list})))
            }
            ("GET", ["actions", "artifacts", _, "zip"]) => {
                Some((200, Value::String("PK\u{5}\u{6}".to_string() + &"\0".repeat(18))))
            }
            ("GET", ["actions", "runs", run, "pending_deployments"]) => {
                Some((200, json!(self.pending.get(&id(run)?).cloned().unwrap_or_default())))
            }
            ("GET", ["actions", "runs", run, "concurrency_groups"]) => {
                let groups = self.concurrency.get(&id(run)?).cloned().unwrap_or_default();
                Some((200, json!({"total_count": groups.len(), "concurrency_groups": groups})))
            }
            ("GET", ["actions", "concurrency_groups", group]) => {
                let name = group.replace("%2F", "/").replace("%20", " ");
                Some((200, self.concurrency_groups.get(&name)?.clone()))
            }
            ("GET", ["actions", "caches"]) => {
                Some((200, json!({"total_count": self.caches.len(), "actions_caches": self.caches})))
            }
            ("GET", ["actions", "cache", "usage"]) => Some((200, super::caches::usage(&self.caches))),
            ("DELETE", ["actions", "caches", cache]) => {
                let cache = id(cache)?;
                self.caches.iter().any(|c| c["id"] == cache).then_some(())?;
                self.caches.retain(|c| c["id"] != cache);
                Some((204, json!({})))
            }
            ("DELETE", ["actions", "runs", run]) => {
                let run = id(run)?;
                let live = self.jobs.iter().any(|j| j.run == run && j.cancelled.is_none() && j.end() > now());
                if live {
                    return Some((403, json!({"message": "Cannot delete a workflow run that is not completed"})));
                }
                self.run_mut(run)?;
                self.runs.retain(|r| r["id"] != run);
                self.jobs.retain(|j| j.run != run);
                self.artifacts.remove(&run);
                self.concurrency.remove(&run);
                Some((204, json!({})))
            }
            ("POST", ["actions", "runs", run, "rerun"]) => self.again(id(run)?, |_| true).and_then(|()| done()),
            ("POST", ["actions", "runs", run, "rerun-failed-jobs"]) => {
                self.again(id(run)?, |j| j["conclusion"] != "success").and_then(|()| done())
            }
            ("POST", ["actions", "jobs", job, "rerun"]) => {
                let run = self.jobs.iter().find(|j| Some(j.id) == id(job))?.run;
                self.again(run, |j| j["id"].as_u64() == id(job)).and_then(|()| done())
            }
            ("POST", ["actions", "runs", run, "cancel" | "force-cancel"]) => {
                let run = id(run)?;
                for job in self.jobs.iter_mut().filter(|j| j.run == run && j.end() > now()) {
                    job.cancelled = Some(now());
                }
                Some((202, json!({})))
            }
            ("POST", ["actions", "runs", run, "pending_deployments"]) => {
                let run = id(run)?;
                self.pending.remove(&run);
                self.run_mut(run)?["status"] = json!("queued");
                self.next += 1;
                if body["state"] != "approved" {
                    let steps = vec![step("Rejected", 0, "failure")];
                    self.add_job(self.next, run, "deploy / production", now(), steps);
                } else {
                    let steps = vec![
                        step("Set up job", 3, "success"),
                        step("Deploy", 25, "success"),
                        step("Complete job", 0, "success"),
                    ];
                    self.add_job(self.next, run, "deploy / production", now() + 3, steps);
                }
                Some((200, json!([])))
            }
            ("POST", ["actions", "workflows", file, "dispatches"]) => {
                self.next += 1;
                let run = self.next;
                let title = format!("Started by hand: {}", body["inputs"]["version"].as_str().unwrap_or("no version"));
                let who = who["login"].as_str().unwrap_or("mona-dev").to_string();
                self.add_run(run, file, &title, "workflow_dispatch", body["ref"].as_str().unwrap_or("main"), 0, &who);
                self.next += 1;
                self.add_job(self.next, run, "deploy", now() + 3, usual_steps(true));
                Some((204, json!({})))
            }
            ("PUT", ["actions", "workflows", file, what @ ("enable" | "disable")]) => {
                let flow = self.workflows.iter_mut().find(|w| w["path"].as_str().is_some_and(|p| p.ends_with(file)))?;
                flow["state"] = json!(if *what == "enable" { "active" } else { "disabled_manually" });
                Some((204, json!({})))
            }
            ("DELETE", ["actions", "artifacts", artifact]) => {
                let artifact = id(artifact)?;
                self.artifacts.values_mut().for_each(|list| list.retain(|a| a["id"] != artifact));
                Some((204, json!({})))
            }
            _ => None,
        }
    }
}
