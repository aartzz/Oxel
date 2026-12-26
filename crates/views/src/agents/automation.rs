//! One automation: what it does, what starts it, the tasks it made and how it was before.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use github::{
    agents::{Task as Work, Tasks},
    automations::{Automation, Revision, Revisions, ToolCatalog, TriggerKind},
    models::User,
};
use gpui_kit::{component::button::ButtonVariant, prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Priority, Want,
    automations::{self as wants, AutomationChange, Settings},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, InputEvent, Octicon, PopupMenuItem, Textarea,
    TextareaState, WindowExt, color, octicon, time,
};

use super::{
    Leave, Refresh, Start,
    automations::{access, act, automation, label, note, outbox, switch},
    form::{self, AutomationForm, FormEvent, boxed, tool_name},
    later, look, model_name, task, triggers,
};
use crate::pace::{Pace, on_battery, pause};
use crate::{
    Page, Route,
    bits::{heading, hstack, page_column, strong, subheading, tag, vstack},
    code::state_box,
    hub, refused,
    repos::small_note,
};

pub struct AutomationPage {
    account: u64,
    repo: String,
    id: String,
    keys: HashSet<String>,
    now: Option<Automation>,
    kinds: Vec<TriggerKind>,
    catalog: Option<ToolCatalog>,
    tasks: Option<Vec<Work>>,
    versions: Option<Vec<Revision>>,
    /// The version whose settings are shown.
    open: Option<String>,
    form: Option<Entity<AutomationForm>>,
    /// The refused change whose words are back in the form.
    restored: Option<OutboxEntry>,
    refused: Vec<(OutboxEntry, String)>,
    /// What Copilot should know for one run. The field shows while somebody is about to start it.
    context: Entity<TextareaState>,
    running: bool,
    /// A run that GitHub doesn't have yet.
    starting: bool,
    eager_until: Option<Instant>,
    tick: Option<Task<()>>,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl AutomationPage {
    pub fn new(account: u64, repo: String, id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe_in(&hub, window, |this, _, change: &Change, window, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Outbox(account) if *account == this.account => this.look_at_outbox(window, cx),
            Change::Status(account) if *account == this.account => cx.notify(),
            _ => {}
        })
        .detach();
        let context = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 10).placeholder("What Copilot should know this time. Optional.")
        });
        cx.subscribe(&context, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            id,
            keys: HashSet::new(),
            now: None,
            kinds: vec![],
            catalog: None,
            tasks: None,
            versions: None,
            open: None,
            form: None,
            restored: None,
            refused: vec![],
            context,
            running: false,
            starting: false,
            eager_until: None,
            tick: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.look_at_outbox(window, cx);
        this.ask(15, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::one(&self.repo, &self.id), max_age, cx);
        self.want(wants::tasks(&self.repo, &self.id), max_age, cx);
        self.want(wants::revisions(&self.repo, &self.id), max_age, cx);
        self.want(wants::configuration(&self.repo), max_age.min(300), cx);
        self.want(wants::trigger_kinds(&self.repo), 3600, cx);
        self.want(wants::tools(&self.repo), 3600, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let (account, repo, id) = (self.account, &self.repo, &self.id);
        self.now = store.page_as(account, &wants::one(repo, id).key()).ok().flatten();
        let kinds = store.page_as(account, &wants::trigger_kinds(repo).key());
        self.kinds = kinds.ok().flatten().unwrap_or_default();
        self.catalog = store.page_as(account, &wants::tools(repo).key()).ok().flatten();
        let tasks = store.page_as::<Tasks>(account, &wants::tasks(repo, id).key()).ok().flatten();
        let tasks = tasks.map(|answer| answer.tasks);
        let newest = |tasks: &Option<Vec<Work>>| tasks.iter().flatten().map(|t| t.created_at.clone()).max();
        if newest(&tasks) > newest(&self.tasks) {
            self.eager_until = None;
        }
        self.tasks = tasks;
        let versions = store.page_as::<Revisions>(account, &wants::revisions(repo, id).key()).ok().flatten();
        self.versions = versions.map(|answer| answer.revisions);
        let editors = self.versions.iter().flatten().filter_map(|v| Some(v.editor.as_ref()?.id));
        let editors: HashSet<u64> = editors.filter(|id| *id != 0 && *id != self.account).collect();
        for id in editors {
            self.want(wants::user(id), 24 * 3600, cx);
        }
        cx.notify();
    }

    fn look_at_outbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ours = |change: &AutomationChange| match change {
            AutomationChange::Create(_) => false,
            AutomationChange::Set { id, .. } | AutomationChange::Run { id, .. } | AutomationChange::Delete { id } => {
                *id == self.id
            }
        };
        let all = outbox(&hub(cx).read(cx).store, self.account, &self.repo);
        let (failed, waiting): (Vec<_>, Vec<_>) =
            all.into_iter().filter(|(_, c)| ours(c)).partition(|(entry, _)| entry.state == OutboxState::Failed);
        self.starting = waiting.iter().any(|(_, change)| matches!(change, AutomationChange::Run { .. }));
        // Somebody pressed "Try again" above, so what is written here is on its way.
        if self.restored.as_ref().is_some_and(|old| waiting.iter().any(|(entry, _)| entry.id == old.id)) {
            (self.restored, self.form, self.running) = (None, None, false);
            self.context.update(cx, |field, cx| field.set_value("", window, cx));
            self.focus.clone().focus(window, cx);
        }
        let fresh = failed.iter().rev().find(|(entry, _)| self.refused.iter().all(|(old, _)| old.id != entry.id));
        let fresh = fresh.cloned();
        self.refused = failed.into_iter().map(|(entry, change)| (entry, label(&change).to_string())).collect();
        // What somebody wrote goes back to where it was written.
        match fresh {
            Some((entry, AutomationChange::Set { settings, .. })) if settings.enabled.is_none() => {
                if self.form.is_none() && self.now.is_some() {
                    self.edit(Some(settings), window, cx);
                    self.restored = Some(entry);
                }
            }
            Some((entry, AutomationChange::Run { context, .. })) if !context.is_empty() && !self.running => {
                self.context.update(cx, |field, cx| field.set_value(context, window, cx));
                (self.running, self.restored) = (true, Some(entry));
            }
            _ => {}
        }
        cx.notify();
    }

    fn change(&mut self, change: AutomationChange, cx: &mut Context<Self>) {
        if let Some(entry) = self.restored.take() {
            let _ = hub(cx).read(cx).engine.discard(&entry);
        }
        act(self.account, &self.repo, change, cx);
        cx.notify();
    }

    /// Opens the form, with changes that aren't on GitHub if there are some.
    fn edit(&mut self, with: Option<Settings>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = &self.now else { return };
        let (with, now) = (with.unwrap_or_default(), Settings::of(now));
        // Somebody else may change the automation while the form is open. Only what is different from
        // this is the user's. What GitHub refused is too, also if nobody touches it again.
        let old = now.clone().without(&with);
        let from = automation(with.or(now));
        let (account, repo) = (self.account, self.repo.clone());
        let form = cx.new(|cx| AutomationForm::new(account, repo, false, &from, window, cx));
        cx.subscribe_in(&form, window, move |this, _, event: &FormEvent, window, cx| match event {
            FormEvent::Changed => {}
            FormEvent::Save(settings) => {
                this.close_form(window, cx);
                let Some(now) = &this.now else { return };
                let settings = (**settings).clone().since(&old).changes(now);
                if !settings.is_empty() {
                    this.change(AutomationChange::Set { id: this.id.clone(), settings }, cx);
                }
            }
            FormEvent::Cancel => this.close_form(window, cx),
        })
        .detach();
        self.form = Some(form);
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let context = self.context.read(cx).value().trim().to_string();
        if !self.running || context.chars().count() > wants::CONTEXT || !access(self.account, &self.repo, cx).0 {
            return;
        }
        self.change(AutomationChange::Run { id: self.id.clone(), context }, cx);
        self.context.update(cx, |field, cx| field.set_value("", window, cx));
        self.running = false;
        (self.eager_until, self.tick) = (Some(Instant::now() + Duration::from_secs(45)), None);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = &self.now else { return };
        let (title, view) = (format!("Delete {}?", now.title()), cx.weak_entity());
        let about = if now.is_shared() {
            "It is deleted for everyone in the repository and can't be brought back. The tasks it made stay."
        } else {
            "It can't be brought back. The tasks it made stay."
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(title.clone())
                .description(about)
                .show_cancel(true)
                .ok_text("Delete automation")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.change(AutomationChange::Delete { id: this.id.clone() }, cx);
                        let (account, list) = (this.account, Route::Automations(this.repo.clone()));
                        hub(cx).clone().update(cx, |h, cx| h.open(account, list, false, cx));
                    });
                    true
                })
        });
    }

    /// Makes an earlier version the current one. GitHub counts that as a change like others.
    fn restore(&mut self, version: &Revision, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(now), Some(then)) = (&self.now, &version.snapshot) else { return };
        let settings = Settings::of(then).changes(now);
        let (title, view) = (format!("Restore version {}?", version.revision_number), cx.weak_entity());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, settings) = (view.clone(), settings.clone());
            dialog
                .title(title.clone())
                .description("The settings of today stay among the versions.")
                .show_cancel(true)
                .ok_text("Restore")
                .on_ok(move |_, _, cx| {
                    let settings = settings.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.change(AutomationChange::Set { id: this.id.clone(), settings }, cx);
                    });
                    true
                })
        });
    }

    /// Looks again while a task is at work and the page is on screen.
    fn keep_fresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        let eager = self.eager_until.is_some_and(|t| Instant::now() < t);
        if self.tick.is_some() || !(eager || self.tasks.iter().flatten().any(Work::is_busy)) {
            return;
        }
        let pace = if eager { Pace::Eager } else { Pace::Busy };
        let Some(wait) = pause(pace, window.is_visible(), on_battery()) else { return };
        self.tick = Some(later(wait, cx, |this, cx| {
            this.tick = None;
            this.want(wants::tasks(&this.repo, &this.id), 2, cx);
            cx.notify();
        }));
    }

    // Drawing

    fn head(&self, now: &Automation, may: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let mut facts =
            vec![if now.is_shared() { "Shared with the repository" } else { "Only you see it" }.to_string()];
        facts.push(if now.model.is_empty() { "Any model".into() } else { model_name(&now.model) });
        if !now.reasoning_effort.is_empty() {
            facts.push(format!("{} effort", super::words(&now.reasoning_effort)));
        }
        let view = cx.weak_entity();
        let more = Button::new("more").icon(Octicon::KebabHorizontal).accessibility_label("More").dropdown_menu(
            move |menu, _, _| {
                let view = view.clone();
                menu.item(PopupMenuItem::new("Delete…").on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.delete(window, cx));
                }))
            },
        );
        vstack(4.)
            .child(
                hstack(8.)
                    .child(div().min_w_0().flex_1().child(heading(now.title().to_string()).truncate()))
                    .when(!may, |d| {
                        let words = if now.is_on() { "On" } else { "Off" };
                        d.child(tag(words, p.fg_muted, p.border_default))
                    })
                    .when(may, |d| {
                        d.child(div().px(px(8.)).child(switch(self.account, &self.repo, now, "automation-on")))
                            .child(
                                Button::new("run")
                                    .icon(Octicon::Play)
                                    .label("Run now")
                                    .loading(self.starting)
                                    .disabled(self.starting || self.running)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.running = true;
                                        this.context.read(cx).focus_handle(cx).focus(window, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("edit")
                                    .icon(Octicon::Pencil)
                                    .label("Edit")
                                    .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))),
                            )
                            .child(more)
                    }),
            )
            .child(small_note(facts.join(" · "), cx))
    }

    fn run_box(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let long = self.context.read(cx).value().trim().chars().count();
        let too_long = long > wants::CONTEXT;
        let hint = if too_long {
            format!("{} characters too many.", long - wants::CONTEXT)
        } else {
            "Copilot starts right away. This uses your plan's credits.".into()
        };
        boxed(cx).child(
            vstack(8.)
                .p(px(16.))
                .child(Textarea::new(&self.context).aria_label("What Copilot should know this time"))
                .child(
                    hstack(8.)
                        .child(small_note(hint, cx).flex_1())
                        .child(Button::new("no-run").small().label("Cancel").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.running = false;
                                this.focus.clone().focus(window, cx);
                                cx.notify();
                            },
                        )))
                        .child(
                            Button::new("run-now")
                                .small()
                                .primary()
                                .label("Run")
                                .disabled(too_long)
                                .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
                        ),
                ),
        )
    }

    fn starts(&self, of: &Automation, cx: &App) -> Vec<Div> {
        let p = cx.palette();
        let row = |(at, (id, set)): (usize, (&String, &serde_json::Value))| {
            let facts = triggers::facts(id, set, &self.kinds);
            let facts = facts.into_iter().map(|(name, value)| {
                hstack(4.)
                    .items_start()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(div().flex_none().child(format!("{name}:")))
                    .child(div().flex_1().min_w_0().text_color(color(p.fg_default)).child(value))
            });
            hstack(12.)
                .items_start()
                .px(px(16.))
                .py(px(10.))
                .when(at > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .child(div().pt(px(2.)).child(octicon(form::icon(id), p.fg_muted)))
                .child(vstack(2.).flex_1().min_w_0().child(triggers::title(id, &self.kinds)).children(facts))
        };
        of.triggers.iter().enumerate().map(row).collect()
    }

    /// What it does, with what and when. `order` tells its text from others on the page.
    fn settings(&self, of: &Automation, id: usize, cx: &App) -> Vec<AnyElement> {
        let p = cx.palette();
        let prompt = if of.prompt.trim().is_empty() {
            div().text_color(color(p.fg_muted)).child("No description.").into_any_element()
        } else {
            task::text(("automation-prompt", id).into(), id as u64 + 1, of.prompt.trim()).into_any_element()
        };
        let starts = self.starts(of, cx);
        let tools = of.tools.iter().map(|id| tag(tool_name(id, self.catalog.as_ref()), p.fg_default, p.border_default));
        let section =
            |name: &'static str, body: AnyElement| vstack(8.).child(strong(name)).child(body).into_any_element();
        vec![
            section(
                "What Copilot does",
                boxed(cx).child(div().px(px(16.)).py(px(12.)).child(prompt)).into_any_element(),
            ),
            section(
                "Starts",
                if starts.is_empty() {
                    small_note("Only when somebody starts it.", cx).into_any_element()
                } else {
                    boxed(cx).children(starts).into_any_element()
                },
            ),
            section(
                "Tools",
                if of.tools.is_empty() {
                    small_note("None.", cx).into_any_element()
                } else {
                    hstack(8.).flex_wrap().children(tools).into_any_element()
                },
            ),
        ]
    }

    /// What a list holds, or why it's empty.
    fn quiet(&self, want: &Want, empty: &'static str, cx: &App) -> Div {
        let state = hub(cx).read(cx).engine.page_state(self.account, &want.key());
        let words = match state.error {
            Some(error) => format!("{}.", refused::why(&error)),
            None if state.loading => "Loading…".into(),
            None => empty.into(),
        };
        div().px(px(16.)).py(px(12.)).child(small_note(words, cx))
    }

    fn task_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tasks = self.tasks.as_deref().unwrap_or_default();
        if tasks.is_empty() {
            let want = wants::tasks(&self.repo, &self.id);
            return vec![self.quiet(&want, "It hasn't started any task yet.", cx).into_any_element()];
        }
        let p = cx.palette();
        let now = time::now();
        let row = |(at, task): (usize, &Work)| {
            let (icon, tint, state) = look(&task.state, p);
            let route = Route::AgentTask { repo: task.repo().unwrap_or(self.repo.clone()), id: task.id.clone() };
            let account = self.account;
            hstack(12.)
                .id(("made", at))
                .role(Role::Link)
                .aria_label(format!("{state}: {}", task.title()))
                .px(px(16.))
                .h(px(41.))
                .when(at > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(move |e: &ClickEvent, _, cx| {
                    let (route, background) = (route.clone(), e.modifiers().secondary(cx));
                    hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
                })
                .child(octicon(icon, tint))
                .child(div().flex_1().min_w_0().truncate().child(task.title().to_string()))
                .child(small_note(state, cx).flex_none())
                .child(
                    small_note(time::ago(task.changed_at(), now), cx).flex_none().w(px(time::column(96.))).text_right(),
                )
                .into_any_element()
        };
        tasks.iter().enumerate().map(row).collect()
    }

    fn editor(&self, version: &Revision, cx: &App) -> String {
        match version.editor.as_ref().map(|e| e.id) {
            None | Some(0) => String::new(),
            Some(id) if id == self.account => "you".into(),
            Some(id) => {
                let user = hub(cx).read(cx).saved::<User>(self.account, &wants::user(id));
                user.map(|user| user.login.clone()).unwrap_or_default()
            }
        }
    }

    fn version_rows(&self, may: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let versions = self.versions.as_deref().unwrap_or_default();
        if versions.is_empty() {
            let want = wants::revisions(&self.repo, &self.id);
            return vec![self.quiet(&want, "GitHub has no versions of it.", cx).into_any_element()];
        }
        let p = cx.palette();
        let now = time::now();
        let mut rows = vec![];
        for (at, version) in versions.iter().enumerate() {
            let open = self.open.as_ref() == Some(&version.id);
            let before = versions.get(at + 1).and_then(|v| v.snapshot.as_ref());
            let what = what_changed(version, before);
            let who = self.editor(version, cx);
            let who = if who.is_empty() { String::new() } else { format!("by {who}") };
            let id = version.id.clone();
            let title = format!("Version {}", version.revision_number);
            rows.push(
                hstack(12.)
                    .id(("version", at))
                    .role(Role::Button)
                    .aria_label(title.clone())
                    .aria_expanded(open)
                    .px(px(16.))
                    .h(px(41.))
                    .when(at > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open = if open { None } else { Some(id.clone()) };
                        cx.notify();
                    }))
                    .child(octicon(if open { Octicon::ChevronDown } else { Octicon::ChevronRight }, p.fg_muted))
                    .child(div().flex_none().child(title))
                    .child(small_note(what, cx).flex_1().min_w_0().truncate())
                    .child(small_note(who, cx).flex_none())
                    .child(
                        small_note(time::ago(&version.changed_at, now), cx)
                            .flex_none()
                            .w(px(time::column(96.)))
                            .text_right(),
                    )
                    .into_any_element(),
            );
            let Some(then) = version.snapshot.as_ref().filter(|_| open) else { continue };
            let same = self.now.as_ref().is_none_or(|now| Settings::of(then).changes(now).is_empty());
            let of = version.clone();
            rows.push(
                vstack(16.)
                    .px(px(16.))
                    .py(px(16.))
                    .bg(color(p.bg_muted))
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .children(self.settings(then, at + 1, cx))
                    .when(may && !same, |d| {
                        let button = Button::new(("restore", at)).small().icon(Octicon::History).label("Restore");
                        d.child(hstack(0.).child(
                            button.on_click(cx.listener(move |this, _, window, cx| this.restore(&of, window, cx))),
                        ))
                    })
                    .into_any_element(),
            );
        }
        rows
    }
}

/// What a version changed about the one before it.
fn what_changed(version: &Revision, before: Option<&Automation>) -> String {
    let kind = match version.change_type.as_str() {
        "disabled" => "Switched off".to_string(),
        "enabled" => "Switched on".into(),
        kind => super::words(kind),
    };
    let (Some(now), Some(before)) = (&version.snapshot, before) else { return kind };
    let new = Settings::of(now).changes(before);
    let parts = [
        (new.name.is_some(), "name"),
        (new.prompt.is_some(), "description"),
        (new.triggers.is_some(), "triggers"),
        (new.tools.is_some(), "tools"),
        (new.model.is_some() || new.reasoning_effort.is_some(), "model"),
    ];
    let parts: Vec<_> = parts.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect();
    if parts.is_empty() { kind } else { format!("{kind}: {}", parts.join(", ")) }
}

impl Focusable for AutomationPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for AutomationPage {
    fn title(&self, _: &App) -> SharedString {
        self.now.as_ref().map_or("Automation".into(), |now| now.title().to_string().into())
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Automation", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Zap, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Automation { repo: self.repo.clone(), id: self.id.clone() })
    }
}

impl Render for AutomationPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_fresh(window, cx);
        let p = cx.palette();
        let (may, why) = access(self.account, &self.repo, cx);
        let banners = refused::banners(&self.refused, cx);
        let content: AnyElement = match (&self.now, &self.form) {
            (None, _) => {
                let want = wants::one(&self.repo, &self.id);
                let state = hub(cx).read(cx).engine.page_state(self.account, &want.key());
                let view = cx.weak_entity();
                let retry = std::rc::Rc::new(move |cx: &mut App| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                });
                div()
                    .flex()
                    .h(px(320.))
                    .child(state_box(self.account, &state, "Nothing here.", retry, cx))
                    .into_any_element()
            }
            (Some(_), Some(form)) => vstack(24.)
                .max_w(px(768.))
                .child(heading("Edit automation"))
                .children(banners)
                .child(form.clone())
                .into_any_element(),
            (Some(now), None) => {
                let now = now.clone();
                let versions = match self.versions.as_deref().unwrap_or_default().len() {
                    n if n >= wants::VERSIONS => format!("The latest {n} versions"),
                    _ => "Versions".into(),
                };
                vstack(24.)
                    .child(self.head(&now, may, cx))
                    .children(why.map(|why| note(why, cx)))
                    .children(banners)
                    .when(self.running && may, |d| d.child(self.run_box(cx)))
                    .children(self.settings(&now, 0, cx))
                    .child(vstack(8.).child(subheading("Tasks")).child(boxed(cx).children(self.task_rows(cx))))
                    .child(vstack(8.).child(subheading(versions)).child(boxed(cx).children(self.version_rows(may, cx))))
                    .into_any_element()
            }
        };
        div()
            .id("automation-page")
            .key_context("Agents")
            .track_focus(&self.focus)
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Start, window, cx| match &this.form {
                Some(form) => form.clone().update(cx, |form, cx| form.save(cx)),
                None => this.run(window, cx),
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| {
                match &this.form {
                    Some(form) if form.read(cx).is_picking() => {
                        form.clone().update(cx, |form, cx| form.stop_picking(cx));
                    }
                    // Escape alone doesn't throw away what was typed.
                    Some(_) => {}
                    None => this.running = false,
                }
                this.focus.clone().focus(window, cx);
                cx.notify();
            }))
            .child(page_column(window).py(px(24.)).child(content))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn says_what_a_version_changed() {
        let old = Automation { name: "Triage".into(), prompt: "Look".into(), ..Default::default() };
        let new = Automation { prompt: "Look twice".into(), model: "gpt-5.4".into(), ..old.clone() };
        let version =
            |change: &str| Revision { change_type: change.into(), snapshot: Some(new.clone()), ..Default::default() };
        assert_eq!(what_changed(&version("edited"), Some(&old)), "Edited: description, model");
        assert_eq!(what_changed(&version("disabled"), Some(&new)), "Switched off");
        assert_eq!(what_changed(&version("rolled_back"), None), "Rolled back");
        assert_eq!(what_changed(&version(""), None), "Unknown");
    }
}
