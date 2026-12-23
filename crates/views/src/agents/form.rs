//! The settings of an automation, for a new one and for changing one. What GitHub offers for
//! triggers and tools comes from GitHub, and what Oxel doesn't know stays as it is.

use std::collections::{HashMap, HashSet};

use github::automations::{Automation, McpServer, Tool, ToolCatalog, TriggerField, TriggerKind};
use gpui_kit::{prelude::*, *};
use serde_json::{Map, Value};
use store::Change;
use sync::{
    Priority,
    automations::{self as wants, Settings},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Radio, Textarea, TextareaState, color, octicon,
};

use super::{MODELS, model_name, triggers};
use crate::{
    bits::{hstack, icon_button, strong, vstack},
    hub,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    repos::{field_label, small_note, trouble},
};

pub enum FormEvent {
    /// Something was typed or chosen.
    Changed,
    Save(Box<Settings>),
    Cancel,
}

/// A trigger with the fields to type its settings in.
struct Trigger {
    id: String,
    /// As GitHub has it. What is typed goes in when it's saved.
    set: Map<String, Value>,
    /// The fields, each with its first text: one that nobody touched changes nothing.
    inputs: HashMap<String, (Entity<InputState>, String)>,
}

pub struct AutomationForm {
    account: u64,
    repo: String,
    new: bool,
    keys: HashSet<String>,
    shared: bool,
    name: Entity<InputState>,
    prompt: Entity<TextareaState>,
    triggers: Vec<Trigger>,
    tools: Vec<String>,
    model: String,
    effort: String,
    kinds: Vec<TriggerKind>,
    catalog: Option<ToolCatalog>,
    picker: Option<Entity<Picker>>,
    /// Why it can't be saved like this.
    wrong: Option<String>,
    /// It's on its way to GitHub.
    pub busy: bool,
}

impl EventEmitter<FormEvent> for AutomationForm {}

impl AutomationForm {
    pub fn new(
        account: u64,
        repo: String,
        new: bool,
        from: &Automation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe_in(&hub, window, |this, _, change: &Change, window, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => {
                this.load(window, cx);
            }
            Change::Status(account) if *account == this.account => cx.notify(),
            _ => {}
        })
        .detach();
        let name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Label new issues").default_value(from.name.clone()));
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(6, 24)
                .placeholder("Read the new issue and set the labels that fit.")
                .default_value(from.prompt.clone())
        });
        cx.subscribe(&name, |_, _, event: &InputEvent, cx| Self::typed(event, cx)).detach();
        cx.subscribe(&prompt, |_, _, event: &InputEvent, cx| Self::typed(event, cx)).detach();
        let trigger = |(id, set): (&String, &Value)| Trigger {
            id: id.clone(),
            set: set.as_object().cloned().unwrap_or_default(),
            inputs: HashMap::new(),
        };
        let mut this = Self {
            account,
            repo,
            new,
            keys: HashSet::new(),
            shared: from.is_shared(),
            name,
            prompt,
            triggers: from.triggers.iter().map(trigger).collect(),
            tools: from.tools.clone(),
            model: from.model.clone(),
            effort: from.reasoning_effort.clone(),
            kinds: vec![],
            catalog: None,
            picker: None,
            wrong: None,
            busy: false,
        };
        for want in [wants::trigger_kinds(&this.repo), wants::tools(&this.repo)] {
            this.keys.insert(want.key());
            hub.read(cx).engine.want(account, want, Priority::Now, 3600);
        }
        this.load(window, cx);
        this
    }

    fn typed(event: &InputEvent, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Change) {
            cx.emit(FormEvent::Changed);
            cx.notify();
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.wrong = None;
        cx.emit(FormEvent::Changed);
        cx.notify();
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let kinds = store.page_as(self.account, &wants::trigger_kinds(&self.repo).key());
        self.kinds = kinds.ok().flatten().unwrap_or_default();
        self.catalog = store.page_as(self.account, &wants::tools(&self.repo).key()).ok().flatten();
        self.make_inputs(window, cx);
        cx.notify();
    }

    /// Gives every setting that is typed its field.
    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for trigger in &mut self.triggers {
            let Some(kind) = self.kinds.iter().find(|k| k.id == trigger.id) else { continue };
            for field in kind.fields.iter().filter(|f| triggers::options(f).is_empty()) {
                if trigger.inputs.contains_key(&field.id) {
                    continue;
                }
                let text = trigger.set.get(&field.id).map(triggers::text_of).unwrap_or_default();
                let hint = if triggers::takes_many(field) { "Separate several with commas" } else { "" };
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(text.clone()));
                cx.subscribe(&input, |_, _, event: &InputEvent, cx| Self::typed(event, cx)).detach();
                trigger.inputs.insert(field.id.clone(), (input, text));
            }
        }
    }

    /// The triggers with what was typed, or what is wrong with them.
    fn read_triggers(&self, cx: &App) -> Result<Map<String, Value>, String> {
        let mut all = Map::new();
        for trigger in &self.triggers {
            let mut set = trigger.set.clone();
            if let Some(kind) = self.kinds.iter().find(|k| k.id == trigger.id) {
                for field in &kind.fields {
                    let Some((input, before)) = trigger.inputs.get(&field.id) else { continue };
                    let text = input.read(cx).value().to_string();
                    if text == *before {
                        continue;
                    }
                    match triggers::read(field, &text)? {
                        Some(value) => drop(set.insert(field.id.clone(), value)),
                        None => drop(set.remove(&field.id)),
                    }
                }
                if let Some(why) = triggers::missing(&set, kind) {
                    return Err(why);
                }
            }
            all.insert(trigger.id.clone(), set.into());
        }
        Ok(all)
    }

    /// Everything in the form as it is, also if it can't be saved like this.
    pub fn draft(&self, cx: &App) -> Settings {
        let raw = || self.triggers.iter().map(|t| (t.id.clone(), t.set.clone().into())).collect();
        Settings {
            name: Some(self.name.read(cx).value().trim().to_string()),
            enabled: None,
            kind: Some(if self.shared { "shared" } else { "personal" }.into()),
            triggers: Some(self.read_triggers(cx).unwrap_or_else(|_| raw())),
            prompt: Some(self.prompt.read(cx).value().to_string()),
            tools: Some(self.tools.clone()),
            model: Some(self.model.clone()),
            reasoning_effort: Some(self.effort.clone()),
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.busy || !self.is_ready(cx) {
            return;
        }
        match self.read_triggers(cx) {
            Ok(_) => {
                self.wrong = None;
                cx.emit(FormEvent::Save(Box::new(self.draft(cx))));
            }
            Err(why) => self.wrong = Some(why),
        }
        cx.notify();
    }

    fn is_ready(&self, cx: &App) -> bool {
        !self.name.read(cx).value().trim().is_empty() && !self.prompt.read(cx).value().trim().is_empty()
    }

    pub fn is_picking(&self) -> bool {
        self.picker.is_some()
    }

    pub fn stop_picking(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        cx.notify();
    }

    fn pick_triggers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let item = |kind: &TriggerKind| PickerItem {
            id: kind.id.clone(),
            title: triggers::title(&kind.id, &self.kinds),
            detail: Some(kind.description.clone()).filter(|d| !d.is_empty()),
            visual: PickerVisual::Icon(icon(&kind.id)),
        };
        let items: Vec<_> = self.kinds.iter().map(item).collect();
        let now = self.triggers.iter().map(|t| t.id.clone()).collect();
        let picker = cx.new(|cx| Picker::new("Triggers", "Find a trigger", true, items, now, window, cx));
        cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| {
            this.picker = None;
            if let PickerEvent::Close(chosen) = event {
                // One that GitHub doesn't list can't be chosen again, so it only goes on purpose.
                let listed = |id: &str| this.kinds.iter().any(|k| k.id == id);
                this.triggers.retain(|t| chosen.contains(&t.id) || !listed(&t.id));
                for id in chosen {
                    if !this.triggers.iter().any(|t| t.id == *id) {
                        this.triggers.push(Trigger { id: id.clone(), set: Map::new(), inputs: HashMap::new() });
                    }
                }
                this.make_inputs(window, cx);
            }
            this.name.read(cx).focus_handle(cx).focus(window, cx);
            this.changed(cx);
        })
        .detach();
        self.picker = Some(picker);
        cx.notify();
    }

    // Drawing

    fn trigger_field(&self, at: usize, field: &TriggerField, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let trigger = &self.triggers[at];
        let label = if field.label.is_empty() { super::words(&field.id) } else { field.label.clone() };
        let star = field.required.then(|| div().text_color(color(cx.palette().fg_danger)).child("*"));
        let top = hstack(4.).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(label.clone()).children(star);
        let options = triggers::options(field);
        let id = SharedString::from(format!("{}-{}", trigger.id, field.id));
        let now = trigger.set.get(&field.id).cloned().unwrap_or_default();
        let input: AnyElement = if let Some((input, _)) = trigger.inputs.get(&field.id) {
            Input::new(input).aria_label(label).into_any_element()
        } else if triggers::takes_many(field) {
            let boxes = options.into_iter().enumerate().map(|(i, (value, words))| {
                let field = field.clone();
                let on = triggers::holds(&now, &value);
                Checkbox::new(SharedString::from(format!("{id}-{i}"))).label(words).checked(on).on_change(cx.listener(
                    move |this, _: &bool, _, cx| {
                        triggers::toggle(&mut this.triggers[at].set, &field, &value);
                        this.changed(cx);
                    },
                ))
            });
            hstack(16.).flex_wrap().min_h(px(32.)).children(boxes).into_any_element()
        } else {
            let (view, key) = (cx.weak_entity(), field.id.clone());
            let shown = options.iter().find(|(value, _)| *value == now).map(|(_, words)| words.clone());
            Button::new(id)
                .label(shown.unwrap_or_else(|| "Not set".into()))
                .accessibility_label(label)
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    let none = std::iter::once((Value::Null, "Not set".to_string()));
                    for (value, words) in none.chain(options.clone()) {
                        let (view, key) = (view.clone(), key.clone());
                        let item = PopupMenuItem::new(words).checked(value == now);
                        menu = menu.item(item.on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                let set = &mut this.triggers[at].set;
                                if value.is_null() {
                                    set.remove(&key)
                                } else {
                                    set.insert(key.clone(), value.clone())
                                };
                                this.changed(cx);
                            });
                        }));
                    }
                    menu
                })
                .into_any_element()
        };
        // Days have names here, so nobody needs to know their numbers.
        let about = Some(field.description.clone()).filter(|d| !d.is_empty() && field.id != "day_of_week");
        vstack(4.).min_w(px(220.)).flex_1().child(top).child(input).children(about.map(|about| small_note(about, cx)))
    }

    fn trigger(&self, at: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let trigger = &self.triggers[at];
        let kind = self.kinds.iter().find(|k| k.id == trigger.id).cloned();
        let about = match &kind {
            Some(kind) => kind.description.clone(),
            None if self.kinds.is_empty() => String::new(),
            None => "Oxel can't change this trigger, but it stays as it is.".into(),
        };
        let fields = kind.map(|k| k.fields).unwrap_or_default();
        let title = triggers::title(&trigger.id, &self.kinds);
        let remove = icon_button(("remove-trigger", at), Octicon::X, "Remove this trigger", p);
        vstack(12.)
            .px(px(16.))
            .py(px(12.))
            .when(at > 0, |d| d.border_t_1().border_color(color(p.border_default)))
            .child(
                hstack(12.)
                    .child(octicon(icon(&trigger.id), p.fg_muted))
                    .child(vstack(0.).flex_1().min_w_0().child(strong(title)).child(small_note(about, cx)))
                    .child(remove.on_click(cx.listener(move |this, _, _, cx| {
                        this.triggers.remove(at);
                        this.changed(cx);
                    }))),
            )
            .when(!fields.is_empty(), |d| {
                let fields: Vec<_> = fields.iter().map(|field| self.trigger_field(at, field, cx)).collect();
                d.child(div().flex().flex_wrap().items_start().gap(px(16.)).pl(px(28.)).children(fields))
            })
    }

    fn tool(&self, tool: &Tool, last: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let id = tool.id.clone();
        let title = if tool.title.is_empty() { id.clone() } else { tool.title.clone() };
        let writes = tool.scope.as_deref() == Some("write");
        let on = self.tools.contains(&id);
        let switch = cx.listener(move |this, _: &bool, _, cx| {
            match this.tools.iter().position(|t| *t == id) {
                Some(i) => drop(this.tools.remove(i)),
                None => this.tools.push(id.clone()),
            }
            this.changed(cx);
        });
        let row = Checkbox::new(SharedString::from(format!("tool-{}", tool.id)))
            .accessibility_label(title.clone())
            .checked(on)
            .on_change(switch);
        hstack(12.)
            .px(px(16.))
            .py(px(8.))
            .when(!last, |d| d.border_b_1().border_color(color(p.border_muted)))
            .child(row)
            .child(
                vstack(0.)
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(title))
                    .when(!tool.description.is_empty(), |d| d.child(small_note(tool.description.clone(), cx))),
            )
            .when(writes, |d| d.child(small_note("Can change things", cx)))
    }

    fn tool_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(catalog) = &self.catalog else {
            let state = hub(cx).read(cx).engine.page_state(self.account, &wants::tools(&self.repo).key());
            let words = if state.error.is_some() { "GitHub didn't say which tools there are." } else { "Loading…" };
            return small_note(words, cx).into_any_element();
        };
        let groups = tool_groups(catalog, &self.tools);
        let boxes = groups.into_iter().map(|(title, tools)| {
            let count = tools.len();
            let rows: Vec<_> = tools.iter().enumerate().map(|(i, t)| self.tool(t, i + 1 == count, cx)).collect();
            let head = strong(title)
                .px(px(16.))
                .py(px(8.))
                .bg(color(p.bg_muted))
                .border_b_1()
                .border_color(color(p.border_default))
                .text_size(px(12.));
            boxed(cx).child(head).children(rows)
        });
        vstack(12.).children(boxes.collect::<Vec<_>>()).into_any_element()
    }

    /// Who an automation belongs to. That can't change later.
    fn owner(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let choice = |id: &'static str, name: &'static str, about: &'static str, shared: bool| {
            let radio = Radio::new(id).accessibility_label(name).checked(self.shared == shared);
            hstack(12.)
                .child(radio.on_change(cx.listener(move |this, _, _, cx| {
                    this.shared = shared;
                    this.changed(cx);
                })))
                .child(vstack(0.).child(strong(name)).child(small_note(about, cx)))
        };
        let own = choice("personal", "Personal", "Only you see it, and what it does is done in your name.", false);
        let shared = choice("shared", "Shared", "Everyone who can read the repository sees it.", true);
        vstack(8.).child(field_label("Belongs to", false, cx)).child(own).child(shared)
    }

    fn model(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut models: Vec<String> = MODELS.iter().map(|id| (*id).to_string()).collect();
        if !self.model.is_empty() && !models.contains(&self.model) {
            models.insert(0, self.model.clone());
        }
        let name = |id: &str| if id.is_empty() { "Any model".into() } else { model_name(id) };
        let (view, now) = (cx.weak_entity(), self.model.clone());
        let button = Button::new("automation-model")
            .icon(Octicon::Cpu)
            .label(name(&now))
            .accessibility_label("The model it uses")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for id in std::iter::once(String::new()).chain(models.clone()) {
                    let view = view.clone();
                    let item = PopupMenuItem::new(name(&id)).checked(id == now);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if this.model != id {
                                // How much another model thinks has other names.
                                this.effort.clear();
                            }
                            this.model = id.clone();
                            this.changed(cx);
                        });
                    }));
                }
                menu
            });
        vstack(6.).items_start().child(field_label("Model", false, cx)).child(button)
    }
}

/// A box for rows.
pub fn boxed(cx: &App) -> Div {
    vstack(0.).rounded(px(6.)).border_1().border_color(color(cx.palette().border_default)).overflow_hidden()
}

/// The icon of what a trigger waits for.
pub fn icon(trigger: &str) -> Octicon {
    match trigger {
        "interval" => Octicon::Clock,
        "workflow_run" => Octicon::Play,
        id if id.starts_with("pull_request") => Octicon::GitPullRequest,
        id if id.starts_with("issue") || id.starts_with("sub_issue") => Octicon::IssueOpened,
        id if id.starts_with("discussion") => Octicon::CommentDiscussion,
        id if id.ends_with("_alert") => Octicon::Shield,
        _ => Octicon::Zap,
    }
}

/// The tools to choose from, group by group. Those that are chosen but not offered come last.
fn tool_groups(catalog: &ToolCatalog, chosen: &[String]) -> Vec<(String, Vec<Tool>)> {
    let own = catalog.tool_groups.iter().map(|group| (group.title.clone(), group.tools.clone()));
    let of_server = |server: &McpServer| {
        let every = server.supports_wildcard.then(|| Tool {
            id: format!("{}/*", server.name),
            title: format!("Everything {} offers", server.name),
            ..Default::default()
        });
        (server.name.clone(), every.into_iter().chain(server.tools.iter().cloned()).collect::<Vec<_>>())
    };
    let mut groups: Vec<_> = own.chain(catalog.mcp_servers.iter().map(of_server)).collect();
    groups.retain(|(_, tools)| !tools.is_empty());
    let offered: HashSet<&str> = groups.iter().flat_map(|(_, tools)| tools).map(|t| t.id.as_str()).collect();
    let rest = chosen.iter().filter(|id| !offered.contains(id.as_str()));
    let rest: Vec<Tool> = rest.map(|id| Tool { id: id.clone(), ..Default::default() }).collect();
    if !rest.is_empty() {
        groups.push(("No longer offered".into(), rest));
    }
    groups
}

/// What a tool is called.
pub fn tool_name(id: &str, catalog: Option<&ToolCatalog>) -> String {
    if let Some(server) = id.strip_suffix("/*") {
        return format!("Everything {server} offers");
    }
    let all = catalog.into_iter().flat_map(|c| c.tool_groups.iter().flat_map(|g| &g.tools));
    let known = all.into_iter().find(|t| t.id == id).map(|t| t.title.clone()).filter(|t| !t.is_empty());
    known.unwrap_or_else(|| id.to_string())
}

impl Render for AutomationForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.is_ready(cx) && !self.busy;
        let triggers: Vec<_> = (0..self.triggers.len()).map(|at| self.trigger(at, cx)).collect();
        let state = hub(cx).read(cx).engine.page_state(self.account, &wants::trigger_kinds(&self.repo).key());
        let hint = match (self.kinds.is_empty(), state.error.is_some(), triggers.is_empty()) {
            (true, true, _) => Some("GitHub didn't say which triggers there are."),
            (_, _, true) => Some("Without a trigger it only runs when you start it."),
            _ => None,
        };
        let add = Button::new("add-trigger")
            .small()
            .icon(Octicon::Plus)
            .label("Triggers")
            .accessibility_label("Choose triggers")
            .disabled(self.kinds.is_empty())
            .on_click(cx.listener(|this, _, window, cx| this.pick_triggers(window, cx)));
        let picker = self
            .picker
            .clone()
            .map(|picker| deferred(div().absolute().top(px(32.)).right_0().child(picker)).with_priority(2));
        vstack(24.)
            .child(vstack(6.).child(field_label("Name", true, cx)).child(Input::new(&self.name).aria_label("Name")))
            .child(
                vstack(6.)
                    .child(field_label("What Copilot does", true, cx))
                    .child(Textarea::new(&self.prompt).aria_label("What Copilot does")),
            )
            .child(
                vstack(8.)
                    .child(
                        hstack(8.)
                            .relative()
                            .child(field_label("Starts", false, cx))
                            .child(div().flex_1())
                            .child(add)
                            .children(picker),
                    )
                    .when(!triggers.is_empty(), |d| d.child(boxed(cx).children(triggers)))
                    .children(hint.map(|hint| small_note(hint, cx))),
            )
            .child(vstack(8.).child(field_label("Tools", false, cx)).child(self.tool_box(cx)))
            .child(self.model(cx))
            .when(self.new, |d| d.child(self.owner(cx)))
            .children(self.wrong.clone().map(|why| trouble(format!("{why}."), cx)))
            .child(
                hstack(8.)
                    .child(
                        Button::new("save-automation")
                            .primary()
                            .label(if self.new { "Create automation" } else { "Save changes" })
                            .loading(self.busy)
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                    .child(
                        Button::new("cancel-automation")
                            .label("Cancel")
                            .disabled(self.busy)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FormEvent::Cancel))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn keeps_tools_that_are_gone() {
        let catalog: ToolCatalog = serde_json::from_str(
            r#"{"tool_groups":[{"title":"Issues","tools":[{"id":"github/issue_read","title":"Read issues"}]},
                {"title":"Empty","tools":[]}],"mcp_servers":[{"name":"sentry","tools":[],"supports_wildcard":true}]}"#,
        )
        .unwrap();
        let chosen = ["github/issue_read".to_string(), "sentry/*".into(), "github/telepathy".into()];
        let groups = tool_groups(&catalog, &chosen);
        let shape: Vec<_> = groups.iter().map(|(title, tools)| (title.as_str(), tools[0].id.as_str())).collect();
        assert_eq!(
            shape,
            [("Issues", "github/issue_read"), ("sentry", "sentry/*"), ("No longer offered", "github/telepathy")]
        );
        assert_eq!(tool_name("github/issue_read", Some(&catalog)), "Read issues");
        assert_eq!(tool_name("sentry/*", None), "Everything sentry offers");
        assert_eq!(tool_name("github/telepathy", Some(&catalog)), "github/telepathy");
    }
}
