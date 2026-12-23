//! Pure checks and completions for GitHub Actions workflow files.

use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

use serde_json::Value;
use serde_saphyr::{MessageFormatter as _, UserMessageFormatter};

use crate::workflow_words;

/// One problem found in a workflow file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// 1-based line number in the file.
    pub line: usize,
    pub message: String,
}

/// One completion suggestion at the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub insert: String,
    pub detail: String,
    /// Byte range in the source text that `insert` replaces.
    pub replace: Range<usize>,
}

const TOP_KEYS: &[(&str, &str)] = &[
    ("name", "Workflow name shown in Actions"),
    ("run-name", "Name for each workflow run"),
    ("on", "Events that trigger this workflow"),
    ("permissions", "Default GITHUB_TOKEN permissions"),
    ("env", "Environment variables for all jobs"),
    ("defaults", "Default run settings for all jobs"),
    ("concurrency", "Limit concurrent runs"),
    ("jobs", "Jobs to run in this workflow"),
];

const JOB_KEYS: &[(&str, &str)] = &[
    ("name", "Display name for this job"),
    ("runs-on", "Runner label or group"),
    ("needs", "Jobs that must finish first"),
    ("if", "Condition for running this job"),
    ("permissions", "GITHUB_TOKEN permissions for this job"),
    ("environment", "Deployment environment"),
    ("concurrency", "Limit concurrent runs of this job"),
    ("outputs", "Outputs shared with dependent jobs"),
    ("env", "Environment variables for this job"),
    ("defaults", "Default run settings for this job"),
    ("steps", "Steps to run in this job"),
    ("timeout-minutes", "Maximum minutes before canceling"),
    ("strategy", "Matrix and fail-fast settings"),
    ("continue-on-error", "Allow the job to fail without failing the run"),
    ("container", "Container image to run steps in"),
    ("services", "Service containers for this job"),
    ("uses", "Reusable workflow to call"),
    ("with", "Inputs for a reusable workflow"),
    ("secrets", "Secrets for a reusable workflow"),
    ("snapshot", "Custom runner image snapshot"),
];

const STEP_KEYS: &[(&str, &str)] = &[
    ("name", "Display name for this step"),
    ("id", "Identifier for referencing outputs"),
    ("if", "Condition for running this step"),
    ("uses", "Action to run"),
    ("run", "Shell command to run"),
    ("with", "Input parameters for the action"),
    ("env", "Environment variables for this step"),
    ("working-directory", "Directory where the command runs"),
    ("shell", "Shell to use for run"),
    ("continue-on-error", "Allow this step to fail"),
    ("timeout-minutes", "Maximum minutes before canceling"),
];

const EVENTS: &[(&str, &str)] = &[
    ("push", "When commits or tags are pushed"),
    ("pull_request", "When a pull request is opened or updated"),
    ("pull_request_target", "Pull request event in the base repo context"),
    ("workflow_dispatch", "Allow manual runs from GitHub"),
    ("workflow_call", "Allow other workflows to call this one"),
    ("workflow_run", "When another workflow finishes or starts"),
    ("schedule", "Run on a cron schedule"),
    ("release", "When a release is published or changed"),
    ("issues", "When an issue is opened or changed"),
    ("issue_comment", "When a comment is added to an issue or PR"),
    ("merge_group", "When a pull request enters a merge queue"),
    ("repository_dispatch", "Custom webhook event via the GitHub API"),
    ("pull_request_review", "When a pull request review is submitted"),
    ("pull_request_review_comment", "When a PR diff comment is created"),
    ("pull_request_comment", "When a pull request comment is created"),
    ("check_run", "When a check run is created or completed"),
    ("check_suite", "When a check suite is completed or requested"),
    ("create", "When a branch or tag is created"),
    ("delete", "When a branch or tag is deleted"),
    ("deployment", "When a deployment is created"),
    ("deployment_status", "When a deployment status changes"),
    ("discussion", "When a discussion is created or changed"),
    ("discussion_comment", "When a discussion comment is created"),
    ("fork", "When the repository is forked"),
    ("gollum", "When a wiki page is updated"),
    ("label", "When a label is created or changed"),
    ("milestone", "When a milestone is created or changed"),
    ("page_build", "When a GitHub Pages site builds"),
    ("public", "When a private repository becomes public"),
    ("registry_package", "When a package is published or updated"),
    ("status", "When a commit status changes"),
    ("watch", "When someone stars the repository"),
    ("branch_protection_rule", "When a branch protection rule changes"),
    ("project", "When a classic project changes"),
    ("project_card", "When a classic project card changes"),
    ("project_column", "When a classic project column changes"),
];

const RUNNER_LABELS: &[(&str, &str)] = &[
    ("ubuntu-latest", "Latest Ubuntu GitHub-hosted runner"),
    ("ubuntu-24.04", "Ubuntu 24.04 runner"),
    ("ubuntu-22.04", "Ubuntu 22.04 runner"),
    ("macos-latest", "Latest macOS GitHub-hosted runner"),
    ("macos-15", "macOS 15 runner"),
    ("macos-14", "macOS 14 runner"),
    ("windows-latest", "Latest Windows GitHub-hosted runner"),
    ("windows-2022", "Windows Server 2022 runner"),
    ("self-hosted", "Self-hosted runner"),
];

const COMMON_ACTIONS: &[(&str, &str)] = &[
    ("actions/checkout", "Check out the repository"),
    ("actions/setup-node", "Set up Node.js"),
    ("actions/setup-python", "Set up Python"),
    ("actions/setup-go", "Set up Go"),
    ("actions/setup-java", "Set up Java"),
    ("actions/cache", "Cache dependencies and build outputs"),
    ("actions/upload-artifact", "Upload build artifacts"),
    ("actions/download-artifact", "Download build artifacts"),
    ("actions/github-script", "Run a script using the GitHub API"),
    ("actions/configure-pages", "Configure GitHub Pages"),
    ("actions/upload-pages-artifact", "Package a GitHub Pages artifact"),
    ("actions/deploy-pages", "Deploy a GitHub Pages artifact"),
    ("dtolnay/rust-toolchain", "Install a Rust toolchain"),
    ("Swatinem/rust-cache", "Cache Rust build artifacts"),
    ("docker/setup-buildx-action", "Set up Docker Buildx"),
    ("docker/login-action", "Log in to a container registry"),
    ("docker/build-push-action", "Build and push Docker images"),
];

/// Whether `path` points to a workflow YAML file under `.github/workflows/`.
pub fn is_workflow_path(path: &str) -> bool {
    let trimmed = path.trim().trim_start_matches("./");
    let Some(file) = trimmed.strip_prefix(".github/workflows/") else {
        return false;
    };
    if file.is_empty() || file.contains('/') {
        return false;
    }
    let lower = file.to_ascii_lowercase();
    (lower.ends_with(".yml") && file.len() > 4) || (lower.ends_with(".yaml") && file.len() > 5)
}

/// Checks a workflow YAML document and returns any problems found.
pub fn check(text: &str) -> Vec<Problem> {
    if text.lines().all(|l| {
        let t = l.trim();
        t.is_empty() || t.starts_with('#')
    }) {
        return Vec::new();
    }

    let doc: Value = match serde_saphyr::from_str(text) {
        Ok(v) => v,
        Err(err) => {
            let line = err.location().map(|l| l.line() as usize).filter(|&l| l > 0).unwrap_or(1);
            let msg = UserMessageFormatter.format_message(&err);
            return vec![Problem { line, message: format!("Invalid YAML: {msg}") }];
        }
    };

    if doc.is_null() {
        return Vec::new();
    }
    let Some(root) = doc.as_object() else {
        return vec![Problem { line: 1, message: "Workflow file must be a YAML mapping.".into() }];
    };

    let mut problems = Vec::new();
    let top_names: Vec<&str> = TOP_KEYS.iter().map(|(k, _)| *k).collect();
    let job_names: Vec<&str> = JOB_KEYS.iter().map(|(k, _)| *k).collect();
    let step_names: Vec<&str> = STEP_KEYS.iter().map(|(k, _)| *k).collect();
    let event_names: Vec<&str> = EVENTS.iter().map(|(k, _)| *k).collect();

    // Unknown top-level keys.
    for key in root.keys() {
        if key == "true" || key == "<<" || has_expr(key) {
            continue;
        }
        if !top_names.contains(&key.as_str()) {
            let line = find_key_line(text, &[key.as_str()]).unwrap_or(1);
            problems.push(Problem { line, message: unknown_message("key", key, None, &top_names) });
        }
    }

    // Missing `on` or `jobs`.
    let on_val = root.get("on").or_else(|| root.get("true"));
    if on_val.is_none() {
        problems.push(Problem { line: 1, message: "Missing \"on\" to say when this workflow runs.".into() });
    }
    if root.get("jobs").is_none() {
        problems.push(Problem { line: 1, message: "Missing \"jobs\".".into() });
    }

    // Events and cron schedules under `on`.
    if let Some(on_val) = on_val {
        check_on(text, on_val, &event_names, &mut problems);
    }

    // Jobs, steps, and `needs`.
    if let Some(Value::Object(jobs)) = root.get("jobs") {
        let all_job_ids: Vec<&str> = jobs.keys().map(String::as_str).collect();
        for (job_id, job_val) in jobs {
            let Some(job) = job_val.as_object() else {
                continue;
            };
            let job_line = find_key_line(text, &["jobs", job_id]).unwrap_or(1);

            for key in job.keys() {
                if key == "<<" || has_expr(key) {
                    continue;
                }
                if !job_names.contains(&key.as_str()) {
                    let line = find_key_line(text, &["jobs", job_id, key]).unwrap_or(job_line);
                    let where_text = format!("in job \"{job_id}\"");
                    problems
                        .push(Problem { line, message: unknown_message("key", key, Some(&where_text), &job_names) });
                }
            }

            if !job.contains_key("runs-on") && !job.contains_key("uses") {
                problems.push(Problem {
                    line: job_line,
                    message: format!("Job \"{job_id}\" needs \"runs-on\" or \"uses\"."),
                });
            }

            if let Some(needs) = job.get("needs") {
                let needs_line = find_key_line(text, &["jobs", job_id, "needs"]).unwrap_or(job_line);
                for dep in string_list(needs) {
                    if has_expr(dep) {
                        continue;
                    }
                    if !jobs.contains_key(dep) {
                        let others: Vec<&str> = all_job_ids.iter().copied().filter(|&id| id != job_id).collect();
                        let mut message = format!("Job \"{job_id}\" needs unknown job \"{dep}\".");
                        if let Some(guess) = did_you_mean(dep, &others) {
                            message.push_str(&format!(" Did you mean \"{guess}\"?"));
                        }
                        problems.push(Problem { line: needs_line, message });
                    }
                }
            }

            if let Some(Value::Array(steps)) = job.get("steps") {
                for (idx, step_val) in steps.iter().enumerate() {
                    let Some(step) = step_val.as_object() else {
                        continue;
                    };
                    let step_line = find_step_line(text, job_id, idx).unwrap_or(job_line);

                    for key in step.keys() {
                        if key == "<<" || has_expr(key) {
                            continue;
                        }
                        if !step_names.contains(&key.as_str()) {
                            let line = find_step_key_line(text, job_id, idx, key).unwrap_or(step_line);
                            let where_text = format!("in step {} of job \"{job_id}\"", idx + 1);
                            problems.push(Problem {
                                line,
                                message: unknown_message("key", key, Some(&where_text), &step_names),
                            });
                        }
                    }

                    let has_run = step.contains_key("run");
                    let has_uses = step.contains_key("uses");
                    if !has_run && !has_uses {
                        problems.push(Problem {
                            line: step_line,
                            message: format!("Step {} in job \"{job_id}\" needs \"run\" or \"uses\".", idx + 1),
                        });
                    } else if has_run && has_uses {
                        problems.push(Problem {
                            line: step_line,
                            message: format!(
                                "Step {} in job \"{job_id}\" cannot have both \"run\" and \"uses\".",
                                idx + 1
                            ),
                        });
                    }
                }
            }
        }

        check_needs_cycles(text, jobs, &mut problems);
    }

    problems.sort_by_key(|p| p.line);
    problems
}

fn check_on(text: &str, on_val: &Value, valid_events: &[&str], problems: &mut Vec<Problem>) {
    let on_line = find_key_line(text, &["on"]).unwrap_or(1);
    let check_event = |event: &str, line: usize, problems: &mut Vec<Problem>| {
        if has_expr(event) || valid_events.contains(&event) {
            return;
        }
        problems.push(Problem { line, message: unknown_message("event", event, Some("in \"on\""), valid_events) });
    };

    match on_val {
        Value::String(event) => check_event(event, on_line, problems),
        Value::Array(events) => {
            for ev in events.iter().filter_map(Value::as_str) {
                let line = find_on_event_line(text, ev).unwrap_or(on_line);
                check_event(ev, line, problems);
            }
        }
        Value::Object(map) => {
            for (ev, val) in map {
                let line = find_key_line(text, &["on", ev]).or_else(|| find_on_event_line(text, ev)).unwrap_or(on_line);
                check_event(ev, line, problems);
                if ev == "schedule"
                    && let Value::Array(items) = val
                {
                    for (idx, item) in items.iter().enumerate() {
                        if let Some(cron) = item.get("cron").and_then(Value::as_str)
                            && !has_expr(cron)
                            && workflow_words::next(cron, 1_700_000_000).is_none()
                        {
                            let cron_line = find_cron_line(text, cron, idx).unwrap_or(line);
                            problems.push(Problem {
                                line: cron_line,
                                message: format!("Cannot read cron schedule \"{cron}\"."),
                            });
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn check_needs_cycles(text: &str, jobs: &serde_json::Map<String, Value>, problems: &mut Vec<Problem>) {
    let ids: Vec<&str> = jobs.keys().map(String::as_str).collect();
    let index_of = |name: &str| ids.iter().position(|&id| id == name);
    let adj: Vec<Vec<usize>> = ids
        .iter()
        .map(|&id| {
            jobs.get(id)
                .and_then(|j| j.get("needs"))
                .map(|n| string_list(n).into_iter().filter_map(index_of).collect())
                .unwrap_or_default()
        })
        .collect();

    let mut state = vec![0u8; ids.len()]; // 0 = unvisited, 1 = visiting, 2 = done
    let mut stack = Vec::new();
    let mut seen_cycles: HashSet<Vec<usize>> = HashSet::new();

    #[allow(clippy::too_many_arguments)]
    fn dfs(
        u: usize,
        adj: &[Vec<usize>],
        ids: &[&str],
        text: &str,
        state: &mut [u8],
        stack: &mut Vec<usize>,
        seen_cycles: &mut HashSet<Vec<usize>>,
        problems: &mut Vec<Problem>,
    ) {
        state[u] = 1;
        stack.push(u);
        for &v in &adj[u] {
            if state[v] == 1 {
                if let Some(pos) = stack.iter().position(|&n| n == v) {
                    let cycle = &stack[pos..];
                    let min_pos = cycle.iter().enumerate().min_by_key(|&(_, &id)| id).map(|(i, _)| i).unwrap_or(0);
                    let mut canonical = Vec::with_capacity(cycle.len());
                    canonical.extend_from_slice(&cycle[min_pos..]);
                    canonical.extend_from_slice(&cycle[..min_pos]);
                    if seen_cycles.insert(canonical.clone()) {
                        let first_id = ids[canonical[0]];
                        let line = find_key_line(text, &["jobs", first_id, "needs"])
                            .or_else(|| find_key_line(text, &["jobs", first_id]))
                            .unwrap_or(1);
                        let message = if canonical.len() == 1 {
                            format!("Job \"{first_id}\" waits for itself.")
                        } else {
                            let mut names: Vec<&str> = canonical.iter().map(|&i| ids[i]).collect();
                            names.push(first_id);
                            format!("Jobs wait for each other in a circle: {}.", names.join(" -> "))
                        };
                        problems.push(Problem { line, message });
                    }
                }
            } else if state[v] == 0 {
                dfs(v, adj, ids, text, state, stack, seen_cycles, problems);
            }
        }
        stack.pop();
        state[u] = 2;
    }

    for i in 0..ids.len() {
        if state[i] == 0 {
            dfs(i, &adj, &ids, text, &mut state, &mut stack, &mut seen_cycles, problems);
        }
    }
}

fn has_expr(s: &str) -> bool {
    s.contains("${{")
}

fn string_list(v: &Value) -> Vec<&str> {
    match v {
        Value::String(one) => vec![one.as_str()],
        Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn unknown_message(kind: &str, name: &str, where_text: Option<&str>, valid: &[&str]) -> String {
    let mut msg = match where_text {
        Some(w) => format!("Unknown {kind} \"{name}\" {w}."),
        None => format!("Unknown {kind} \"{name}\"."),
    };
    if let Some(guess) = did_you_mean(name, valid) {
        msg.push_str(&format!(" Did you mean \"{guess}\"?"));
    }
    msg
}

fn did_you_mean<'a>(word: &str, candidates: &[&'a str]) -> Option<&'a str> {
    let max_dist = if word.len() >= 6 { 3 } else { 2 };
    let mut best: Option<(&'a str, usize)> = None;
    for &cand in candidates {
        let d = edit_distance(word, cand);
        if d <= max_dist && d < word.len() && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((cand, d));
        }
    }
    best.map(|(c, _)| c)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];
    for (i, &ac) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

// ---------------------------------------------------------------------------
// Line lookup by key path
// ---------------------------------------------------------------------------

fn unquote(s: &str) -> &str {
    let s = s.trim();
    if s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// Extracts `(indent, key, rest_after_colon)` from a YAML mapping line.
fn parse_key_line(line: &str) -> Option<(usize, &str, &str)> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    let rest = &line[indent..];
    if rest.is_empty() || rest.starts_with('#') || rest.starts_with("- ") || rest == "-" {
        return None;
    }
    let colon = find_key_colon(rest)?;
    let key = unquote(&rest[..colon]);
    if key.is_empty() {
        return None;
    }
    Some((indent, key, &rest[colon + 1..]))
}

/// Finds the `:` ending a YAML mapping key, respecting quotes.
fn find_key_colon(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: Option<u8> = None;
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'\'' | b'"' if i == 0 => quote = Some(b),
            b'#' => return None,
            b':' if i + 1 == bytes.len() || matches!(bytes[i + 1], b' ' | b'\t' | b'\r') => return Some(i),
            _ => {}
        }
    }
    None
}

fn key_matches(line_key: &str, wanted: &str) -> bool {
    line_key == wanted || (wanted == "on" && line_key == "true") || (wanted == "true" && line_key == "on")
}

/// Finds the 1-based line number of a nested YAML key path such as `["jobs", "build", "needs"]`.
fn find_key_line(text: &str, path: &[&str]) -> Option<usize> {
    if path.is_empty() {
        return None;
    }
    let mut stack: Vec<(usize, &str)> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let Some((indent, key, _)) = parse_key_line(line) else {
            continue;
        };
        while stack.last().is_some_and(|&(top_indent, _)| top_indent >= indent) {
            stack.pop();
        }
        stack.push((indent, key));
        if stack.len() == path.len() && stack.iter().zip(path).all(|((_, k), &w)| key_matches(k, w)) {
            return Some(i + 1);
        }
    }
    None
}

/// Finds the 1-based line of an event name inside `on:` (list item, mapping key, or flow array).
fn find_on_event_line(text: &str, event: &str) -> Option<usize> {
    let mut on_indent: Option<usize> = None;
    for (i, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        if let Some(oi) = on_indent {
            if indent <= oi {
                break;
            }
            let body = trimmed.strip_prefix("- ").unwrap_or(trimmed);
            let token = body.split([':', '#', ' ']).next().map(unquote).unwrap_or("");
            if token == event {
                return Some(i + 1);
            }
        } else if let Some((ki, key, rest)) = parse_key_line(line)
            && key_matches(key, "on")
        {
            if rest.contains(event) {
                return Some(i + 1);
            }
            on_indent = Some(ki);
        }
    }
    None
}

/// Finds the 1-based line of a cron entry under `on.schedule`.
fn find_cron_line(text: &str, cron: &str, target_idx: usize) -> Option<usize> {
    let mut in_schedule: Option<usize> = None;
    let mut seen = 0usize;
    let mut first_match = None;
    for (i, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        if let Some(si) = in_schedule {
            if indent <= si {
                break;
            }
            let body = trimmed.strip_prefix("- ").unwrap_or(trimmed);
            if let Some(colon) = find_key_colon(body)
                && unquote(&body[..colon]) == "cron"
            {
                let val = unquote(body[colon + 1..].split('#').next().unwrap_or("").trim());
                if seen == target_idx {
                    return Some(i + 1);
                }
                if val == cron && first_match.is_none() {
                    first_match = Some(i + 1);
                }
                seen += 1;
            }
        } else if let Some((ki, key, _)) = parse_key_line(line)
            && key == "schedule"
        {
            in_schedule = Some(ki);
        }
    }
    first_match
}

/// Returns `(step_start_line, step_dash_indent, step_end_line)` (1-based) for `steps[target_idx]` in `job_id`.
fn find_step_span(text: &str, job_id: &str, target_idx: usize) -> Option<(usize, usize, usize)> {
    let steps_line = find_key_line(text, &["jobs", job_id, "steps"])?;
    let lines: Vec<&str> = text.lines().collect();
    let steps_indent = lines[steps_line - 1].bytes().take_while(|&b| b == b' ').count();
    let mut item_indent: Option<usize> = None;
    let mut current_idx: Option<usize> = None;
    let mut found_start: Option<(usize, usize)> = None;

    for (i, line) in lines.iter().enumerate().skip(steps_line) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        if indent <= steps_indent && !(indent == steps_indent && trimmed.starts_with("- ")) {
            if let Some((start, di)) = found_start {
                return Some((start, di, i));
            }
            break;
        }
        if trimmed.starts_with("- ") || trimmed == "-" {
            let expected = *item_indent.get_or_insert(indent);
            if indent == expected {
                let next = current_idx.map_or(0, |n| n + 1);
                current_idx = Some(next);
                if next == target_idx {
                    found_start = Some((i + 1, indent));
                } else if let Some((start, di)) = found_start {
                    return Some((start, di, i));
                }
            }
        }
    }
    found_start.map(|(start, di)| (start, di, lines.len()))
}

fn find_step_line(text: &str, job_id: &str, target_idx: usize) -> Option<usize> {
    find_step_span(text, job_id, target_idx).map(|(start, _, _)| start)
}

fn find_step_key_line(text: &str, job_id: &str, target_idx: usize, key: &str) -> Option<usize> {
    let (start, dash_indent, end) = find_step_span(text, job_id, target_idx)?;
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate().take(end).skip(start - 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        let (eff_indent, body) = if i == start - 1 && trimmed.starts_with("- ") {
            (indent + 2, trimmed[2..].trim_start())
        } else {
            (indent, trimmed)
        };
        if eff_indent > dash_indent + 2 {
            continue;
        }
        if let Some(colon) = find_key_colon(body)
            && unquote(&body[..colon]) == key
        {
            return Some(i + 1);
        }
    }
    Some(start)
}

// ---------------------------------------------------------------------------
// Completions
// ---------------------------------------------------------------------------

/// Suggests workflow keys, events, runner labels, or actions at `cursor_offset` (byte index).
pub fn complete(text: &str, cursor_offset: usize) -> Vec<Completion> {
    let mut offset = cursor_offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }

    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..offset];
    if in_comment(before) {
        return Vec::new();
    }

    let indent = before.bytes().take_while(|&b| b == b' ').count();
    let trimmed = &before[indent..];
    let (is_list_item, after_dash, content_indent) = if let Some(rest) = trimmed.strip_prefix("- ") {
        (true, rest, indent + 2)
    } else if trimmed == "-" {
        (true, "", indent + 2)
    } else {
        (false, trimmed, indent)
    };

    // Value position: `key: <cursor>` on the current line.
    if let Some(colon) = find_key_colon_for_completion(after_dash) {
        let key = unquote(after_dash[..colon].trim());
        let val_start = line_start + (before.len() - after_dash.len()) + colon + 1;
        let val = &text[val_start..offset];
        return match key {
            "runs-on" => complete_runner(val, val_start, offset),
            "uses" => complete_uses(text, line_start, val, val_start, offset),
            "on" => complete_on_value(val, val_start, offset),
            _ => Vec::new(),
        };
    }

    // Key or list-item position: determine ancestor path from indentation.
    let token_start = line_start + (before.len() - after_dash.len());
    let prefix = after_dash.trim_start();
    let replace = (token_start + (after_dash.len() - prefix.len()))..offset;

    let ancestors = ancestor_path(text, line_start, if is_list_item { indent } else { content_indent });
    let anc: Vec<&str> = ancestors.iter().map(String::as_str).collect();

    if is_list_item {
        match anc.as_slice() {
            ["on"] | ["true"] => return filter_items(EVENTS, prefix, replace, false),
            [.., "runs-on"] => return filter_items(RUNNER_LABELS, prefix, replace, false),
            ["jobs", _, "steps"] => return filter_keys(STEP_KEYS, prefix, replace),
            _ => return Vec::new(),
        }
    }

    match anc.as_slice() {
        [] => filter_keys(TOP_KEYS, prefix, replace),
        ["on"] | ["true"] => filter_items(EVENTS, prefix, replace, true),
        ["jobs", _] => filter_keys(JOB_KEYS, prefix, replace),
        ["jobs", _, "steps"] => filter_keys(STEP_KEYS, prefix, replace),
        _ => Vec::new(),
    }
}

fn in_comment(before: &str) -> bool {
    let mut quote: Option<u8> = None;
    for b in before.bytes() {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'#' => return true,
            _ => {}
        }
    }
    false
}

fn find_key_colon_for_completion(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: Option<u8> = None;
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'\'' | b'"' if i == 0 => quote = Some(b),
            b':' => return Some(i),
            _ => {}
        }
    }
    None
}

fn ancestor_path(text: &str, line_start: usize, target_indent: usize) -> Vec<String> {
    if target_indent == 0 {
        return Vec::new();
    }
    let mut path = Vec::new();
    let mut min_indent = target_indent;

    for line in text[..line_start].lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        if trimmed.starts_with("- ") || trimmed == "-" {
            // A `- key:` item is only an ancestor if our target is indented deeper than its key.
            let body = trimmed.strip_prefix("- ").unwrap_or("");
            let eff_indent = indent + 2;
            if eff_indent < min_indent
                && let Some(colon) = find_key_colon(body)
            {
                let key = unquote(&body[..colon]);
                if !key.is_empty() {
                    path.push(key.to_string());
                    min_indent = indent;
                }
            }
            continue;
        }
        if indent < min_indent
            && let Some((_, key, _)) = parse_key_line(line)
        {
            path.push(key.to_string());
            min_indent = indent;
            if min_indent == 0 {
                break;
            }
        }
    }

    path.reverse();
    path
}

fn token_after_delims(val: &str, val_start: usize, cursor: usize) -> (&str, Range<usize>) {
    let skip = val.rfind([' ', '\t', '[', ',', '\'', '"']).map_or(0, |i| i + 1);
    let prefix = &val[skip..];
    (prefix, (val_start + skip)..cursor)
}

fn complete_runner(val: &str, val_start: usize, cursor: usize) -> Vec<Completion> {
    let (prefix, replace) = token_after_delims(val, val_start, cursor);
    filter_items(RUNNER_LABELS, prefix, replace, false)
}

fn complete_on_value(val: &str, val_start: usize, cursor: usize) -> Vec<Completion> {
    let (prefix, replace) = token_after_delims(val, val_start, cursor);
    filter_items(EVENTS, prefix, replace, false)
}

fn complete_uses(text: &str, current_line_start: usize, val: &str, val_start: usize, cursor: usize) -> Vec<Completion> {
    let (prefix, replace) = token_after_delims(val, val_start, cursor);
    let used = collect_used_actions(text, current_line_start);

    let mut seen_names: HashSet<String> = HashSet::new();
    let mut candidates: Vec<(String, String)> = Vec::new();

    for &(name, desc) in COMMON_ACTIONS {
        seen_names.insert(name.to_string());
        if let Some(versions) = used.get(name) {
            for ver in versions {
                candidates.push((format!("{name}@{ver}"), desc.to_string()));
            }
        } else {
            candidates.push((format!("{name}@"), desc.to_string()));
        }
    }

    for (name, versions) in &used {
        if seen_names.contains(name) {
            continue;
        }
        for ver in versions {
            candidates.push((format!("{name}@{ver}"), "Used in this file".to_string()));
        }
    }

    let lower_prefix = prefix.to_ascii_lowercase();
    candidates
        .into_iter()
        .filter(|(insert, _)| lower_prefix.is_empty() || insert.to_ascii_lowercase().starts_with(&lower_prefix))
        .map(|(insert, detail)| Completion { insert, detail, replace: replace.clone() })
        .collect()
}

/// Collects `action -> [versions]` already pinned with `@` elsewhere in `text`.
fn collect_used_actions(text: &str, skip_line_start: usize) -> BTreeMap<String, Vec<String>> {
    let mut used: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut pos = 0usize;
    for line in text.split_inclusive('\n') {
        let this_start = pos;
        pos += line.len();
        if this_start == skip_line_start {
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed.strip_prefix("- ").unwrap_or(trimmed);
        let Some(colon) = find_key_colon(body) else {
            continue;
        };
        if unquote(&body[..colon]) != "uses" {
            continue;
        }
        let raw_val = body[colon + 1..].split('#').next().unwrap_or("").trim();
        let val = unquote(raw_val);
        if val.is_empty() || has_expr(val) {
            continue;
        }
        if let Some((name, ver)) = val.split_once('@')
            && !name.is_empty()
            && !ver.is_empty()
        {
            let list = used.entry(name.to_string()).or_default();
            if !list.iter().any(|v| v == ver) {
                list.push(ver.to_string());
            }
        }
    }
    used
}

fn filter_keys(items: &[(&str, &str)], prefix: &str, replace: Range<usize>) -> Vec<Completion> {
    let lower = prefix.to_ascii_lowercase();
    items
        .iter()
        .filter(|(k, _)| lower.is_empty() || k.to_ascii_lowercase().starts_with(&lower))
        .map(|(k, detail)| {
            let insert = match *k {
                "on" | "jobs" | "steps" | "env" | "defaults" | "permissions" | "strategy" | "outputs" | "with"
                | "secrets" | "services" => format!("{k}:"),
                _ => format!("{k}: "),
            };
            Completion { insert, detail: (*detail).to_string(), replace: replace.clone() }
        })
        .collect()
}

fn filter_items(items: &[(&str, &str)], prefix: &str, replace: Range<usize>, with_colon: bool) -> Vec<Completion> {
    let lower = prefix.to_ascii_lowercase();
    items
        .iter()
        .filter(|(k, _)| lower.is_empty() || k.to_ascii_lowercase().starts_with(&lower))
        .map(|(k, detail)| Completion {
            insert: if with_colon { format!("{k}:") } else { (*k).to_string() },
            detail: (*detail).to_string(),
            replace: replace.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_ci_matrix_expressions_and_anchors_have_no_problems() {
        let yaml = r#"
name: CI
run-name: CI for ${{ github.ref_name }}
on:
  push:
    branches: [main]
  pull_request:
  schedule:
    - cron: "0 4 * * 1-5"
  workflow_dispatch:

permissions:
  contents: read

concurrency:
  group: ${{ github.workflow }}-${{ github.ref }}
  cancel-in-progress: true

env: &common_env
  CARGO_TERM_COLOR: always

jobs:
  lint:
    name: Lint
    runs-on: ubuntu-latest
    env:
      <<: *common_env
      RUSTFLAGS: "-D warnings"
    steps:
      - uses: actions/checkout@v4
      - name: Clippy
        run: cargo clippy --all-targets

  test:
    name: Test (${{ matrix.os }})
    needs: lint
    runs-on: ${{ matrix.os }}
    strategy:
      fail-fast: false
      matrix:
        os: [ubuntu-latest, macos-latest]
        include:
          - os: ubuntu-latest
            extra: --all-features
    steps:
      - uses: actions/checkout@v4
      - run: cargo test ${{ matrix.extra }}
"#;
        assert_eq!(check(yaml), Vec::<Problem>::new());
    }

    #[test]
    fn valid_reusable_workflow_caller_has_no_problems() {
        let yaml = r#"
name: Release
on:
  workflow_call:
  release:
    types: [published]

jobs:
  build:
    uses: org/repo/.github/workflows/build.yml@main
    with:
      target: release
    secrets: inherit
  notify:
    needs: [build]
    runs-on: ubuntu-latest
    steps:
      - run: echo done
"#;
        assert_eq!(check(yaml), Vec::<Problem>::new());
    }

    #[test]
    fn valid_short_on_forms_have_no_problems() {
        let single = "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n";
        let list =
            "on: [push, pull_request]\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n";
        assert_eq!(check(single), Vec::<Problem>::new());
        assert_eq!(check(list), Vec::<Problem>::new());
    }

    #[test]
    fn invalid_yaml_reports_line() {
        let yaml = "name: CI\non: push\njobs:\n  build: [unclosed\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].line >= 4, "got {:?}", problems[0]);
        assert!(problems[0].message.contains("Invalid YAML"));
    }

    #[test]
    fn unknown_top_key_suggests_close_match() {
        let yaml = "nmae: CI\non: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: true\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 1);
        assert!(problems[0].message.contains("Did you mean \"name\"?"), "{}", problems[0].message);
    }

    #[test]
    fn unknown_job_key_suggests_close_match() {
        let yaml = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    timout-minutes: 10\n    steps:\n      - run: true\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 5);
        assert!(problems[0].message.contains("Did you mean \"timeout-minutes\"?"), "{}", problems[0].message);
    }

    #[test]
    fn unknown_step_key_suggests_close_match() {
        let yaml = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - name: Hi\n        shel: bash\n        run: echo hi\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 7);
        assert!(problems[0].message.contains("Did you mean \"shell\"?"), "{}", problems[0].message);
    }

    #[test]
    fn missing_on_and_jobs_are_reported() {
        let problems = check("name: Empty\n");
        assert_eq!(problems.len(), 2);
        assert!(problems.iter().any(|p| p.message.contains("Missing \"on\"")));
        assert!(problems.iter().any(|p| p.message.contains("Missing \"jobs\"")));
    }

    #[test]
    fn job_without_runs_on_or_uses_is_reported() {
        let yaml = "on: push\njobs:\n  build:\n    steps:\n      - run: echo hi\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 3);
        assert!(problems[0].message.contains("runs-on"));
    }

    #[test]
    fn step_with_neither_or_both_run_and_uses_is_reported() {
        let yaml = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - name: Empty\n      - name: Both\n        uses: actions/checkout@v4\n        run: echo hi\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[0].line, 6);
        assert!(problems[0].message.contains("needs \"run\" or \"uses\""));
        assert_eq!(problems[1].line, 7);
        assert!(problems[1].message.contains("both \"run\" and \"uses\""));
    }

    #[test]
    fn needs_unknown_job_is_reported() {
        let yaml = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: true\n  test:\n    runs-on: ubuntu-latest\n    needs: biuld\n    steps:\n      - run: true\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 9);
        assert!(problems[0].message.contains("unknown job \"biuld\""));
        assert!(problems[0].message.contains("Did you mean \"build\"?"));
    }

    #[test]
    fn needs_cycle_is_reported_once() {
        let yaml = "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    needs: b\n    steps:\n      - run: true\n  b:\n    runs-on: ubuntu-latest\n    needs: a\n    steps:\n      - run: true\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 5);
        assert!(problems[0].message.contains("circle"), "{}", problems[0].message);
    }

    #[test]
    fn unknown_event_in_on_is_reported() {
        let yaml = "on:\n  pussh:\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: true\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 2);
        assert!(problems[0].message.contains("Did you mean \"push\"?"), "{}", problems[0].message);
    }

    #[test]
    fn unreadable_cron_is_reported() {
        let yaml = "on:\n  schedule:\n    - cron: \"99 * * * *\"\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: true\n";
        let problems = check(yaml);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 3);
        assert!(problems[0].message.contains("cron"));
    }

    #[test]
    fn completes_keys_by_indentation() {
        let top = "na";
        let items = complete(top, top.len());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].insert, "name: ");
        assert_eq!(items[0].replace, 0..2);

        let job = "jobs:\n  build:\n    runs";
        let items = complete(job, job.len());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].insert, "runs-on: ");
        assert_eq!(&job[items[0].replace.clone()], "runs");

        let step = "jobs:\n  build:\n    steps:\n      - name: Hi\n        us";
        let items = complete(step, step.len());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].insert, "uses: ");
        assert_eq!(&step[items[0].replace.clone()], "us");
    }

    #[test]
    fn completes_events_under_on() {
        let block = "on:\n  pull_";
        let items = complete(block, block.len());
        assert!(items.iter().any(|c| c.insert == "pull_request:"));
        assert!(items.iter().all(|c| &block[c.replace.clone()] == "pull_"));

        let inline = "on: [push, work";
        let items = complete(inline, inline.len());
        assert!(items.iter().any(|c| c.insert == "workflow_dispatch"));
        assert!(items.iter().all(|c| &inline[c.replace.clone()] == "work"));
    }

    #[test]
    fn completes_runs_on_labels() {
        let text = "jobs:\n  a:\n    runs-on: ub";
        let items = complete(text, text.len());
        assert!(items.iter().any(|c| c.insert == "ubuntu-latest"));
        assert!(items.iter().all(|c| &text[c.replace.clone()] == "ub"));
    }

    #[test]
    fn completes_uses_without_inventing_versions() {
        let fresh = "jobs:\n  a:\n    steps:\n      - uses: actions/check";
        let items = complete(fresh, fresh.len());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].insert, "actions/checkout@");
        assert_eq!(&fresh[items[0].replace.clone()], "actions/check");

        let pinned =
            "jobs:\n  a:\n    steps:\n      - uses: actions/checkout@v4\n  b:\n    steps:\n      - uses: actions/check";
        let items = complete(pinned, pinned.len());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].insert, "actions/checkout@v4");
    }

    #[test]
    fn workflow_path_detection() {
        assert!(is_workflow_path(".github/workflows/ci.yml"));
        assert!(is_workflow_path(".github/workflows/release.yaml"));
        assert!(!is_workflow_path(".github/workflows/sub/ci.yml"));
        assert!(!is_workflow_path(".github/dependabot.yml"));
        assert!(!is_workflow_path(".github/workflows/.yml"));
    }
}
