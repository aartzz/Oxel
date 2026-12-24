//! Standalone fake GitHub server with demo data for manual testing and screenshots.
//!
//! Usage: `cargo run -p testkit --bin demo -- [PORT]` (default 4810).
//! Set `DEMO_SCOPES` (comma- or space-separated scopes, e.g. `repo,notifications`) to test
//! missing-scope responses; if `DEMO_SCOPES` is set and lacks `project`, project GraphQL
//! requests answer with GitHub's `INSUFFICIENT_SCOPES` error.
//! `POST /demo/push/OWNER/REPO/NUMBER` is a force push to a pull request.
//! `DEMO_COPILOT` is `none`, `personal` (only `gh` starts tasks) or `business` (the default).

use std::io::{self, Write};
use std::thread;

fn main() {
    let port: u16 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(4810);
    let _gh = testkit::demo::start_with(port, testkit::demo::Copilot::from_env());
    println!("demo on http://127.0.0.1:{port}");
    let _ = io::stdout().flush();
    loop {
        thread::park();
    }
}
