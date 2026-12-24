//! The projects beside an issue or pull request, with their fields.

use std::rc::Rc;

use github::{
    issue_fields::STATUS,
    projects::{Field, InProject, Project, ProjectAnswer, ProjectName, ThreadProjectsAnswer, Value},
};
use gpui_kit::{prelude::*, *};
use store::{OutboxEntry, OutboxState};
use sync::{
    Action, Edit,
    issue_links::LinkChange,
    projects::{NewValue, ProjectChange, project, thread_projects},
};
use ui::{ActiveLook, Button, ButtonVariants, Input, InputEvent, InputState, Octicon, Palette, Small, color, octicon};

use super::{ThreadPage, side::PickerKind};
use crate::{
    bits::{hstack, icon_button, vstack},
    create, hub, open_link,
    picker::{Picker, PickerEvent, PickerFooter},
    project::{
        cells::{format_date, tinted_pill},
        edit::{chosen_change, chosen_ids, field_choices, parse_typed, typed_text},
        ops::is_pending,
    },
    refused,
    sign_in::SignInAgain,
};

/// Projects change their fields rarely.
const FRESH_FIELDS: u64 = 600;
/// More projects than this don't get their fields asked for.
const MOST: usize = 5;

/// What the issue's own fields are filed under, where those of a project have the id of its item.
pub(super) const THIS_ISSUE: &str = "this-issue";

/// The field of a project, or of the issue itself, that is being changed.
pub(super) struct FieldEdit {
    item: String,
    field: Field,
    before: String,
    with: With,
}

enum With {
    Menu(Entity<Picker>),
    Typing { input: Entity<InputState>, wrong: Option<&'static str> },
}

/// How a project is written in searches, which also tells projects apart in a menu.
pub(super) fn project_id(project: &ProjectName) -> String {
    format!("{}/{}", project.owner.login, project.number)
}

impl ThreadPage {
    fn sees_projects(&self, cx: &App) -> Option<bool> {
        hub(cx).read(cx).engine.has_scope(self.subject.account, "project")
    }

    fn projects_answer(&self, cx: &App) -> Option<Rc<ThreadProjectsAnswer>> {
        let want = thread_projects(&self.subject.repo, self.subject.number);
        hub(cx).read(cx).saved(self.subject.account, &want)
    }

    pub(super) fn in_projects(&self, cx: &App) -> Vec<InProject> {
        self.projects_answer(cx).map(|answer| answer.items().cloned().collect()).unwrap_or_default()
    }

    /// A query of its own, because without the scope it fails as a whole.
    pub(super) fn ask_projects(&mut self, max_age: u64, cx: &App) {
        if self.sees_projects(cx) == Some(true) {
            self.want(thread_projects(&self.subject.repo, self.subject.number), max_age, cx);
        }
    }

    /// What the fields of these projects can be set to.
    pub(super) fn ask_fields(&mut self, cx: &App) {
        for item in self.in_projects(cx).iter().take(MOST) {
            let want = project(&item.project.owner.login, item.project.number);
            if !self.keys.contains(&want.key()) {
                self.want(want, FRESH_FIELDS, cx);
            }
        }
    }

    fn act_on_project(&mut self, project: &ProjectName, change: ProjectChange, cx: &mut Context<Self>) {
        let (owner, number) = (project.owner.login.clone(), project.number);
        let action = Action::Project { owner, number, project: project.id.clone(), change };
        let _ = hub(cx).read(cx).engine.act(self.subject.account, action);
        cx.notify();
    }

    /// Puts it into the projects that were ticked, and takes it out of the others.
    pub(super) fn change_projects(&mut self, before: &[String], chosen: &[String], cx: &mut Context<Self>) {
        for item in self.in_projects(cx) {
            let id = project_id(&item.project);
            if before.contains(&id) && !chosen.contains(&id) && !is_pending(&item.id) {
                self.act_on_project(&item.project, ProjectChange::Delete { item: item.id.clone() }, cx);
            }
        }
        let (repo, number) = (self.subject.repo.clone(), self.subject.number);
        for card in create::load_projects(self.subject.account, &repo, cx) {
            let project = ProjectName { id: card.id, number: card.number, owner: card.owner, ..Default::default() };
            let id = project_id(&project);
            if chosen.contains(&id) && !before.contains(&id) {
                let add = ProjectChange::Add { repo: repo.clone(), item_number: number, set: vec![] };
                self.act_on_project(&project, add, cx);
            }
        }
    }

    fn change_field(&mut self, change: ProjectChange, cx: &mut Context<Self>) {
        let (item, field, value) = match &change {
            ProjectChange::Set { item, field, value } => (item, field, Some(value)),
            ProjectChange::Clear { item, field } => (item, field, None),
            _ => return,
        };
        if item == THIS_ISSUE {
            let change = match value {
                Some(NewValue::Choice(id)) if field == STATUS => LinkChange::Status { id: id.clone() },
                // There is always one.
                None if field == STATUS => return,
                value => LinkChange::Field { id: field.clone(), value: value.cloned() },
            };
            return self.act(Edit::Link(change), cx);
        }
        let Some(found) = self.in_projects(cx).into_iter().find(|i| i.id == *item) else { return };
        self.act_on_project(&found.project, change, cx);
    }

    fn edit_field(&mut self, item: &InProject, field: &Field, window: &mut Window, cx: &mut Context<Self>) {
        // A press on the button of an open menu closes it.
        if let Some(open) = self.field_edit.take()
            && open.item == item.id
            && open.field.id == field.id
        {
            return cx.notify();
        }
        let value = item.value(&field.id);
        let before = typed_text(value.clone());
        let choices = field_choices(field, cx.palette());
        let with = if matches!(field.data_type.as_str(), "TEXT" | "NUMBER" | "DATE") {
            let hint = if field.data_type == "DATE" { "2026-12-31 or +7" } else { "" };
            let text = before.clone();
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(text));
            input.update(cx, |input, cx| input.focus(window, cx));
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => this.finish_typing(window, cx),
                _ => {}
            })
            .detach();
            With::Typing { input, wrong: None }
        } else {
            let ticked = chosen_ids(value);
            let footer = (!ticked.is_empty() && field.id != STATUS)
                .then(|| PickerFooter { label: "Clear".into(), icon: Some(Octicon::X) });
            let hint = format!("Filter {}", field.name.to_lowercase());
            let several = field.data_type == "MULTI_SELECT";
            let (title, was) = (field.name.clone(), ticked.clone());
            let picker = cx.new(|cx| Picker::new(title, hint, several, choices, was, window, cx).with_footer(footer));
            let (item, field, kind) = (item.id.clone(), field.id.clone(), field.data_type.clone());
            cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| {
                this.field_edit = None;
                this.focus.clone().focus(window, cx);
                let change = match event {
                    PickerEvent::Footer => Some(ProjectChange::Clear { item: item.clone(), field: field.clone() }),
                    PickerEvent::Close(chosen) => chosen_change(&item, &field, &kind, &ticked, chosen),
                };
                if let Some(change) = change {
                    this.change_field(change, cx);
                }
                cx.notify();
            })
            .detach();
            With::Menu(picker)
        };
        self.field_edit = Some(FieldEdit { item: item.id.clone(), field: field.clone(), before, with });
        cx.notify();
    }

    fn finish_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FieldEdit { item, field, before, with: With::Typing { input, wrong } }) = &mut self.field_edit else {
            return;
        };
        let typed = input.read(cx).value().trim().to_string();
        let change = if typed == *before {
            None
        } else if typed.is_empty() {
            Some(ProjectChange::Clear { item: item.clone(), field: field.id.clone() })
        } else {
            match parse_typed(field, &typed) {
                Ok(value) => Some(ProjectChange::Set { item: item.clone(), field: field.id.clone(), value }),
                Err(why) => {
                    *wrong = Some(why);
                    return cx.notify();
                }
            }
        };
        self.field_edit = None;
        self.focus.clone().focus(window, cx);
        if let Some(change) = change {
            self.change_field(change, cx);
        }
        cx.notify();
    }

    /// The fields that the owner gives every issue, and the status.
    pub(super) fn fields_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let known = self.model.fields.as_ref()?;
        let p = cx.palette();
        let heading =
            div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(color(p.fg_muted)).child("Fields");
        let rows: Vec<_> = known
            .fields
            .iter()
            .map(|(field, may)| {
                let value = known.values.value(&field.id);
                self.field_row(&field.name, &known.values, may.then(|| field.clone()), value, cx)
            })
            .collect();
        let section = vstack(4.).py(px(16.)).border_b_1().border_color(color(p.border_muted));
        Some(section.child(heading).children(rows).into_any_element())
    }

    /// Changes to the projects of this thread that GitHub refused.
    fn refused_projects(&self, items: &[InProject], cx: &App) -> Vec<(OutboxEntry, String)> {
        let entries = hub(cx).read(cx).store.outbox(Some(self.subject.account)).unwrap_or_default();
        let failed = entries.into_iter().filter(|e| e.state == OutboxState::Failed);
        failed
            .filter_map(|entry| {
                let Action::Project { change, .. } = serde_json::from_str(&entry.action).ok()? else { return None };
                let title = |id: &str| items.iter().find(|i| i.id == id).map(|i| i.project.title.clone());
                let label = match &change {
                    ProjectChange::Set { item, .. } | ProjectChange::Clear { item, .. } => {
                        format!("Couldn't change {}", title(item)?)
                    }
                    ProjectChange::Delete { item } => format!("Couldn't remove it from {}", title(item)?),
                    ProjectChange::Add { repo, item_number, .. }
                        if repo.eq_ignore_ascii_case(&self.subject.repo) && *item_number == self.subject.number =>
                    {
                        "Couldn't add it to the project".into()
                    }
                    _ => return None,
                };
                Some((entry, label))
            })
            .collect()
    }

    pub(super) fn projects_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = cx.palette();
        let sees = self.sees_projects(cx)?;
        let answer = self.projects_answer(cx);
        if sees && answer.is_none() {
            return None;
        }
        let items: Vec<InProject> = answer.map(|a| a.items().cloned().collect()).unwrap_or_default();
        let muted = |text: &'static str| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
        let heading =
            hstack(4.).w_full().child(muted("Projects").flex_1().font_weight(FontWeight::SEMIBOLD)).when(
                sees && self.can_edit_meta(cx),
                |d| {
                    d.child(icon_button("gear-Projects", Octicon::Gear, "Projects", p).size(px(24.)).on_click(
                        cx.listener(|this, _, window, cx| this.open_picker(PickerKind::Projects, window, cx)),
                    ))
                },
            );
        let refused = refused::banners(&self.refused_projects(&items, cx), cx);
        let none = sees && items.is_empty();
        let rows: Vec<_> = items.iter().enumerate().map(|(i, item)| self.project_row(i, item, cx)).collect();
        Some(
            vstack(8.)
                .py(px(16.))
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(heading)
                .children(refused)
                .children(rows)
                .when(none, |d| d.child(muted("None yet")))
                .when(!sees, |d| {
                    let button = Button::new("projects-sign-in")
                        .link()
                        .small()
                        .px_0()
                        .label("Sign in again to see projects")
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(SignInAgain::default()), cx));
                    // Alone in a column it would be as wide as that, with its words in the middle.
                    d.child(hstack(0.).child(button))
                })
                .into_any_element(),
        )
    }

    fn project_row(&self, index: usize, item: &InProject, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let account = self.subject.account;
        let about = &item.project;
        let answer: Option<Rc<ProjectAnswer>> =
            hub(cx).read(cx).saved(account, &project(&about.owner.login, about.number));
        let known = answer.as_deref().and_then(ProjectAnswer::project);
        let editable = about.viewer_can_update && !is_pending(&item.id);
        let fields = |known: &Project| -> Vec<Field> {
            known.fields.iter().filter(|f| f.editable() && f.name != "Status").cloned().collect()
        };
        let others = known.map(fields).unwrap_or_default();
        let open = self.unfolded_projects.contains(&item.id);
        let url = about.url.clone();
        let title = hstack(8.)
            .w_full()
            .child(octicon(Octicon::Table, p.fg_muted))
            .child(
                div()
                    .id(("project", index))
                    .role(Role::Link)
                    .aria_label(about.title.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(p.fg_link)))
                    .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().platform, cx))
                    .child(about.title.clone()),
            )
            .when(!others.is_empty(), |d| {
                let (id, icon) = (item.id.clone(), if open { Octicon::ChevronUp } else { Octicon::ChevronDown });
                let label = if open { "Hide fields" } else { "Show fields" };
                d.child(icon_button(("project-fields", index), icon, label, p).size(px(24.)).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if !this.unfolded_projects.remove(&id) {
                            this.unfolded_projects.insert(id.clone());
                        }
                        cx.notify();
                    },
                )))
            });
        let field = known.and_then(|k| k.fields.iter().find(|f| f.name == "Status" && f.editable()));
        let status = (field.is_some() || item.status().is_some()).then(|| {
            let field = field.cloned();
            self.field_row("Status", item, field.filter(|_| editable), item.status(), cx)
        });
        let rest = others.into_iter().filter(|_| open).map(|field| {
            let (name, value) = (field.name.clone(), item.value(&field.id));
            self.field_row(&name, item, editable.then_some(field), value, cx)
        });
        vstack(4.).w_full().child(title).children(status).children(rest.collect::<Vec<_>>()).into_any_element()
    }

    /// A field's name and value. The value is a button if there is a `field` to change.
    fn field_row(
        &self,
        name: &str,
        item: &InProject,
        field: Option<Field>,
        value: Option<Value>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = cx.palette();
        let edit = self
            .field_edit
            .as_ref()
            .filter(|e| e.item == item.id && field.as_ref().is_some_and(|field| field.id == e.field.id));
        let label = div()
            .w(px(96.))
            .flex_none()
            .truncate()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child(name.to_string());
        // Under a project's name they are indented.
        let indent = px(if item.id == THIS_ISSUE { 0. } else { 24. });
        let row = hstack(8.).pl(indent).w_full().min_h(px(28.)).child(label);
        if let Some(With::Typing { input, wrong }) = edit.map(|e| &e.with) {
            let typing = vstack(4.)
                .flex_1()
                .min_w_0()
                .child(Input::new(input).small().aria_label(name.to_string()))
                .children(wrong.map(|why| div().text_size(px(12.)).text_color(color(p.fg_danger)).child(why)));
            return row.child(typing).into_any_element();
        }
        let shown = draw_value(value.as_ref(), p);
        let Some(field) = field else {
            return row.child(div().flex_1().min_w_0().child(shown)).into_any_element();
        };
        let menu = edit.and_then(|e| match &e.with {
            With::Menu(picker) => Some(picker.clone()),
            With::Typing { .. } => None,
        });
        let press = item.clone();
        let button = div()
            .id(SharedString::from(format!("field-{}-{}", item.id, field.id)))
            .role(Role::Button)
            .aria_label(format!("Change {name}"))
            .flex_1()
            .min_w_0()
            .min_h(px(28.))
            .px(px(6.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(4.))
            .child(div().min_w_0().child(shown))
            .child(octicon(Octicon::TriangleDown, p.fg_muted))
            .on_click(cx.listener(move |this, _, window, cx| this.edit_field(&press, &field, window, cx)));
        row.relative()
            .child(button)
            .children(menu.map(|picker| {
                let place = anchored().snap_to_window_with_margin(px(8.)).child(picker);
                div().absolute().top(px(32.)).left(indent).child(deferred(place).with_priority(2))
            }))
            .into_any_element()
    }
}

fn draw_value(value: Option<&Value>, p: &Palette) -> AnyElement {
    let text = |text: String| div().text_size(px(12.)).truncate().child(text).into_any_element();
    match value {
        None => div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Not set").into_any_element(),
        Some(Value::Choice { name, color, .. }) => hstack(0.).child(tinted_pill(name, color, p)).into_any_element(),
        Some(Value::Choices(list)) => hstack(4.)
            .flex_wrap()
            .children(list.iter().map(|choice| tinted_pill(&choice.name, &choice.color, p)))
            .into_any_element(),
        Some(Value::Date(date)) => text(format_date(date)),
        Some(Value::Iteration { title, .. }) => text(title.clone()),
        Some(value @ (Value::Text(_) | Value::Number(_))) => text(typed_text(Some(value.clone()))),
    }
}
