//! Actions workflow performance over the last 28 days.

use std::collections::{BTreeMap, HashMap, HashSet};

use github::actions::{Job, Jobs, WorkflowRun, WorkflowRuns};
use gpui_kit::{prelude::*, *};
use sync::{Want, insights as wants};
use ui::{
    ActiveLook,
    chart::{Chart, Data, Kind, Series, Tint},
    color, time,
};

use super::{Part, Tries, boxed, card, missing, scrolled, start};
use crate::{
    Route,
    bits::{grouped, hstack, leads_to, strong, vstack},
    hub,
};

const DAYS: i64 = 28;
const MAX_PAGES: u64 = 5;
const PAGE_SIZE: usize = 100;
const MAX_FLAKY_RUNS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
struct Summary {
    runs: usize,
    failed: usize,
    avg_secs: i64,
    max_secs: i64,
    weeks: Vec<WeekStats>,
    workflows: Vec<WorkflowStats>,
    flaky_run_ids: Vec<u64>,
    flaky_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct WeekStats {
    start: i64,
    passed: usize,
    failed: usize,
    avg_secs: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct WorkflowStats {
    name: String,
    file: String,
    runs: usize,
    failed: usize,
    avg_secs: i64,
    max_secs: i64,
}

#[derive(Debug, Clone, PartialEq)]
struct FlakyJob {
    job_name: String,
    workflow: String,
    count: usize,
    run_id: u64,
    job_id: Option<u64>,
}

fn is_counted(run: &WorkflowRun) -> bool {
    let Some(conclusion) = run.conclusion.as_deref() else { return false };
    // A run that waits for approval is "completed" too, though nothing ran.
    run.is_done() && !matches!(conclusion, "skipped" | "cancelled" | "action_required" | "stale")
}

fn is_failed(conclusion: Option<&str>) -> bool {
    matches!(conclusion, Some("failure" | "timed_out" | "startup_failure"))
}

fn run_duration(run: &WorkflowRun) -> Option<i64> {
    let start = run.run_started_at.as_deref().unwrap_or(&run.created_at);
    let (from, to) = (time::parse(start)?, time::parse(&run.updated_at)?);
    Some((to - from).max(0))
}

fn week_start(unix: i64) -> i64 {
    let day = unix.div_euclid(86_400);
    let dow = (day + 4).rem_euclid(7);
    (day - dow) * 86_400
}

fn workflow_file(path: &str) -> String {
    // Some paths end with the branch, as in `.github/workflows/ci.yml@refs/heads/main`.
    let path = path.split('@').next().unwrap_or(path);
    path.rsplit('/').next().unwrap_or(path).to_string()
}

fn workflow_label(run: &WorkflowRun) -> String {
    if !run.name.is_empty() {
        run.name.clone()
    } else if !run.path.is_empty() {
        workflow_file(&run.path)
    } else {
        format!("Workflow #{}", run.workflow_id)
    }
}

/// Two workflows can have the same name, but not the same file.
fn workflow_key(run: &WorkflowRun) -> String {
    let file = workflow_file(&run.path);
    if file.is_empty() { workflow_label(run) } else { file }
}

fn format_rate(failed: usize, total: usize) -> String {
    if total == 0 {
        return "0%".into();
    }
    let pct = failed as f64 / total as f64 * 100.0;
    if pct == 0.0 || pct == 100.0 || (pct.fract().abs() < 0.05) { format!("{pct:.0}%") } else { format!("{pct:.1}%") }
}

/// Name, file, runs, failed ones, seconds of all, how many have a time, seconds of the slowest.
type WorkflowSums = (String, String, usize, usize, i64, i64, i64);

fn summarize(runs: &[WorkflowRun]) -> Summary {
    let finished: Vec<&WorkflowRun> = runs.iter().filter(|r| is_counted(r)).collect();
    let total = finished.len();
    let mut failed = 0usize;
    let mut total_secs = 0i64;
    let mut dur_count = 0i64;
    let mut max_secs = 0i64;

    // Week -> (passed, failed, sum_secs, dur_count)
    let mut by_week: BTreeMap<i64, (usize, usize, i64, i64)> = BTreeMap::new();
    let mut by_wf: HashMap<String, WorkflowSums> = HashMap::new();
    // (workflow, head_sha) -> (earliest_fail_ts, latest_pass_ts)
    let mut sha_events: HashMap<(String, String), (Option<i64>, Option<i64>)> = HashMap::new();

    for run in &finished {
        let bad = is_failed(run.conclusion.as_deref());
        if bad {
            failed += 1;
        }
        let dur = run_duration(run);
        if let Some(d) = dur {
            total_secs += d;
            dur_count += 1;
            max_secs = max_secs.max(d);
        }
        let ts = time::parse(run.run_started_at.as_deref().unwrap_or(&run.created_at))
            .or_else(|| time::parse(&run.updated_at));
        if let Some(ts) = ts {
            let entry = by_week.entry(week_start(ts)).or_default();
            if bad {
                entry.1 += 1;
            } else {
                entry.0 += 1;
            }
            if let Some(d) = dur {
                entry.2 += d;
                entry.3 += 1;
            }
        }
        let wf = workflow_key(run);
        let entry =
            by_wf.entry(wf.clone()).or_insert_with(|| (workflow_label(run), workflow_file(&run.path), 0, 0, 0, 0, 0));
        entry.2 += 1;
        if bad {
            entry.3 += 1;
        }
        if let Some(d) = dur {
            entry.4 += d;
            entry.5 += 1;
            entry.6 = entry.6.max(d);
        }
        if !run.head_sha.is_empty()
            && let Some(ts) = ts
        {
            let ev = sha_events.entry((wf, run.head_sha.clone())).or_default();
            if bad {
                ev.0 = Some(ev.0.map_or(ts, |prev| prev.min(ts)));
            } else if run.conclusion.as_deref() == Some("success") {
                ev.1 = Some(ev.1.map_or(ts, |prev| prev.max(ts)));
            }
        }
    }

    let weeks = by_week
        .into_iter()
        .map(|(start, (passed, failed, sum, count))| WeekStats {
            start,
            passed,
            failed,
            avg_secs: if count > 0 { sum as f64 / count as f64 } else { 0.0 },
        })
        .collect();

    let mut workflows: Vec<WorkflowStats> = by_wf
        .into_values()
        .map(|(name, file, runs, failed, sum, count, max_secs)| WorkflowStats {
            name,
            file,
            runs,
            failed,
            avg_secs: if count > 0 { sum / count } else { 0 },
            max_secs,
        })
        .collect();
    workflows.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| a.name.cmp(&b.name)).then_with(|| a.file.cmp(&b.file)));

    // Flaky: passed when tried again, or passed after another run failed on the same commit.
    let mut flaky_shas: HashSet<(String, String)> = HashSet::new();
    for (key, (fail_ts, pass_ts)) in sha_events {
        if let (Some(f), Some(p)) = (fail_ts, pass_ts)
            && p > f
        {
            flaky_shas.insert(key);
        }
    }

    let mut flaky_count = 0usize;
    let mut flaky_run_ids = Vec::new();
    for run in &finished {
        let passed = run.conclusion.as_deref() == Some("success");
        // Once for each commit, however many runs it had.
        let of_commit = passed && flaky_shas.remove(&(workflow_key(run), run.head_sha.clone()));
        if of_commit || (passed && run.run_attempt > 1) {
            flaky_count += 1;
        }
        // One that failed in the end can still have jobs that passed on the second try.
        if run.run_attempt > 1 && flaky_run_ids.len() < MAX_FLAKY_RUNS {
            flaky_run_ids.push(run.id);
        }
    }

    Summary {
        runs: total,
        failed,
        avg_secs: if dur_count > 0 { total_secs / dur_count } else { 0 },
        max_secs,
        weeks,
        workflows,
        flaky_run_ids,
        flaky_count,
    }
}

/// Finds jobs that failed in one attempt and passed in a later attempt of the same run.
fn find_flaky_jobs(runs: &[WorkflowRun], jobs_by_run: &HashMap<u64, Vec<Job>>) -> Vec<FlakyJob> {
    let run_wf: HashMap<u64, String> = runs.iter().map(|r| (r.id, workflow_label(r))).collect();
    // (workflow, job_name) -> (count, latest_run_id, latest_job_id)
    let mut counts: HashMap<(String, String), (usize, u64, Option<u64>)> = HashMap::new();

    for (&run_id, jobs) in jobs_by_run {
        let workflow = run_wf.get(&run_id).cloned().unwrap_or_default();
        // job_name -> (earliest_failed_attempt, latest_passed_attempt, job_id_of_latest_pass)
        #[expect(clippy::type_complexity)]
        let mut by_name: HashMap<&str, (Option<u64>, Option<(u64, u64)>)> = HashMap::new();
        for job in jobs {
            let entry = by_name.entry(job.name.as_str()).or_default();
            if is_failed(job.conclusion.as_deref()) {
                entry.0 = Some(entry.0.map_or(job.run_attempt, |a| a.min(job.run_attempt)));
            } else if job.conclusion.as_deref() == Some("success") {
                let replace = entry.1.is_none_or(|(a, _)| job.run_attempt > a);
                if replace {
                    entry.1 = Some((job.run_attempt, job.id));
                }
            }
        }
        for (job_name, (fail_att, pass_att)) in by_name {
            if let (Some(f), Some((p, job_id))) = (fail_att, pass_att)
                && p > f
            {
                let entry = counts.entry((workflow.clone(), job_name.to_string())).or_insert((0, run_id, Some(job_id)));
                entry.0 += 1;
                if run_id > entry.1 {
                    entry.1 = run_id;
                    entry.2 = Some(job_id);
                }
            }
        }
    }

    let mut list: Vec<FlakyJob> = counts
        .into_iter()
        .map(|((workflow, job_name), (count, run_id, job_id))| FlakyJob { job_name, workflow, count, run_id, job_id })
        .collect();
    list.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.job_name.cmp(&b.job_name)));
    list
}

/// Every week since `from`, also those without a run: a gap says something too.
fn every_week(weeks: &[WeekStats], from: i64, now: i64) -> Vec<WeekStats> {
    let known = |start: i64| weeks.iter().find(|w| w.start == start).cloned();
    let starts = (0..5).rev().map(|n| week_start(now) - n * 7 * 86_400);
    let starts = starts.filter(|start| *start >= week_start(from));
    starts.map(|start| known(start).unwrap_or(WeekStats { start, passed: 0, failed: 0, avg_secs: 0. })).collect()
}

/// What the numbers are made from.
fn counted(runs: usize, cut_at: Option<i64>) -> String {
    let word = if runs == 1 { "run" } else { "runs" };
    let since = match cut_at {
        Some(day) => format!("since {}. Older ones aren't counted.", time::short_day(day)),
        None => "of the last 28 days.".into(),
    };
    format!("Counted here from {} finished {word} {since}", grouped(runs as u64))
}

fn failures_chart(weeks: &[WeekStats]) -> Data {
    Data {
        kind: Kind::Bars,
        name: "Failures by week".into(),
        axis: "Week of".into(),
        labels: weeks.iter().map(|w| time::short_day(w.start).into()).collect(),
        series: vec![
            Series::new("passed", Tint::Green, weeks.iter().map(|w| w.passed as f64).collect()),
            Series::new("failed", Tint::Red, weeks.iter().map(|w| w.failed as f64).collect()),
        ],
    }
}

fn duration_chart(weeks: &[WeekStats]) -> Data {
    Data {
        kind: Kind::Bars,
        name: "Average time by week".into(),
        axis: "Week of".into(),
        labels: weeks.iter().map(|w| time::short_day(w.start).into()).collect(),
        series: vec![Series::new("average", Tint::Accent, weeks.iter().map(|w| w.avg_secs).collect())],
    }
}

fn show_duration(secs: f64) -> String {
    time::took(secs.round() as i64)
}

pub struct Performance {
    account: u64,
    repo: String,
    since: String,
    pages_loaded: u64,
    runs: Option<Vec<WorkflowRun>>,
    summary: Option<Summary>,
    /// The day of the oldest counted run, if there are more than Oxel asks for.
    cut_at: Option<i64>,
    flaky_jobs: Vec<FlakyJob>,
    tries: Tries,
    failures: Entity<Chart>,
    durations: Entity<Chart>,
}

impl Performance {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let since = time::iso_day(time::now() - DAYS * 86_400);
        let failures = cx.new(|cx| Chart::new(Data::default(), cx));
        let durations = cx.new(|cx| Chart::new(Data::default(), cx).show(show_duration));
        let mut this = Self {
            account,
            repo,
            since,
            pages_loaded: 1,
            runs: None,
            summary: None,
            cut_at: None,
            flaky_jobs: vec![],
            tries: Tries::new(),
            failures,
            durations,
        };
        start(&mut this, cx);
        this
    }
}

impl Part for Performance {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        let mut list: Vec<Want> =
            (1..=self.pages_loaded).map(|page| wants::runs_since(&self.repo, &self.since, page)).collect();
        if let Some(summary) = &self.summary {
            for &id in &summary.flaky_run_ids {
                list.push(wants::all_jobs(&self.repo, id));
            }
        }
        list
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let mut all_runs = Vec::new();
        // A run that starts while the pages load pushes the last one of a page onto the next.
        let mut seen = HashSet::new();
        let mut any = false;
        let mut cut = false;
        let mut next_pages = 1u64;

        for page in 1..=MAX_PAGES {
            let Some(answer) =
                hub.saved::<WorkflowRuns>(self.account, &wants::runs_since(&self.repo, &self.since, page))
            else {
                break;
            };
            any = true;
            let count = answer.workflow_runs.len();
            all_runs.extend(answer.workflow_runs.iter().filter(|r| seen.insert(r.id)).cloned());
            cut = answer.total_count > page * PAGE_SIZE as u64;
            if count >= PAGE_SIZE && page < MAX_PAGES {
                next_pages = page + 1;
            } else {
                next_pages = page;
                break;
            }
        }
        self.pages_loaded = next_pages;

        if !any {
            self.runs = None;
            self.summary = None;
            self.flaky_jobs.clear();
            return;
        }

        let summary = summarize(&all_runs);
        let mut jobs_by_run = HashMap::new();
        for &id in &summary.flaky_run_ids {
            if let Some(jobs) = hub.saved::<Jobs>(self.account, &wants::all_jobs(&self.repo, id)) {
                jobs_by_run.insert(id, jobs.jobs.clone());
            }
        }
        self.flaky_jobs = find_flaky_jobs(&all_runs, &jobs_by_run);
        let now = time::now();
        self.cut_at = all_runs.iter().filter_map(|r| time::parse(&r.created_at)).min().filter(|_| cut);
        let weeks = every_week(&summary.weeks, self.cut_at.unwrap_or(now - DAYS * 86_400), now);
        let fail_data = failures_chart(&weeks);
        let dur_data = duration_chart(&weeks);
        self.failures.update(cx, |chart, cx| chart.set(fail_data, cx));
        self.durations.update(cx, |chart, cx| chart.set(dur_data, cx));
        self.runs = Some(all_runs);
        self.summary = Some(summary);
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Performance {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = wants::runs_since(&self.repo, &self.since, 1);
        let summary = match &self.summary {
            Some(s) if s.runs > 0 => s,
            Some(_) => return missing(self, &first, "Nothing ran in the last 28 days.", cx),
            None => return missing(self, &first, "Nothing ran in the last 28 days.", cx),
        };
        let p = cx.palette();

        let stat = |label: &'static str, value: String| {
            boxed(cx)
                .flex_1()
                .min_w(px(140.))
                .p(px(14.))
                .gap(px(4.))
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(label))
                .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(value))
        };

        let top = div()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .child(stat("Runs", grouped(summary.runs as u64)))
            .child(stat("Failure rate", format_rate(summary.failed, summary.runs)))
            .child(stat("Average time", time::took(summary.avg_secs)))
            .child(stat("Slowest run", time::took(summary.max_secs)));

        let note = div().text_size(px(12.)).text_color(color(p.fg_muted)).child(counted(summary.runs, self.cut_at));

        let fail_card =
            card("Failures by week", "Passed and failed workflow runs each week.", cx).child(self.failures.clone());
        let dur_card =
            card("Average time by week", "How long finished runs took on average.", cx).child(self.durations.clone());

        let wf_head = hstack(12.)
            .px(px(16.))
            .py(px(8.))
            .bg(color(p.bg_muted))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(p.fg_muted))
            .child(div().flex_1().min_w_0().child("Workflow"))
            .child(div().w(px(64.)).text_right().child("Runs"))
            .child(div().w(px(84.)).text_right().child("Failure rate"))
            .child(div().w(px(84.)).text_right().child("Average"))
            .child(div().w(px(84.)).text_right().child("Slowest"));

        let wf_rows = summary.workflows.iter().enumerate().map(|(i, wf)| {
            let name_el: AnyElement = if !wf.file.is_empty() {
                let route = Route::Actions { repo: self.repo.clone(), workflow: wf.file.clone(), query: String::new() };
                let link = div()
                    .id(("perf-wf", i))
                    .aria_label(wf.name.clone())
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(|s| s.text_color(color(p.fg_link)).underline())
                    .child(wf.name.clone());
                leads_to(link, self.account, route).into_any_element()
            } else {
                div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(wf.name.clone()).into_any_element()
            };
            hstack(12.)
                .px(px(16.))
                .py(px(10.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(div().flex_1().min_w_0().child(name_el))
                .child(div().w(px(64.)).text_right().text_size(px(12.)).child(grouped(wf.runs as u64)))
                .child(div().w(px(84.)).text_right().text_size(px(12.)).child(format_rate(wf.failed, wf.runs)))
                .child(div().w(px(84.)).text_right().text_size(px(12.)).child(time::took(wf.avg_secs)))
                .child(div().w(px(84.)).text_right().text_size(px(12.)).child(time::took(wf.max_secs)))
        });

        let wf_table = boxed(cx)
            .child(
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .child(strong("Workflows")),
            )
            .child(wf_head)
            .children(wf_rows);

        let flaky_section = (!self.flaky_jobs.is_empty() || summary.flaky_count > 0).then(|| {
            let mut box_el = boxed(cx).child(
                vstack(2.)
                    .px(px(16.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .child(strong("Flaky jobs"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child("Jobs that failed in one attempt and passed in a later one."),
                    ),
            );
            if self.flaky_jobs.is_empty() {
                box_el =
                    box_el.child(div().px(px(16.)).py(px(12.)).text_size(px(12.)).text_color(color(p.fg_muted)).child(
                        match summary.flaky_count {
                            1 => "1 flaky run found.".to_string(),
                            n => format!("{n} flaky runs found."),
                        },
                    ));
            } else {
                let head = hstack(12.)
                    .px(px(16.))
                    .py(px(8.))
                    .bg(color(p.bg_muted))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_muted))
                    .child(div().flex_1().min_w_0().child("Job"))
                    .child(div().w(px(160.)).min_w_0().truncate().child("Workflow"))
                    .child(div().w(px(72.)).text_right().child("Flaked"));
                let rows = self.flaky_jobs.iter().enumerate().map(|(i, item)| {
                    let route =
                        Route::Run { repo: self.repo.clone(), id: item.run_id, attempt: None, job: item.job_id };
                    let link = div()
                        .id(("flaky-job", i))
                        .aria_label(format!("{} in {}", item.job_name, item.workflow))
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(|s| s.text_color(color(p.fg_link)).underline())
                        .child(item.job_name.clone());
                    hstack(12.)
                        .px(px(16.))
                        .py(px(10.))
                        .border_t_1()
                        .border_color(color(p.border_muted))
                        .child(div().flex_1().min_w_0().child(leads_to(link, self.account, route)))
                        .child(
                            div()
                                .w(px(160.))
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(color(p.fg_muted))
                                .child(item.workflow.clone()),
                        )
                        .child(div().w(px(72.)).text_right().text_size(px(12.)).child(format!("{}×", item.count)))
                });
                box_el = box_el.child(head).children(rows);
            }
            box_el
        });

        scrolled(
            "actions-performance",
            vstack(16.).child(top).child(note).child(fail_card).child(dur_card).child(wf_table).children(flaky_section),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn weeks_without_runs_are_there_too() {
        let now = time::parse("2026-12-24T10:00:00Z").unwrap();
        let this = week_start(now);
        let weeks =
            every_week(&[WeekStats { start: this, passed: 2, failed: 1, avg_secs: 9. }], now - 28 * 86_400, now);
        assert_eq!(weeks.iter().map(|w| w.passed).collect::<Vec<_>>(), [0, 0, 0, 0, 2]);
        assert_eq!(weeks[0].start, this - 28 * 86_400);
        // Weeks from which no run was asked for aren't weeks without runs.
        assert_eq!(every_week(&[], now - 8 * 86_400, now).len(), 2);
        assert!(counted(500, Some(this)).ends_with("500 finished runs since Dec 20. Older ones aren't counted."));
    }

    #[expect(clippy::too_many_arguments)]
    fn run(
        id: u64,
        name: &str,
        path: &str,
        status: &str,
        conclusion: Option<&str>,
        started: &str,
        updated: &str,
        attempt: u64,
        sha: &str,
    ) -> WorkflowRun {
        WorkflowRun {
            id,
            name: name.into(),
            path: path.into(),
            status: status.into(),
            conclusion: conclusion.map(String::from),
            run_started_at: Some(started.into()),
            created_at: started.into(),
            updated_at: updated.into(),
            run_attempt: attempt,
            head_sha: sha.into(),
            ..Default::default()
        }
    }

    #[test]
    fn counts_finished_runs_and_skips_cancelled() {
        let runs = vec![
            run(
                1,
                "CI",
                ".github/workflows/ci.yml",
                "completed",
                Some("success"),
                "2026-12-10T10:00:00Z",
                "2026-12-10T10:02:00Z",
                1,
                "aaa",
            ),
            run(
                2,
                "CI",
                ".github/workflows/ci.yml",
                "completed",
                Some("failure"),
                "2026-12-10T11:00:00Z",
                "2026-12-10T11:04:00Z",
                1,
                "bbb",
            ),
            run(
                3,
                "CI",
                ".github/workflows/ci.yml",
                "completed",
                Some("cancelled"),
                "2026-12-10T12:00:00Z",
                "2026-12-10T12:01:00Z",
                1,
                "ccc",
            ),
            run(
                4,
                "CI",
                ".github/workflows/ci.yml",
                "completed",
                Some("skipped"),
                "2026-12-10T13:00:00Z",
                "2026-12-10T13:00:10Z",
                1,
                "ddd",
            ),
            run(
                5,
                "CI",
                ".github/workflows/ci.yml",
                "in_progress",
                None,
                "2026-12-10T14:00:00Z",
                "2026-12-10T14:05:00Z",
                1,
                "eee",
            ),
            run(
                6,
                "Ship",
                ".github/workflows/ship.yml",
                "completed",
                Some("success"),
                "2026-12-18T10:00:00Z",
                "2026-12-18T10:06:00Z",
                2,
                "fff",
            ),
        ];
        let s = summarize(&runs);
        assert_eq!(s.runs, 3);
        assert_eq!(s.failed, 1);
        assert_eq!(s.avg_secs, 240);
        assert_eq!(s.max_secs, 360);
        assert_eq!(s.weeks.len(), 2);
        assert_eq!((s.weeks[0].passed, s.weeks[0].failed), (1, 1));
        assert_eq!((s.weeks[1].passed, s.weeks[1].failed), (1, 0));
        assert_eq!(s.workflows.len(), 2);
        assert_eq!(s.workflows[0].name, "CI");
        assert_eq!(s.workflows[0].file, "ci.yml");
        assert_eq!(s.flaky_run_ids, vec![6]);
        assert_eq!(s.flaky_count, 1);
    }

    #[test]
    fn only_failures_count_as_failed_and_files_keep_workflows_apart() {
        let at = "2026-12-10T10:00:00Z";
        let of = |id, path, conclusion| run(id, "CI", path, "completed", Some(conclusion), at, at, 1, "");
        let s = summarize(&[
            of(1, ".github/workflows/a.yml", "neutral"),
            of(2, ".github/workflows/a.yml@refs/heads/main", "timed_out"),
            of(3, ".github/workflows/b.yml", "startup_failure"),
            of(4, ".github/workflows/b.yml", "action_required"),
        ]);
        assert_eq!((s.runs, s.failed), (3, 2));
        let files: Vec<_> = s.workflows.iter().map(|w| (w.file.as_str(), w.runs, w.failed)).collect();
        assert_eq!(files, [("a.yml", 2, 1), ("b.yml", 1, 1)]);
    }

    #[test]
    fn detects_flaky_same_sha_and_flaky_jobs() {
        let runs = vec![
            run(
                10,
                "CI",
                ".github/workflows/ci.yml",
                "completed",
                Some("failure"),
                "2026-12-10T10:00:00Z",
                "2026-12-10T10:01:00Z",
                1,
                "same",
            ),
            run(
                11,
                "CI",
                ".github/workflows/ci.yml",
                "completed",
                Some("success"),
                "2026-12-10T10:05:00Z",
                "2026-12-10T10:06:00Z",
                1,
                "same",
            ),
            run(
                12,
                "CI",
                ".github/workflows/ci.yml",
                "completed",
                Some("success"),
                "2026-12-11T10:00:00Z",
                "2026-12-11T10:02:00Z",
                2,
                "retry",
            ),
        ];
        let s = summarize(&runs);
        assert_eq!(s.flaky_count, 2);
        assert_eq!(s.flaky_run_ids, vec![12]);

        let mut jobs = HashMap::new();
        jobs.insert(
            12,
            vec![
                Job {
                    id: 101,
                    run_id: 12,
                    run_attempt: 1,
                    name: "test".into(),
                    conclusion: Some("failure".into()),
                    ..Default::default()
                },
                Job {
                    id: 102,
                    run_id: 12,
                    run_attempt: 2,
                    name: "test".into(),
                    conclusion: Some("success".into()),
                    ..Default::default()
                },
                Job {
                    id: 103,
                    run_id: 12,
                    run_attempt: 1,
                    name: "lint".into(),
                    conclusion: Some("success".into()),
                    ..Default::default()
                },
            ],
        );
        let flaky = find_flaky_jobs(&runs, &jobs);
        assert_eq!(flaky.len(), 1);
        assert_eq!(flaky[0].job_name, "test");
        assert_eq!(flaky[0].workflow, "CI");
        assert_eq!(flaky[0].count, 1);
        assert_eq!(flaky[0].run_id, 12);
        assert_eq!(flaky[0].job_id, Some(102));
    }
}
