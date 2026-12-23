//! One run: how it went, its jobs, what they said, and what they left behind.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use github::{
    actions::{Annotation, Artifact, Artifacts, Job, Jobs, PendingDeployment, WorkflowRun},
    models::Repository,
    run_graph::{self, Graph},
};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, Store};
use sync::{
    Action, Priority, Want,
    actions::{self as wants, RunChange},
    agents::{self, AgentChange},
    code,
};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, DropdownMenu, Input, InputState, Octicon,
    PopupMenuItem, Small, Spinner, Tooltip, WindowExt, color, octicon, time,
};

use super::{
    Find, Leave, Next, Previous, Refresh,
    failures::{self, FirstError},
    graph, later,
    log::Log,
    log_view::{LogEvent, LogView, Need},
    look, refusals, refused,
    runs::cause,
    seconds,
    tries::Tries,
    watched::{self, WatchedRun},
};
use crate::{
    Page, Route,
    bits::{counter, hstack, icon_button, leads_to, person, strong, vstack},
    code::{FRESH, format_bytes, short_sha, state_box},
    hub,
};

/// Jobs whose remarks are fetched. A run can have hundreds.
const ASK_ABOUT: usize = 30;
/// Seconds after a job in which its log may still be on its way.
const JUST_ENDED: i64 = 120;
/// Remarks shown on the summary.
const REMARKS: usize = 100;
/// Failed jobs whose first error is shown on the summary. Each needs its whole log.
const ERRORS: usize = 3;

enum Download {
    Running,
    Done(PathBuf),
    Failed(String),
}

pub struct RunPage {
    account: u64,
    repo: String,
    id: u64,
    attempt: Option<u64>,
    job: Option<u64>,
    /// The open job's name, to find it again when the run starts over.
    job_name: Option<String>,
    keys: HashSet<String>,
    repo_info: Option<Repository>,
    run: Option<WorkflowRun>,
    /// How many attempts there are.
    attempts: u64,
    jobs: Vec<Job>,
    /// How the jobs depend on each other, once the workflow file is here.
    graph: Option<Graph>,
    remarks: Vec<(String, Annotation)>,
    artifacts: Vec<Artifact>,
    pending: Vec<PendingDeployment>,
    /// Why jobs failed, by their id. `None` while the log is read, or if it says nothing.
    errors: HashMap<u64, Option<FirstError>>,
    comment: Entity<InputState>,
    downloads: HashMap<u64, Download>,
    refused: Vec<(OutboxEntry, RunChange)>,
    /// When the user asked to cancel. The run takes a while to stop.
    cancelling: bool,
    log: Entity<LogView>,
    /// How often each log was asked for, by the key of its [`Want`].
    tries: HashMap<String, Tries>,
    tick: Option<Task<()>>,
    asked: Instant,
    focus: FocusHandle,
}

/// All pages of a run's jobs, as far as they are here.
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

/// A name in the Downloads folder that isn't taken.
fn free_name(folder: PathBuf, name: &str) -> PathBuf {
    let name = name.replace(['/', ':', '\0'], "-");
    let name = name.trim_start_matches('.');
    let first = folder.join(format!("{name}.zip"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| folder.join(format!("{name} {n}.zip"))).find(|p| !p.exists()).unwrap_or(first)
}

impl RunPage {
    pub fn new(
        account: u64,
        repo: String,
        id: u64,
        attempt: Option<u64>,
        job: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Outbox(account) if *account == this.account => this.reload(cx),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        let log = cx.new(|cx| LogView::new(account, repo.clone(), window, cx));
        cx.subscribe(&log, |this, _, event: &LogEvent, cx| {
            if let (LogEvent::TryAgain(step), Some(job)) = (event, this.job) {
                this.tries.remove(&wants::step_log(&this.repo, job, *step).key());
            }
            this.feed_log(cx);
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            id,
            attempt,
            job,
            job_name: None,
            keys: HashSet::new(),
            repo_info: None,
            run: None,
            attempts: 1,
            jobs: vec![],
            graph: None,
            remarks: vec![],
            artifacts: vec![],
            pending: vec![],
            errors: HashMap::new(),
            comment: cx.new(|cx| InputState::new(window, cx).placeholder("Leave a comment (optional)")),
            downloads: HashMap::new(),
            refused: vec![],
            cancelling: false,
            log,
            tries: HashMap::new(),
            tick: None,
            asked: Instant::now(),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(4, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.asked = Instant::now();
        self.want(code::repository(&self.repo), FRESH, cx);
        self.want(wants::artifacts(&self.repo, self.id), max_age, cx);
        self.want(wants::pending_deployments(&self.repo, self.id), max_age, cx);
        self.want(wants::jobs(&self.repo, self.id, self.attempt), max_age, cx);
        self.want(wants::run(&self.repo, self.id, None), max_age, cx);
        if self.attempt.is_some() {
            self.want(wants::run(&self.repo, self.id, self.attempt), FRESH, cx);
        }
    }

    /// The workflow file as it was for this run. It never changes, so it's asked for once.
    fn read_graph(&mut self, store: &Store, cx: &App) {
        self.graph = None;
        let Some(run) = self.run.as_ref().filter(|r| r.path.starts_with(".github/")) else { return };
        let want = code::blob_raw(&self.repo, &run.head_sha, run.path.split('@').next().unwrap_or_default());
        let Some(page) = store.page(self.account, &want.key()).ok().flatten() else {
            if !self.keys.contains(&want.key()) {
                self.want(want, u64::MAX, cx);
            }
            return;
        };
        let Ok(file) = serde_saphyr::from_str::<serde_json::Value>(&page.body) else { return };
        let names: Vec<_> = self.jobs.iter().map(|j| j.name.clone()).collect();
        self.graph = Some(run_graph::layout(&run_graph::planned(&file), &names));
    }

    /// Looks for the first error of the jobs that failed, while the summary is open.
    fn find_errors(&mut self, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let failed = |j: &&Job| j.is_done() && j.conclusion.as_deref() == Some("failure");
        let failed: Vec<Job> = self.jobs.iter().filter(failed).take(ERRORS).cloned().collect();
        for job in failed.into_iter().filter(|j| !self.errors.contains_key(&j.id)).collect::<Vec<_>>() {
            let ended = job.completed_at.as_deref().and_then(time::parse);
            let fresh = ended.is_some_and(|at| time::now() - at < JUST_ENDED);
            let Some(text) = self.text(wants::log(&self.repo, job.id), fresh, cx) else { continue };
            let id = job.id;
            self.errors.insert(id, None);
            let read = cx.background_spawn(async move { failures::first_error(&Log::parse(text, &job.steps), &job) });
            cx.spawn(async move |this, cx| {
                let found = read.await;
                let _ = this.update(cx, |this, cx| {
                    this.errors.insert(id, found);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// What a finished job said never changes.
    fn ask_about_jobs(&mut self, cx: &App) {
        let mut done: Vec<_> = self.jobs.iter().filter(|j| j.is_done()).collect();
        done.sort_by_key(|j| j.conclusion.as_deref() != Some("failure"));
        let ids: Vec<u64> = done.iter().take(ASK_ABOUT).map(|j| j.id).collect();
        for id in ids {
            let want = wants::annotations(&self.repo, id);
            if !self.keys.contains(&want.key()) {
                self.want(want, u64::MAX, cx);
            }
        }
    }

    /// Hands the open job's log what is saved, and asks for what isn't: the whole log once the
    /// job is done, and before that what single steps printed.
    fn feed_log(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.open_job().cloned() else { return };
        let log = self.log.clone();
        match log.update(cx, |log, cx| log.show(&job, cx)) {
            Need::Nothing => {}
            Need::Whole => {
                let ended = job.completed_at.as_deref().and_then(time::parse);
                let fresh = ended.is_some_and(|at| time::now() - at < JUST_ENDED);
                if let Some(text) = self.text(wants::log(&self.repo, job.id), fresh, cx) {
                    log.update(cx, |log, cx| log.read_whole(text, cx));
                }
            }
            Need::Steps(steps) => {
                let mut pieces = vec![];
                for step in steps {
                    let want = wants::step_log(&self.repo, job.id, step);
                    let key = want.key();
                    if let Some(text) = self.text(want, true, cx) {
                        pieces.push((step, text));
                    }
                    let gone = self.tries.get(&key).is_some_and(Tries::is_over);
                    let why = gone.then(|| match self.log_error(&key, cx) {
                        Some(why) if !why.contains("not found") => format!("The output didn't load: {why}."),
                        _ => "GitHub doesn't have the output of this step yet.".into(),
                    });
                    log.update(cx, |log, cx| log.set_failed(step, why, cx));
                }
                if !pieces.is_empty() {
                    log.update(cx, |log, cx| log.read_steps(pieces, cx));
                }
            }
        }
    }

    fn log_error(&self, key: &str, cx: &App) -> Option<String> {
        hub(cx).read(cx).engine.page_state(self.account, key).error
    }

    /// A log, if it is saved. If not, asks for it, and if there's `hope`, a few times again: GitHub
    /// may need some seconds after a step or a job has ended.
    fn text(&mut self, want: Want, hope: bool, cx: &App) -> Option<String> {
        let key = want.key();
        if let Some(page) = hub(cx).read(cx).store.page(self.account, &key).ok().flatten() {
            self.tries.remove(&key);
            return Some(page.body);
        }
        let failed = self.log_error(&key, cx).is_some();
        if self.tries.entry(key).or_default().ask_now(failed, hope, Instant::now()) {
            // What a finished step or job said never changes.
            self.want(want, u64::MAX, cx);
        }
        None
    }

    fn open_job(&self) -> Option<&Job> {
        self.jobs.iter().find(|j| Some(j.id) == self.job)
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let (account, repo) = (self.account, self.repo.clone());
        self.repo_info = store.page_as(account, &code::repository(&repo).key()).ok().flatten();
        let latest: Option<WorkflowRun> =
            store.page_as(account, &wants::run(&repo, self.id, None).key()).ok().flatten();
        self.attempts = latest.as_ref().map_or(1, |r| r.run_attempt.max(1));
        self.run = match self.attempt {
            Some(_) => store.page_as(account, &wants::run(&repo, self.id, self.attempt).key()).ok().flatten(),
            None => latest,
        };
        if self.run.as_ref().is_some_and(WorkflowRun::is_done) {
            self.cancelling = false;
        }
        let jobs = saved_jobs(&store, account, &wants::jobs(&repo, self.id, self.attempt).key());
        if !jobs.is_empty() {
            self.jobs = jobs;
        }
        self.find_job(&store, cx);
        self.read_graph(&store, cx);
        let artifacts = store.page_as::<Artifacts>(account, &wants::artifacts(&repo, self.id).key()).ok().flatten();
        self.artifacts = artifacts.unwrap_or_default().artifacts;
        self.pending = store
            .page_as(account, &wants::pending_deployments(&repo, self.id).key())
            .ok()
            .flatten()
            .unwrap_or_default();
        self.ask_about_jobs(cx);
        self.remarks = self
            .jobs
            .iter()
            .filter(|j| j.is_done())
            .flat_map(|j| {
                let saved = store.list::<Annotation>(account, &wants::annotations(&repo, j.id).key()).ok().flatten();
                saved.unwrap_or_default().into_iter().map(|a| (j.name.clone(), a))
            })
            .collect();
        self.remarks.sort_by_key(|(_, a)| match a.annotation_level.as_str() {
            "failure" => 0,
            "warning" => 1,
            _ => 2,
        });
        self.feed_log(cx);
        self.find_errors(cx);
        let run = self.id;
        self.refused = refused(&store, account, &repo, |change| match change {
            RunChange::Rerun { run: id, .. }
            | RunChange::RerunJob { run: id, .. }
            | RunChange::Cancel { run: id, .. }
            | RunChange::Approve { run: id }
            | RunChange::Review { run: id, .. }
            | RunChange::DeleteRun { run: id }
            | RunChange::DeleteArtifact { run: id, .. } => *id == run,
            RunChange::Start { .. } | RunChange::Enable { .. } | RunChange::DeleteCache { .. } => false,
        });
        if self.refused.iter().any(|(_, change)| matches!(change, RunChange::Cancel { .. })) {
            self.cancelling = false;
        }
        cx.notify();
    }

    /// Keeps the same job open when a new attempt gives it another id, and finds the attempt
    /// of a job that isn't in the last one.
    fn find_job(&mut self, store: &Store, cx: &mut Context<Self>) {
        let Some(id) = self.job else { return };
        if let Some(job) = self.open_job() {
            self.job_name = Some(job.name.clone());
            return;
        }
        if self.jobs.is_empty() {
            return;
        }
        if let Some(name) = &self.job_name {
            self.job = self.jobs.iter().find(|j| j.name == *name).map(|j| j.id);
            return;
        }
        let want = wants::job(&self.repo, id);
        match store.page_as::<Job>(self.account, &want.key()).ok().flatten() {
            Some(job) if job.run_id == self.id && self.attempt != Some(job.run_attempt) => {
                self.attempt = Some(job.run_attempt);
                self.jobs.clear();
                self.ask(4, cx);
            }
            Some(_) => self.job = None,
            None if !self.keys.contains(&want.key()) => self.want(want, u64::MAX, cx),
            None => {}
        }
    }

    fn is_live(&self) -> bool {
        self.run.as_ref().is_some_and(|r| !r.is_done()) || self.jobs.iter().any(|j| !j.is_done())
    }

    /// While the run goes on: moves the clocks every second, and asks every five. Also asks
    /// again for a log that wasn't there yet.
    fn keep_fresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        let live = self.is_live();
        if self.tick.is_some() || !(live || self.tries.values().any(Tries::is_waiting)) {
            return;
        }
        let wait = if window.is_window_active() { 1 } else { 15 };
        self.tick = Some(later(Duration::from_secs(wait), cx, move |this, cx| {
            this.tick = None;
            if live && this.asked.elapsed() >= Duration::from_secs(5) {
                this.ask(3, cx);
            }
            if this.tries.values().any(Tries::is_waiting) {
                this.feed_log(cx);
                this.find_errors(cx);
            }
            cx.notify();
        }));
    }

    fn select(&mut self, job: Option<u64>, cx: &mut Context<Self>) {
        if self.job != job {
            self.job = job;
            self.job_name = None;
            self.reload(cx);
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let now = self.job.and_then(|id| self.jobs.iter().position(|j| j.id == id)).map_or(0, |i| i + 1);
        let next = now.saturating_add_signed(by).min(self.jobs.len());
        self.select(next.checked_sub(1).map(|i| self.jobs[i].id), cx);
    }

    fn set_attempt(&mut self, attempt: Option<u64>, cx: &mut Context<Self>) {
        self.attempt = attempt;
        (self.job, self.job_name) = (None, None);
        self.jobs.clear();
        self.reload(cx);
        self.ask(4, cx);
    }

    fn change(&mut self, change: RunChange, cx: &mut Context<Self>) {
        match change {
            RunChange::Cancel { .. } => self.cancelling = true,
            // The new attempt is the last one.
            RunChange::Rerun { .. } | RunChange::RerunJob { .. } => self.attempt = None,
            _ => {}
        }
        let _ = hub(cx).read(cx).engine.act(self.account, Action::Run { repo: self.repo.clone(), change });
        self.reload(cx);
    }

    fn as_watched(&self) -> WatchedRun {
        WatchedRun { account: self.account, repo: self.repo.clone(), run: self.id }
    }

    fn is_watched(&self, cx: &App) -> bool {
        watched::watched(&hub(cx).read(cx).store).contains(&self.as_watched())
    }

    fn can_write(&self) -> bool {
        self.repo_info.as_ref().is_some_and(|r| r.permissions.push && !r.archived)
    }

    fn review(&mut self, approve: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ours: Vec<_> = self.pending.iter().filter(|d| d.current_user_can_approve).collect();
        let environments: Vec<u64> = ours.iter().map(|d| d.environment.id).collect();
        let names = ours.iter().map(|d| d.environment.name.as_str()).collect::<Vec<_>>().join(", ");
        let (run, view) = (self.id, cx.weak_entity());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, environments) = (view.clone(), environments.clone());
            let (title, about, ok) = if approve {
                (format!("Deploy to {names}?"), "The jobs that wait for this start right away.", "Approve and deploy")
            } else {
                (format!("Reject the deployment to {names}?"), "The jobs that wait for this fail.", "Reject")
            };
            dialog
                .title(title)
                .description(about)
                .show_cancel(true)
                .ok_text(ok)
                .ok_variant(if approve { ButtonVariant::Primary } else { ButtonVariant::Danger })
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let comment = this.comment.read(cx).value().trim().to_string();
                        let environments = environments.clone();
                        this.change(RunChange::Review { run, environments, approve, comment }, cx);
                    });
                    true
                })
        });
    }

    fn delete_run(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (run, view) = (self.id, cx.weak_entity());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Delete this run?")
                .description("Its logs and artifacts go with it, for everyone. This can't be undone.")
                .show_cancel(true)
                .ok_text("Delete run")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.change(RunChange::DeleteRun { run }, cx);
                        let workflow = this.run.as_ref().map(|r| r.path.clone()).unwrap_or_default();
                        let workflow = workflow.rsplit('/').next().unwrap_or_default();
                        let list = Route::Actions {
                            repo: this.repo.clone(),
                            workflow: workflow.split('@').next().unwrap_or_default().into(),
                            query: String::new(),
                        };
                        let account = this.account;
                        // The run's page has nothing left to show.
                        cx.defer(move |cx| hub(cx).clone().update(cx, |h, cx| h.open(account, list, false, cx)));
                    });
                    true
                })
        });
    }

    /// Hands a failure to Copilot, after asking: it costs credits of the user's plan.
    fn fix_with_copilot(&self, prompt: String, window: &mut Window, cx: &mut Context<Self>) {
        let (account, repo) = (self.account, self.repo.clone());
        let base = self.run.as_ref().and_then(|r| r.head_branch.clone()).unwrap_or_default();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (repo, base, prompt) = (repo.clone(), base.clone(), prompt.clone());
            dialog
                .title("Ask Copilot to fix this?")
                .description(
                    "It gets the error above, works on GitHub and opens a pull request. This uses your plan's credits.",
                )
                .show_cancel(true)
                .ok_text("Ask Copilot")
                .ok_variant(ButtonVariant::Primary)
                .on_ok(move |_, _, cx| {
                    let (prompt, base) = (prompt.clone(), base.clone());
                    let change = AgentChange::Start { prompt, base, agent: None, model: None };
                    let _ = hub(cx).read(cx).engine.act(account, Action::Agent { repo: repo.clone(), change });
                    let tasks = Route::Agents { repo: Some(repo.clone()) };
                    cx.defer(move |cx| hub(cx).clone().update(cx, |h, cx| h.open(account, tasks, false, cx)));
                    true
                })
        });
    }

    fn error_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = cx.palette();
        let Some(run) = &self.run else { return vec![] };
        let copilot = hub(cx).read(cx).saved::<serde_json::Value>(self.account, &agents::copilot(&self.repo));
        let copilot = self.can_write() && copilot.is_some_and(|answer| agents::has_copilot(&answer));
        let found = self.jobs.iter().filter_map(|j| Some((j, self.errors.get(&j.id)?.as_ref()?)));
        let row = |(i, (job, error)): (usize, (&Job, &FirstError))| {
            let (id, last) = (job.id, error.lines.len().saturating_sub(1));
            let text = failures::as_markdown(run, job, error);
            let task = failures::as_task(run, job, error);
            let lines = error
                .lines
                .iter()
                .enumerate()
                .map(|(n, line)| div().when(n == last, |d| d.text_color(color(p.fg_danger))).child(line.clone()));
            vstack(8.)
                .px(px(16.))
                .py(px(12.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .child(
                    hstack(8.)
                        .flex_wrap()
                        .child(octicon(Octicon::XCircleFill, p.fg_danger))
                        .child(strong(job.name.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(60.))
                                .truncate()
                                .text_color(color(p.fg_muted))
                                .child(error.step.clone()),
                        )
                        .child(
                            Button::new(("copy-error", id))
                                .small()
                                .icon(Octicon::Copy)
                                .label("Copy for an issue")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                }),
                        )
                        .when(copilot, |d| {
                            d.child(
                                Button::new(("fix-error", id))
                                    .small()
                                    .icon(Octicon::Agent)
                                    .label("Fix with Copilot…")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.fix_with_copilot(task.clone(), window, cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new(("open-error", id))
                                .small()
                                .label("Open log")
                                .on_click(cx.listener(move |this, _, _, cx| this.select(Some(id), cx))),
                        ),
                )
                .child(
                    vstack(0.)
                        .p(px(12.))
                        .rounded(px(6.))
                        .bg(color(p.bg_muted))
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(12.))
                        .line_height(px(20.))
                        .children(lines),
                )
                .into_any_element()
        };
        found.enumerate().map(row).collect()
    }

    fn delete_artifact(&self, artifact: &Artifact, window: &mut Window, cx: &mut Context<Self>) {
        let (run, id, name, view) = (self.id, artifact.id, artifact.name.clone(), cx.weak_entity());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(format!("Delete {name}?"))
                .description("It is deleted from GitHub for everyone and can't be brought back.")
                .show_cancel(true)
                .ok_text("Delete artifact")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ =
                        view.update(cx, |this, cx| this.change(RunChange::DeleteArtifact { run, artifact: id }, cx));
                    true
                })
        });
    }

    fn download(&mut self, artifact: &Artifact, cx: &mut Context<Self>) {
        let Some(home) = std::env::home_dir() else { return };
        let to = free_name(home.join("Downloads"), &artifact.name);
        let answer = hub(cx).read(cx).engine.download_artifact(self.account, &self.repo, artifact.id, to);
        let id = artifact.id;
        self.downloads.insert(id, Download::Running);
        cx.spawn(async move |this, cx| {
            let result = answer.recv().await.unwrap_or_else(|_| Err("the download stopped".into()));
            let _ = this.update(cx, |this, cx| {
                this.downloads.insert(id, result.map_or_else(Download::Failed, Download::Done));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // Drawing

    fn link(&self, id: impl Into<ElementId>, text: String, route: Route, cx: &App) -> Stateful<Div> {
        let account = self.account;
        div()
            .id(id)
            .role(Role::Link)
            .aria_label(text.clone())
            .cursor_pointer()
            .text_color(color(cx.palette().fg_link))
            .hover(|s| s.underline())
            .on_click(move |e, _, cx| {
                let route = route.clone();
                hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().platform, cx));
            })
            .child(text)
    }

    fn head(&self, run: &WorkflowRun, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let (icon, tint, _) = look(&run.status, run.conclusion.as_deref(), p);
        let list = Route::Actions {
            repo: self.repo.clone(),
            workflow: run.path.rsplit('/').next().unwrap_or_default().split('@').next().unwrap_or_default().into(),
            query: String::new(),
        };
        let writable = self.can_write();
        let done = run.is_done();
        let id = self.id;
        let attempt_menu = (self.attempts > 1).then(|| {
            let (view, last) = (cx.weak_entity(), self.attempts);
            let now = self.attempt.unwrap_or(last);
            Button::new("attempt")
                .small()
                .label(if now == last { format!("Latest attempt #{now}") } else { format!("Attempt #{now}") })
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for n in (1..=last).rev().take(20) {
                        let view = view.clone();
                        let item = PopupMenuItem::new(format!("Attempt #{n}")).checked(n == now);
                        menu = menu.item(item.on_click(move |_, _, cx| {
                            let attempt = (n != last).then_some(n);
                            let _ = view.update(cx, |this, cx| this.set_attempt(attempt, cx));
                        }));
                    }
                    menu
                })
        });
        let rerun = (writable && done && self.attempt.is_none()).then(|| {
            let view = cx.weak_entity();
            let any_failed = self.jobs.iter().any(|j| !matches!(j.conclusion.as_deref(), Some("success" | "skipped")));
            Button::new("rerun").small().label("Re-run jobs").dropdown_caret(true).dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, failed_only: bool, debug: bool| {
                    let view = view.clone();
                    PopupMenuItem::new(label).disabled(failed_only && !any_failed).on_click(move |_, _, cx| {
                        let change = RunChange::Rerun { run: id, failed_only, debug };
                        let _ = view.update(cx, |this, cx| this.change(change, cx));
                    })
                };
                menu.item(item("Re-run all jobs", false, false))
                    .item(item("Re-run failed jobs", true, false))
                    .separator()
                    .item(item("Re-run all jobs with debug logging", false, true))
                    .item(item("Re-run failed jobs with debug logging", true, true))
            })
        });
        let cancel = (writable && !done && self.attempt.is_none()).then(|| {
            hstack(6.)
                .child(
                    Button::new("cancel-run")
                        .small()
                        .label(if self.cancelling { "Cancelling…" } else { "Cancel run" })
                        .disabled(self.cancelling)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change(RunChange::Cancel { run: id, force: false }, cx);
                        })),
                )
                .when(self.cancelling, |d| {
                    d.child(
                        Button::new("force-cancel")
                            .small()
                            .ghost()
                            .label("Force cancel")
                            .tooltip("Also stops jobs that insist on finishing")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(RunChange::Cancel { run: id, force: true }, cx);
                            })),
                    )
                })
        });
        let alert = (!done && self.attempt.is_none()).then(|| {
            let on = self.is_watched(cx);
            Button::new("alert-me")
                .small()
                .icon(if on { Octicon::BellFill } else { Octicon::Bell })
                .label(if on { "You'll be told" } else { "Tell me when it ends" })
                .tooltip(if on { "Click to not be told" } else { "Shows an alert on this Mac" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    watched::watch(&hub(cx).read(cx).store, &this.as_watched(), !on);
                    cx.notify();
                }))
        });
        let delete = (writable && done).then(|| {
            icon_button("delete-run", Octicon::Trash, "Delete run", p)
                .tooltip(|w, cx| Tooltip::new("Delete run").build(w, cx))
                .on_click(cx.listener(|this, _, window, cx| this.delete_run(window, cx)))
        });
        let web = run.html_url.clone();
        vstack(4.)
            .flex_none()
            .px(px(24.))
            .pt(px(12.))
            .pb(px(16.))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(
                hstack(4.)
                    .text_size(px(12.))
                    .child(octicon(Octicon::ArrowLeft, p.fg_muted).size(px(12.)))
                    .child(self.link("run-workflow", run.name.clone(), list, cx)),
            )
            .child(
                hstack(8.)
                    .child(octicon(icon, tint).size(px(20.)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(20.))
                            .line_height(px(32.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(run.display_title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(20.))
                            .line_height(px(32.))
                            .text_color(color(p.fg_muted))
                            .child(format!("#{}", run.run_number)),
                    )
                    .child(div().flex_1())
                    .children(attempt_menu)
                    .children(alert)
                    .children(rerun)
                    .children(cancel)
                    .children(delete)
                    .child(
                        icon_button("run-web", Octicon::LinkExternal, "Open in browser", p)
                            .tooltip(|w, cx| Tooltip::new("Open in browser").build(w, cx))
                            .on_click(move |_, _, cx| crate::leave(&web, crate::Gap::SamePage, cx)),
                    ),
            )
    }

    fn sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let entry = |id: ElementId, icon: AnyElement, name: String, job: Option<u64>, cx: &mut Context<Self>| {
            let active = self.job == job;
            hstack(8.)
                .id(id)
                .role(Role::Tab)
                .aria_label(name.clone())
                .aria_selected(active)
                .min_h(px(32.))
                .px(px(8.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(active, |d| d.bg(color(p.control_transparent_bg_selected)).font_weight(FontWeight::SEMIBOLD))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(cx.listener(move |this, _, _, cx| this.select(job, cx)))
                .child(icon)
                .child(div().flex_1().min_w_0().truncate().child(name))
        };
        let home = octicon(Octicon::Home, p.fg_muted).into_any_element();
        let summary = entry("summary".into(), home, "Summary".into(), None, cx);
        let jobs: Vec<_> = self
            .jobs
            .iter()
            .map(|job| {
                let (icon, tint, _) = look(&job.status, job.conclusion.as_deref(), p);
                let icon = octicon(icon, tint).into_any_element();
                entry(("job", job.id).into(), icon, job.name.clone(), Some(job.id), cx)
            })
            .collect();
        let file = self.run.as_ref().filter(|r| r.path.starts_with(".github/")).map(|run| {
            let path = run.path.split('@').next().unwrap_or_default().to_string();
            let route = Route::Code { repo: self.repo.clone(), rev: run.head_sha.clone(), path };
            let link = self.link("run-file", "Workflow file".into(), route, cx);
            hstack(8.).h(px(32.)).px(px(8.)).child(octicon(Octicon::FileCode, p.fg_muted)).child(link)
        });
        let label = |text: &'static str| {
            let look = div().px(px(8.)).pt(px(12.)).pb(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD);
            look.text_color(color(p.fg_muted)).child(text)
        };
        div()
            .id("run-jobs")
            .flex_none()
            .w(px(if window.viewport_size().width >= px(1012.) { 280. } else { 216. }))
            .h_full()
            .overflow_y_scroll()
            .p(px(16.))
            .border_r_1()
            .border_color(color(p.border_default))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(summary)
            .child(label("Jobs"))
            .children(jobs)
            .when(file.is_some(), |d| d.child(label("Run details")))
            .children(file)
    }

    fn card(&self, title: String, count: Option<usize>, cx: &App) -> Div {
        let p = cx.palette();
        let head = hstack(8.)
            .px(px(16.))
            .h(px(40.))
            .bg(color(p.bg_muted))
            .rounded_t(px(6.))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(strong(title))
            .children(count.map(|n| counter(n, p)));
        div().flex_none().rounded(px(6.)).border_1().border_color(color(p.border_default)).child(head)
    }

    fn facts(&self, run: &WorkflowRun, cx: &App) -> impl IntoElement {
        let p = cx.palette();
        let (_, _, state) = look(&run.status, run.conclusion.as_deref(), p);
        let now = time::now();
        let started = run.run_started_at.as_deref().unwrap_or(&run.created_at);
        let took = seconds(Some(started), Some(&run.updated_at), run.is_done()).map_or("–".into(), time::took);
        let fact = |label: String, value: AnyElement| {
            vstack(4.)
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(label))
                .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(value))
        };
        let who = run.triggering_actor.as_ref().or(run.actor.as_ref());
        let commit = Route::Commit { repo: self.repo.clone(), sha: run.head_sha.clone() };
        let pull = run.pull_requests.first().map(|pull| {
            let route = Route::pull(&self.repo, pull.number);
            self.link("run-pull", format!("#{}", pull.number), route, cx)
        });
        let branch = run.head_branch.clone().map(|branch| {
            let route = Route::Code { repo: self.repo.clone(), rev: branch.clone(), path: String::new() };
            self.link("run-branch", branch, route, cx).min_w_0().truncate()
        });
        hstack(32.)
            .flex_none()
            .items_start()
            .p(px(16.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .child(
                vstack(6.)
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!(
                        "{} · {}",
                        cause(run),
                        time::ago(started, now)
                    )))
                    .child(
                        hstack(8.)
                            .children(who.map(|u| person(self.account, u, cx)))
                            .children(pull)
                            .child(
                                hstack(4.)
                                    .font_family(cx.look().code_font.clone())
                                    .text_size(px(12.))
                                    .child(octicon(Octicon::GitCommit, p.fg_muted))
                                    .child(self.link("run-commit", short_sha(&run.head_sha).to_string(), commit, cx)),
                            )
                            .children(branch),
                    ),
            )
            .child(fact("Status".into(), div().child(state).into_any_element()))
            .child(fact("Total duration".into(), div().child(took).into_any_element()))
            .child(fact("Artifacts".into(), div().child(self.artifacts.len().to_string()).into_any_element()))
    }

    fn waiting(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = cx.palette();
        let boxed = |d: Div| {
            d.flex_none()
                .p(px(16.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_attention_muted))
                .bg(color(p.bg_attention_muted))
        };
        let run = self.run.as_ref()?;
        if run.conclusion.as_deref() == Some("action_required") {
            let id = self.id;
            let about = "Someone new to this project started this. Look at what they changed before it runs.";
            return Some(
                boxed(hstack(12.))
                    .child(octicon(Octicon::Alert, p.fg_attention))
                    .child(vstack(2.).flex_1().min_w_0().child(strong("This run needs approval")).child(about))
                    .when(self.can_write(), |d| {
                        d.child(Button::new("approve-run").small().label("Approve and run").on_click(
                            cx.listener(move |this, _, _, cx| this.change(RunChange::Approve { run: id }, cx)),
                        ))
                    })
                    .into_any_element(),
            );
        }
        if self.pending.is_empty() || run.is_done() {
            return None;
        }
        let ours = self.pending.iter().any(|d| d.current_user_can_approve);
        let rows = self.pending.iter().map(|d| {
            let names: Vec<_> =
                d.reviewers.iter().filter_map(|r| r.reviewer.login.clone().or(r.reviewer.name.clone())).collect();
            let mut why = if names.is_empty() { String::new() } else { format!("Reviewers: {}", names.join(", ")) };
            if d.wait_timer > 0 {
                why = format!("{why} Waits {} minutes.", d.wait_timer);
            }
            hstack(8.)
                .child(octicon(Octicon::Rocket, p.fg_attention))
                .child(strong(format!("{} is waiting for a review", d.environment.name)))
                .child(div().text_color(color(p.fg_muted)).child(why))
        });
        Some(
            boxed(vstack(12.))
                .children(rows)
                .when(ours, |d| {
                    d.child(
                        hstack(8.)
                            .child(
                                div()
                                    .flex_1()
                                    .max_w(px(420.))
                                    .child(Input::new(&self.comment).small().aria_label("Comment on this deployment")),
                            )
                            .child(
                                Button::new("deploy-approve")
                                    .small()
                                    .primary()
                                    .label("Approve and deploy…")
                                    .on_click(cx.listener(|this, _, window, cx| this.review(true, window, cx))),
                            )
                            .child(
                                Button::new("deploy-reject")
                                    .small()
                                    .danger()
                                    .label("Reject…")
                                    .on_click(cx.listener(|this, _, window, cx| this.review(false, window, cx))),
                            ),
                    )
                })
                .into_any_element(),
        )
    }

    fn job_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = cx.palette();
        let row =
            |(i, job): (usize, &Job)| {
                let (icon, tint, state) = look(&job.status, job.conclusion.as_deref(), p);
                // The step to look at: what failed, or what is being done.
                let step = job.steps.iter().find(|s| match job.conclusion.as_deref() {
                    Some("failure") => s.conclusion.as_deref() == Some("failure"),
                    None => s.status == "in_progress",
                    _ => false,
                });
                let detail = step.map_or(state.to_string(), |s| s.name.clone());
                let took = seconds(job.started_at.as_deref(), job.completed_at.as_deref(), job.is_done())
                    .filter(|_| job.status != "queued" && job.conclusion.as_deref() != Some("skipped"));
                let id = job.id;
                hstack(10.)
                    .id(("job-row", id))
                    .role(Role::Link)
                    .aria_label(format!("{}: {state}", job.name))
                    .h(px(40.))
                    .px(px(16.))
                    .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select(Some(id), cx)))
                    .child(octicon(icon, tint))
                    .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(job.name.clone()))
                    .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).child(detail))
                    .children(took.map(|s| {
                        div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(time::took(s))
                    }))
                    .into_any_element()
            };
        self.jobs.iter().enumerate().map(row).collect()
    }

    fn remark_rows(&self, cx: &App) -> Vec<AnyElement> {
        let p = cx.palette();
        let sha = self.run.as_ref().map(|r| r.head_sha.clone()).unwrap_or_default();
        let row = |(i, (job, remark)): (usize, &(String, Annotation))| {
            let (icon, tint) = match remark.annotation_level.as_str() {
                "failure" => (Octicon::XCircleFill, p.fg_danger),
                "warning" => (Octicon::Alert, p.fg_attention),
                _ => (Octicon::Info, p.fg_note),
            };
            let place = remark.file().map(|file| {
                let line = remark.start_line.max(1) as usize;
                let route = Route::Lines {
                    repo: self.repo.clone(),
                    rev: sha.clone(),
                    path: file.to_string(),
                    from: line,
                    to: line,
                };
                self.link(("remark-file", i), format!("{file}:{}", remark.start_line), route, cx).text_size(px(12.))
            });
            hstack(10.)
                .items_start()
                .px(px(16.))
                .py(px(10.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .child(div().pt(px(2.)).child(octicon(icon, tint)))
                .child(
                    vstack(2.)
                        .flex_1()
                        .min_w_0()
                        .child(strong(remark.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| job.clone())))
                        .child(div().text_color(color(p.fg_muted)).child(remark.message.clone()))
                        .children(place),
                )
                .into_any_element()
        };
        self.remarks.iter().take(REMARKS).enumerate().map(row).collect()
    }

    fn artifact_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = cx.palette();
        let writable = self.can_write();
        let row =
            |(i, artifact): (usize, &Artifact)| {
                let (get, delete, id) = (artifact.clone(), artifact.clone(), artifact.id);
                let state: AnyElement = match self.downloads.get(&id) {
                    _ if artifact.expired => div().text_color(color(p.fg_muted)).child("Expired").into_any_element(),
                    Some(Download::Running) => Spinner::new().small().into_any_element(),
                    Some(Download::Done(path)) => {
                        let path = path.clone();
                        Button::new(("artifact-show", id))
                            .small()
                            .label("Show in Finder")
                            .on_click(move |_, _, cx| cx.reveal_path(&path))
                            .into_any_element()
                    }
                    other => hstack(8.)
                        .child(leads_to(
                            icon_button(("artifact-look", id), Octicon::Eye, "Look inside", p)
                                .tooltip(|w, cx| Tooltip::new("Look inside").build(w, cx)),
                            self.account,
                            Route::Artifact { repo: self.repo.clone(), run: self.id, id },
                        ))
                        .children(match other {
                            Some(Download::Failed(why)) => {
                                Some(div().text_size(px(12.)).text_color(color(p.fg_danger)).child(why.clone()))
                            }
                            _ => None,
                        })
                        .child(
                            icon_button(("artifact-get", id), Octicon::Download, "Download", p)
                                .tooltip(|w, cx| Tooltip::new("Save to Downloads").build(w, cx))
                                .on_click(cx.listener(move |this, _, _, cx| this.download(&get, cx))),
                        )
                        .into_any_element(),
                };
                let kept = artifact.expires_at.as_deref().and_then(time::day);
                hstack(10.)
                    .h(px(44.))
                    .px(px(16.))
                    .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                    .child(octicon(Octicon::Package, p.fg_muted))
                    .child(div().flex_1().min_w_0().truncate().child(artifact.name.clone()))
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(match kept {
                        Some(day) if !artifact.expired => {
                            format!("{} · until {day}", format_bytes(artifact.size_in_bytes))
                        }
                        _ => format_bytes(artifact.size_in_bytes),
                    }))
                    .child(state)
                    .when(writable, |d| {
                        d.child(icon_button(("artifact-delete", id), Octicon::Trash, "Delete artifact", p).on_click(
                            cx.listener(move |this, _, window, cx| this.delete_artifact(&delete, window, cx)),
                        ))
                    })
                    .into_any_element()
            };
        self.artifacts.iter().enumerate().map(row).collect()
    }

    fn summary(&self, run: &WorkflowRun, cx: &mut Context<Self>) -> AnyElement {
        let mut parts = vec![self.facts(run, cx).into_any_element()];
        parts.extend(self.waiting(cx));
        let errors = self.error_rows(cx);
        if !errors.is_empty() {
            parts.push(self.card("What went wrong first".into(), None, cx).children(errors).into_any_element());
        }
        // A single job needs no picture.
        if let Some(graph) = self.graph.as_ref().filter(|g| g.stages.len() > 1 && !self.jobs.is_empty()) {
            let view = cx.weak_entity();
            let open = move |id, cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.select(Some(id), cx));
            };
            parts.push(graph::draw(graph, &self.jobs, open, cx));
        }
        if !self.jobs.is_empty() {
            let rows = self.job_rows(cx);
            parts.push(self.card("Jobs".into(), Some(self.jobs.len()), cx).children(rows).into_any_element());
        }
        if !self.remarks.is_empty() {
            let count = |level: &str| self.remarks.iter().filter(|(_, a)| a.annotation_level == level).count();
            let part = |n: usize, one: &str| match n {
                0 => None,
                1 => Some(format!("1 {one}")),
                n => Some(format!("{n} {one}s")),
            };
            let (errors, warnings) = (count("failure"), count("warning"));
            let words = [
                part(errors, "error"),
                part(warnings, "warning"),
                part(self.remarks.len() - errors - warnings, "notice"),
            ];
            let words = words.into_iter().flatten().collect::<Vec<_>>().join(", ");
            let rows = self.remark_rows(cx);
            parts.push(self.card(format!("Annotations: {words}"), None, cx).children(rows).into_any_element());
        }
        if !self.artifacts.is_empty() {
            let rows = self.artifact_rows(cx);
            let count = Some(self.artifacts.len());
            parts.push(self.card("Artifacts".into(), count, cx).children(rows).into_any_element());
        }
        div()
            .id("run-summary")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(parts)
            .into_any_element()
    }

    fn job_view(&self, job: &Job, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let (icon, tint, state) = look(&job.status, job.conclusion.as_deref(), p);
        let took = seconds(job.started_at.as_deref(), job.completed_at.as_deref(), job.is_done()).map(time::took);
        let when = job.completed_at.as_deref().map(|at| time::ago(at, time::now()));
        let about = match (&when, &took) {
            _ if job.status == "queued" => match job.labels.join(", ") {
                labels if labels.is_empty() => "Waiting for a runner".to_string(),
                labels => format!("Waiting for a runner with {labels}"),
            },
            (Some(when), Some(took)) => format!("{state} {when} in {took}"),
            (_, Some(took)) => format!("{state} for {took}"),
            _ => state.to_string(),
        };
        let (run, id) = (self.id, job.id);
        let rerun = (self.can_write()
            && job.is_done()
            && self.attempt.is_none()
            && self.run.as_ref().is_some_and(WorkflowRun::is_done))
        .then(|| {
            Button::new("rerun-job").small().icon(Octicon::Sync).label("Re-run job").on_click(
                cx.listener(move |this, _, _, cx| this.change(RunChange::RerunJob { run, job: id, debug: false }, cx)),
            )
        });
        let key = wants::log(&self.repo, id).key();
        let page = hub(cx).read(cx).engine.page_state(self.account, &key);
        let over = job.is_done() && self.tries.get(&key).is_some_and(Tries::is_over);
        let note = over.then(|| match page.error {
            Some(why) if !why.contains("not found") => format!("The log didn't load: {why}."),
            _ => "This log is gone. GitHub keeps logs for a limited time, usually 90 days.".into(),
        });
        vstack(0.)
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                hstack(8.)
                    .flex_none()
                    .px(px(16.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(octicon(icon, tint))
                    .child(
                        vstack(0.)
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(job.name.clone()))
                            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(about)),
                    )
                    .when(page.loading, |d| d.child(Spinner::new().small()))
                    .children(rerun),
            )
            .children(note.map(|note| {
                hstack(8.)
                    .flex_none()
                    .px(px(16.))
                    .py(px(8.))
                    .bg(color(p.bg_muted))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(octicon(Octicon::Info, p.fg_muted))
                    .child(div().flex_1().min_w_0().child(note))
                    .child(Button::new("log-retry").xsmall().label("Try again").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.tries.remove(&key);
                            this.feed_log(cx);
                            cx.notify();
                        },
                    )))
            }))
            .child(self.log.clone())
            .into_any_element()
    }
}

impl Focusable for RunPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for RunPage {
    fn title(&self, _: &App) -> SharedString {
        match &self.run {
            Some(run) => run.display_title.clone().into(),
            None => format!("Run {}", self.id).into(),
        }
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Actions", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        let p = cx.palette();
        match &self.run {
            Some(run) => {
                let (icon, tint, _) = look(&run.status, run.conclusion.as_deref(), p);
                (icon, tint)
            }
            None => (Octicon::Play, p.fg_muted),
        }
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Run { repo: self.repo.clone(), id: self.id, attempt: self.attempt, job: self.job })
    }
}

impl Render for RunPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_fresh(window, cx);
        let p = cx.palette();
        let page = div()
            .id("run-page")
            .key_context("Actions")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                if this.job.is_some() {
                    this.log.clone().update(cx, |log, cx| log.focus_find(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)));
        let Some(run) = self.run.clone() else {
            let key = wants::run(&self.repo, self.id, self.attempt).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            let retry = std::rc::Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            });
            return page.child(state_box(self.account, &state, "This run isn't here.", retry, cx));
        };
        let main = match self.open_job().cloned() {
            Some(job) => self.job_view(&job, cx),
            None => self.summary(&run, cx),
        };
        page.child(self.head(&run, cx))
            .children(refusals(&self.refused, cx).map(|d| d.flex_none().px(px(24.)).py(px(8.))))
            .child(div().flex().flex_1().min_h_0().child(self.sidebar(window, cx)).child(main))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn downloads_never_replace_a_file_or_leave_the_folder() {
        let dir = std::env::temp_dir().join(format!("oxel-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_name(dir.clone(), "app"), dir.join("app.zip"));
        std::fs::write(dir.join("app.zip"), "").unwrap();
        std::fs::write(dir.join("app 2.zip"), "").unwrap();
        assert_eq!(free_name(dir.clone(), "app"), dir.join("app 3.zip"));
        assert_eq!(free_name(dir.clone(), "../../x:y"), dir.join("-..-x-y.zip"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
