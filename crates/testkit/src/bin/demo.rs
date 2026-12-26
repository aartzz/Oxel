//! Standalone fake GitHub server with demo data for manual testing and screenshots.
//!
//! Usage: `cargo run -p testkit --bin demo -- [PORT]` (default 4810).
//! Set `DEMO_SCOPES` (comma- or space-separated scopes, e.g. `repo,notifications`) to test
//! missing-scope responses; if `DEMO_SCOPES` is set and lacks `project`, project GraphQL
//! requests answer with GitHub's `INSUFFICIENT_SCOPES` error.
//! `POST /demo/push/OWNER/REPO/NUMBER` is a force push to a pull request.
//! `DEMO_LOG=1` prints every change that arrives, as `status method path body`. `DEMO_LOG=all` prints what is read too.
//! `DEMO_COPILOT` is `none`, `personal` (only `gh` starts tasks) or `business` (the default).
//! `DEMO_LONG_LOG=100000` makes the logs of finished jobs so many lines longer.
//! `DEMO_REFUSE="PUT /notifications"` refuses that change. Several are separated by commas,
//! and `PUT /notifications=502` answers with that status instead of 403.

use std::io::{self, Write};
use std::{thread, time::Duration};

fn main() {
    let port: u16 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(4810);
    let gh = testkit::demo::start_with(port, testkit::demo::Copilot::from_env());
    let refused = std::env::var("DEMO_REFUSE").unwrap_or_default();
    let refused: Vec<(String, u16)> = refused
        .split(',')
        .map(|r| r.trim().split_once('=').unwrap_or((r.trim(), "403")))
        .map(|(change, status)| (change.to_string(), status.parse().unwrap_or(403)))
        .collect();
    gh.before(move |r| {
        let change = format!("{} {}", r.method, r.path);
        let (_, status) = refused.iter().find(|(refused, _)| *refused == change)?;
        Some((*status, serde_json::json!({ "message": "The demo refuses this." })))
    });
    println!("demo on http://127.0.0.1:{port}");
    let _ = io::stdout().flush();
    if std::env::var_os("DEMO_LOG").is_none() {
        loop {
            thread::park();
        }
    }
    let all_of_it = std::env::var("DEMO_LOG").is_ok_and(|what| what == "all");
    let mut seen = 0;
    loop {
        let all = gh.requests();
        for r in &all[seen..] {
            let reads = r.method == "GET" || r.path.ends_with("/graphql") && !r.body.contains("\"query\":\"mutation");
            if all_of_it || !reads {
                println!("{} {} {} {}", r.status, r.method, r.path, r.body);
            }
        }
        seen = all.len();
        let _ = io::stdout().flush();
        thread::sleep(Duration::from_millis(100));
    }
}
