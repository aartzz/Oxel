//! The tasks of Copilot's agent, and the field that hands it another one.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

use github::{
    agents::{Task as Work, TaskPull, TaskPulls, Tasks},
    editing::Branch,
};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority, Want,
    agents::{self as wants, AgentChange},
    editing, profile,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, InputEvent, Octicon, PopupMenuItem, Scrollbar,
    Small, Spinner, Textarea, TextareaState, color, octicon, time,
};

use super::{
    Leave, MODELS, Next, OpenTask, Previous, Refresh, STATES, Start, known_without, later, look, model_name, none_key,
    pull_chip,
};
use crate::pace::{Pace, on_battery, pause};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, heading, hstack, list_box, page_column, row_height, vstack},
    code::state_box,
    hub,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    refused,
};

const HEAD_HEIGHT: f32 = 49.;

/// What is in the field, kept until the task has started.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Draft {
    prompt: String,
    repo: String,
    base: String,
    agent: Option<String>,
    model: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Picking {
    Repo,
    Branch,
}

pub struct AgentsPage {
    account: u64,
    /// `None` shows the tasks of all repositories.
    repo: Option<String>,
    /// One of GitHub's states, or empty.
    state: String,
    /// Shows only the tasks of this repository.
    only: Option<String>,
    keys: HashSet<String>,
    tasks: Vec<Work>,
    pulls: HashMap<String, TaskPull>,
    shown: Vec<usize>,
    selected: Option<String>,
    list: ListState,
    draft: Draft,
    prompt: Entity<TextareaState>,
    agents: Vec<String>,
    picker: Option<(Picking, Entity<Picker>)>,
    /// Tasks on their way to GitHub, and those it refused.
    starting: usize,
    refused: Vec<(OutboxEntry, String)>,
    /// The refused task whose words are back in the field.
    restored: Option<OutboxEntry>,
    /// GitHub said that there is no Copilot here.
    without: bool,
    tick: Option<Task<()>>,
    save: Option<Task<()>>,
    /// A task was just started, so look often until it shows up.
    eager_until: Option<Instant>,
    focus: FocusHandle,
}

impl AgentsPage {
    pub fn new(account: u64, repo: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe_in(&hub, window, |this, _, change: &Change, window, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Outbox(account) if *account == this.account => this.look_at_outbox(window, cx),
            Change::Status(account) if *account == this.account => this.check_error(cx),
            _ => {}
        })
        .detach();
        let store = hub.read(cx).store.clone();
        let mut draft: Draft = store.setting(&draft_key(account)).ok().flatten().unwrap_or_default();
        if let Some(repo) = repo.as_ref().filter(|repo| **repo != draft.repo) {
            draft = Draft { prompt: draft.prompt, repo: repo.clone(), model: draft.model, ..Default::default() };
        }
        let text = draft.prompt.clone();
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 12)
                .placeholder("Describe a task for Copilot")
                .default_value(text)
        });
        cx.subscribe(&prompt, |this, prompt, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.draft.prompt = prompt.read(cx).value().to_string();
                this.keep_draft(cx);
                cx.notify();
            }
        })
        .detach();
        let without = known_without(&store, account, repo.as_deref());
        let mut this = Self {
            account,
            repo,
            state: String::new(),
            only: None,
            keys: HashSet::new(),
            tasks: vec![],
            pulls: HashMap::new(),
            shown: vec![],
            selected: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            draft,
            prompt,
            agents: vec![],
            picker: None,
            starting: 0,
            refused: vec![],
            restored: None,
            without,
            tick: None,
            save: None,
            eager_until: None,
            focus: cx.focus_handle(),
        };
        this.look_at_outbox(window, cx);
        this.reload(cx);
        this.ask(15, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn tasks_want(&self) -> Want {
        wants::tasks(self.repo.as_deref(), &self.state)
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        if self.without {
            return;
        }
        self.want(self.tasks_want(), max_age, cx);
        self.want(profile::my_repos(), 300, cx);
        self.ask_repo(cx);
    }

    /// What the field needs to know about its repository.
    fn ask_repo(&mut self, cx: &App) {
        let repo = self.draft.repo.clone();
        if !repo.is_empty() {
            self.want(wants::copilot(&repo), 3600, cx);
            self.want(wants::custom_agents(&repo), 300, cx);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub_ref = hub(cx).read(cx);
        let store = hub_ref.store.clone();
        if self.draft.repo.is_empty()
            && let Some(first) = hub_ref.my_repos(self.account).and_then(|all| Some(all.first()?.full_name.clone()))
        {
            self.draft.repo = first;
            self.ask_repo(cx);
        }
        let saved = store.page_as::<Tasks>(self.account, &self.tasks_want().key()).ok().flatten();
        let newest = |tasks: &[Work]| tasks.iter().map(|t| t.created_at.clone()).max();
        let answer = saved.unwrap_or_default().tasks;
        if newest(&answer) > newest(&self.tasks) {
            self.eager_until = None;
        }
        self.tasks = answer;

        let ids: Vec<&str> = self.tasks.iter().filter_map(Work::pull).collect();
        if !ids.is_empty() {
            let want = wants::pulls(&ids);
            let found = store.page_as::<TaskPulls>(self.account, &want.key()).ok().flatten();
            for pull in found.unwrap_or_default().nodes.into_iter().flatten() {
                self.pulls.insert(pull.id.clone(), pull);
            }
            // A pull request may have been merged since.
            self.want(want, 30, cx);
        }
        let files = store.page_as::<serde_json::Value>(self.account, &wants::custom_agents(&self.draft.repo).key());
        self.agents = files.ok().flatten().map(|files| wants::agent_names(&files)).unwrap_or_default();
        self.filter();
        self.check_error(cx);
        cx.notify();
    }

    /// Remembers it when GitHub says that there is no Copilot, so that Oxel doesn't keep asking.
    fn check_error(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let state = hub.engine.page_state(self.account, &self.tasks_want().key());
        let no = state.error.as_deref().is_some_and(wants::no_copilot);
        if no && !self.without {
            let key = none_key(self.account, self.repo.as_deref());
            let _ = hub.store.set_setting(&key, &time::now());
        }
        self.without |= no;
        cx.notify();
    }

    /// Asks GitHub again although it said no.
    fn ask_again(&mut self, cx: &mut Context<Self>) {
        let _ = hub(cx).read(cx).store.forget_setting(&none_key(self.account, self.repo.as_deref()));
        self.without = false;
        self.ask(0, cx);
        cx.notify();
    }

    fn filter(&mut self) {
        let fits = |task: &Work| self.only.is_none() || task.repo() == self.only;
        self.shown = (0..self.tasks.len()).filter(|&i| fits(&self.tasks[i])).collect();
        // Rows are all the same height, so the place in the list can stay.
        if self.list.item_count() != self.shown.len() {
            self.list.splice(0..self.list.item_count(), self.shown.len());
        }
    }

    fn look_at_outbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let entries = hub.store.outbox(Some(self.account)).unwrap_or_default();
        let ours = entries.into_iter().filter_map(|entry| match serde_json::from_str(&entry.action).ok()? {
            Action::Agent { repo, change: AgentChange::Start { prompt, base, agent, model } }
                if self.repo.as_ref().is_none_or(|here| *here == repo) =>
            {
                Some((entry, Draft { prompt, repo, base, agent, model }))
            }
            _ => None,
        });
        let (failed, waiting): (Vec<_>, Vec<_>) = ours.partition(|(entry, _)| entry.state == OutboxState::Failed);
        self.starting = waiting.len();
        let before = self.refused.len();
        self.refused = failed.iter().map(|(entry, _)| (entry.clone(), "Task not started".to_string())).collect();
        // The words go back into the field, to be changed or sent again.
        if self.refused.len() > before
            && let Some((entry, draft)) = failed.into_iter().next_back()
            && self.draft.prompt.trim().is_empty()
        {
            (self.draft, self.restored) = (draft, Some(entry));
            let text = self.draft.prompt.clone();
            self.prompt.update(cx, |field, cx| field.set_value(text, window, cx));
            self.ask_repo(cx);
        }
        cx.notify();
    }

    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        self.save = Some(later(Duration::from_millis(350), cx, |this, cx| {
            let _ = hub(cx).read(cx).store.set_setting(&draft_key(this.account), &this.draft);
        }));
    }

    /// Whether Copilot can work in the repository of the field. `None` while that isn't known.
    fn may_start(&self, cx: &App) -> Option<bool> {
        let saved = hub(cx).read(cx).saved::<serde_json::Value>(self.account, &wants::copilot(&self.draft.repo));
        saved.map(|answer| wants::has_copilot(&answer))
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = self.draft.prompt.trim().to_string();
        if prompt.is_empty() || self.draft.repo.is_empty() || self.may_start(cx) != Some(true) {
            return;
        }
        let Draft { repo, base, agent, model, .. } = self.draft.clone();
        let change = AgentChange::Start { prompt, base, agent, model };
        let engine = hub(cx).read(cx).engine.clone();
        if let Some(entry) = self.restored.take() {
            let _ = engine.discard(&entry);
        }
        let _ = engine.act(self.account, Action::Agent { repo, change });
        self.prompt.update(cx, |field, cx| field.set_value("", window, cx));
        self.draft.prompt.clear();
        self.keep_draft(cx);
        (self.eager_until, self.tick) = (Some(Instant::now() + Duration::from_secs(45)), None);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(last) = self.shown.len().checked_sub(1) else { return };
        let now = self.shown.iter().position(|&i| Some(&self.tasks[i].id) == self.selected.as_ref());
        let next = now.map_or(0, |i| i.saturating_add_signed(by).min(last));
        self.selected = Some(self.tasks[self.shown[next]].id.clone());
        self.list.scroll_to_reveal_item(next);
        cx.notify();
    }

    fn open(&self, id: &str, background: bool, cx: &mut App) {
        let repo = self.tasks.iter().find(|t| t.id == id).and_then(Work::repo).or(self.repo.clone());
        let route = Route::AgentTask { repo: repo.unwrap_or_default(), id: id.into() };
        let account = self.account;
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
    }

    /// Looks again now and then while the page is on screen, often if something is going on.
    fn keep_fresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.tick.is_some() || self.without {
            return;
        }
        let eager = self.eager_until.is_some_and(|t| Instant::now() < t);
        let busy = self.tasks.iter().any(Work::is_busy);
        let pace = match (eager, busy) {
            (true, _) => Pace::Eager,
            (_, true) => Pace::Busy,
            _ => Pace::Quiet,
        };
        let Some(wait) = pause(pace, window.is_visible(), on_battery()) else { return };
        self.tick = Some(later(wait, cx, |this, cx| {
            this.tick = None;
            this.ask(2, cx);
            cx.notify();
        }));
    }

    fn pick(&mut self, picking: Picking, window: &mut Window, cx: &mut Context<Self>) {
        let (account, repo) = (self.account, self.draft.repo.clone());
        if picking == Picking::Branch {
            self.want(editing::branches(&repo), 300, cx);
        }
        let of = hub(cx).clone();
        let items = move |cx: &App| -> Option<Vec<PickerItem>> {
            let hub = of.read(cx);
            let item = |name: String, icon| PickerItem {
                id: name.clone(),
                title: name,
                detail: None,
                visual: PickerVisual::Icon(icon),
            };
            match picking {
                Picking::Repo => {
                    let all = hub.my_repos(account)?;
                    let open = all.iter().filter(|r| r.permissions.push && !r.archived);
                    Some(open.map(|r| item(r.full_name.clone(), Octicon::Repo)).collect())
                }
                Picking::Branch => {
                    let all = hub.store.list::<Branch>(account, &editing::branches(&repo).key()).ok().flatten()?;
                    Some(all.into_iter().map(|b| item(b.name, Octicon::GitBranch)).collect())
                }
            }
        };
        let (title, find, now) = match picking {
            Picking::Repo => ("Repository", "Find a repository", self.draft.repo.clone()),
            Picking::Branch => ("Start from", "Find a branch", self.draft.base.clone()),
        };
        let loaded = items(cx);
        let loading = loaded.is_none();
        let want_key = match picking {
            Picking::Repo => sync::profile::my_repos().key(),
            Picking::Branch => editing::branches(&self.draft.repo).key(),
        };
        let hub = hub(cx).clone();
        let picker = cx.new(|cx| {
            cx.subscribe(&hub, move |picker: &mut Picker, _, change: &Change, cx| {
                if matches!(change, Change::Page(a, k) if *a == account && *k == want_key)
                    && let Some(list) = items(cx)
                {
                    picker.set_items(list, false, cx);
                }
            })
            .detach();
            Picker::new(title, find, false, loaded.unwrap_or_default(), vec![now], window, cx).with_loading(loading)
        });
        cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| {
            this.picker = None;
            this.focus.clone().focus(window, cx);
            if let PickerEvent::Close(chosen) = event {
                let chosen = chosen.first().cloned();
                match picking {
                    Picking::Repo => {
                        if let Some(repo) = chosen.filter(|repo| *repo != this.draft.repo) {
                            (this.draft.repo, this.draft.agent) = (repo, None);
                            this.draft.base.clear();
                            this.ask_repo(cx);
                            this.reload(cx);
                        }
                    }
                    // Nothing chosen is the default branch.
                    Picking::Branch => this.draft.base = chosen.unwrap_or_default(),
                }
                this.keep_draft(cx);
            }
            cx.notify();
        })
        .detach();
        self.picker = Some((picking, picker));
        cx.notify();
    }

    // Drawing

    /// The field for a new task, with what it runs on below.
    fn form(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let may = self.may_start(cx);
        let choice = |id: &'static str,
                      what: &'static str,
                      icon: Octicon,
                      none: &'static str,
                      now: Option<String>,
                      options: Vec<(String, String)>,
                      set: fn(&mut Draft, Option<String>)| {
            let view = cx.weak_entity();
            let shown = now.as_ref().map(|now| {
                let known = options.iter().find(|(id, _)| id == now);
                known.map_or_else(|| now.clone(), |(_, label)| label.clone())
            });
            Button::new(id)
                .small()
                .icon(icon)
                .label(shown.unwrap_or_else(|| none.into()))
                .accessibility_label(what)
                .tooltip(what)
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    let pick = |value: Option<String>| {
                        let view = view.clone();
                        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                            let _ = view.update(cx, |this, cx| {
                                set(&mut this.draft, value.clone());
                                this.keep_draft(cx);
                                cx.notify();
                            });
                        }
                    };
                    menu = menu.item(PopupMenuItem::new(none).checked(now.is_none()).on_click(pick(None)));
                    for (id, label) in &options {
                        let on = now.as_ref() == Some(id);
                        let item = PopupMenuItem::new(label.clone()).checked(on);
                        menu = menu.item(item.on_click(pick(Some(id.clone()))));
                    }
                    menu
                })
        };
        let base = &self.draft.base;
        let base = if base.is_empty() { "Default branch".to_string() } else { base.clone() };
        let no_repo = self.draft.repo.is_empty();
        let repo = if no_repo { "Choose a repository".to_string() } else { self.draft.repo.clone() };
        let agents: Vec<_> = self.agents.iter().map(|name| (name.clone(), name.clone())).collect();
        let models = MODELS.iter().map(|id| ((*id).to_string(), model_name(id))).collect();
        let has_agents = !agents.is_empty();
        let hint = match may {
            Some(false) => format!("Copilot can't work in {repo}, or you can't change it."),
            _ => "Copilot works on GitHub and opens a pull request. This uses your plan's credits.".into(),
        };
        let ready = may == Some(true) && !self.draft.prompt.trim().is_empty();
        vstack(8.)
            .flex_none()
            .child(Textarea::new(&self.prompt).aria_label("Task for Copilot"))
            .child(
                hstack(8.)
                    .flex_wrap()
                    .when(self.repo.is_none(), |d| {
                        d.child(
                            Button::new("task-repo")
                                .small()
                                .icon(Octicon::Repo)
                                .label(repo)
                                .dropdown_caret(true)
                                .on_click(cx.listener(|this, _, window, cx| this.pick(Picking::Repo, window, cx))),
                        )
                    })
                    .child(
                        Button::new("task-base")
                            .small()
                            .icon(Octicon::GitBranch)
                            .label(base)
                            .tooltip("The branch it starts from")
                            .dropdown_caret(true)
                            .disabled(no_repo)
                            .on_click(cx.listener(|this, _, window, cx| this.pick(Picking::Branch, window, cx))),
                    )
                    .when(has_agents, |d| {
                        d.child(choice(
                            "task-agent",
                            "One of the repository's own agents",
                            Octicon::Agent,
                            "Copilot",
                            self.draft.agent.clone(),
                            agents,
                            |draft, agent| draft.agent = agent,
                        ))
                    })
                    .child(choice(
                        "task-model",
                        "The model it uses",
                        Octicon::Cpu,
                        "Any model",
                        self.draft.model.clone(),
                        models,
                        |draft, model| draft.model = model,
                    ))
                    .child(div().flex_1())
                    .child(
                        Button::new("task-start")
                            .small()
                            .primary()
                            .label("Start task")
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
                    ),
            )
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(hint))
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let count = match self.shown.len() {
            1 => "1 task".to_string(),
            // GitHub says how many are at work, but not how many there are.
            n if n >= wants::TASKS => format!("The latest {n} tasks"),
            n => format!("{n} tasks"),
        };
        let state = self.state.clone();
        let label = STATES.iter().find(|(id, _)| *id == state).map(|(_, words)| *words);
        let view = cx.weak_entity();
        let states = Button::new("filter-state")
            .ghost()
            .label(label.map_or("State".into(), |words| format!("State: {words}")))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (id, words) in std::iter::once(("", "Any")).chain(STATES) {
                    let view = view.clone();
                    let item = PopupMenuItem::new(words).checked(state == id);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            (this.state, this.tasks) = (id.into(), vec![]);
                            this.reload(cx);
                            this.ask(15, cx);
                        });
                    }));
                }
                menu
            });
        let mut repos: Vec<String> = self.tasks.iter().filter_map(Work::repo).collect();
        repos.sort_unstable();
        repos.dedup();
        let only = self.only.clone();
        let view = cx.weak_entity();
        let places = Button::new("filter-repo")
            .ghost()
            .label(only.as_ref().map_or("Repository".into(), |repo| format!("Repository: {repo}")))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                let pick = |repo: Option<String>| {
                    let view = view.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        let _ = view.update(cx, |this, cx| {
                            this.only = repo.clone();
                            this.filter();
                            cx.notify();
                        });
                    }
                };
                menu = menu.item(PopupMenuItem::new("Any").checked(only.is_none()).on_click(pick(None)));
                for repo in &repos {
                    let item = PopupMenuItem::new(repo.clone()).checked(only.as_ref() == Some(repo));
                    menu = menu.item(item.on_click(pick(Some(repo.clone()))));
                }
                menu
            });
        hstack(4.)
            .flex_none()
            .h(px(HEAD_HEIGHT))
            .pl(px(16.))
            .pr(px(8.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(count))
            .when(self.starting > 0, |d| {
                let words = hstack(6.).ml(px(8.)).text_size(px(12.)).text_color(color(p.fg_muted));
                d.child(words.child(Spinner::new().small()).child("Handing it to Copilot…"))
            })
            .child(div().flex_1())
            .child(states)
            .when(self.repo.is_none(), |d| d.child(places))
    }

    fn row(&self, index: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(task) = self.shown.get(index).and_then(|&i| self.tasks.get(i)) else {
            return div().into_any_element();
        };
        let (icon, tint, state) = look(&task.state, p);
        let id = task.id.clone();
        let selected = self.selected.as_ref() == Some(&id);
        let mut facts = vec![];
        if self.repo.is_none() {
            facts.extend(task.repo());
        }
        facts.extend(task.custom_agent.as_ref().map(|agent| agent.id.clone()).filter(|id| !id.is_empty()));
        if task.session_count > 1 {
            facts.push(format!("{} sessions", task.session_count));
        }
        let mut about = vec![state.clone()];
        about.extend(facts);
        let pull = task.pull().and_then(|id| self.pulls.get(id));
        hstack(12.)
            .id(("task", index))
            .role(Role::Link)
            .aria_label(format!("{state}: {}", task.title()))
            .aria_selected(selected)
            .w_full()
            .h(row_height(64., 46., cx))
            .px(px(16.))
            .when(index + 1 < self.shown.len(), |d| d.border_b_1().border_color(color(p.border_muted)))
            .cursor_pointer()
            .when(selected, |d| d.bg(color(p.control_transparent_bg_selected)))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                this.selected = Some(id.clone());
                this.open(&id, e.modifiers().secondary(cx), cx);
            }))
            .child(octicon(icon, tint))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(task.title().to_string()))
                    .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(about.join(" · "))),
            )
            .children(pull.map(|pull| pull_chip(self.account, pull, cx)))
            .child(
                div()
                    .flex_none()
                    .w(px(time::column(96.)))
                    .text_right()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(time::timestamp(task.changed_at(), now)),
            )
            .into_any_element()
    }

    /// The page of someone without Copilot.
    fn nothing_here(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let words = match &self.repo {
            Some(repo) => format!("Copilot's agent isn't available in {repo}."),
            None => "This account can't use Copilot's agent. It comes with GitHub's paid Copilot plans.".into(),
        };
        vstack(12.)
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(octicon(Octicon::Agent, p.fg_muted).size(px(24.)))
            .child(div().max_w(px(520.)).text_center().text_color(color(p.fg_muted)).child(words))
            .child(
                Button::new("ask-again")
                    .small()
                    .label("Check again")
                    .on_click(cx.listener(|this, _, _, cx| this.ask_again(cx))),
            )
            .into_any_element()
    }
}

fn draft_key(account: u64) -> String {
    format!("agent-draft:{account}")
}

impl Focusable for AgentsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for AgentsPage {
    fn title(&self, _: &App) -> SharedString {
        self.route().map(|r| r.title()).unwrap_or_default().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        match &self.repo {
            Some(repo) => format!("{} · Agents", repo.replace('/', " / ")).into(),
            None => "Agents".into(),
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Agent, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Agents { repo: self.repo.clone() })
    }
}

impl Render for AgentsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_fresh(window, cx);
        let p = cx.palette();
        let content: AnyElement = if self.without {
            self.nothing_here(cx)
        } else {
            let body: AnyElement = if self.shown.is_empty() {
                let state = hub(cx).read(cx).engine.page_state(self.account, &self.tasks_want().key());
                let view = cx.weak_entity();
                let any = self.state.is_empty() && self.only.is_none();
                let empty = if any { "No tasks yet. Describe the first one above." } else { "No tasks match." };
                let retry = Rc::new(move |cx: &mut App| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                });
                state_box(self.account, &state, empty, retry, cx)
            } else {
                let (now, view) = (time::now(), cx.entity());
                let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, now, cx)));
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(rows.size_full())
                    .child(Scrollbar::vertical(&self.list))
                    .into_any_element()
            };
            let height = if self.shown.is_empty() {
                EMPTY_LIST
            } else {
                f32::from(row_height(64., 46., cx)) * self.shown.len() as f32
            };
            page_column(window)
                .flex_1()
                .min_h_0()
                .py(px(16.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(hstack(8.).flex_none().child(heading("Agents")).child(div().flex_1()).child({
                    let (icon, name, to) = match self.repo.clone() {
                        Some(repo) => (Octicon::Zap, "Automations", Route::Automations(repo)),
                        None => (Octicon::Stack, "Spaces", Route::Spaces),
                    };
                    let account = self.account;
                    Button::new("to-more").icon(icon).label(name).on_click(move |_, _, cx| {
                        let to = to.clone();
                        hub(cx).clone().update(cx, |h, cx| h.open(account, to, false, cx));
                    })
                }))
                .child(self.form(cx))
                .children(refused::banners(&self.refused, cx))
                .child(list_box(HEAD_HEIGHT + height, p).child(self.filters(cx)).child(body))
                .into_any_element()
        };
        let picker = self.picker.as_ref().map(|(_, picker)| {
            let place = page_column(window).child(picker.clone());
            deferred(div().absolute().top(px(180.)).left_0().right_0().child(place)).with_priority(2)
        });
        div()
            .id("agents-page")
            .key_context("Agents")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &OpenTask, _, cx| {
                if let Some(id) = this.selected.clone() {
                    this.open(&id, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Start, window, cx| this.start(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| {
                this.picker = None;
                this.focus.clone().focus(window, cx);
                cx.notify();
            }))
            .child(content)
            .children(picker)
    }
}
