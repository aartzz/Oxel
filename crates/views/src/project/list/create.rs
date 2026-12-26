//! The project number is known only after GitHub accepts the change.
use super::*;
use crate::refused;
use sync::{Action, Created, projects::NewProject};
use ui::{ButtonVariants, Disableable, DropdownMenu, menu_item};

#[derive(Default)]
pub(super) struct Creation {
    title: Option<Entity<InputState>>,
    source: Option<(String, String)>,
    drafts: bool,
    waiting: Option<u64>,
    failed: Vec<(store::OutboxEntry, String)>,
    error: Option<String>,
}

impl ProjectList {
    pub(super) fn check_creation(&mut self, cx: &mut Context<Self>) {
        let ProjectListSource::Owner { login, .. } = &self.source else { return };
        let h = hub(cx).read(cx);
        let c = &mut self.creation;
        c.failed.clear();
        if let Some(id) = c.waiting
            && let Ok(Some(created)) = h.store.setting::<Created>(&format!("created:{id}"))
        {
            let route = Route::Project {
                owner: created.repo,
                org: matches!(self.source, ProjectListSource::Owner { is_org: true, .. }),
                number: created.number,
                view: None,
            };
            let account = self.account;
            *c = Creation::default();
            cx.defer(move |cx| hub(cx).clone().update(cx, |h, cx| h.open(account, route, false, cx)));
        } else if let Ok(entries) = h.store.outbox(Some(self.account)) {
            if c.waiting.is_some_and(|id| !entries.iter().any(|e| e.id as u64 == id)) {
                c.waiting = None;
            }
            for e in entries {
                if e.state == store::OutboxState::Failed
                    && let Ok(Action::CreateProject(new)) = serde_json::from_str(&e.action)
                    && new.owner.eq_ignore_ascii_case(login)
                {
                    c.failed.push((e, format!("Couldn’t create {}", new.title)));
                }
            }
        }
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let ProjectListSource::Owner { login, .. } = &self.source else { return };
        let c = &mut self.creation;
        let Some(input) = &c.title else { return };
        let title = input.read(cx).value().trim().to_owned();
        if title.is_empty() || c.waiting.is_some() {
            return;
        }
        let action = Action::CreateProject(NewProject {
            owner: login.clone(),
            title,
            copy_from: c.source.as_ref().map(|s| s.0.clone()),
            include_drafts: c.drafts,
        });
        match hub(cx).read(cx).engine.create(self.account, action) {
            Ok(id) => c.waiting = Some(id),
            Err(e) => c.error = Some(e.to_string()),
        }
        cx.notify();
    }

    pub(super) fn new_project(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ProjectListSource::Owner { login, is_org } = &self.source else { return None };
        let h = hub(cx).read(cx);
        if (!is_org && !h.account(self.account).is_some_and(|a| a.login.eq_ignore_ascii_case(login)))
            || needs_project_scope(self.account, &h.engine.page_state(self.account, &self.first_key), cx)
        {
            return None;
        }
        let c = &self.creation;
        let top = vstack(8.)
            .children(refused::banners(&c.failed, cx))
            .children(c.error.clone().map(|e| div().text_color(color(cx.palette().fg_danger)).child(e)));
        if c.waiting.is_some() {
            return Some(top.when(c.failed.is_empty(), |d| d.child("Waiting for GitHub to create the project…")));
        }
        let Some(input) = &c.title else {
            return Some(top.child(hstack(8.).child(
                Button::new("new-project").primary().label("New project").on_click(cx.listener(|this, _, w, cx| {
                    let title = cx.new(|cx| InputState::new(w, cx).placeholder("Project title"));
                    cx.subscribe(&title, |_, _, _: &InputEvent, cx| cx.notify()).detach();
                    title.update(cx, |i, cx| i.focus(w, cx));
                    this.creation.title = Some(title);
                    cx.notify();
                })),
            )));
        };
        let view = cx.weak_entity();
        let source = Button::new("copy-from")
            .label(c.source.as_ref().map_or("Blank project".to_owned(), |s| format!("Copy {}", s.1)))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, cx| {
                let Some(page) = view.upgrade() else { return menu };
                let items = &page.read(cx).items;
                for choice in std::iter::once(None).chain(
                    items
                        .iter()
                        .filter(|p| !p.id.is_empty())
                        .map(|p| Some((p.id.clone(), format!("#{} {}", p.number, p.title)))),
                ) {
                    let label = choice.as_ref().map_or("Blank project".to_owned(), |s| s.1.clone());
                    let target = view.clone();
                    menu = menu.item(menu_item(label, Octicon::Project).on_click(move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            this.creation.source = choice.clone();
                            this.creation.drafts = false;
                            cx.notify();
                        });
                    }));
                }
                menu
            });
        Some(
            top.child(Input::new(input).aria_label("Project title")).child(
                hstack(8.)
                    .flex_wrap()
                    .child(source)
                    .when(c.source.is_some(), |d| {
                        d.child(
                            Button::new("copy-drafts")
                                .label(if c.drafts { "Include drafts ✓" } else { "Include drafts" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.creation.drafts = !this.creation.drafts;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("create-project")
                            .primary()
                            .label("Create project")
                            .disabled(input.read(cx).value().trim().is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                    )
                    .child(Button::new("cancel-create").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                        this.creation.title = None;
                        this.creation.source = None;
                        this.creation.drafts = false;
                        this.creation.error = None;
                        cx.notify();
                    }))),
            ),
        )
    }
}
