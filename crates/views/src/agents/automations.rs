//! The automations of a repository, and the page that makes a new one.

use std::{collections::HashSet, rc::Rc};

use github::automations::{Automation, Automations, Configuration, TriggerKind};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState, Store};
use sync::{
    Action, Priority, Want,
    agents::{self, AgentChange},
    automations::{self as wants, AutomationChange, Settings},
};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, Scrollbar, Small, Switch, color, octicon, time};

use super::{
    Leave, Next, OpenTask, Previous, Refresh, Start,
    form::{AutomationForm, FormEvent},
    known_without, later, none_key, triggers,
};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, heading, hstack, list_box, page_column, row_height, strong, tag, vstack},
    code::state_box,
    hub, refused,
    repos::{small_note, trouble},
};

const HEAD_HEIGHT: f32 = 49.;

/// Where Oxel remembers that a repository has no automations.
fn none(account: u64, repo: &str) -> String {
    none_key(account, Some(&format!("{repo}#automations")))
}

/// Whether somebody may change automations here, and why not. `None` while that isn't known.
pub fn access(account: u64, repo: &str, cx: &App) -> (bool, Option<&'static str>) {
    let hub = hub(cx).read(cx);
    let want = wants::configuration(repo);
    let Some(config) = hub.saved::<Configuration>(account, &want) else {
        let failed = hub.engine.page_state(account, &want.key()).error.is_some();
        return (false, failed.then_some("GitHub didn't say whether you may change automations here."));
    };
    match (config.automations_enabled, config.can_manage_automations) {
        (Some(false), _) => (false, Some("Automations are switched off for this repository, so none of them runs.")),
        (_, Some(false)) => (false, Some("You can look at these, but not change them.")),
        _ => (true, None),
    }
}

/// The changes of automations in a repository that wait or were refused.
pub fn outbox(store: &Store, account: u64, repo: &str) -> Vec<(OutboxEntry, AutomationChange)> {
    let all = store.outbox(Some(account)).unwrap_or_default().into_iter();
    all.filter_map(|entry| match serde_json::from_str(&entry.action).ok()? {
        Action::Agent { repo: of, change: AgentChange::Automation(change) } if of == repo => Some((entry, change)),
        _ => None,
    })
    .collect()
}

/// What didn't happen, in front of the reason.
pub fn label(change: &AutomationChange) -> &'static str {
    match change {
        AutomationChange::Create(_) => "Automation not created",
        AutomationChange::Set { .. } => "Automation not changed",
        AutomationChange::Run { .. } => "Automation not started",
        AutomationChange::Delete { .. } => "Automation not deleted",
    }
}

pub fn act(account: u64, repo: &str, change: AutomationChange, cx: &App) -> Option<u64> {
    let action = Action::Agent { repo: repo.into(), change: AgentChange::Automation(change) };
    hub(cx).read(cx).engine.create(account, action).ok()
}

/// A line about something that isn't possible here.
pub fn note(text: &'static str, cx: &App) -> Div {
    let p = cx.palette();
    hstack(8.)
        .flex_none()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_default))
        .bg(color(p.bg_muted))
        .child(octicon(Octicon::Info, p.fg_muted))
        .child(div().flex_1().min_w_0().child(text))
}

/// The switch of an automation.
pub fn switch(account: u64, repo: &str, automation: &Automation, id: impl Into<ElementId>) -> Switch {
    let (repo, of) = (repo.to_string(), automation.id.clone());
    Switch::new(id)
        .small()
        .checked(automation.is_on())
        .accessibility_label(format!("{} is on", automation.title()))
        .on_change(move |on, _, cx| {
            // The row leads to the automation.
            cx.stop_propagation();
            let settings = Settings { enabled: Some(*on), ..Default::default() };
            act(account, &repo, AutomationChange::Set { id: of.clone(), settings }, cx);
        })
}

pub struct AutomationsPage {
    account: u64,
    repo: String,
    keys: HashSet<String>,
    all: Vec<Automation>,
    kinds: Vec<TriggerKind>,
    refused: Vec<(OutboxEntry, String)>,
    selected: Option<String>,
    without: bool,
    list: ListState,
    focus: FocusHandle,
}

impl AutomationsPage {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Outbox(account) | Change::Status(account) if *account == this.account => this.reload(cx),
            _ => {}
        })
        .detach();
        let without = known_without_automations(&hub.read(cx).store, account, &repo);
        let mut this = Self {
            account,
            repo,
            keys: HashSet::new(),
            all: vec![],
            kinds: vec![],
            refused: vec![],
            selected: None,
            without,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(15, cx);
        this
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        if self.without {
            return;
        }
        let rest = [wants::configuration(&self.repo), wants::trigger_kinds(&self.repo)];
        let all = std::iter::once((wants::list(&self.repo), max_age)).chain(rest.map(|want| (want, max_age.min(300))));
        for (want, max_age) in all {
            self.want(want, max_age, cx);
        }
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let list = wants::list(&self.repo);
        self.all = hub.saved::<Automations>(self.account, &list).map(|a| a.automations.clone()).unwrap_or_default();
        let kinds = hub.saved::<Vec<TriggerKind>>(self.account, &wants::trigger_kinds(&self.repo));
        self.kinds = kinds.map(|k| (*k).clone()).unwrap_or_default();
        let failed = outbox(&hub.store, self.account, &self.repo).into_iter();
        let failed = failed.filter(|(entry, _)| entry.state == OutboxState::Failed);
        self.refused = failed.map(|(entry, change)| (entry, label(&change).to_string())).collect();
        let error = hub.engine.page_state(self.account, &list.key()).error;
        let no = error.as_deref().is_some_and(agents::no_copilot);
        if no && !self.without {
            let _ = hub.store.set_setting(&none(self.account, &self.repo), &time::now());
        }
        self.without |= no;
        if self.list.item_count() != self.all.len() {
            self.list.splice(0..self.list.item_count(), self.all.len());
        }
        cx.notify();
    }

    fn ask_again(&mut self, cx: &mut Context<Self>) {
        let _ = hub(cx).read(cx).store.forget_setting(&none(self.account, &self.repo));
        self.without = false;
        self.ask(0, cx);
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(last) = self.all.len().checked_sub(1) else { return };
        let now = self.all.iter().position(|a| Some(&a.id) == self.selected.as_ref());
        let next = now.map_or(0, |i| i.saturating_add_signed(by).min(last));
        self.selected = Some(self.all[next].id.clone());
        self.list.scroll_to_reveal_item(next);
        cx.notify();
    }

    fn open(&self, route: Route, background: bool, cx: &mut App) {
        let account = self.account;
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
    }

    fn row(&self, index: usize, may: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(one) = self.all.get(index) else { return div().into_any_element() };
        let starts: Vec<_> = one.triggers.iter().map(|(id, set)| triggers::short(id, set, &self.kinds)).collect();
        let starts = if starts.is_empty() { "Only when you start it".into() } else { starts.join(" · ") };
        let selected = self.selected.as_ref() == Some(&one.id);
        let to = Route::Automation { repo: self.repo.clone(), id: one.id.clone() };
        let id = one.id.clone();
        hstack(12.)
            .id(("automation", index))
            .role(Role::Link)
            .aria_label(one.title().to_string())
            .aria_selected(selected)
            .w_full()
            .h(row_height(64., 46., cx))
            .px(px(16.))
            .when(index + 1 < self.all.len(), |d| d.border_b_1().border_color(color(p.border_muted)))
            .cursor_pointer()
            .when(selected, |d| d.bg(color(p.control_transparent_bg_selected)))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                this.selected = Some(id.clone());
                this.open(to.clone(), e.modifiers().secondary(cx), cx);
            }))
            .child(octicon(Octicon::Zap, if one.is_on() { p.fg_success } else { p.fg_muted }))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(one.title().to_string()))
                    .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(starts)),
            )
            .when(!one.is_shared(), |d| d.child(tag("Personal", p.fg_muted, p.border_default)))
            .when(!one.is_on(), |d| d.child(tag("Off", p.fg_muted, p.border_default)))
            .when(may, |d| d.child(switch(self.account, &self.repo, one, ("switch", index))))
            .into_any_element()
    }

    fn nothing_here(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let words = format!("Copilot's automations aren't available in {}.", self.repo);
        vstack(12.)
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(octicon(Octicon::Zap, p.fg_muted).size(px(24.)))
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

fn known_without_automations(store: &Store, account: u64, repo: &str) -> bool {
    known_without(store, account, Some(&format!("{repo}#automations")))
}

impl Focusable for AutomationsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for AutomationsPage {
    fn title(&self, _: &App) -> SharedString {
        self.route().map(|r| r.title()).unwrap_or_default().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Automations", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Zap, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Automations(self.repo.clone()))
    }
}

impl Render for AutomationsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let (may, why) = access(self.account, &self.repo, cx);
        let content: AnyElement = if self.without {
            self.nothing_here(cx)
        } else {
            let body: AnyElement = if self.all.is_empty() {
                let state = hub(cx).read(cx).engine.page_state(self.account, &wants::list(&self.repo).key());
                let view = cx.weak_entity();
                let retry = Rc::new(move |cx: &mut App| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                });
                let empty = "No automations yet. One can answer every new issue, or do the same work each week.";
                state_box(self.account, &state, empty, retry, cx)
            } else {
                let view = cx.entity();
                let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, may, cx)));
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(rows.size_full())
                    .child(Scrollbar::vertical(&self.list))
                    .into_any_element()
            };
            let height = match self.all.len() {
                0 => EMPTY_LIST,
                n => f32::from(row_height(64., 46., cx)) * n as f32,
            };
            let count = match self.all.len() {
                1 => "1 automation".to_string(),
                n => format!("{n} automations"),
            };
            let head = hstack(4.)
                .flex_none()
                .h(px(HEAD_HEIGHT))
                .px(px(16.))
                .bg(color(p.bg_muted))
                .border_b_1()
                .border_color(color(p.border_default))
                .child(strong(count));
            let new = Route::NewAutomation(self.repo.clone());
            let tasks = Route::Agents { repo: Some(self.repo.clone()) };
            page_column(window)
                .flex_1()
                .min_h_0()
                .py(px(16.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    hstack(8.)
                        .flex_none()
                        .child(heading("Automations"))
                        .child(div().flex_1())
                        .child(
                            Button::new("to-tasks")
                                .icon(Octicon::Agent)
                                .label("Tasks")
                                .on_click(cx.listener(move |this, _, _, cx| this.open(tasks.clone(), false, cx))),
                        )
                        .when(may, |d| {
                            d.child(
                                Button::new("new-automation")
                                    .primary()
                                    .label("New automation")
                                    .on_click(cx.listener(move |this, _, _, cx| this.open(new.clone(), false, cx))),
                            )
                        }),
                )
                .children(why.map(|why| note(why, cx)))
                .children(refused::banners(&self.refused, cx).map(|d| d.flex_none()))
                .child(list_box(HEAD_HEIGHT + height, p).child(head).child(body))
                .into_any_element()
        };
        div()
            .id("automations-page")
            .key_context("Agents")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &OpenTask, _, cx| {
                if let Some(id) = this.selected.clone() {
                    this.open(Route::Automation { repo: this.repo.clone(), id }, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(content)
    }
}

/// The page for a new automation. What is typed is kept until GitHub has it.
pub struct NewAutomationPage {
    account: u64,
    repo: String,
    form: Entity<AutomationForm>,
    /// The change on its way, and what GitHub had against the last one.
    sent: Option<u64>,
    refused: Option<OutboxEntry>,
    save: Option<Task<()>>,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl NewAutomationPage {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Outbox(account) if *account == this.account => this.look_at_outbox(cx),
            Change::Page(..) => cx.notify(),
            _ => {}
        })
        .detach();
        let store = hub.read(cx).store.clone();
        hub.read(cx).engine.want(account, wants::configuration(&repo), Priority::Now, 300);
        let waiting = outbox(&store, account, &repo).into_iter().rev().find_map(|(entry, change)| match change {
            AutomationChange::Create(settings) => Some((entry, settings)),
            _ => None,
        });
        let draft: Settings = store.setting(&draft_key(account, &repo)).ok().flatten().unwrap_or_default();
        let (entry, draft) = waiting.map_or((None, draft), |(entry, settings)| (Some(entry), settings));
        let from = automation(draft);
        let form = cx.new(|cx| AutomationForm::new(account, repo.clone(), true, &from, window, cx));
        cx.subscribe_in(&form, window, |this, _, event: &FormEvent, _, cx| match event {
            FormEvent::Changed => this.keep(cx),
            FormEvent::Save(settings) => this.create((**settings).clone(), cx),
            FormEvent::Cancel => {
                this.forget(cx);
                this.leave(cx);
            }
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            form,
            sent: None,
            refused: None,
            save: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        match entry {
            Some(entry) if entry.state == OutboxState::Failed => this.refused = Some(entry),
            Some(entry) => {
                this.sent = Some(entry.id as u64);
                this.form.update(cx, |form, _| form.busy = true);
            }
            None => {}
        }
        this
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        self.save = Some(later(std::time::Duration::from_millis(350), cx, |this, cx| {
            let draft = this.form.read(cx).draft(cx);
            let _ = hub(cx).read(cx).store.set_setting(&draft_key(this.account, &this.repo), &draft);
        }));
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.save = None;
        let hub = hub(cx).read(cx);
        let _ = hub.store.forget_setting(&draft_key(self.account, &self.repo));
        if let Some(entry) = self.refused.take() {
            let _ = hub.engine.discard(&entry);
        }
    }

    fn create(&mut self, settings: Settings, cx: &mut Context<Self>) {
        if self.sent.is_some() || !access(self.account, &self.repo, cx).0 {
            return;
        }
        // The new try takes the place of the refused one.
        self.forget(cx);
        self.sent = act(self.account, &self.repo, AutomationChange::Create(settings), cx);
        let busy = self.sent.is_some();
        self.form.update(cx, |form, cx| {
            form.busy = busy;
            cx.notify();
        });
        cx.notify();
    }

    fn look_at_outbox(&mut self, cx: &mut Context<Self>) {
        let Some(sent) = self.sent else { return };
        let all = outbox(&hub(cx).read(cx).store, self.account, &self.repo);
        match all.into_iter().map(|(entry, _)| entry).find(|entry| entry.id as u64 == sent) {
            Some(entry) if entry.state == OutboxState::Failed => {
                (self.sent, self.refused) = (None, Some(entry));
                self.form.update(cx, |form, cx| {
                    form.busy = false;
                    cx.notify();
                });
                self.scroll.set_offset(point(px(0.), px(0.)));
            }
            Some(_) => {}
            None => {
                self.sent = None;
                self.leave(cx);
            }
        }
        cx.notify();
    }

    fn leave(&self, cx: &mut Context<Self>) {
        let (account, route) = (self.account, Route::Automations(self.repo.clone()));
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, false, cx));
    }
}

fn draft_key(account: u64, repo: &str) -> String {
    format!("automation-draft:{account}:{repo}")
}

/// Settings as an automation that has them.
pub fn automation(settings: Settings) -> Automation {
    let Settings { name, enabled, kind, triggers, prompt, tools, model, reasoning_effort } = settings;
    Automation {
        name: name.unwrap_or_default(),
        enabled,
        kind: kind.unwrap_or_default(),
        triggers: triggers.unwrap_or_default(),
        prompt: prompt.unwrap_or_default(),
        tools: tools.unwrap_or_default(),
        model: model.unwrap_or_default(),
        reasoning_effort: reasoning_effort.unwrap_or_default(),
        ..Default::default()
    }
}

impl Focusable for NewAutomationPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for NewAutomationPage {
    fn title(&self, _: &App) -> SharedString {
        self.route().map(|r| r.title()).unwrap_or_default().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · New automation", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Zap, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::NewAutomation(self.repo.clone()))
    }
}

impl Render for NewAutomationPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, why) = access(self.account, &self.repo, cx);
        let refused = self.refused.as_ref().map(|entry| {
            let why = refused::why(entry.error.as_deref().unwrap_or_default());
            trouble(format!("Automation not created: {why}."), cx)
        });
        let inner = vstack(24.)
            .max_w(px(768.))
            .child(
                vstack(4.)
                    .child(heading("New automation"))
                    .child(small_note("Copilot starts by itself, and each time uses your plan's credits.", cx)),
            )
            .children(why.map(|why| note(why, cx)))
            .children(refused)
            .child(self.form.clone());
        div()
            .id("new-automation-page")
            .key_context("Agents")
            .track_focus(&self.focus)
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Start, _, cx| this.form.update(cx, |form, cx| form.save(cx))))
            .on_action(cx.listener(|this, _: &Leave, window, cx| {
                if this.form.read(cx).is_picking() {
                    this.form.update(cx, |form, cx| form.stop_picking(cx));
                }
                this.focus.clone().focus(window, cx);
            }))
            .child(page_column(window).py(px(24.)).child(inner))
    }
}
