//! What went wrong first in a failed job, taken from its log.

use github::actions::{Job, WorkflowRun};

use super::log::{Kind, Log, plain};

/// Lines in front of the error that are shown. Most tools say what's wrong before they give up.
const BEFORE: usize = 12;
const MOST_LINE: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstError {
    pub step: String,
    /// The error is the last of these.
    pub lines: Vec<String>,
}

/// The first error of the step that failed, or of the whole log.
pub fn first_error(log: &Log, job: &Job) -> Option<FirstError> {
    let failed = job.steps.iter().position(|s| s.conclusion.as_deref() == Some("failure"));
    let within = failed.and_then(|i| log.steps.get(i).cloned()).filter(|r| !r.is_empty());
    let mut error = |mut range: std::ops::Range<usize>| range.find(|&i| log.lines[i].kind == Kind::Error);
    let at = within.and_then(&mut error).or_else(|| error(0..log.lines.len()))?;
    let step = log.steps.iter().position(|r| r.contains(&at)).and_then(|i| job.steps.get(i));
    let start = log.steps.iter().find(|r| r.contains(&at)).map_or(0, |r| r.start);
    // Not the head of the step, which only repeats the command.
    let mut from = at;
    while from > start.max(at.saturating_sub(BEFORE)) {
        let line = &log.lines[from - 1];
        if line.group.is_some() || matches!(line.kind, Kind::Group | Kind::Error) {
            break;
        }
        from -= 1;
    }
    let cut = |i: usize| {
        let text = plain(log.text(i));
        text[..text.floor_char_boundary(MOST_LINE)].to_string()
    };
    let lines: Vec<_> = (from..=at).map(cut).skip_while(|l| l.trim().is_empty()).collect();
    Some(FirstError { step: step.map(|s| s.name.clone()).unwrap_or_default(), lines })
}

/// The text for a new issue.
pub fn as_markdown(run: &WorkflowRun, job: &Job, error: &FirstError) -> String {
    // The log may have such a fence itself.
    let longest = error.lines.iter().map(|l| l.chars().take_while(|c| *c == '`').count()).max().unwrap_or(0);
    let fence = "`".repeat(3.max(longest + 1));
    let sha = &run.head_sha[..run.head_sha.floor_char_boundary(7)];
    let branch = run.head_branch.as_deref().map(|b| format!(" on `{b}`")).unwrap_or_default();
    let step = if error.step.is_empty() { String::new() } else { format!(", step “{}”", error.step) };
    format!(
        "**{}** failed in [{} #{}]({}/job/{}){step}, at {sha}{branch}.\n\n{fence}text\n{}\n{fence}\n",
        job.name,
        run.name,
        run.run_number,
        run.html_url,
        job.id,
        error.lines.join("\n"),
    )
}

/// What Copilot is asked to do.
pub fn as_task(run: &WorkflowRun, job: &Job, error: &FirstError) -> String {
    format!("Find out why this job fails, and fix it.\n\n{}", as_markdown(run, job, error))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::actions::Step;

    use super::*;

    fn job() -> Job {
        let step = |name: &str, start: &str, end: &str, how: &str| Step {
            name: name.into(),
            conclusion: Some(how.into()),
            started_at: Some(format!("2026-12-23T03:00:{start}Z")),
            completed_at: Some(format!("2026-12-23T03:00:{end}Z")),
            ..Default::default()
        };
        let steps = vec![step("Set up job", "00", "05", "success"), step("Test", "05", "20", "failure")];
        Job { id: 9, name: "test".into(), steps, ..Default::default() }
    }

    fn log(lines: &[(&str, &str)]) -> Log {
        let raw = lines.iter().map(|(s, text)| format!("2026-12-23T03:00:{s}.0000000Z {text}\n")).collect();
        Log::parse(raw, &job().steps)
    }

    #[test]
    fn the_first_error_comes_with_what_was_said_before() {
        let log = log(&[
            ("01", "Runner"),
            ("06", "##[group]Run cargo test"),
            ("06", "cargo test"),
            ("06", "##[endgroup]"),
            ("07", "\u{1b}[31mpanicked\u{1b}[0m at a.rs:8"),
            ("08", "##[error]Process completed with exit code 101."),
            ("09", "##[error]later"),
        ]);
        let error = first_error(&log, &job()).unwrap();
        assert_eq!(error.step, "Test");
        assert_eq!(error.lines, ["panicked at a.rs:8", "Process completed with exit code 101."]);
        let run = WorkflowRun {
            name: "CI".into(),
            run_number: 4,
            head_sha: "a1b2c3d4e5".into(),
            html_url: "https://github.com/o/r/actions/runs/7".into(),
            ..Default::default()
        };
        let text = as_markdown(&run, &job(), &error);
        assert!(text.contains("[CI #4](https://github.com/o/r/actions/runs/7/job/9)") && text.contains("a1b2c3d."));
        let fenced = FirstError { step: String::new(), lines: vec!["```".into()] };
        assert!(as_markdown(&run, &job(), &fenced).contains("````text\n```\n````"));
    }

    #[test]
    fn a_log_without_errors_has_none() {
        assert_eq!(first_error(&log(&[("06", "fine")]), &job()), None);
        assert_eq!(first_error(&Log::default(), &Job::default()), None);
    }
}
