//! One task of Copilot's agent: what it was asked, how it went, and what it wrote meanwhile.

use std::{collections::HashSet, ops::Range, rc::Rc, time::Duration};

use github::agents::{Session, Task as Work, TaskPull, TaskPulls, is_busy};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority, Want,
    agents::{self as wants, LogNews},
};
use ui::{ActiveLook, Button, Octicon, RichText, Scrollbar, Small, Spinner, color, octicon, time};

use super::{
    Leave, Refresh, later,
    log::{Part, parts},
    look, model_name, pull_chip,
};
use crate::{
    Page, Route,
    bits::{heading, hstack, leads_to, page_row, strong, tag, vstack},
    code::state_box,
    hub, refused,
};

/// A page that nobody looks at for this long stops listening to the log.
const OUT_OF_SIGHT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Head,
    Session(usize),
    LogHead,
    Part(usize),
    /// What is at the end of the log: still coming, stopped, or why there is none.
    End,
}

#[derive(Debug, Clone, PartialEq)]
enum Reading {
    /// Nobody asked for it yet.
    Not,
    /// More may come.
    On,
    Stopped,
    Done,
    Failed(String),
}

pub struct TaskPage {
    account: u64,
    repo: String,
    id: String,
    keys: HashSet<String>,
    task: Option<Work>,
    pull: Option<TaskPull>,
    /// The session whose log shows. `None` is the last one.
    session: Option<String>,
    lines: Vec<String>,
    parts: Vec<Part>,
    /// Steps whose output shows, by their place.
    open: HashSet<usize>,
    reading: Reading,
    listening: Option<Task<()>>,
    rows: Vec<Row>,
    list: ListState,
    tick: Option<Task<()>>,
    /// Ends the listening if the page isn't drawn again soon.
    rest: Option<Task<()>>,
    /// Stopped by itself, so it goes on by itself.
    resting: bool,
    focus: FocusHandle,
}

impl TaskPage {
    pub fn new(account: u64, repo: String, id: String, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Status(account) if *account == this.account || *account == 0 => {
                this.read_log(cx);
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            id,
            keys: HashSet::new(),
            task: None,
            pull: None,
            session: None,
            lines: vec![],
            parts: vec![],
            open: HashSet::new(),
            reading: Reading::Not,
            listening: None,
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(800.)),
            tick: None,
            rest: None,
            resting: false,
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
        self.want(wants::task(&self.repo, &self.id), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let saved = store.page_as::<Work>(self.account, &wants::task(&self.repo, &self.id).key());
        self.task = saved.ok().flatten().or(self.task.take());
        if self.repo.is_empty()
            && let Some(repo) = self.task.as_ref().and_then(Work::repo)
        {
            self.repo = repo;
        }
        if let Some(id) = self.task.as_ref().and_then(Work::pull) {
            let want = wants::pulls(&[id]);
            let found = store.page_as::<TaskPulls>(self.account, &want.key()).ok().flatten().unwrap_or_default();
            self.pull = found.nodes.into_iter().flatten().next().or(self.pull.take());
            self.want(want, 30, cx);
        }
        self.read_log(cx);
        self.lay_out();
        cx.notify();
    }

    fn sessions(&self) -> &[Session] {
        self.task.as_ref().map_or(&[], |t| &t.sessions)
    }

    /// The session whose log shows.
    fn current(&self) -> Option<&Session> {
        let all = self.sessions();
        self.session.as_ref().and_then(|id| all.iter().find(|s| s.id == *id)).or(all.last())
    }

    // The log

    /// Whether `gh` can show the log, or what would help. `None` while Oxel still looks for it.
    fn helper(&self, cx: &App) -> Option<Result<(), String>> {
        let engine = &hub(cx).read(cx).engine;
        match engine.gh() {
            sync::GhInfo::Off => Some(Err("gh is switched off in Oxel's settings".into())),
            _ => engine.gh_for(self.account),
        }
    }

    /// Starts to read the log, once there is a session and something to read it with.
    fn read_log(&mut self, cx: &mut Context<Self>) {
        let Some((session, busy)) = self.current().map(|s| (s.id.clone(), is_busy(&s.state))) else { return };
        if self.reading != Reading::Not || session.is_empty() || self.helper(cx) != Some(Ok(())) {
            return;
        }
        let news = hub(cx).read(cx).engine.agent_log(self.account, &session, busy);
        self.lines.clear();
        self.reading = Reading::On;
        self.listening = Some(cx.spawn(async move |this, cx| {
            while let Ok(news) = news.recv().await {
                let done = matches!(news, LogNews::End(_));
                let told = this.update(cx, |this, cx| {
                    match news {
                        LogNews::Lines(more) => {
                            this.lines.extend(more);
                            // The log knows sooner than the timer that Copilot began, or is done.
                            if this.task.as_ref().is_some_and(|t| t.state == "queued") {
                                this.ask(5, cx);
                            }
                        }
                        LogNews::End(Ok(())) => {
                            this.reading = Reading::Done;
                            if this.task.as_ref().is_some_and(Work::is_busy) {
                                this.ask(0, cx);
                            }
                        }
                        LogNews::End(Err(why)) => this.reading = Reading::Failed(why),
                    }
                    this.show_log(cx);
                });
                if done || told.is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn show_log(&mut self, cx: &mut Context<Self>) {
        let new = parts(&self.lines);
        // A piece at the end may have grown since it was measured.
        let same = self.parts.iter().zip(&new).take_while(|(a, b)| a == b).count();
        if same < self.parts.len()
            && let Some(row) = self.rows.iter().position(|r| matches!(r, Row::Part(i) if *i >= same))
        {
            self.list.remeasure_items(row..self.rows.len());
        }
        self.parts = new;
        self.lay_out();
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        // Dropping the receiver ends `gh`.
        self.listening = None;
        self.reading = Reading::Stopped;
        self.list.set_follow_mode(FollowMode::Normal);
        cx.notify();
    }

    /// Reads it from the start again, which is the only way `gh` has.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        self.reading = Reading::Not;
        self.read_log(cx);
        self.lay_out();
        cx.notify();
    }

    fn choose(&mut self, session: String, cx: &mut Context<Self>) {
        if self.current().is_some_and(|s| s.id == session) {
            return;
        }
        self.session = Some(session);
        (self.listening, self.reading) = (None, Reading::Not);
        self.lines.clear();
        self.parts.clear();
        self.open.clear();
        self.read_log(cx);
        self.lay_out();
        cx.notify();
    }

    /// Works out the rows, and tells the list about those that differ.
    fn lay_out(&mut self) {
        let mut rows = vec![];
        if self.task.is_some() {
            rows.push(Row::Head);
            rows.extend((0..self.sessions().len()).map(Row::Session));
            rows.push(Row::LogHead);
            rows.extend(self.parts.iter().enumerate().filter(|(_, part)| self.shows(part)).map(|(i, _)| Row::Part(i)));
            rows.push(Row::End);
        }
        let same = self.rows.iter().zip(&rows).take_while(|(a, b)| a == b).count();
        let room = self.rows.len().min(rows.len()) - same;
        let tail = self.rows.iter().rev().zip(rows.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
        let gone: Range<usize> = same..self.rows.len() - tail;
        let new = rows.len() - tail - same;
        if !gone.is_empty() || new > 0 {
            self.list.splice(gone, new);
        }
        self.rows = rows;
    }

    fn shows(&self, part: &Part) -> bool {
        match part {
            Part::Code { step: Some(step), .. } => self.open.contains(step),
            _ => true,
        }
    }

    fn toggle(&mut self, step: usize, cx: &mut Context<Self>) {
        if !self.open.remove(&step) {
            self.open.insert(step);
        }
        self.list.set_follow_mode(FollowMode::Normal);
        self.lay_out();
        cx.notify();
    }

    fn keep_fresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.rest = Some(later(OUT_OF_SIGHT, cx, |this, _| {
            if this.reading == Reading::On {
                (this.listening, this.reading, this.resting) = (None, Reading::Not, true);
            }
        }));
        if std::mem::take(&mut self.resting) {
            // Not while drawing.
            let this = cx.weak_entity();
            cx.defer(move |cx| drop(this.update(cx, |this, cx| this.read_log(cx))));
        }
        if self.tick.is_some() {
            return;
        }
        let busy = self.task.as_ref().is_none_or(Work::is_busy);
        let wait = match (window.is_window_active(), busy) {
            (true, true) => 10,
            (_, true) => 30,
            _ => 60,
        };
        self.tick = Some(later(Duration::from_secs(wait), cx, |this, cx| {
            this.tick = None;
            this.ask(2, cx);
            cx.notify();
        }));
    }

    // Drawing

    fn head(&self, task: &Work, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let (icon, tint, state) = look(&task.state, p);
        let muted = |text: String| div().text_color(color(p.fg_muted)).child(text);
        let mut line = hstack(8.)
            .flex_wrap()
            .text_size(px(12.))
            .child(hstack(6.).child(octicon(icon, tint).size(px(14.))).child(strong(state)));
        if !self.repo.is_empty() {
            let link = div().id("task-repo").text_color(color(p.fg_link)).hover(|s| s.underline());
            line = line.child(leads_to(link, self.account, Route::Repo(self.repo.clone())).child(self.repo.clone()));
        }
        line = line.child(muted(format!("started {}", time::ago(&task.created_at, time::now()))));
        if let Some(agent) = task.custom_agent.as_ref().filter(|a| !a.id.is_empty()) {
            line = line.child(tag(agent.id.clone(), p.fg_muted, p.border_default));
        }
        let branch = task.branch().filter(|_| !self.repo.is_empty()).map(|branch| {
            let route = Route::Code { repo: self.repo.clone(), rev: branch.to_string(), path: String::new() };
            let link = div()
                .id("task-branch")
                .aria_label(format!("Open the branch {branch}"))
                .px(px(7.))
                .py(px(2.))
                .rounded(px(6.))
                .bg(color(p.bg_accent_muted))
                .font_family(cx.look().code_font.clone())
                .text_color(color(p.fg_link));
            leads_to(link, self.account, route).child(branch.to_string())
        });
        let pull = self.pull.as_ref().map(|pull| {
            let title = div().min_w_0().truncate().child(pull.title.clone());
            hstack(8.).child(pull_chip(self.account, pull, cx)).child(title)
        });
        vstack(8.)
            .pt(px(16.))
            .pb(px(8.))
            .child(heading(task.title().to_string()))
            .child(line.children(branch))
            .children(pull)
            .into_any_element()
    }

    /// Text that somebody else wrote. Nothing in it leads anywhere.
    fn text(id: ElementId, order: u64, text: &str) -> RichText {
        let shared: SharedString = text.to_string().into();
        RichText {
            id,
            order,
            text: shared.clone(),
            styled: StyledText::new(shared),
            code: vec![],
            links: Rc::new([]),
            on_link: Rc::new(|_, _, _, _| {}),
        }
    }

    fn session(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(session) = self.sessions().get(index) else { return div().into_any_element() };
        let many = self.sessions().len() > 1;
        let shown = self.current().is_some_and(|s| s.id == session.id);
        let (icon, tint, state) = look(&session.state, p);
        let mut facts = vec![state];
        facts.extend(session.model.as_deref().filter(|m| !m.is_empty()).map(model_name));
        if let Some(usage) = session.usage.as_ref().filter(|u| u.amount > 0.) {
            let kind = usage.kind.replace('_', " ");
            facts.push(format!(
                "{} {}",
                (usage.amount * 100.).round() / 100.,
                if kind.is_empty() { "credits" } else { &kind }
            ));
        }
        let end = session.completed_at.as_deref().and_then(time::parse);
        if let (Some(from), Some(to)) = (time::parse(&session.created_at), end) {
            facts.push(format!("took {}", time::took((to - from).max(0))));
        }
        let id = session.id.clone();
        let top = hstack(8.)
            .px(px(16.))
            .py(px(8.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .text_size(px(12.))
            .child(octicon(icon, tint).size(px(14.)))
            .child(strong(if many { format!("Session {}", index + 1) } else { "Request".into() }))
            .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).child(facts.join(" · ")))
            .when(many, |d| {
                let button =
                    Button::new(("show-log", index)).small().label(if shown { "Log below" } else { "Show log" });
                d.child(button.on_click(cx.listener(move |this, _, _, cx| this.choose(id.clone(), cx))))
            });
        let error = session.error.as_ref().and_then(|e| e.message.clone()).filter(|m| !m.is_empty());
        let empty = session.prompt.trim().is_empty();
        let body = if empty {
            div().text_color(color(p.fg_muted)).child("No description.").into_any_element()
        } else {
            let order = (index as u64 + 1) << 8;
            Self::text(("prompt", index).into(), order, session.prompt.trim()).into_any_element()
        };
        vstack(0.)
            .my(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .overflow_hidden()
            .child(top)
            .child(div().px(px(16.)).py(px(12.)).child(body))
            .children(error.map(|why| {
                hstack(8.)
                    .items_start()
                    .px(px(16.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(color(p.border_danger_muted))
                    .bg(color(p.bg_danger_muted))
                    .child(octicon(Octicon::Alert, p.fg_danger))
                    .child(div().flex_1().min_w_0().child(why))
            }))
            .into_any_element()
    }

    fn log_head(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let at = self.sessions().iter().position(|s| self.current().is_some_and(|now| now.id == s.id));
        let title = match at {
            Some(i) if self.sessions().len() > 1 => format!("Log of session {}", i + 1),
            _ => "Log".into(),
        };
        let busy = self.current().is_some_and(|s| is_busy(&s.state));
        hstack(8.)
            .pt(px(8.))
            .pb(px(4.))
            .child(strong(title).text_size(px(16.)))
            .when(self.reading == Reading::On && busy, |d| {
                d.child(Spinner::new().small())
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Following"))
            })
            .child(div().flex_1())
            .when(self.reading == Reading::On && busy, |d| {
                let button = Button::new("stop-following").small().label("Stop following");
                d.child(button.on_click(cx.listener(|this, _, _, cx| this.stop(cx)))).child(
                    Button::new("to-end").small().icon(Octicon::ArrowDown).label("To the end").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.list.set_follow_mode(FollowMode::Tail);
                            cx.notify();
                        },
                    )),
                )
            })
            .when(self.reading == Reading::Stopped, |d| {
                let button = Button::new("follow").small().label("Follow");
                d.child(button.on_click(cx.listener(|this, _, _, cx| this.go_on(cx))))
            })
            .into_any_element()
    }

    fn part(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let order = (index as u64 + 1) << 24;
        match &self.parts[index] {
            Part::Text(text) => {
                div().py(px(6.)).child(Self::text(("said", index).into(), order, text)).into_any_element()
            }
            Part::Code { text, .. } => {
                // Pieces of the same output look like one.
                let of = |i: usize| match self.parts.get(i) {
                    Some(Part::Code { step, .. }) => Some(*step),
                    _ => None,
                };
                let here = of(index);
                let joined = |other: Option<Option<usize>>| other == here && here != Some(None);
                let (above, below) = (index.checked_sub(1).is_some_and(|i| joined(of(i))), joined(of(index + 1)));
                div()
                    .px(px(12.))
                    .bg(color(p.bg_muted))
                    .when(!above, |d| d.mt(px(2.)).pt(px(8.)).rounded_t(px(6.)))
                    .when(!below, |d| d.mb(px(8.)).pb(px(8.)).rounded_b(px(6.)))
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .child(Self::text(("printed", index).into(), order, text))
                    .into_any_element()
            }
            Part::Step(title) => {
                let has =
                    matches!(self.parts.get(index + 1), Some(Part::Code { step: Some(step), .. }) if *step == index);
                let open = self.open.contains(&index);
                let chevron = if open { Octicon::ChevronDown } else { Octicon::ChevronRight };
                let row = hstack(6.)
                    .id(("step", index))
                    .py(px(4.))
                    .text_color(color(p.fg_muted))
                    .child(
                        div().flex_none().w(px(16.)).when(has, |d| d.child(octicon(chevron, p.fg_muted).size(px(14.)))),
                    )
                    .child(div().min_w_0().truncate().child(title.clone()));
                if !has {
                    return row.into_any_element();
                }
                row.role(Role::Button)
                    .aria_label(title.clone())
                    .aria_expanded(open)
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(p.fg_default)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, cx)))
                    .into_any_element()
            }
        }
    }

    fn end(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let muted = |text: &str| div().text_color(color(p.fg_muted)).child(text.to_string());
        let wait = |text: &str| {
            hstack(8.).pt(px(8.)).pb(px(32.)).child(Spinner::new().small()).child(muted(text)).into_any_element()
        };
        let line = hstack(8.).py(px(8.)).flex_wrap();
        let body = match (&self.reading, self.helper(cx)) {
            (Reading::On, _) if self.parts.is_empty() => return wait("Reading the log…"),
            (Reading::On, _) => return div().h(px(32.)).into_any_element(),
            (Reading::Stopped, _) => line.child(muted("You stopped following. Copilot keeps working.")),
            (Reading::Done, _) if self.parts.is_empty() => line.child(muted("Copilot wrote nothing.")),
            (Reading::Done, _) => return div().h(px(32.)).into_any_element(),
            (Reading::Failed(why), _) => line
                .child(octicon(Octicon::Alert, p.fg_danger))
                .child(div().min_w_0().child(format!("The log didn't load: {why}")))
                .children(refused::command_for(why))
                .child(
                    Button::new("log-again")
                        .small()
                        .label("Try again")
                        .on_click(cx.listener(|this, _, _, cx| this.go_on(cx))),
                ),
            (Reading::Not, Some(Err(why))) => {
                let said = refused::why(&why);
                line.child(muted(&format!("Only GitHub's own gh command can read this log, but {said}.")))
                    .children(refused::command_for(&why))
            }
            (Reading::Not, None) => return wait("Looking for gh…"),
            (Reading::Not, _) => line.child(muted("There is no session yet.")),
        };
        body.pb(px(32.)).into_any_element()
    }

    fn row(&self, index: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (Some(row), Some(task)) = (self.rows.get(index), &self.task) else { return div().into_any_element() };
        let inner = match *row {
            Row::Head => self.head(task, cx),
            Row::Session(i) => self.session(i, cx),
            Row::LogHead => self.log_head(cx),
            Row::Part(i) if i < self.parts.len() => self.part(i, cx),
            Row::Part(_) => div().into_any_element(),
            Row::End => self.end(cx),
        };
        page_row(window, inner).into_any_element()
    }
}

impl Focusable for TaskPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for TaskPage {
    fn title(&self, _: &App) -> SharedString {
        self.task.as_ref().map_or("Task".into(), |t| t.title().to_string().into())
    }

    fn heading(&self, _: &App) -> SharedString {
        if self.repo.is_empty() {
            "Agents".into()
        } else {
            format!("{} · Agents", self.repo.replace('/', " / ")).into()
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        let p = cx.palette();
        self.task.as_ref().map_or((Octicon::Agent, p.fg_muted), |t| {
            let (icon, tint, _) = look(&t.state, p);
            (icon, tint)
        })
    }

    fn route(&self) -> Option<Route> {
        Some(Route::AgentTask { repo: self.repo.clone(), id: self.id.clone() })
    }
}

impl Render for TaskPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_fresh(window, cx);
        let p = cx.palette();
        let content: AnyElement = if self.task.is_none() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &wants::task(&self.repo, &self.id).key());
            let view = cx.weak_entity();
            let retry = Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            });
            state_box(self.account, &state, "This task is gone.", retry, cx)
        } else {
            let view = cx.entity();
            let rows =
                list(self.list.clone(), move |i, window, cx| view.update(cx, |this, cx| this.row(i, window, cx)));
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(rows.size_full())
                .child(Scrollbar::vertical(&self.list))
                .into_any_element()
        };
        div()
            .id("task-page")
            .key_context("Agents")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| {
                this.focus.clone().focus(window, cx);
                cx.notify();
            }))
            .child(content)
    }
}
