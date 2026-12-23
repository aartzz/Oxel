//! Compares two runs of the same workflow side by side: total time, jobs, and steps.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, VecDeque},
};

use github::actions::{Job, Jobs, Step, WorkflowRun, WorkflowRuns};
use gpui_kit::{prelude::*, *};
use store::{Change, Store};
use sync::{
    PageState, Priority, Want,
    actions::{self as wants, RunFilter},
};
use ui::{ActiveLook, Octicon, Palette, Scrollbar, color, octicon, time};

use super::{Leave, Refresh, look, seconds};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, heading, hstack, leads_to, list_box, row_height, side_column, vstack},
    code::{short_sha, state_box},
    hub,
};

const HEAD: f32 = 41.;

/// How a job or step differs from the earlier run, besides its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mark {
    None,
    New,
    Gone,
    Changed { from: &'static str, to: &'static str },
}

/// One matched pair of steps inside a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepComparison {
    pub name: String,
    pub before: Option<i64>,
    pub after: Option<i64>,
    pub delta: Option<i64>,
    pub mark: Mark,
    pub status: (String, Option<String>),
}

/// One matched pair of jobs between two runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobComparison {
    pub name: String,
    pub before: Option<i64>,
    pub after: Option<i64>,
    pub delta: Option<i64>,
    pub mark: Mark,
    pub status: (String, Option<String>),
    pub steps: Vec<StepComparison>,
}

#[derive(Clone, Copy)]
enum Row {
    Job(usize),
    Step(usize, usize),
}

pub struct CompareRunsPage {
    account: u64,
    repo: String,
    before: u64,
    after: u64,
    keys: HashSet<String>,
    before_run: Option<WorkflowRun>,
    after_run: Option<WorkflowRun>,
    before_jobs: Vec<Job>,
    after_jobs: Vec<Job>,
    jobs: Vec<JobComparison>,
    expanded: HashSet<usize>,
    rows: Vec<Row>,
    list: ListState,
    focus: FocusHandle,
}

/// All saved pages of a run's jobs, as far as they are here.
fn saved_jobs(store: &Store, account: u64, key: &str) -> Vec<Job> {
    let mut jobs = vec![];
    for n in 1.. {
        let key = if n == 1 { key.to_string() } else { format!("{key}#{n}") };
        let Ok(Some(page)) = store.page(account, &key) else { break };
        jobs.extend(serde_json::from_str::<Jobs>(&page.body).unwrap_or_default().jobs);
        if page.next.is_none() {
            break;
        }
    }
    jobs
}

/// The want that lists finished runs of the same workflow and branch.
pub(super) fn previous_run_want(repo: &str, run: &WorkflowRun) -> Want {
    let filter = RunFilter {
        workflow: run.path.rsplit('/').next().unwrap_or_default().split('@').next().unwrap_or_default().into(),
        branch: run.head_branch.clone().unwrap_or_default(),
        status: "completed".into(),
        ..Default::default()
    };
    wants::runs(repo, &filter, 1)
}

/// The newest finished run before `current_id`.
pub(super) fn previous_run_id(runs: &WorkflowRuns, current_id: u64) -> Option<u64> {
    runs.workflow_runs.iter().filter(|r| r.id < current_id && r.is_done()).map(|r| r.id).max()
}

fn elapsed(started_at: Option<&str>, completed_at: Option<&str>) -> Option<i64> {
    let start = time::parse(started_at?)?;
    let end = time::parse(completed_at?)?;
    Some((end - start).max(0))
}

fn outcome(status: &str, conclusion: Option<&str>) -> &'static str {
    match (status, conclusion) {
        ("completed", Some("success")) => "Success",
        ("completed", Some("cancelled")) => "Cancelled",
        ("completed", Some("skipped")) => "Skipped",
        ("completed", Some("neutral" | "stale")) => "Neutral",
        ("completed", Some("action_required")) => "Needs approval",
        ("completed", Some("timed_out")) => "Timed out",
        ("completed", _) => "Failure",
        ("in_progress", _) => "In progress",
        ("waiting", _) => "Waiting",
        ("pending", _) => "Pending",
        _ => "Queued",
    }
}

fn mark_for(before: Option<(&str, Option<&str>)>, after: Option<(&str, Option<&str>)>) -> Mark {
    match (before, after) {
        (None, Some(_)) => Mark::New,
        (Some(_), None) => Mark::Gone,
        (Some((bs, bc)), Some((as_, ac))) => {
            let (from, to) = (outcome(bs, bc), outcome(as_, ac));
            if from != to { Mark::Changed { from, to } } else { Mark::None }
        }
        (None, None) => Mark::None,
    }
}

/// Pairs items with the same name in order: the nth of a name with the nth of that name.
fn pair_by_name<'a, T>(
    before: &'a [T],
    after: &'a [T],
    name: impl Fn(&T) -> &str,
) -> Vec<(Option<&'a T>, Option<&'a T>)> {
    let mut after_by_name: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (i, item) in after.iter().enumerate() {
        after_by_name.entry(name(item)).or_default().push_back(i);
    }
    let mut used = vec![false; after.len()];
    let mut pairs = Vec::with_capacity(before.len().max(after.len()));
    for item in before {
        if let Some(i) = after_by_name.get_mut(name(item)).and_then(VecDeque::pop_front) {
            used[i] = true;
            pairs.push((Some(item), Some(&after[i])));
        } else {
            pairs.push((Some(item), None));
        }
    }
    for (i, item) in after.iter().enumerate() {
        if !used[i] {
            pairs.push((None, Some(item)));
        }
    }
    pairs
}

fn compare_steps(before: &[Step], after: &[Step]) -> Vec<StepComparison> {
    let mut rows: Vec<StepComparison> = pair_by_name(before, after, |s| s.name.as_str())
        .into_iter()
        .map(|(b, a)| {
            let name = a.or(b).map(|s| s.name.clone()).unwrap_or_default();
            let before_secs = b.and_then(|s| elapsed(s.started_at.as_deref(), s.completed_at.as_deref()));
            let after_secs = a.and_then(|s| elapsed(s.started_at.as_deref(), s.completed_at.as_deref()));
            let delta = before_secs.zip(after_secs).map(|(b, a)| a - b);
            let mark = mark_for(
                b.map(|s| (s.status.as_str(), s.conclusion.as_deref())),
                a.map(|s| (s.status.as_str(), s.conclusion.as_deref())),
            );
            let status =
                a.or(b).map(|s| (s.status.clone(), s.conclusion.clone())).unwrap_or_else(|| ("queued".into(), None));
            StepComparison { name, before: before_secs, after: after_secs, delta, mark, status }
        })
        .collect();
    rows.sort_by_key(|s| (s.delta.is_none(), s.delta.map(Reverse)));
    rows
}

/// Matches jobs and their steps by name and sorts biggest slowdowns first.
pub(crate) fn compare_jobs(before: &[Job], after: &[Job]) -> Vec<JobComparison> {
    let mut rows: Vec<JobComparison> = pair_by_name(before, after, |j| j.name.as_str())
        .into_iter()
        .map(|(b, a)| {
            let name = a.or(b).map(|j| j.name.clone()).unwrap_or_default();
            let before_secs = b.and_then(|j| elapsed(j.started_at.as_deref(), j.completed_at.as_deref()));
            let after_secs = a.and_then(|j| elapsed(j.started_at.as_deref(), j.completed_at.as_deref()));
            let delta = before_secs.zip(after_secs).map(|(b, a)| a - b);
            let mark = mark_for(
                b.map(|j| (j.status.as_str(), j.conclusion.as_deref())),
                a.map(|j| (j.status.as_str(), j.conclusion.as_deref())),
            );
            let status =
                a.or(b).map(|j| (j.status.clone(), j.conclusion.clone())).unwrap_or_else(|| ("queued".into(), None));
            let steps = compare_steps(b.map_or(&[], |j| j.steps.as_slice()), a.map_or(&[], |j| j.steps.as_slice()));
            JobComparison { name, before: before_secs, after: after_secs, delta, mark, status, steps }
        })
        .collect();
    rows.sort_by_key(|j| (j.delta.is_none(), j.delta.map(Reverse)));
    rows
}

fn format_time(secs: Option<i64>) -> String {
    secs.map_or_else(|| "-".into(), time::took)
}

fn format_delta(delta: Option<i64>) -> String {
    match delta {
        Some(d) if d > 0 => format!("+{}", time::took(d)),
        Some(d) if d < 0 => format!("-{}", time::took(-d)),
        Some(_) => "0s".into(),
        None => "-".into(),
    }
}

fn run_duration(run: &WorkflowRun) -> Option<i64> {
    let started = run.run_started_at.as_deref().unwrap_or(&run.created_at);
    seconds(Some(started), Some(&run.updated_at), run.is_done())
}

fn delta_color(delta: Option<i64>, p: &Palette) -> u32 {
    match delta {
        Some(d) if d > 0 => p.fg_danger,
        Some(d) if d < 0 => p.fg_success,
        _ => p.fg_muted,
    }
}

fn mark_badge(mark: &Mark, p: &Palette) -> Option<AnyElement> {
    let (text, fg, bg) = match mark {
        Mark::None => return None,
        Mark::New => ("New".to_string(), p.fg_accent, p.bg_accent_muted),
        Mark::Gone => ("Gone".to_string(), p.fg_muted, p.bg_neutral_muted),
        Mark::Changed { from, to } => (format!("{from} -> {to}"), p.fg_attention, p.bg_attention_muted),
    };
    Some(
        div()
            .flex_none()
            .max_w(px(170.))
            .truncate()
            .px(px(7.))
            .py(px(2.))
            .rounded(px(6.))
            .bg(color(bg))
            .text_size(px(12.))
            .text_color(color(fg))
            .child(text)
            .into_any_element(),
    )
}

impl CompareRunsPage {
    pub fn new(account: u64, repo: String, before: u64, after: u64, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            before,
            after,
            keys: HashSet::new(),
            before_run: None,
            after_run: None,
            before_jobs: vec![],
            after_jobs: vec![],
            jobs: vec![],
            expanded: HashSet::new(),
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(15, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::run(&self.repo, self.before, None), max_age, cx);
        self.want(wants::run(&self.repo, self.after, None), max_age, cx);
        self.want(wants::jobs(&self.repo, self.before, None), max_age, cx);
        self.want(wants::jobs(&self.repo, self.after, None), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        self.before_run = store.page_as(self.account, &wants::run(&self.repo, self.before, None).key()).ok().flatten();
        self.after_run = store.page_as(self.account, &wants::run(&self.repo, self.after, None).key()).ok().flatten();
        self.before_jobs = saved_jobs(&store, self.account, &wants::jobs(&self.repo, self.before, None).key());
        self.after_jobs = saved_jobs(&store, self.account, &wants::jobs(&self.repo, self.after, None).key());
        self.jobs = compare_jobs(&self.before_jobs, &self.after_jobs);
        self.expanded.retain(|&i| i < self.jobs.len());
        self.rebuild_rows(cx);
    }

    fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let mut rows = Vec::with_capacity(self.jobs.len());
        for (ji, job) in self.jobs.iter().enumerate() {
            rows.push(Row::Job(ji));
            if self.expanded.contains(&ji) {
                for si in 0..job.steps.len() {
                    rows.push(Row::Step(ji, si));
                }
            }
        }
        self.rows = rows;
        if self.list.item_count() != self.rows.len() {
            self.list.splice(0..self.list.item_count(), self.rows.len());
        }
        cx.notify();
    }

    fn toggle(&mut self, job: usize, cx: &mut Context<Self>) {
        if !self.expanded.remove(&job) {
            self.expanded.insert(job);
        }
        self.rebuild_rows(cx);
    }

    fn page_state(&self, cx: &App) -> PageState {
        let engine = &hub(cx).read(cx).engine;
        let keys = [
            wants::jobs(&self.repo, self.after, None).key(),
            wants::jobs(&self.repo, self.before, None).key(),
            wants::run(&self.repo, self.after, None).key(),
            wants::run(&self.repo, self.before, None).key(),
        ];
        let states: Vec<PageState> = keys.iter().map(|k| engine.page_state(self.account, k)).collect();
        if let Some(failed) = states.iter().find(|s| s.error.is_some()) {
            return failed.clone();
        }
        if let Some(loading) = states.iter().find(|s| s.loading) {
            return loading.clone();
        }
        states.into_iter().next().unwrap_or_default()
    }

    fn run_card(
        &self,
        tag: &'static str,
        id: u64,
        run: Option<&WorkflowRun>,
        total_delta: Option<i64>,
        cx: &App,
    ) -> impl IntoElement {
        let p = cx.palette();
        let route = Route::Run { repo: self.repo.clone(), id, attempt: None, job: None };
        let card = vstack(6.)
            .flex_1()
            .min_w_0()
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted));
        let Some(run) = run else {
            return card
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(tag))
                .child(div().text_color(color(p.fg_muted)).child(format!("Run {id}")));
        };
        let (icon, tint, word) = look(&run.status, run.conclusion.as_deref(), p);
        let title_link = leads_to(
            div().id(("compare-run", id)).aria_label(format!("Open {tag} run #{}", run.run_number)),
            self.account,
            route,
        )
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(p.fg_link))
        .child(format!("#{} {}", run.run_number, run.display_title));
        let commit_route = Route::Commit { repo: self.repo.clone(), sha: run.head_sha.clone() };
        let commit = leads_to(
            div().id(("compare-commit", id)).aria_label(format!("Open commit {}", short_sha(&run.head_sha))),
            self.account,
            commit_route,
        )
        .font_family(cx.look().code_font.clone())
        .text_size(px(12.))
        .text_color(color(p.fg_link))
        .child(short_sha(&run.head_sha).to_string());
        let branch = run.head_branch.as_ref().filter(|b| !b.is_empty()).map(|b| {
            div()
                .flex_none()
                .max_w(px(160.))
                .truncate()
                .px(px(6.))
                .py(px(1.))
                .rounded(px(6.))
                .bg(color(p.bg_accent_muted))
                .font_family(cx.look().code_font.clone())
                .text_size(px(12.))
                .text_color(color(p.fg_link))
                .child(b.clone())
        });
        let took = format_time(run_duration(run));
        let delta = total_delta.map(|d| {
            div()
                .flex_none()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(delta_color(Some(d), p)))
                .child(format_delta(Some(d)))
        });
        card.child(
            hstack(8.)
                .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(tag))
                .child(title_link),
        )
        .child(
            hstack(8.)
                .text_size(px(12.))
                .child(octicon(icon, tint).size(px(14.)))
                .child(div().flex_none().text_color(color(tint)).child(word))
                .children(branch)
                .child(commit)
                .child(div().flex_1())
                .child(div().flex_none().text_color(color(p.fg_muted)).child(took))
                .children(delta),
        )
    }

    fn head(&self, cx: &App) -> impl IntoElement {
        let p = cx.palette();
        let back_route = Route::Run { repo: self.repo.clone(), id: self.after, attempt: None, job: None };
        let back_label =
            self.after_run.as_ref().map_or_else(|| "Back to run".into(), |r| format!("Run #{}", r.run_number));
        let back = leads_to(div().id("compare-runs-back").aria_label(back_label.clone()), self.account, back_route);
        let total_delta = self
            .before_run
            .as_ref()
            .and_then(run_duration)
            .zip(self.after_run.as_ref().and_then(run_duration))
            .map(|(b, a)| a - b);
        vstack(12.)
            .flex_none()
            .child(
                vstack(4.)
                    .child(
                        hstack(4.)
                            .text_size(px(12.))
                            .child(octicon(Octicon::ArrowLeft, p.fg_muted).size(px(12.)))
                            .child(back.text_color(color(p.fg_link)).child(back_label)),
                    )
                    .child(heading("Compare runs")),
            )
            .child(
                hstack(12.)
                    .items_stretch()
                    .child(self.run_card("Before", self.before, self.before_run.as_ref(), None, cx))
                    .child(self.run_card("After", self.after, self.after_run.as_ref(), total_delta, cx)),
            )
    }

    fn list_head(&self, cx: &App) -> impl IntoElement {
        let p = cx.palette();
        let col = |label: &'static str, width: f32| {
            div()
                .flex_none()
                .w(px(width))
                .text_right()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(p.fg_muted))
                .child(label)
        };
        let count = match self.jobs.len() {
            0 => "Jobs".to_string(),
            1 => "1 job".to_string(),
            n => format!("{n} jobs"),
        };
        hstack(12.)
            .flex_none()
            .h(px(HEAD))
            .px(px(16.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(count))
            .child(col("Before", 80.))
            .child(col("After", 80.))
            .child(col("Change", 90.))
            .child(col("Note", 170.))
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(&row) = self.rows.get(index) else {
            return div().into_any_element();
        };
        let last = index + 1 == self.rows.len();
        let cell = |text: String, width: f32, tint: u32| {
            div().flex_none().w(px(width)).text_right().text_size(px(12.)).text_color(color(tint)).child(text)
        };
        match row {
            Row::Job(ji) => {
                let Some(job) = self.jobs.get(ji) else { return div().into_any_element() };
                let open = self.expanded.contains(&ji);
                let (icon, tint, _) = look(&job.status.0, job.status.1.as_deref(), p);
                let chevron = if open { Octicon::ChevronDown } else { Octicon::ChevronRight };
                let aria =
                    if open { format!("Hide steps for {}", job.name) } else { format!("Show steps for {}", job.name) };
                hstack(12.)
                    .id(("compare-job", ji))
                    .role(Role::Button)
                    .aria_label(aria)
                    .w_full()
                    .h(row_height(46., 38., cx))
                    .px(px(16.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .when(!last, |d| d.border_b_1().border_color(color(p.border_muted)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(ji, cx)))
                    .child(octicon(chevron, p.fg_muted).size(px(14.)))
                    .child(octicon(icon, tint))
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(job.name.clone()))
                    .child(cell(format_time(job.before), 80., p.fg_muted))
                    .child(cell(format_time(job.after), 80., p.fg_default))
                    .child(cell(format_delta(job.delta), 90., delta_color(job.delta, p)))
                    .child(div().flex_none().w(px(170.)).flex().justify_end().children(mark_badge(&job.mark, p)))
                    .into_any_element()
            }
            Row::Step(ji, si) => {
                let Some(step) = self.jobs.get(ji).and_then(|j| j.steps.get(si)) else {
                    return div().into_any_element();
                };
                let (icon, tint, _) = look(&step.status.0, step.status.1.as_deref(), p);
                hstack(12.)
                    .id(("compare-step", ji * 10_000 + si))
                    .w_full()
                    .h(row_height(36., 32., cx))
                    .pl(px(44.))
                    .pr(px(16.))
                    .bg(color(p.bg_inset))
                    .when(!last, |d| d.border_b_1().border_color(color(p.border_muted)))
                    .child(octicon(icon, tint).size(px(14.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(step.name.clone()),
                    )
                    .child(cell(format_time(step.before), 80., p.fg_muted))
                    .child(cell(format_time(step.after), 80., p.fg_default))
                    .child(cell(format_delta(step.delta), 90., delta_color(step.delta, p)))
                    .child(div().flex_none().w(px(170.)).flex().justify_end().children(mark_badge(&step.mark, p)))
                    .into_any_element()
            }
        }
    }
}

impl Focusable for CompareRunsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for CompareRunsPage {
    fn title(&self, _: &App) -> SharedString {
        let short = self.repo.split('/').next_back().unwrap_or(&self.repo);
        match (&self.before_run, &self.after_run) {
            (Some(b), Some(a)) => format!("Compare #{} and #{} · {short}", b.run_number, a.run_number).into(),
            _ => format!("Compare runs · {short}").into(),
        }
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Actions", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::GitCompare, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::CompareRuns { repo: self.repo.clone(), before: self.before, after: self.after })
    }
}

impl Render for CompareRunsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let (height, body) = if self.rows.is_empty() {
            let state = self.page_state(cx);
            let view = cx.weak_entity();
            let retry = std::rc::Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            });
            (EMPTY_LIST, state_box(self.account, &state, "Neither run has any jobs.", retry, cx))
        } else {
            let view = cx.entity();
            let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, cx))).size_full();
            let body = div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list));
            let job_h = f32::from(row_height(46., 38., cx));
            let step_h = f32::from(row_height(36., 32., cx));
            let total: f32 = self
                .rows
                .iter()
                .map(|r| match r {
                    Row::Job(_) => job_h,
                    Row::Step(_, _) => step_h,
                })
                .sum();
            (total, body.into_any_element())
        };
        div()
            .id("compare-runs-page")
            .key_context("Actions")
            .track_focus(&self.focus)
            .size_full()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .child(
                side_column(window)
                    .h_full()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(self.head(cx))
                    .child(list_box(HEAD + height, p).child(self.list_head(cx)).child(body)),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn stamp(secs: u32) -> String {
        format!("2026-12-23T00:{:02}:{:02}Z", secs / 60, secs % 60)
    }

    fn step(name: &str, status: &str, conclusion: Option<&str>, start: Option<u32>, end: Option<u32>) -> Step {
        Step {
            name: name.into(),
            status: status.into(),
            conclusion: conclusion.map(str::to_string),
            started_at: start.map(stamp),
            completed_at: end.map(stamp),
            ..Default::default()
        }
    }

    fn job(
        name: &str,
        status: &str,
        conclusion: Option<&str>,
        start: Option<u32>,
        end: Option<u32>,
        steps: Vec<Step>,
    ) -> Job {
        Job {
            name: name.into(),
            status: status.into(),
            conclusion: conclusion.map(str::to_string),
            started_at: start.map(stamp),
            completed_at: end.map(stamp),
            steps,
            ..Default::default()
        }
    }

    #[test]
    fn pairs_duplicate_names_in_order_and_sorts_slowest_first() {
        let before = vec![
            job(
                "build",
                "completed",
                Some("success"),
                Some(0),
                Some(30),
                vec![
                    step("run", "completed", Some("success"), Some(0), Some(10)),
                    step("run", "completed", Some("success"), Some(10), Some(30)),
                ],
            ),
            job("build", "completed", Some("success"), Some(0), Some(20), vec![]),
        ];
        let after = vec![
            job(
                "build",
                "completed",
                Some("success"),
                Some(0),
                Some(25),
                vec![
                    step("run", "completed", Some("success"), Some(0), Some(18)),
                    step("run", "completed", Some("success"), Some(18), Some(25)),
                ],
            ),
            job("build", "completed", Some("success"), Some(0), Some(45), vec![]),
        ];
        let compared = compare_jobs(&before, &after);
        assert_eq!(compared.len(), 2);
        // Second "build" slowed down by +25s, so it comes before the first (-5s).
        assert_eq!((compared[0].before, compared[0].after, compared[0].delta), (Some(20), Some(45), Some(25)));
        assert_eq!((compared[1].before, compared[1].after, compared[1].delta), (Some(30), Some(25), Some(-5)));
        // Inside the first "build", first "run" (+8s) comes before second "run" (-13s).
        assert_eq!(compared[1].steps.len(), 2);
        assert_eq!(compared[1].steps[0].delta, Some(8));
        assert_eq!(compared[1].steps[1].delta, Some(-13));
    }

    #[test]
    fn marks_new_gone_unfinished_and_changed_results() {
        let before = vec![
            job("lint", "completed", Some("success"), Some(0), Some(10), vec![]),
            job("removed", "completed", Some("success"), Some(0), Some(15), vec![]),
            job("still-going", "completed", Some("success"), Some(0), Some(20), vec![]),
        ];
        let after = vec![
            job("lint", "completed", Some("failure"), Some(0), Some(12), vec![]),
            job("added", "completed", Some("success"), Some(0), Some(5), vec![]),
            job("still-going", "in_progress", None, Some(0), None, vec![]),
        ];
        let compared = compare_jobs(&before, &after);
        // "lint" has a numeric delta (+2s), so it comes first; the rest have no delta.
        assert_eq!(compared[0].name, "lint");
        assert_eq!(compared[0].delta, Some(2));
        assert_eq!(compared[0].mark, Mark::Changed { from: "Success", to: "Failure" });

        let by_name = |name: &str| compared.iter().find(|j| j.name == name).unwrap();
        assert_eq!(by_name("removed").mark, Mark::Gone);
        assert_eq!(
            (by_name("removed").before, by_name("removed").after, by_name("removed").delta),
            (Some(15), None, None)
        );
        assert_eq!(by_name("added").mark, Mark::New);
        assert_eq!((by_name("added").before, by_name("added").after, by_name("added").delta), (None, Some(5), None));
        assert_eq!(by_name("still-going").mark, Mark::Changed { from: "Success", to: "In progress" });
        assert_eq!(
            (by_name("still-going").before, by_name("still-going").after, by_name("still-going").delta),
            (Some(20), None, None)
        );
    }

    #[test]
    fn finds_newest_older_finished_run() {
        let run = |id: u64, status: &str| WorkflowRun { id, status: status.into(), ..Default::default() };
        let runs = WorkflowRuns {
            total_count: 4,
            workflow_runs: vec![run(12, "completed"), run(10, "in_progress"), run(9, "completed"), run(4, "completed")],
        };
        assert_eq!(previous_run_id(&runs, 10), Some(9));
        assert_eq!(previous_run_id(&runs, 4), None);
    }
}
