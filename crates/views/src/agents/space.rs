//! One space: what Copilot should know there, and the code, issues and notes in it.

use std::{collections::HashSet, rc::Rc};

use github::{
    models::Repository,
    spaces::{Resource, Resources, Space},
};
use gpui_kit::{component::button::ButtonVariant, prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Priority, Want, repos as people,
    spaces::{self as wants, NewResource, Owner, Settings, SpaceChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Textarea, TextareaState, WindowExt, color, octicon, time,
};

use super::{
    Leave, Refresh, Start,
    automations::note,
    form::boxed,
    space_form::{SpaceForm, SpaceFormEvent},
    spaces::{act, label, outbox, owner, role_name},
    task,
};
use crate::{
    Page, Route,
    bits::{heading, hstack, icon_button, one_line, page_column, strong, vstack},
    code::state_box,
    hub, refused,
    repos::{small_note, trouble},
};

/// What is being put into the space.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Writing {
    Link,
    /// A text, a new one or the one with this number.
    Text(Option<u64>),
}

pub struct SpacePage {
    account: u64,
    login: String,
    number: u64,
    keys: HashSet<String>,
    /// Unknown until the user's organizations are known.
    owner: Option<Owner>,
    now: Option<Space>,
    resources: Option<Vec<Resource>>,
    /// Texts that are shown whole.
    open: HashSet<u64>,
    form: Option<Entity<SpaceForm>>,
    writing: Option<Writing>,
    link: Entity<InputState>,
    name: Entity<InputState>,
    text: Entity<TextareaState>,
    /// Why the link leads to nothing that a space can hold.
    wrong: Option<&'static str>,
    /// What GitHub doesn't have yet.
    adding: Vec<String>,
    /// The refused change whose words are back where they were written.
    restored: Option<OutboxEntry>,
    refused: Vec<(OutboxEntry, String)>,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl SpacePage {
    pub fn new(account: u64, login: String, number: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe_in(&hub, window, |this, _, change: &Change, window, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => {
                this.find_owner(window, cx);
                this.reload(cx);
            }
            Change::Outbox(account) if *account == this.account => this.look_at_outbox(window, cx),
            Change::Status(account) if *account == this.account => {
                this.find_owner(window, cx);
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let link = cx.new(|cx| InputState::new(window, cx).placeholder("https://github.com/owner/name/issues/1"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 20).placeholder("What Copilot should know"));
        for field in [&link, &name] {
            cx.subscribe(field, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.wrong = None;
                    cx.notify();
                }
            })
            .detach();
        }
        cx.subscribe(&text, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            account,
            login,
            number,
            keys: HashSet::new(),
            owner: None,
            now: None,
            resources: None,
            open: HashSet::new(),
            form: None,
            writing: None,
            link,
            name,
            text,
            wrong: None,
            adding: vec![],
            restored: None,
            refused: vec![],
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.ask(600, cx);
        this.find_owner(window, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn find_owner(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.owner.is_some() {
            return;
        }
        self.owner = owner(self.account, &self.login, cx);
        if self.owner.is_some() {
            self.ask(15, cx);
            self.reload(cx);
            self.look_at_outbox(window, cx);
        }
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        let Some(owner) = self.owner.clone() else { return self.want(people::my_orgs(), max_age, cx) };
        self.want(wants::one(&owner, self.number), max_age, cx);
        self.want(wants::resources(&owner, self.number), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = &self.owner else { return };
        let store = hub(cx).read(cx).store.clone();
        self.now = store.page_as(self.account, &wants::one(owner, self.number).key()).ok().flatten();
        let resources = store.page_as::<Resources>(self.account, &wants::resources(owner, self.number).key());
        self.resources = resources.ok().flatten().map(|answer| answer.resources);
        let ids = self.resources.iter().flatten().filter_map(|r| r.metadata.repository_id);
        for id in ids.collect::<HashSet<_>>() {
            let want = wants::repository(id);
            if !self.keys.contains(&want.key()) {
                self.want(want, 24 * 3600, cx);
            }
        }
        cx.notify();
    }

    /// Whether the user may change it, as far as Oxel can know. GitHub decides about organizations.
    fn may(&self, cx: &App) -> bool {
        let me = hub(cx).read(cx).account(self.account).map(|a| a.login.clone()).unwrap_or_default();
        self.owner.as_ref().is_some_and(|owner| owner.org || owner.login.eq_ignore_ascii_case(&me))
    }

    fn look_at_outbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = outbox(&hub(cx).read(cx).store, self.account).into_iter();
        let ours =
            all.filter(|(_, owner, change)| Some(owner) == self.owner.as_ref() && change.number() == Some(self.number));
        let (failed, waiting): (Vec<_>, Vec<_>) = ours.partition(|(entry, ..)| entry.state == OutboxState::Failed);
        let new = waiting.iter().filter_map(|(_, _, change)| match change {
            SpaceChange::Add { resource, .. } => Some(name_of(resource)),
            _ => None,
        });
        self.adding = new.collect();
        // Somebody pressed "Try again" above, so what is written here is on its way.
        if self.restored.as_ref().is_some_and(|old| waiting.iter().any(|(entry, ..)| entry.id == old.id)) {
            (self.restored, self.form) = (None, None);
            self.stop_writing(window, cx);
        }
        let fresh = failed.iter().rev().find(|(entry, ..)| self.refused.iter().all(|(old, _)| old.id != entry.id));
        let fresh = fresh.cloned();
        self.refused = failed.into_iter().map(|(entry, _, change)| (entry, label(&change).to_string())).collect();
        // What somebody wrote goes back to where it was written.
        if let Some((entry, _, change)) = fresh
            && self.form.is_none()
            && self.writing.is_none()
        {
            let back = match change {
                SpaceChange::Set { settings, .. } if self.now.is_some() => {
                    self.edit(settings, window, cx);
                    true
                }
                SpaceChange::Add { resource: NewResource::Text { name, text }, .. } => {
                    self.write(Writing::Text(None), &name, &text, window, cx);
                    true
                }
                SpaceChange::SetText { id, name, text, .. } => {
                    self.write(Writing::Text(Some(id)), &name, &text, window, cx);
                    true
                }
                SpaceChange::Add { resource, .. } => {
                    self.write(Writing::Link, &link_of(&resource), "", window, cx);
                    true
                }
                _ => false,
            };
            self.restored = back.then_some(entry);
        }
        cx.notify();
    }

    fn change(&mut self, change: SpaceChange, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.clone() else { return };
        if let Some(entry) = self.restored.take() {
            let _ = hub(cx).read(cx).engine.discard(&entry);
        }
        act(self.account, &owner, change, cx);
        cx.notify();
    }

    /// Opens the form, with changes that aren't on GitHub if there are some.
    fn edit(&mut self, with: Settings, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(now), Some(owner)) = (&self.now, self.owner.clone()) else { return };
        let old = Settings::of(now);
        let from = Settings {
            name: with.name.or(old.name),
            description: with.description.or(old.description),
            instructions: with.instructions.or(old.instructions),
            role: with.role.or(old.role),
        };
        let form = cx.new(|cx| SpaceForm::new(false, owner, &from, window, cx));
        cx.subscribe_in(&form, window, |this, form, event: &SpaceFormEvent, window, cx| match event {
            SpaceFormEvent::Changed => {}
            SpaceFormEvent::Save => {
                let settings = form.read(cx).draft(cx);
                this.close_form(window, cx);
                let Some(now) = &this.now else { return };
                let settings = settings.changes(now);
                if !settings.is_empty() {
                    this.change(SpaceChange::Set { number: this.number, settings }, cx);
                }
            }
            SpaceFormEvent::Cancel => this.close_form(window, cx),
        })
        .detach();
        self.form = Some(form);
        self.stop_writing(window, cx);
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    /// Opens the fields for a link, which goes into `first`, or for a text with its name.
    fn write(&mut self, what: Writing, first: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let field = if what == Writing::Link { &self.link } else { &self.name };
        field.update(cx, |field, cx| field.set_value(first.to_string(), window, cx));
        self.text.update(cx, |field, cx| field.set_value(text.to_string(), window, cx));
        field.read(cx).focus_handle(cx).focus(window, cx);
        (self.writing, self.wrong) = (Some(what), None);
        cx.notify();
    }

    fn stop_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.writing, self.wrong) = (None, None);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    /// Whether the text field holds something to save.
    fn has_text(&self, cx: &App) -> bool {
        !self.text.read(cx).value().trim().is_empty() && !self.name.read(cx).value().trim().is_empty()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(writing), true) = (self.writing, self.may(cx)) else { return };
        let number = self.number;
        let change = match writing {
            Writing::Link => match read_link(&self.link.read(cx).value()) {
                Ok(resource) => SpaceChange::Add { number, resource },
                Err(why) => {
                    self.wrong = Some(why);
                    return cx.notify();
                }
            },
            Writing::Text(_) if !self.has_text(cx) => return,
            Writing::Text(id) => {
                let name = self.name.read(cx).value().trim().to_string();
                let text = self.text.read(cx).value().to_string();
                match id {
                    Some(id) => SpaceChange::SetText { number, id, name, text },
                    None => SpaceChange::Add { number, resource: NewResource::Text { name, text } },
                }
            }
        };
        self.change(change, cx);
        self.stop_writing(window, cx);
    }

    fn remove(&mut self, resource: &Resource, window: &mut Window, cx: &mut Context<Self>) {
        let change = SpaceChange::Remove { number: self.number, id: resource.id };
        // The rest is still on GitHub and can be added again.
        if route_of(resource, "o/r").is_some() {
            return self.change(change, cx);
        }
        let (title, view) = (format!("Remove {}?", self.title_of(resource, cx)), cx.weak_entity());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, change) = (view.clone(), change.clone());
            dialog
                .title(title.clone())
                .description("It is only in this space, so it can't be brought back.")
                .show_cancel(true)
                .ok_text("Remove")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.change(change.clone(), cx));
                    true
                })
        });
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(now), Some(owner)) = (&self.now, &self.owner) else { return };
        let view = cx.weak_entity();
        // GitHub wants the permission `user` for this one thing. It allows far more, so Oxel doesn't ask.
        if !owner.org && hub(cx).read(cx).engine.has_scope(self.account, "user") == Some(false) {
            let title = format!("Delete {} on GitHub", now.title());
            let url = match now.html_url.starts_with("https://github.com/") {
                true => now.html_url.clone(),
                false => Route::Space { owner: self.login.clone(), number: self.number }.url(),
            };
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let url = url.clone();
                dialog
                    .title(title.clone())
                    .description(
                        "To delete a personal space, GitHub wants the permission to change your whole profile. Oxel \
                         doesn't ask for that, but you can delete the space on github.com.",
                    )
                    .show_cancel(true)
                    .ok_text("Open on GitHub")
                    .on_ok(move |_, _, cx| {
                        crate::leave(&url, crate::Gap::Access, cx);
                        true
                    })
            });
            return;
        }
        let title = format!("Delete {}?", now.title());
        let about = if owner.org {
            "It is deleted for everyone in the organization, with the texts in it, and can't be brought back."
        } else {
            "It is deleted with the texts in it, and can't be brought back."
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(title.clone())
                .description(about)
                .show_cancel(true)
                .ok_text("Delete space")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.change(SpaceChange::Delete { number: this.number }, cx);
                        let account = this.account;
                        hub(cx).clone().update(cx, |h, cx| h.open(account, Route::Spaces, false, cx));
                    });
                    true
                })
        });
    }

    /// The repository of a resource. GitHub only tells its number, so the name comes a little later.
    fn repo_of(&self, resource: &Resource, cx: &App) -> Option<String> {
        let id = resource.metadata.repository_id?;
        let repo = hub(cx).read(cx).saved::<Repository>(self.account, &wants::repository(id));
        repo.map(|repo| repo.full_name.clone()).filter(|name| !name.is_empty())
    }

    fn title_of(&self, resource: &Resource, cx: &App) -> String {
        let of = &resource.metadata;
        let repo = || match (self.repo_of(resource, cx), of.repository_id) {
            (Some(name), _) => name,
            (None, Some(id))
                if hub(cx).read(cx).engine.page_state(self.account, &wants::repository(id).key()).error.is_some() =>
            {
                "A repository you can't see".into()
            }
            _ => "…".into(),
        };
        match (resource.kind.as_str(), of.number) {
            ("repository", _) => repo(),
            ("github_file", _) if !of.file_path.is_empty() => of.file_path.clone(),
            ("github_issue" | "github_pull_request", Some(number)) => format!("{}#{number}", repo()),
            _ if !of.name.trim().is_empty() => of.name.clone(),
            (kind, _) => kind_name(kind),
        }
    }

    // Drawing

    fn head(&self, now: &Space, may: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let org = self.owner.as_ref().is_some_and(|owner| owner.org);
        let mut facts = vec![self.login.clone()];
        facts.extend(role_name(&now.base_role, org).map(String::from));
        if !now.updated_at.is_empty() {
            facts.push(format!("Changed {}", time::ago(&now.updated_at, time::now())));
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
        let about = Some(now.description.trim().to_string()).filter(|about| !about.is_empty());
        vstack(4.)
            .child(hstack(8.).child(div().min_w_0().flex_1().child(heading(now.title().to_string()).truncate())).when(
                may,
                |d| {
                    d.child(
                        Button::new("edit")
                            .icon(Octicon::Pencil)
                            .label("Edit")
                            .on_click(cx.listener(|this, _, window, cx| this.edit(Settings::default(), window, cx))),
                    )
                    .child(more)
                },
            ))
            .children(about.map(|about| div().child(about)))
            .child(small_note(facts.join(" · "), cx))
    }

    fn write_box(&self, writing: Writing, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (fields, name, ready): (AnyElement, _, _) = match writing {
            Writing::Link => (
                vstack(8.)
                    .child(Input::new(&self.link).aria_label("Link"))
                    .child(match self.wrong {
                        Some(why) => trouble(why, cx),
                        None => small_note("The address of a repository, a file, an issue or a pull request.", cx),
                    })
                    .into_any_element(),
                "Add",
                !self.link.read(cx).value().trim().is_empty(),
            ),
            Writing::Text(id) => (
                vstack(8.)
                    .child(Input::new(&self.name).aria_label("Name"))
                    .child(Textarea::new(&self.text).aria_label("Text"))
                    .into_any_element(),
                if id.is_some() { "Save" } else { "Add" },
                self.has_text(cx),
            ),
        };
        vstack(8.).p(px(16.)).child(fields).child(
            hstack(8.)
                .child(div().flex_1())
                .child(
                    Button::new("stop-writing")
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| this.stop_writing(window, cx))),
                )
                .child(
                    Button::new("save-resource")
                        .primary()
                        .label(name)
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                ),
        )
    }

    fn row(&self, at: usize, resource: &Resource, may: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if self.writing == Some(Writing::Text(Some(resource.id))) {
            let line = div().when(at > 0, |d| d.border_t_1().border_color(color(p.border_muted)));
            return line.child(self.write_box(Writing::Text(Some(resource.id)), cx)).into_any_element();
        }
        let of = &resource.metadata;
        let title = self.title_of(resource, cx);
        let route = self.repo_of(resource, cx).and_then(|repo| route_of(resource, &repo));
        let (id, account, open) = (resource.id, self.account, self.open.contains(&resource.id));
        let has_text = !of.text.trim().is_empty();
        let detail = match resource.kind.as_str() {
            "github_file" => self.repo_of(resource, cx).unwrap_or_default(),
            _ if has_text => one_line(&of.text),
            kind => kind_name(kind),
        };
        let row = hstack(12.)
            .id(("resource", at))
            .px(px(16.))
            .h(px(41.))
            .child(octicon(icon(&resource.kind), p.fg_muted))
            .child(div().flex_none().max_w(relative(0.6)).truncate().child(title.clone()))
            .child(small_note(detail, cx).flex_1().min_w_0().truncate());
        let leads = route.is_some() || has_text;
        let row = match route {
            Some(route) => row.role(Role::Link).aria_label(title).on_click(move |e: &ClickEvent, _, cx| {
                let (route, background) = (route.clone(), e.modifiers().secondary(cx));
                hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
            }),
            None if has_text => row.role(Role::Button).aria_label(title).aria_expanded(open).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !this.open.remove(&id) {
                        this.open.insert(id);
                    }
                    cx.notify();
                },
            )),
            None => row,
        };
        let row = row.when(leads, |d| d.cursor_pointer().hover(|s| s.bg(color(p.control_transparent_bg_hover))));
        let text = (open && has_text).then(|| {
            div()
                .px(px(16.))
                .py(px(12.))
                .bg(color(p.bg_muted))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(task::text(("resource-text", at).into(), at as u64 + 2, of.text.trim()))
        });
        vstack(0.)
            .when(at > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .child(self.with_buttons(row, resource, may, cx))
            .children(text)
            .into_any_element()
    }

    fn with_buttons(&self, row: Stateful<Div>, of: &Resource, may: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        if !may {
            return row;
        }
        let p = cx.palette();
        let (text, gone) = (of.clone(), of.clone());
        let edit = (of.kind == "free_text").then(|| {
            icon_button(("edit-text", of.id), Octicon::Pencil, "Edit text", p).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    let (name, words) = (&text.metadata.name, &text.metadata.text);
                    this.write(Writing::Text(Some(text.id)), name, words, window, cx);
                },
            ))
        });
        let remove = icon_button(("remove", of.id), Octicon::X, "Remove from the space", p).on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                this.remove(&gone, window, cx);
            },
        ));
        row.child(hstack(4.).flex_none().children(edit).child(remove))
    }

    fn contents(&self, may: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let all = self.resources.clone().unwrap_or_default();
        let mut rows: Vec<_> = all.iter().enumerate().map(|(at, one)| self.row(at, one, may, cx)).collect();
        for name in &self.adding {
            let line = hstack(12.).px(px(16.)).h(px(41.)).child(octicon(Octicon::Clock, p.fg_muted));
            let line = line.when(!rows.is_empty(), |d| d.border_t_1().border_color(color(p.border_muted)));
            let name = small_note(format!("Adding {name}…"), cx).flex_1().min_w_0().truncate();
            rows.push(line.child(name).into_any_element());
        }
        if rows.is_empty() {
            let want = self.owner.as_ref().map(|owner| wants::resources(owner, self.number).key());
            let state = want.map(|key| hub(cx).read(cx).engine.page_state(self.account, &key)).unwrap_or_default();
            let words = match state.error {
                Some(error) => format!("{}.", refused::why(&error)),
                None if self.resources.is_none() => "Loading…".into(),
                None => "Nothing in it yet, so Copilot only has the instructions.".into(),
            };
            rows.push(div().px(px(16.)).py(px(12.)).child(small_note(words, cx)).into_any_element());
        }
        let new = self.writing.filter(|writing| !matches!(writing, Writing::Text(Some(_))));
        let add = |id: &'static str, icon, name: &'static str, what: Writing| {
            let button = Button::new(id).icon(icon).label(name);
            button.on_click(cx.listener(move |this, _, window, cx| this.write(what, "", "", window, cx)))
        };
        let link = add("add-link", Octicon::Link, "Add from GitHub", Writing::Link);
        let text = add("add-text", Octicon::Note, "Add text", Writing::Text(None));
        vstack(8.)
            .child(hstack(8.).child(strong("Copilot answers from").flex_1()).when(may, |d| d.child(link).child(text)))
            .children(new.map(|writing| boxed(cx).child(self.write_box(writing, cx))))
            .child(boxed(cx).children(rows))
    }
}

/// What kind of thing it is, also if Oxel doesn't know it.
fn kind_name(kind: &str) -> String {
    match kind {
        "repository" => "Repository".into(),
        "github_file" => "File".into(),
        "free_text" => "Text".into(),
        "github_issue" => "Issue".into(),
        "github_pull_request" => "Pull request".into(),
        "media_content" => "Picture".into(),
        "uploaded_text_file" => "Uploaded file".into(),
        kind => super::words(kind),
    }
}

fn icon(kind: &str) -> Octicon {
    match kind {
        "repository" => Octicon::Repo,
        "github_file" => Octicon::File,
        "github_issue" => Octicon::IssueOpened,
        "github_pull_request" => Octicon::GitPullRequest,
        "media_content" => Octicon::Image,
        "uploaded_text_file" => Octicon::Paperclip,
        "free_text" => Octicon::Note,
        _ => Octicon::Stack,
    }
}

/// Where a resource leads, if it is something on GitHub.
fn route_of(resource: &Resource, repo: &str) -> Option<Route> {
    let (repo, of) = (repo.to_string(), &resource.metadata);
    match resource.kind.as_str() {
        "repository" => Some(Route::Repo(repo)),
        "github_file" => Some(Route::Code { repo, rev: "HEAD".into(), path: of.file_path.clone() }),
        "github_issue" => Some(Route::Issue { repo, number: of.number? }),
        "github_pull_request" => Some(Route::pull(repo, of.number?)),
        _ => None,
    }
}

fn name_of(resource: &NewResource) -> String {
    match resource {
        NewResource::Repository { repo } => repo.clone(),
        NewResource::File { path, .. } => path.clone(),
        NewResource::Issue { repo, number } | NewResource::Pull { repo, number } => format!("{repo}#{number}"),
        NewResource::Text { name, .. } => name.clone(),
    }
}

fn link_of(resource: &NewResource) -> String {
    let route = match resource.clone() {
        NewResource::Repository { repo } => Route::Repo(repo),
        NewResource::File { repo, path } => {
            let folder = Route::Code { repo, rev: "HEAD".into(), path }.url();
            return folder.replacen("/tree/HEAD/", "/blob/HEAD/", 1);
        }
        NewResource::Issue { repo, number } => Route::Issue { repo, number },
        NewResource::Pull { repo, number } => Route::pull(repo, number),
        NewResource::Text { .. } => return String::new(),
    };
    route.url()
}

/// What an address stands for: a link to github.com, or just `owner/name`.
fn read_link(text: &str) -> Result<NewResource, &'static str> {
    let text = text.trim();
    let short = text.split('/').count() == 2 && !text.contains([':', '#', ' ']);
    let route = if short { Route::from_url(&format!("https://github.com/{text}")) } else { Route::from_url(text) };
    match route.map(|r| r.split().0) {
        Some(Route::Repo(repo)) => Ok(NewResource::Repository { repo }),
        Some(Route::Code { repo, path, .. }) if path.is_empty() => Ok(NewResource::Repository { repo }),
        Some(Route::Code { repo, path, .. } | Route::Lines { repo, path, .. }) => {
            let folder = text.split_once(repo.as_str()).is_some_and(|(_, rest)| rest.starts_with("/tree/"));
            if folder {
                Err("A space can hold a file or a whole repository, but not a folder.")
            } else {
                Ok(NewResource::File { repo, path })
            }
        }
        Some(Route::Issue { repo, number }) => Ok(NewResource::Issue { repo, number }),
        Some(Route::Pull { repo, number, .. }) => Ok(NewResource::Pull { repo, number }),
        _ => Err("This isn't the address of a repository, a file, an issue or a pull request on GitHub."),
    }
}

impl Focusable for SpacePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SpacePage {
    fn title(&self, _: &App) -> SharedString {
        self.now.as_ref().map_or("Space".into(), |now| now.title().to_string().into())
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Space", self.login).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Stack, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Space { owner: self.login.clone(), number: self.number })
    }
}

impl Render for SpacePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let may = self.may(cx);
        let banners = refused::banners(&self.refused, cx);
        let content: AnyElement = match (&self.now, &self.form) {
            (None, _) => {
                let key = match &self.owner {
                    Some(owner) => wants::one(owner, self.number).key(),
                    None => people::my_orgs().key(),
                };
                let state = hub(cx).read(cx).engine.page_state(self.account, &key);
                let view = cx.weak_entity();
                let retry = Rc::new(move |cx: &mut App| {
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
                .child(heading("Edit space"))
                .children(banners)
                .child(form.clone())
                .into_any_element(),
            (Some(now), None) => {
                let now = now.clone();
                let how = now.general_instructions.trim();
                let how = if how.is_empty() {
                    small_note("None.", cx).into_any_element()
                } else {
                    let text = task::text("space-instructions".into(), 1, how);
                    boxed(cx).child(div().px(px(16.)).py(px(12.)).child(text)).into_any_element()
                };
                vstack(24.)
                    .child(self.head(&now, may, cx))
                    .when(!may, |d| d.child(note("You can look at this space, but only its owner can change it.", cx)))
                    .children(banners)
                    .child(vstack(8.).child(strong("Instructions")).child(how))
                    .child(self.contents(may, cx))
                    .into_any_element()
            }
        };
        div()
            .id("space-page")
            .key_context("Agents")
            .track_focus(&self.focus)
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Start, window, cx| match &this.form {
                Some(form) => form.clone().update(cx, |form, cx| form.save(cx)),
                None => this.save(window, cx),
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            // Escape alone doesn't throw away what was typed.
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .child(page_column(window).py(px(24.)).child(content))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn reads_what_a_link_leads_to() {
        let repo = || "acme/rocket".to_string();
        let whole = Ok(NewResource::Repository { repo: repo() });
        assert_eq!(read_link(" acme/rocket "), whole);
        assert_eq!(read_link("https://github.com/acme/rocket"), whole);
        let file = Ok(NewResource::File { repo: repo(), path: "src/main.rs".into() });
        assert_eq!(read_link("https://github.com/acme/rocket/blob/main/src/main.rs"), file);
        assert_eq!(read_link("https://github.com/acme/rocket/blob/main/src/main.rs#L3-L5"), file);
        assert!(read_link("https://github.com/acme/rocket/tree/main/src").unwrap_err().contains("not a folder"));
        let issue = NewResource::Issue { repo: repo(), number: 38 };
        assert_eq!(read_link("https://github.com/acme/rocket/issues/38"), Ok(issue));
        let pull = NewResource::Pull { repo: repo(), number: 42 };
        assert_eq!(read_link("https://github.com/acme/rocket/pull/42/files"), Ok(pull));
        for wrong in ["", "rocket", "acme/rocket#38", "https://example.com/acme/rocket", "https://github.com/acme"] {
            assert!(read_link(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_refused_link_comes_back_as_it_was() {
        for new in [
            NewResource::Repository { repo: "o/r".into() },
            NewResource::File { repo: "o/r".into(), path: "a b/c.md".into() },
            NewResource::Issue { repo: "o/r".into(), number: 1 },
            NewResource::Pull { repo: "o/r".into(), number: 2 },
        ] {
            assert_eq!(read_link(&link_of(&new)), Ok(new));
        }
    }
}
