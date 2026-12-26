//! The form for a new repository, as at github.com/new.

use github::models::License;
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use store::Change;
use sync::{Action, Priority, repos as wants, repos::NewRepo};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Input, InputState, Octicon, Selectable, color, time,
};

use super::{
    Making, Submit, field_label,
    name::{NameEvent, RepoName},
    open_new, outcome, small_note, trouble, visibility,
};
use crate::{
    Page, Route,
    bits::{heading, hstack, leads_to, page_column, strong, vstack},
    hub,
    picker::{Picker, PickerEvent, PickerFooter, PickerItem, PickerVisual},
};

/// What the user chose the last time.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Usual {
    pub owner: String,
    pub private: bool,
    readme: bool,
    gitignore: Option<String>,
    license: Option<String>,
}

impl Default for Usual {
    fn default() -> Self {
        // Nobody publishes something by accident then.
        Self { owner: String::new(), private: true, readme: false, gitignore: None, license: None }
    }
}

impl Usual {
    fn key(account: u64) -> String {
        format!("new-repo:{account}")
    }

    pub fn of(account: u64, cx: &App) -> Self {
        hub(cx).read(cx).store.setting(&Self::key(account)).ok().flatten().unwrap_or_default()
    }

    pub fn save(&self, account: u64, cx: &App) {
        let _ = hub(cx).read(cx).store.set_setting(&Self::key(account), self);
    }
}

/// Files GitHub can put in to start with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    Gitignore,
    License,
}

pub struct NewRepoPage {
    account: u64,
    template: Option<String>,
    all_branches: bool,
    name: Entity<RepoName>,
    about: Entity<InputState>,
    usual: Usual,
    picker: Option<(Start, Entity<Picker>)>,
    /// The change GitHub hasn't answered yet.
    asked: Option<u64>,
    error: Option<String>,
    focus: FocusHandle,
}

/// "New" and "Import" are two sides of one page.
pub fn new_or_import(account: u64, import: bool) -> Div {
    let one = |id: &'static str, icon, label: &'static str, on: bool, route: Route| {
        let button = Button::new(id).icon(icon).label(label).when(!on, ButtonVariants::ghost);
        button.selected(on).on_click(move |e, _, cx| {
            let (route, background) = (route.clone(), e.modifiers().secondary(cx));
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
        })
    };
    hstack(4.).child(one("new", Octicon::Repo, "New", !import, Route::NewRepo { template: None })).child(one(
        "import",
        Octicon::RepoPush,
        "Import",
        import,
        Route::Import,
    ))
}

impl NewRepoPage {
    pub fn new(account: u64, template: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let usual = Usual::of(account, cx);
        let owner = Some(usual.owner.clone()).filter(|o| !o.is_empty());
        let name = cx.new(|cx| RepoName::new(account, owner, None, "", window, cx));
        cx.subscribe(&name, |this, _, event: &NameEvent, cx| match event {
            NameEvent::Change => cx.notify(),
            NameEvent::Enter => this.submit(cx),
        })
        .detach();
        let about = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Outbox(account) if *account == this.account => this.look(cx),
            Change::Page(account, key)
                if *account == this.account
                    && [wants::gitignore_templates().key(), wants::licenses().key()].contains(key) =>
            {
                this.fill_picker(cx);
            }
            _ => {}
        })
        .detach();
        if template.is_none() {
            let engine = &hub(cx).read(cx).engine;
            for want in [wants::gitignore_templates(), wants::licenses()] {
                engine.want(account, want, Priority::Now, 24 * 60 * 60);
            }
        }
        Self {
            account,
            template,
            all_branches: false,
            name,
            about,
            usual,
            picker: None,
            asked: None,
            error: None,
            focus: cx.focus_handle(),
        }
    }

    fn set_private(&mut self, private: bool, cx: &mut Context<Self>) {
        self.usual.private = private;
        self.name.update(cx, RepoName::forgive);
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx);
        if self.asked.is_some() || !name.is_ready(cx) {
            return;
        }
        let from_template = self.template.is_some();
        let start = |file: &Option<String>| file.clone().filter(|_| !from_template);
        let new = NewRepo {
            owner: name.owner().login.clone(),
            org: name.owner().org,
            name: name.name(cx),
            description: self.about.read(cx).value().trim().to_string(),
            private: self.usual.private,
            readme: self.usual.readme && !from_template,
            gitignore: start(&self.usual.gitignore),
            license: start(&self.usual.license),
            template: self.template.clone(),
            all_branches: self.all_branches,
        };
        self.usual.owner.clone_from(&new.owner);
        match hub(cx).read(cx).engine.create(self.account, Action::CreateRepo(new)) {
            Ok(id) => (self.asked, self.error) = (Some(id), None),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        match self.asked.and_then(|id| outcome(self.account, id, cx)) {
            None => return,
            Some(Ok(created)) => {
                self.asked = None;
                self.usual.save(self.account, cx);
                if let Some(from) = self.template.clone() {
                    Making { from, fork: false, since: time::now() }.save(self.account, &created.repo, cx);
                }
                open_new(self.account, created.repo, cx);
            }
            Some(Err(why)) => {
                self.asked = None;
                self.name.update(cx, |name, cx| name.refuse(why, cx));
            }
        }
        cx.notify();
    }

    fn items(&self, start: Start, cx: &App) -> Option<Vec<PickerItem>> {
        let hub = hub(cx).read(cx);
        let visual = PickerVisual::Icon(if start == Start::License { Octicon::Law } else { Octicon::File });
        let item = |id: &str, title: &str, detail: Option<String>| PickerItem {
            id: id.into(),
            title: title.into(),
            detail,
            visual: visual.clone(),
        };
        match start {
            Start::Gitignore => {
                let names = hub.saved::<Vec<String>>(self.account, &wants::gitignore_templates())?;
                Some(names.iter().map(|name| item(name, name, None)).collect())
            }
            Start::License => {
                let licenses = hub.saved::<Vec<License>>(self.account, &wants::licenses())?;
                Some(licenses.iter().map(|l| item(&l.key, &l.name, l.spdx_id.clone())).collect())
            }
        }
    }

    fn open_picker(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some_and(|(open, _)| open == start) {
            cx.notify();
            return;
        }
        let (title, hint, chosen) = match start {
            Start::Gitignore => (".gitignore template", "Filter templates", &self.usual.gitignore),
            Start::License => ("License", "Filter licenses", &self.usual.license),
        };
        let none = chosen.is_some().then(|| PickerFooter { label: "None".into(), icon: Some(Octicon::X) });
        let items = self.items(start, cx);
        let (chosen, loading) = (chosen.iter().cloned().collect(), items.is_none());
        let picker = cx.new(|cx| {
            let picker = Picker::new(title, hint, false, items.unwrap_or_default(), chosen, window, cx);
            picker.with_footer(none).with_loading(loading)
        });
        cx.subscribe(&picker, move |this, _, event: &PickerEvent, cx| {
            this.picker = None;
            let chosen = match event {
                PickerEvent::Close(chosen) => chosen.first().cloned(),
                PickerEvent::Footer => None,
            };
            match start {
                Start::Gitignore => this.usual.gitignore = chosen,
                Start::License => this.usual.license = chosen,
            }
            cx.notify();
        })
        .detach();
        self.picker = Some((start, picker));
        cx.notify();
    }

    fn fill_picker(&mut self, cx: &mut Context<Self>) {
        if let Some((start, picker)) = self.picker.clone()
            && let Some(items) = self.items(start, cx)
        {
            picker.update(cx, |picker, cx| picker.set_items(items, false, cx));
        }
        cx.notify();
    }

    fn start_with(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let line = |title: &'static str, about: &'static str, control: AnyElement| {
            hstack(16.)
                .px(px(16.))
                .py(px(12.))
                .child(vstack(0.).flex_1().min_w_0().child(strong(title)).child(small_note(about, cx)))
                .child(control)
        };
        let readme = Checkbox::new("readme").accessibility_label("Add a README").checked(self.usual.readme);
        let readme = readme.on_change(cx.listener(|this, on: &bool, _, cx| {
            this.usual.readme = *on;
            cx.notify();
        }));
        let license = self.usual.license.as_ref().map(|key| {
            let known = hub(cx).read(cx).saved::<Vec<License>>(self.account, &wants::licenses());
            let name = known.and_then(|all| all.iter().find(|l| l.key == *key).map(|l| l.name.clone()));
            name.unwrap_or_else(|| key.clone())
        });
        let choose = |start: Start, id: &'static str, chosen: Option<String>| {
            let button = Button::new(id).label(chosen.unwrap_or_else(|| "None".into())).dropdown_caret(true);
            let button = button
                .max_w(px(260.))
                .on_click(cx.listener(move |this, _, window, cx| this.open_picker(start, window, cx)));
            let open = self.picker.as_ref().filter(|(open, _)| *open == start);
            let picker = open.map(|(_, picker)| {
                deferred(div().absolute().top(px(36.)).right_0().child(picker.clone())).with_priority(2)
            });
            div().relative().flex_none().child(button).children(picker).into_any_element()
        };
        let gitignore = choose(Start::Gitignore, "gitignore", self.usual.gitignore.clone());
        let license = choose(Start::License, "license", license);
        let border = color(p.border_default);
        vstack(0.)
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .child(line("Add a README", "Where a longer description goes.", readme.into_any_element()))
            .child(
                line("Add .gitignore", "Which files git doesn't track.", gitignore).border_t_1().border_color(border),
            )
            .child(
                line("Add a license", "What others may do with your code.", license).border_t_1().border_color(border),
            )
    }

    fn template_box(&self, template: &str, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let link = leads_to(div().id("template"), self.account, Route::Repo(template.into()));
        let all = Checkbox::new("all-branches").label("Include all branches").checked(self.all_branches);
        vstack(8.)
            .px(px(16.))
            .py(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .child(
                hstack(4.)
                    .child("Starts with the files of")
                    .child(link.text_color(color(p.fg_link)).child(template.to_string())),
            )
            .child(all.on_change(cx.listener(|this, on: &bool, _, cx| {
                this.all_branches = *on;
                cx.notify();
            })))
    }
}

impl Focusable for NewRepoPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl Page for NewRepoPage {
    fn title(&self, _: &App) -> SharedString {
        "New repository".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Repo, cx.palette().fg_muted)
    }
}

/// The frame of a form: as wide as github.com's, and scrolling if the window is low.
pub fn form(id: &'static str, focus: &FocusHandle, window: &Window, cx: &App, inner: Div) -> Stateful<Div> {
    let column = page_column(window).max_w(px(768.)).pt(px(24.)).pb(px(64.)).child(inner);
    div()
        .id(id)
        .key_context("RepoForm")
        .track_focus(focus)
        .size_full()
        .overflow_y_scroll()
        .bg(color(cx.palette().bg_default))
        .child(column)
}

impl Render for NewRepoPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let what = if self.usual.private { "a private" } else { "a public" };
        let whose = self.name.read(cx).owner().clone();
        let whose = if whose.org { format!("the organization {}", whose.login) } else { "your account".into() };
        let ready = self.name.read(cx).is_ready(cx);
        let busy = self.asked.is_some();
        let create = Button::new("create").primary().label("Create repository").loading(busy).disabled(!ready || busy);
        let template = self.template.clone();
        let rest = match &template {
            Some(template) => self.template_box(template, cx).into_any_element(),
            None => {
                vstack(8.).child(field_label("Start with", false, cx)).child(self.start_with(cx)).into_any_element()
            }
        };
        let inner = vstack(24.)
            .child(new_or_import(self.account, false))
            .child(
                vstack(4.).child(heading("Create a new repository")).child(
                    div()
                        .text_color(color(cx.palette().fg_muted))
                        .child("A repository holds the files of a project and everything that happened to them."),
                ),
            )
            .child(self.name.clone())
            .child(vstack(6.).child(field_label("Description", false, cx)).child(Input::new(&self.about)))
            .child(visibility(self.usual.private, &view, Self::set_private, cx))
            .child(rest)
            .children(self.error.clone().map(|e| trouble(e, cx)))
            .child(
                hstack(12.)
                    .child(create.on_click(cx.listener(|this, _, _, cx| this.submit(cx))))
                    .child(small_note(format!("You are creating {what} repository in {whose}."), cx)),
            );
        form("new-repo-page", &self.focus, window, cx, inner)
            .on_action(cx.listener(|this, _: &Submit, _, cx| this.submit(cx)))
    }
}
