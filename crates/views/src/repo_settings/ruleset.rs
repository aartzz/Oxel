//! One ruleset: to read, or for admins to change. Nothing is sent before "Save", because rules only
//! make sense together.

use std::collections::HashMap;

use github::editing::Branch;
use gpui_kit::{prelude::*, *};
use serde_json::{Value, json};
use sync::{
    Priority, Want, code, editing,
    repo_settings::SettingChange,
    rulesets::{self as rs, Field, Kind},
    wants,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Switch, color, octicon,
};

use super::{
    form::{Form, Status, progress, refusal},
    meta,
    rules::{confirm, in_words, state},
};
use crate::{
    Route,
    bits::{hstack, strong, tag, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::{small_note, trouble},
    route::SettingsTab,
};

/// A ruleset made elsewhere, for the page of a new one.
#[derive(Default)]
struct Handed(Option<Value>);

impl Global for Handed {}

pub(super) fn hand_over(ruleset: Value, cx: &mut App) {
    cx.set_global(Handed(Some(ruleset)));
}

const STATES: [(&str, &str); 3] = [
    ("active", "Refuses what breaks a rule."),
    ("evaluate", "Refuses nothing, and shows what would have been refused. Needs GitHub Enterprise."),
    ("disabled", "Does nothing."),
];

const BYPASS: [(&str, u64); 5] =
    [("RepositoryRole", 5), ("RepositoryRole", 2), ("RepositoryRole", 4), ("OrganizationAdmin", 1), ("DeployKey", 0)];

pub(super) struct Ruleset {
    account: u64,
    repo: String,
    id: Option<u64>,
    /// What GitHub had when the changes began.
    before: Value,
    draft: Value,
    form: Entity<Form>,
    /// Text fields, by the place in the draft that they fill in.
    inputs: HashMap<String, Entity<InputState>>,
    /// The version whose changes show.
    version: Option<u64>,
    note: Option<String>,
    sent: bool,
    tries: Tries,
}

impl Ruleset {
    pub fn new(account: u64, repo: String, id: Option<u64>, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(account, repo.clone(), cx));
        cx.observe(&form, |this, _, cx| this.follow(cx)).detach();
        let handed = if id.is_none() && cx.has_global::<Handed>() { cx.global_mut::<Handed>().0.take() } else { None };
        let draft = if id.is_none() { handed.unwrap_or_else(rs::fresh_ruleset) } else { Value::Null };
        let mut this = Self {
            account,
            repo,
            id,
            before: Value::Null,
            draft,
            form,
            inputs: HashMap::new(),
            version: None,
            note: None,
            sent: false,
            tries: Tries::default(),
        };
        start(&mut this, cx);
        this
    }

    fn change(&self) -> SettingChange {
        let before = self.id.map(|_| self.before.clone());
        SettingChange::Ruleset { before, body: rs::sendable(&self.draft) }
    }

    /// Asks GitHub again after a conflict, so that the page can show what the other person did.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if let (Some(id), Status::Refused(old)) = (self.id, self.form.read(cx).status(&self.change()))
            && old.0.error.as_deref().is_some_and(|e| e.contains(rs::CHANGED))
            && self.sent
        {
            self.sent = false;
            hub(cx).read(cx).engine.want(self.account, rs::ruleset(&self.repo, id), Priority::Now, 0);
        }
        cx.notify();
    }

    fn saved(&self, cx: &App) -> Option<std::rc::Rc<Value>> {
        hub(cx).read(cx).saved::<Value>(self.account, &rs::ruleset(&self.repo, self.id?))
    }

    /// The ruleset as GitHub has it now, if somebody else changed it.
    fn conflict(&self, cx: &App) -> Option<Value> {
        let now = self.saved(cx)?;
        (rs::sendable(&now) != rs::sendable(&self.before)).then(|| (*now).clone())
    }

    fn fixed(&self, cx: &App) -> bool {
        let admin = meta(self.account, &self.repo, cx).is_some_and(|meta| meta.permissions.admin);
        !admin || (self.id.is_some() && self.before["source_type"] != "Repository")
    }

    fn take(&mut self, ruleset: Value, cx: &mut Context<Self>) {
        self.draft = ruleset;
        self.inputs.clear();
        cx.notify();
    }

    fn set(&mut self, path: &str, value: Value, cx: &mut Context<Self>) {
        // A part that isn't there yet, such as the parameters of a rule, is made.
        let mut at = &mut self.draft;
        for key in path.trim_start_matches('/').split('/') {
            at = match key.parse::<usize>() {
                Ok(i) if at.is_array() => &mut at[i],
                _ => {
                    if !at.is_object() {
                        *at = json!({});
                    }
                    &mut at[key]
                }
            };
        }
        *at = value;
        cx.notify();
    }

    fn at(&self, path: &str) -> Value {
        self.draft.pointer(path).cloned().unwrap_or_default()
    }

    /// The text field for a place. What is typed goes through `read` into the draft.
    fn text(
        &mut self,
        path: &str,
        now: String,
        read: impl Fn(&str) -> Option<Value> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = self.inputs.get(path) {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(now));
        let place = path.to_string();
        cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(value) = read(&input.read(cx).value())
            {
                this.set(&place, value, cx);
            }
        })
        .detach();
        self.inputs.insert(path.into(), input.clone());
        input
    }

    /// Names that can be taken away, a field to add one, and some to choose from.
    #[allow(clippy::too_many_arguments)]
    fn names(
        &mut self,
        path: &str,
        label: &str,
        names: Vec<String>,
        offers: Vec<String>,
        put: impl Fn(&Value, Vec<String>) -> Value + Clone + 'static,
        read: fn(&str, &str) -> Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = format!("add:{path}");
        let input = self.inputs.get(&key).cloned().unwrap_or_else(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Type, then press Return"));
            let (place, put) = (path.to_string(), put.clone());
            cx.subscribe_in(&input, window, move |this, input, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::PressEnter { .. }) {
                    return;
                }
                let target = this.draft["target"].as_str().unwrap_or("branch").to_string();
                let Some(name) = read(&input.read(cx).value(), &target) else { return };
                let old = this.at(&place);
                let mut names = names_in(&old);
                names.push(name);
                this.set(&place, put(&old, names), cx);
                input.update(cx, |input, cx| input.set_value("", window, cx));
            })
            .detach();
            self.inputs.insert(key, input.clone());
            input
        });
        let p = cx.palette();
        let chips = names.iter().enumerate().map(|(i, name)| {
            let (place, put) = (path.to_string(), put.clone());
            let words = rs::pattern_words(name);
            let away = Button::new(SharedString::from(format!("away:{path}:{i}"))).icon(Octicon::X).ghost().xsmall();
            let away =
                away.accessibility_label(format!("Take away {words}")).on_click(cx.listener(move |this, _, _, cx| {
                    let old = this.at(&place);
                    let mut names = names_in(&old);
                    if i < names.len() {
                        names.remove(i);
                    }
                    this.set(&place, put(&old, names), cx);
                }));
            hstack(4.)
                .pl(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .child(words)
                .child(away)
        });
        let chips: Vec<_> = chips.collect();
        let offers = offers.into_iter().filter(|offer| !names.contains(offer)).take(8).map(|offer| {
            let (place, put, words) = (path.to_string(), put.clone(), rs::pattern_words(&offer));
            Button::new(SharedString::from(format!("offer:{path}:{offer}")))
                .icon(Octicon::Plus)
                .ghost()
                .small()
                .label(words)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let old = this.at(&place);
                    let mut names = names_in(&old);
                    names.push(offer.clone());
                    this.set(&place, put(&old, names), cx);
                }))
        });
        let offers: Vec<_> = offers.collect();
        vstack(6.)
            .child(label.to_string())
            .when(!chips.is_empty(), |d| d.child(hstack(6.).flex_wrap().children(chips)))
            .child(div().max_w(px(360.)).child(Input::new(&input).aria_label(format!("Add to {label}"))))
            .when(!offers.is_empty(), |d| d.child(hstack(4.).flex_wrap().children(offers)))
    }

    fn pick(
        &self,
        path: &str,
        label: &str,
        options: Vec<(Value, SharedString)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let now = self.at(path);
        let words = options.iter().find(|o| o.0 == now).map_or("Choose".into(), |o| o.1.clone());
        let (view, path) = (cx.weak_entity(), path.to_string());
        Button::new(SharedString::from(format!("pick:{path}")))
            .accessibility_label(format!("{label}: {words}"))
            .label(words)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (value, words) in options.clone() {
                    let (view, path, on) = (view.clone(), path.clone(), value == now);
                    menu = menu.item(PopupMenuItem::new(words).checked(on).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| this.set(&path, value.clone(), cx));
                    }));
                }
                menu
            })
    }

    fn field(&mut self, field: &'static Field, path: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let now = self.at(path);
        let line = |control: AnyElement| hstack(16.).child(div().flex_1().min_w_0().child(field.name)).child(control);
        match field.kind {
            Kind::Switch => {
                let place = path.to_string();
                let switch = Switch::new(SharedString::from(path.to_string())).accessibility_label(field.name);
                let switch = switch.checked(now == json!(true));
                line(
                    switch
                        .on_click(cx.listener(move |this, on: &bool, _, cx| this.set(&place, json!(on), cx)))
                        .into_any_element(),
                )
            }
            Kind::Number(least, most) => {
                let read = move |typed: &str| {
                    typed.trim().parse().ok().filter(|n| (least..=most).contains(n)).map(|n: u64| json!(n))
                };
                let input = self.text(path, now.as_u64().map(|n| n.to_string()).unwrap_or_default(), read, window, cx);
                let wrong = read(&input.read(cx).value()).is_none();
                let wrong = wrong.then(|| {
                    small_note(format!("From {least} to {most}"), cx).text_color(color(cx.palette().fg_danger))
                });
                let label = Input::new(&input).aria_label(field.name);
                line(hstack(8.).children(wrong).child(div().w(px(90.)).child(label)).into_any_element())
            }
            Kind::Text => {
                let input =
                    self.text(path, now.as_str().unwrap_or_default().into(), |typed| Some(json!(typed)), window, cx);
                line(div().w(px(260.)).child(Input::new(&input).aria_label(field.name)).into_any_element())
            }
            Kind::Pick(words) => {
                let options = words.iter().map(|(id, words)| (json!(id), (*words).into())).collect();
                line(self.pick(path, field.name, options, cx).into_any_element())
            }
            Kind::Some(words) => {
                let on = field.names(&now);
                let all = words.iter().map(|(id, words)| {
                    let (place, on, id) = (path.to_string(), on.clone(), id.to_string());
                    let is = on.contains(&id);
                    let button = Button::new(SharedString::from(format!("{path}:{id}"))).small().label(*words);
                    let button = button.when(is, |b| b.icon(Octicon::Check));
                    // GitHub wants at least one.
                    button.disabled(is && on.len() == 1).on_click(cx.listener(move |this, _, _, cx| {
                        let mut on = on.clone();
                        if is {
                            on.retain(|o| *o != id)
                        } else {
                            on.push(id.clone())
                        }
                        this.set(&place, json!(on), cx);
                    }))
                });
                let all: Vec<_> = all.collect();
                line(hstack(4.).flex_wrap().children(all).into_any_element())
            }
            Kind::Names | Kind::Keyed(..) => {
                let offers = match field.id {
                    "required_status_checks" => self.seen_checks(cx),
                    "code_scanning_tools" => vec!["CodeQL".into()],
                    _ => vec![],
                };
                let read = |typed: &str, _: &str| Some(typed.trim().to_string()).filter(|t| !t.is_empty());
                let put = move |old: &Value, names: Vec<String>| field.with_names(old, &names);
                self.names(path, field.name, field.names(&now), offers, put, read, window, cx)
            }
        }
    }

    fn default_branch(&self, cx: &App) -> String {
        meta(self.account, &self.repo, cx).map(|meta| meta.default_branch.clone()).unwrap_or_default()
    }

    /// Checks that ran for the default branch lately.
    fn seen_checks(&self, cx: &App) -> Vec<String> {
        let want = wants::check_runs(&self.repo, &self.default_branch(cx));
        let Some(answer) = hub(cx).read(cx).saved::<Value>(self.account, &want) else { return vec![] };
        let runs = answer.as_array().or(answer["check_runs"].as_array()).cloned().unwrap_or_default();
        let mut names: Vec<String> = runs.iter().filter_map(|run| run["name"].as_str().map(Into::into)).collect();
        names.sort();
        names.dedup();
        names
    }

    fn main_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let name = self.text(
            "/name",
            self.draft["name"].as_str().unwrap_or_default().into(),
            |t| Some(json!(t.trim())),
            window,
            cx,
        );
        let states = STATES.iter().map(|(id, _)| (json!(id), rs::state_words(id).into())).collect();
        let about = STATES.iter().find(|s| self.draft["enforcement"] == s.0).map_or("", |s| s.1);
        let targets = ["branch", "tag", "push"].map(|id| (json!(id), rs::target_words(id).into())).into();
        // GitHub can't turn a ruleset for branches into one for tags.
        let target = match self.id {
            Some(_) => {
                div().child(rs::target_words(self.draft["target"].as_str().unwrap_or_default())).into_any_element()
            }
            None => self.pick("/target", "Target", targets, cx).into_any_element(),
        };
        let line = |name: &'static str, about: &'static str, control: AnyElement| {
            hstack(16.).child(vstack(2.).flex_1().min_w_0().child(name).child(small_note(about, cx))).child(control)
        };
        let import = self.id.is_none().then(|| {
            let button = Button::new("ruleset-import").small().label("Import from a file…");
            hstack(0.).child(button.on_click(cx.listener(|this, _, _, cx| this.import(cx))))
        });
        let rows = [
            line("Name", "", div().w(px(260.)).child(Input::new(&name).aria_label("Name")).into_any_element()),
            line("Target", "What it is about.", target),
        ];
        let state = self.pick("/enforcement", "State", states, cx).into_any_element();
        let state =
            hstack(16.).child(vstack(2.).flex_1().min_w_0().child("State").child(small_note(about, cx))).child(state);
        card("Ruleset", "All of its rules hold together.", cx).children(import).children(rows).child(state)
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Import".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let read = std::fs::read_to_string(&path).map_err(|e| format!("The file can't be read: {e}."));
            let read = read.and_then(|text| rs::imported(&text));
            let _ = this.update(cx, |this, cx| match read {
                Ok(ruleset) => {
                    this.note = None;
                    this.take(ruleset, cx);
                }
                Err(why) => {
                    this.note = Some(why);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn export(&self, cx: &mut Context<Self>) {
        let text = serde_json::to_string_pretty(&rs::sendable(&self.before)).unwrap_or_default();
        let folder = std::env::home_dir().unwrap_or_default().join("Downloads");
        let name = format!("{}.json", self.before["name"].as_str().unwrap_or("ruleset").replace('/', "-"));
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = chosen.await else { return };
            if let Err(e) = std::fs::write(&to, text) {
                let _ = this.update(cx, |this, cx| {
                    this.note = Some(format!("The file can't be written: {e}."));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn where_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let tag = self.draft["target"] == "tag";
        let put = |_: &Value, names: Vec<String>| json!(names);
        let all: Vec<String> = if tag { vec!["~ALL".into()] } else { vec!["~DEFAULT_BRANCH".into(), "~ALL".into()] };
        let mut parts = vec![];
        for (part, label, offers) in [("include", "Covers", all), ("exclude", "Leaves out", vec![])] {
            let path = format!("/conditions/ref_name/{part}");
            let names = rs::patterns(&self.draft, part);
            parts.push(self.names(&path, label, names, offers, put, rs::full_pattern, window, cx));
        }
        let main = self.default_branch(cx);
        let branches = hub(cx).read(cx).saved::<Vec<Branch>>(self.account, &editing::branches(&self.repo));
        let caught = branches.filter(|_| !tag).map(|all| {
            let names = all.iter().map(|b| b.name.as_str());
            let caught: Vec<_> = names.filter(|name| rs::covers(&self.draft, name, &main)).collect();
            let more = caught.len().saturating_sub(12);
            let shown = caught.iter().take(12).map(|name| tag_of(name, cx));
            let head = match caught.len() {
                0 => "No branch of now is caught.".to_string(),
                n => format!("Catches {n} of {} branches now{}", all.len(), if more > 0 { ", such as" } else { "" }),
            };
            vstack(6.).child(small_note(head, cx)).child(hstack(6.).flex_wrap().children(shown))
        });
        let about = "* stands for anything up to a slash, and **/ for any folders: release/**/* catches release/1 and release/a/b.";
        card(if tag { "Which tags" } else { "Which branches" }, about, cx).children(parts).children(caught)
    }

    fn bypass_card(&self, cx: &mut Context<Self>) -> Div {
        let card = card("Who may bypass", "Nobody else gets around the rules, not even admins.", cx);
        let Some(actors) = self.draft["bypass_actors"].as_array().cloned() else {
            return card.child(small_note("GitHub didn't say who may bypass. That stays as it is.", cx));
        };
        let view = cx.weak_entity();
        let rows = actors.iter().enumerate().map(|(i, actor)| {
            let mut plain = actor.clone();
            plain["bypass_mode"] = json!("always");
            let words = rs::bypass_words(&plain);
            let modes =
                vec![(json!("always"), "Always".into()), (json!("pull_request"), "Only in pull requests".into())];
            let mode = self.pick(&format!("/bypass_actors/{i}/bypass_mode"), &words, modes, cx);
            let away = Button::new(("bypass-away", i))
                .icon(Octicon::Trash)
                .ghost()
                .accessibility_label(format!("Remove {words}"));
            let away = away.on_click(cx.listener(move |this, _, _, cx| {
                if let Some(all) = this.draft["bypass_actors"].as_array_mut().filter(|all| i < all.len()) {
                    all.remove(i);
                }
                cx.notify();
            }));
            hstack(8.).child(div().flex_1().min_w_0().child(words)).child(mode).child(away)
        });
        let rows: Vec<_> = rows.collect();
        let org = meta(self.account, &self.repo, cx).is_some_and(|meta| meta.owner.kind == "Organization");
        let add =
            Button::new("bypass-add").small().label("Add").dropdown_caret(true).dropdown_menu(move |mut menu, _, _| {
                for (kind, id) in BYPASS.into_iter().filter(|(kind, _)| org || *kind != "OrganizationAdmin") {
                    let id = if kind == "DeployKey" { Value::Null } else { json!(id) };
                    let actor = json!({ "actor_id": id, "actor_type": kind, "bypass_mode": "always" });
                    let there = actors.iter().any(|a| a["actor_type"] == kind && a["actor_id"] == actor["actor_id"]);
                    let (view, words) = (view.clone(), rs::bypass_words(&actor));
                    menu = menu.item(PopupMenuItem::new(words).disabled(there).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if let Some(all) = this.draft["bypass_actors"].as_array_mut() {
                                all.push(actor.clone());
                            }
                            cx.notify();
                        });
                    }));
                }
                menu
            });
        let shut = rs::shuts_everyone_out(&self.draft)
            .then(|| trouble("Nobody could push there any more, not even you. Add somebody who may bypass.", cx));
        card.children(rows).child(hstack(0.).child(add)).children(shut)
    }

    fn rules_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let target = self.draft["target"].as_str().unwrap_or("branch").to_string();
        let rules = self.draft["rules"].as_array().cloned().unwrap_or_default();
        let place = |id: &str| rules.iter().position(|rule| rule["type"] == id);
        let mut rows = vec![];
        for kind in rs::RULES {
            let at = place(kind.id);
            if at.is_none() && !kind.targets.contains(&target.as_str()) {
                continue;
            }
            let switch = Switch::new(kind.id).accessibility_label(kind.name).checked(at.is_some());
            let switch = switch.on_click(cx.listener(move |this, on: &bool, _, cx| {
                // Another rule may take this place now, so the fields are made anew.
                this.inputs.retain(|key, _| !key.contains("/rules/"));
                let Some(rules) = this.draft["rules"].as_array_mut() else { return };
                match on {
                    true => rules.push(rs::fresh_rule(kind)),
                    false => rules.retain(|rule| rule["type"] != kind.id),
                }
                cx.notify();
            }));
            let words = vstack(2.).flex_1().min_w_0().child(strong(kind.name)).child(small_note(kind.says, cx));
            let mut row = vstack(10.).py(px(10.)).border_t_1().border_color(color(cx.palette().border_muted));
            row = row.child(hstack(16.).child(words).child(switch));
            if let Some(i) = at {
                for field in kind.fields {
                    let path = format!("/rules/{i}/parameters/{}", field.id);
                    row = row.child(div().pl(px(24.)).child(self.field(field, &path, window, cx)));
                }
            }
            rows.push(row);
        }
        let odd = rules.iter().filter(|rule| rs::rule_kind(rule["type"].as_str().unwrap_or_default()).is_none());
        let odd: Vec<_> = odd.collect();
        let odd = (!odd.is_empty()).then(|| {
            let note = small_note("These stay exactly as they are when you save.", cx);
            vstack(8.).pt(px(10.)).child(in_words(odd, cx)).child(note)
        });
        card("Rules", "What has to hold, or is refused.", cx).children(rows).children(odd)
    }

    fn save_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let changes = rs::differences(&self.before, &self.draft);
        let new = self.id.is_none();
        let status = self.form.read(cx).status(&self.change());
        let busy = matches!(status, Status::Waiting | Status::Saving);
        let conflict = self.conflict(cx).filter(|_| !busy && !changes.is_empty());
        let nameless = self.draft["name"].as_str().is_none_or(str::is_empty);
        let lines = changes.iter().filter(|_| !new).map(|change| {
            let p = cx.palette();
            let mark = if change.loosens {
                octicon(Octicon::Alert, p.fg_attention)
            } else {
                octicon(Octicon::Dot, p.fg_muted)
            };
            hstack(8.).items_start().child(mark).child(div().flex_1().min_w_0().child(change.words.clone()))
        });
        let lines: Vec<_> = lines.collect();
        let save = Button::new("ruleset-save").primary().label(if new { "Create" } else { "Save changes" });
        let save = save.disabled(busy || nameless || conflict.is_some() || (!new && changes.is_empty()));
        let save = save.on_click(cx.listener(|this, _, window, cx| this.ask_save(window, cx)));
        // The conflict box has its own way back.
        let undo = (!new && conflict.is_none() && !changes.is_empty()).then(|| {
            Button::new("ruleset-undo")
                .label("Undo all")
                .on_click(cx.listener(|this, _, _, cx| this.take(this.before.clone(), cx)))
        });
        let trouble_box = match (&conflict, &status) {
            (Some(theirs), _) => Some(self.conflict_box(theirs.clone(), cx)),
            (None, Status::Refused(old)) => Some(refusal(&self.form, old, cx)),
            _ => None,
        };
        let title = if new {
            "Create it"
        } else if lines.is_empty() {
            "No changes yet"
        } else {
            "Your changes"
        };
        let head = card(title, "Nothing is sent before you save.", cx).children(lines).children(trouble_box);
        head.child(hstack(8.).child(save).children(undo).children(progress(&status, cx))).into_any_element()
    }

    fn conflict_box(&self, theirs: Value, cx: &mut Context<Self>) -> Div {
        let did = rs::differences(&self.before, &theirs);
        let did: Vec<_> = did.into_iter().map(|d| small_note(format!("• {}", d.words), cx)).collect();
        let (a, b) = (theirs.clone(), theirs);
        let take =
            Button::new("conflict-theirs").label("Drop my changes").on_click(cx.listener(move |this, _, _, cx| {
                this.settle(cx);
                this.before = a.clone();
                this.take(a.clone(), cx);
            }));
        let keep =
            Button::new("conflict-mine").label("Keep mine instead").on_click(cx.listener(move |this, _, _, cx| {
                this.settle(cx);
                this.before = b.clone();
                cx.notify();
            }));
        vstack(8.)
            .child(trouble("Somebody else changed this ruleset in the meantime:", cx))
            .children(did)
            .child(small_note("With yours, theirs is undone. The list shows that before you save.", cx))
            .child(hstack(8.).flex_wrap().child(take).child(keep))
    }

    /// Forgets the refused change, now that somebody decided.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if let Status::Refused(old) = self.form.read(cx).status(&self.change()) {
            let _ = hub(cx).read(cx).engine.discard(&old.0);
        }
    }

    fn ask_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut lines: Vec<String> = match self.id {
            Some(_) => {
                rs::differences(&self.before, &self.draft).into_iter().filter(|d| d.loosens).map(|d| d.words).collect()
            }
            None => vec![],
        };
        if rs::shuts_everyone_out(&self.draft) {
            lines.push("Nobody can push there any more, not even you.".into());
        }
        if lines.is_empty() {
            return self.save(cx);
        }
        let view = cx.weak_entity();
        let go = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.save(cx));
        };
        confirm("Allow more than now?", lines, "Save anyway", go, window, cx);
    }

    fn to_the_list(&self, cx: &mut Context<Self>) {
        let route = Route::RepoSettings { repo: self.repo.clone(), page: SettingsTab::Rules };
        hub(cx).clone().update(cx, |hub, cx| hub.open(self.account, route, false, cx));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let change = self.change();
        self.sent = true;
        self.form.update(cx, |form, cx| form.send(change, cx));
        if self.id.is_none() {
            self.to_the_list(cx);
        }
    }

    fn versions_card(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let want = rs::versions(&self.repo, id);
        let Some(all) = hub(cx).read(cx).saved::<Vec<Value>>(self.account, &want) else {
            return missing(self, &want, "GitHub keeps no earlier versions here.", cx);
        };
        let now = github::auth::now() as i64;
        let mut rows = vec![];
        for (i, entry) in all.iter().enumerate() {
            let Some(version) = entry["version_id"].as_u64() else { continue };
            let open = self.version == Some(version);
            let when = ui::time::ago(entry["updated_at"].as_str().unwrap_or_default(), now);
            let words = if i == 0 { format!("The current one, {when}") } else { format!("Version {version}, {when}") };
            let show = (i > 0).then(|| {
                let button = Button::new(("version", version)).small().label(if open { "Hide" } else { "Compare" });
                button.on_click(cx.listener(move |this, _, _, cx| {
                    this.version = (!open).then_some(version);
                    hub(cx).read(cx).engine.want(
                        this.account,
                        rs::version(&this.repo, id, version),
                        Priority::Now,
                        3600,
                    );
                    cx.notify();
                }))
            });
            rows.push(hstack(8.).child(div().flex_1().child(words)).children(show));
            if !open {
                continue;
            }
            let want = rs::version(&self.repo, id, version);
            let Some(old) = hub(cx).read(cx).saved::<Value>(self.account, &want) else {
                rows.push(div().child(missing(self, &want, "This version is gone.", cx)));
                continue;
            };
            let state = old["state"].clone();
            let back = rs::differences(&self.before, &state);
            let same = back.is_empty();
            let lines: Vec<_> = back.into_iter().map(|d| small_note(format!("• {}", d.words), cx)).collect();
            let restore = Button::new("version-restore").small().label("Restore").disabled(same);
            let restore = restore.on_click(cx.listener(move |this, _, _, cx| {
                // Only what can be sent. The rest says which ruleset this is.
                let mut draft = this.before.clone();
                if let (Some(draft), Value::Object(old)) = (draft.as_object_mut(), rs::sendable(&state)) {
                    draft.extend(old);
                }
                this.take(draft, cx);
            }));
            let head = if same { "It's the same as now." } else { "Going back to it means:" };
            rows.push(
                vstack(6.).pl(px(24.)).child(head).children(lines).child(
                    hstack(8.).child(restore).child(small_note("You can look at it again before you save.", cx)),
                ),
            );
        }
        card("Earlier versions", "Compare one with now, and go back to it.", cx).children(rows).into_any_element()
    }

    fn end_card(&self, id: u64, cx: &mut Context<Self>) -> Div {
        let export =
            Button::new("ruleset-export").label("Export…").on_click(cx.listener(|this, _, _, cx| this.export(cx)));
        let drop = SettingChange::DropRuleset { id };
        let status = self.form.read(cx).status(&drop);
        let refused = if let Status::Refused(old) = &status { Some(refusal(&self.form, old, cx)) } else { None };
        let delete =
            Button::new("ruleset-delete").danger().label("Delete").on_click(cx.listener(move |this, _, window, cx| {
                let rules = this.before["rules"].as_array().cloned().unwrap_or_default();
                let mut lines = vec!["These rules hold no longer, unless another ruleset has them too:".to_string()];
                lines.extend(rules.iter().map(|rule| rs::rule_name(rule["type"].as_str().unwrap_or_default())));
                let (view, drop) = (cx.weak_entity(), drop.clone());
                let go = move |_: &mut Window, cx: &mut App| {
                    let _ = view.update(cx, |this, cx| {
                        this.form.update(cx, |form, cx| form.send(drop.clone(), cx));
                        this.to_the_list(cx);
                    });
                };
                let name = this.before["name"].as_str().unwrap_or_default();
                confirm(format!("Delete “{name}”?"), lines, "Delete", go, window, cx);
            }));
        card("File and deletion", "The file has GitHub's own format, so it works in other repositories too.", cx)
            .children(refused)
            .child(hstack(8.).child(export).child(delete).children(progress(&status, cx)))
    }

    fn reading(&self, cx: &App) -> Div {
        let set = &self.before;
        let list =
            |part: &str| rs::patterns(set, part).iter().map(|p| rs::pattern_words(p)).collect::<Vec<_>>().join(", ");
        let (covers, out) = (list("include"), list("exclude"));
        let target = rs::target_words(set["target"].as_str().unwrap_or_default());
        let about =
            if out.is_empty() { format!("{target}: {covers}") } else { format!("{target}: {covers}. Not {out}") };
        let rules = set["rules"].as_array().map(Vec::as_slice).unwrap_or_default();
        let head = hstack(8.).child(state(set["enforcement"].as_str().unwrap_or_default(), cx));
        let from = set["source"].as_str().filter(|_| set["source_type"] != "Repository");
        let why = from.map_or("Only admins of the repository can change it.".into(), |from| {
            format!("Set by {from}. It can only be changed there.")
        });
        card(set["name"].as_str().unwrap_or_default().to_string(), about, cx)
            .child(head)
            .child(in_words(rules, cx))
            .child(small_note(why, cx))
    }
}

/// The names in a list, whatever its entries look like.
fn names_in(list: &Value) -> Vec<String> {
    let name = |entry: &Value| {
        let name = entry.as_str().or(entry["context"].as_str()).or(entry["tool"].as_str());
        name.map(String::from)
    };
    list.as_array().into_iter().flatten().filter_map(name).collect()
}

fn tag_of(name: &str, cx: &App) -> Div {
    let p = cx.palette();
    tag(name.to_string(), p.fg_muted, p.border_default)
}

impl Part for Ruleset {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut all = vec![code::repository(&self.repo)];
        all.extend(self.id.map(|id| rs::ruleset(&self.repo, id)));
        if (self.id.is_none() || !self.before.is_null()) && !self.fixed(cx) {
            all.push(editing::branches(&self.repo));
            all.push(wants::check_runs(&self.repo, &self.default_branch(cx)));
            all.extend(self.id.map(|id| rs::versions(&self.repo, id)));
        }
        all
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(now) = self.saved(cx) {
            let (untouched, arrived) = (self.draft == self.before, rs::sendable(&now) == rs::sendable(&self.draft));
            if self.before.is_null() || untouched || arrived {
                self.before = (*now).clone();
                if !arrived {
                    self.inputs.clear();
                }
                self.draft = self.before.clone();
            }
        }
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Ruleset {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(id) = self.id.filter(|_| self.before.is_null()) {
            return missing(self, &rs::ruleset(&self.repo, id), "There is no such ruleset.", cx);
        }
        if self.fixed(cx) {
            return scrolled("ruleset", self.reading(cx));
        }
        let mut all = vstack(24.).children(self.note.clone().map(|note| trouble(note, cx)));
        all = all.child(self.main_card(window, cx));
        if self.draft["target"] != "push" {
            all = all.child(self.where_card(window, cx));
        }
        all = all.child(self.bypass_card(cx)).child(self.rules_card(window, cx)).child(self.save_card(cx));
        if let Some(id) = self.id {
            all = all.child(self.versions_card(id, cx)).child(self.end_card(id, cx));
        }
        scrolled("ruleset", all)
    }
}
