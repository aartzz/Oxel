//! Project settings. Edited text survives unrelated project refreshes.
use super::*;
use crate::{
    Gap,
    bits::{page_column, subheading},
    editor::MarkdownEditor,
    outside,
};
use sync::{
    Action,
    projects::{ProjectChange, SettingsChange as Edit},
};
use ui::Disableable;

impl ProjectPage {
    pub(super) fn open_settings(&self, cx: &mut Context<Self>) {
        let route = Route::ProjectSettings { owner: self.owner.clone(), org: self.org, number: self.number };
        let account = self.account;
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, false, cx));
    }
}

pub struct ProjectSettingsPage {
    account: u64,
    owner: String,
    org: bool,
    number: u64,
    key: String,
    focus: FocusHandle,
    project: Option<Project>,
    form: Option<Form>,
    visibility: Option<bool>,
    failed: Vec<(store::OutboxEntry, String)>,
    error: Option<String>,
    deleting: bool,
    repo_keys: HashSet<String>,
    repo_note: Option<String>,
    repos: Vec<String>,
}
struct Form {
    title: Entity<InputState>,
    description: Entity<InputState>,
    readme: Entity<MarkdownEditor>,
    repo: Entity<InputState>,
    confirm: Entity<InputState>,
}

fn changes(p: &Project, title: &str, description: &str, readme: &str) -> Option<Edit> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let title = (title != p.title).then(|| title.to_string());
    let short_description =
        (description != p.short_description.as_deref().unwrap_or_default()).then(|| description.to_string());
    let readme = (readme != p.readme.as_deref().unwrap_or_default()).then(|| readme.to_string());
    (title.is_some() || short_description.is_some() || readme.is_some()).then_some(Edit::Update {
        title,
        short_description,
        readme,
        public: None,
    })
}
fn valid_repo(repo: &str) -> bool {
    let part =
        |s: &str| !matches!(s, "" | "." | "..") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    repo.split_once('/').is_some_and(|(a, b)| part(a) && part(b))
}

impl ProjectSettingsPage {
    pub fn new(account: u64, owner: String, org: bool, number: u64, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let want = wants::project(&owner, number);
        cx.subscribe_in(&hub(cx).clone(), w, |this, _, event: &Change, w, cx| match event {
            Change::Page(a, k) if *a == this.account && (*k == this.key || this.repo_keys.contains(k)) => {
                this.reload(w, cx)
            }
            Change::Outbox(a) if *a == this.account => this.outbox(cx),
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            owner,
            org,
            number,
            key: want.key(),
            focus: cx.focus_handle(),
            project: None,
            form: None,
            visibility: None,
            failed: vec![],
            error: None,
            deleting: false,
            repo_keys: HashSet::new(),
            repo_note: None,
            repos: vec![],
        };
        hub(cx).read(cx).engine.want(account, want, Priority::Now, 0);
        this.reload(w, cx);
        this.outbox(cx);
        this
    }
    fn outbox(&mut self, cx: &mut Context<Self>) {
        self.failed.clear();
        self.deleting = false;
        for entry in hub(cx).read(cx).store.outbox(Some(self.account)).unwrap_or_default() {
            if let Ok(Action::Project { owner, number, change, .. }) = serde_json::from_str(&entry.action)
                && number == self.number
                && owner.eq_ignore_ascii_case(&self.owner)
                && matches!(change, ProjectChange::Settings(_) | ProjectChange::Close { .. })
            {
                if entry.state == store::OutboxState::Failed {
                    self.failed.push((entry, "Couldn’t change project settings".into()));
                } else if matches!(change, ProjectChange::Settings(Edit::DeleteProject)) {
                    self.deleting = true;
                }
            }
        }
        cx.notify();
    }
    fn reload(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let want = wants::project(&self.owner, self.number);
        let project = hub(cx).read(cx).saved::<ProjectAnswer>(self.account, &want).and_then(|a| a.project().cloned());
        if let Some(p) = project.as_ref().filter(|p| p.viewer_can_update && !p.id.is_empty()) {
            self.load_repos(p, cx);
            if self.project.as_ref().is_none_or(|old| old.public != p.public) {
                self.visibility = None;
            }
            if self.form.is_none() {
                let mut input = |value: String, cx: &mut Context<Self>| {
                    let state = cx.new(|cx| InputState::new(w, cx).default_value(value));
                    cx.subscribe(&state, |_, _, _: &InputEvent, cx| cx.notify()).detach();
                    state
                };
                let title = input(p.title.clone(), cx);
                let description = input(p.short_description.clone().unwrap_or_default(), cx);
                let repo = input(String::new(), cx);
                let confirm = input(String::new(), cx);
                let readme = cx.new(|cx| {
                    let mut editor = MarkdownEditor::new(
                        self.account,
                        p.repositories.iter().next().map(|r| r.name_with_owner.clone()).unwrap_or_default(),
                        "Project README in Markdown",
                        p.readme.clone().unwrap_or_default(),
                        (6, 18),
                        w,
                        cx,
                    );
                    editor.refuse_files("to a project README", String::new());
                    editor
                });
                self.form = Some(Form { title, description, repo, confirm, readme });
            } else if let (Some(f), Some(old)) = (&self.form, &self.project) {
                for (field, before, after) in [
                    (&f.title, &old.title, &p.title),
                    (
                        &f.description,
                        &old.short_description.clone().unwrap_or_default(),
                        &p.short_description.clone().unwrap_or_default(),
                    ),
                ] {
                    if before != after && field.read(cx).value().as_ref() == before {
                        field.update(cx, |i, cx| i.set_value(after.clone(), w, cx));
                    }
                }
                if old.readme != p.readme
                    && f.readme.read(cx).value(cx).as_ref() == old.readme.as_deref().unwrap_or_default()
                {
                    f.readme.update(cx, |e, cx| e.set_value(p.readme.clone().unwrap_or_default(), w, cx));
                }
                if old.title != p.title {
                    f.confirm.update(cx, |i, cx| i.set_value("", w, cx));
                }
            }
        } else {
            self.form = None;
        }
        self.project = project;
        cx.notify();
    }
    fn load_repos(&mut self, p: &Project, cx: &App) {
        self.repos.clear();
        self.repo_note = None;
        let h = hub(cx).read(cx);
        let mut page = p.repositories.clone();
        let mut keys = HashSet::new();
        let mut names = HashSet::new();
        loop {
            if page.nodes.is_none() {
                self.repo_note = Some("Repository list unavailable.".into());
                break;
            }
            for repo in page.iter() {
                let name = &repo.name_with_owner;
                if !name.is_empty() && names.insert(name.to_ascii_lowercase()) {
                    self.repos.push(name.clone());
                }
            }
            if !page.page_info.has_next_page {
                break;
            }
            self.repo_note = Some("Couldn’t load all repositories.".into());
            let Some(after) = page.page_info.end_cursor.as_deref() else { break };
            let want = wants::more_repositories(&self.owner, self.number, after);
            let key = want.key();
            if !keys.insert(key.clone()) || keys.len() > 20 {
                break;
            }
            if !self.repo_keys.contains(&key) {
                h.engine.want(self.account, want.clone(), Priority::Now, FRESH);
            }
            let state = h.engine.page_state(self.account, &key);
            if let Some(error) = state.error {
                self.repo_note = Some(refused::sentence(&error));
                break;
            }
            let Some(next) =
                h.saved::<ProjectAnswer>(self.account, &want).and_then(|a| a.project().map(|p| p.repositories.clone()))
            else {
                if state.loading {
                    self.repo_note = Some("Loading repositories…".into());
                }
                break;
            };
            page = next;
            self.repo_note = None;
        }
        self.repo_keys = keys;
    }
    fn send(&mut self, change: ProjectChange, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().filter(|p| p.viewer_can_update && !p.id.is_empty()) else { return };
        let action = Action::Project { owner: self.owner.clone(), number: self.number, project: p.id.clone(), change };
        self.error = hub(cx).read(cx).engine.act(self.account, action).err().map(|e| e.to_string());
        self.visibility = None;
        cx.notify();
    }
    fn is_changed(&self, cx: &App) -> bool {
        let (Some(p), Some(f)) = (&self.project, &self.form) else { return false };
        f.title.read(cx).value().trim() != p.title.trim()
            || f.description.read(cx).value() != p.short_description.as_deref().unwrap_or_default()
            || f.readme.read(cx).value(cx) != p.readme.as_deref().unwrap_or_default()
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        if let (Some(p), Some(f)) = (&self.project, &self.form)
            && let Some(edit) =
                changes(p, &f.title.read(cx).value(), &f.description.read(cx).value(), &f.readme.read(cx).value(cx))
        {
            self.send(ProjectChange::Settings(edit), cx);
        }
    }
    fn body(&self, cx: &mut Context<Self>) -> Div {
        let mut d = vstack(12.);
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.key);
        if let Some(error) = state.error {
            d = d.child(refused::failed(self.account, &error, Octicon::Alert, cx));
        }
        if self.deleting {
            return d.child("Waiting for GitHub to delete the project…");
        }
        let Some(p) = &self.project else {
            return d.child(if state.loading { "Loading project…" } else { "Project unavailable." });
        };
        let Some(f) = &self.form else { return d.child("You need permission to update this project.") };
        let url = Route::ProjectSettings { owner: self.owner.clone(), org: self.org, number: self.number }.url();
        d = d
            .child("Title")
            .child(Input::new(&f.title).aria_label("Project title"))
            .child("Short description")
            .child(Input::new(&f.description).aria_label("Short description"))
            .child("README · Markdown")
            .child(f.readme.clone())
            .child(
                hstack(8.).child(
                    Button::new("save-project")
                        .primary()
                        .label("Save changes")
                        .disabled(f.title.read(cx).value().trim().is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                ),
            )
            .child(subheading("Visibility"));
        if let Some(public) = self.visibility {
            let question = if public {
                "Anyone on the internet will see this project. Private repository items still require access. Make it public?"
            } else {
                "Only people with access will see this project. Make it private?"
            };
            let confirm = Button::new("confirm-visibility")
                .label(if public { "Make public" } else { "Make private" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.visibility == Some(public) {
                        let edit =
                            Edit::Update { title: None, short_description: None, readme: None, public: Some(public) };
                        this.send(ProjectChange::Settings(edit), cx);
                    }
                }));
            let cancel = Button::new("cancel-visibility").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                this.visibility = None;
                cx.notify();
            }));
            d = d.child(question).child(hstack(8.).child(confirm).child(cancel));
        } else {
            d = d.child(hstack(8.).child(if p.public { "Public" } else { "Private" }).child(
                Button::new("visibility").label("Change visibility…").on_click(cx.listener(|this, _, _, cx| {
                    this.visibility = this.project.as_ref().map(|p| !p.public);
                    cx.notify();
                })),
            ));
        }
        if self.org {
            d = d.child(subheading("Organization template"));
            let on = p.template;
            d = d.child(hstack(0.).child(
                Button::new("template").label(if on { "Stop being a template" } else { "Make template" }).on_click(
                    cx.listener(move |this, _, _, cx| this.send(ProjectChange::Settings(Edit::Template(!on)), cx)),
                ),
            ));
        }
        let repo = f.repo.read(cx).value().trim().to_owned();
        d.child(subheading("Linked repositories"))
            .children(self.repos.iter().enumerate().map(|(i, r)| {
                let repo = r.clone();
                hstack(8.).child(div().flex_1().child(r.clone())).child(
                    Button::new(("unlink-repo", i))
                        .small()
                        .label("Unlink")
                        .accessibility_label(format!("Unlink {r}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send(ProjectChange::Settings(Edit::UnlinkRepo { repo: repo.clone() }), cx)
                        })),
                )
            }))
            .children(self.repo_note.clone().map(|note| div().child(note)))
            .child(
                hstack(8.)
                    .child("Owner/repository")
                    .child(div().flex_1().child(Input::new(&f.repo).aria_label("Owner/repository")))
                    .child(
                        Button::new("link-repo")
                            .label("Link repository")
                            .disabled(!valid_repo(&repo) || self.repos.iter().any(|r| r.eq_ignore_ascii_case(&repo)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send(ProjectChange::Settings(Edit::LinkRepo { repo: repo.clone() }), cx)
                            })),
                    ),
            )
            .child(subheading("People with access"))
            .child("GitHub doesn’t let Oxel read project roles.")
            .child(hstack(0.).child(outside(
                "project-access",
                "Manage access on github.com",
                Gap::ProjectManagement,
                format!("{url}/access"),
            )))
            .child(subheading("Project status"))
            .child(hstack(0.).child(
                Button::new("toggle-closed").label(if p.closed { "Reopen project" } else { "Close project" }).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(p) = &this.project {
                            this.send(ProjectChange::Close { closed: !p.closed }, cx);
                        }
                    }),
                ),
            ))
            .child(subheading("Delete project"))
            .child(format!("This cannot be undone. Type “{}” to confirm.", p.title))
            .child(Input::new(&f.confirm).aria_label("Confirm project title"))
            .child(
                hstack(0.).child(
                    Button::new("delete-project")
                        .danger()
                        .label("Delete project")
                        .disabled(p.title.is_empty() || f.confirm.read(cx).value().as_ref() != p.title)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let (Some(p), Some(f)) = (&this.project, &this.form)
                                && !p.title.is_empty()
                                && f.confirm.read(cx).value().as_ref() == p.title
                            {
                                this.send(ProjectChange::Settings(Edit::DeleteProject), cx);
                            }
                        })),
                ),
            )
    }
}
impl Focusable for ProjectSettingsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Page for ProjectSettingsPage {
    fn title(&self, _: &App) -> SharedString {
        match &self.project {
            Some(p) => format!("Settings · {}", p.title).into(),
            None => "Project settings".into(),
        }
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Gear, cx.palette().fg_muted)
    }
    fn ask_before_closing(&self, window: &mut Window, cx: &mut Context<Self>, close: CloseTab) -> bool {
        if !self.is_changed(cx) {
            return false;
        }
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (close, view) = (close.clone(), view.clone());
            dialog
                .title("Discard changes?")
                .description("What you changed in the project's settings isn't saved.")
                .show_cancel(true)
                .ok_text("Discard")
                .ok_variant(ui::ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = view.update(cx, |this, _| this.form = None);
                    close(window, cx);
                    true
                })
        });
        true
    }
}
impl Render for ProjectSettingsPage {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let back = Route::Project { owner: self.owner.clone(), org: self.org, number: self.number, view: None };
        let account = self.account;
        div()
            .id("project-settings")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .when_some(self.form.as_ref(), |d, form| d.track_scroll(form.readme.read(cx).scroll()))
            .child(
                page_column(w).py(px(24.)).child(
                    vstack(16.)
                        .child(
                            hstack(8.)
                                .child(
                                    icon_button("project-back", Octicon::ArrowLeft, "Back to project", cx.palette())
                                        .on_click(move |_, _, cx| {
                                            hub(cx).clone().update(cx, |h, cx| h.open(account, back.clone(), false, cx))
                                        }),
                                )
                                .child(heading("Project settings")),
                        )
                        .children(refused::banners(&self.failed, cx))
                        .children(self.error.clone().map(|e| div().text_color(color(cx.palette().fg_danger)).child(e)))
                        .child(self.body(cx)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[gpui_kit::test]
    fn settings_only_queue_changes_with_update_permission(cx: &mut TestAppContext) {
        use crate::code::testing::{self, Opened};
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let store = cx.update(|cx| hub(cx).read(cx).store.clone());
        let want = wants::project("ana", 1);
        let body = r#"{"repositoryOwner":{"projectV2":{"id":"P","title":"Test","viewerCanUpdate":true,"readme":null,"repositories":{"nodes":[null,{"nameWithOwner":"ana/repo"}]}}}}"#;
        store.save_page(1, &want.key(), body, None, None).unwrap();
        let page = Opened::new(cx, |w, cx| ProjectSettingsPage::new(1, "ana".into(), false, 1, w, cx));
        page.update(cx, |this, w, cx| {
            assert_eq!(this.repos, ["ana/repo"]);
            this.save(cx);
            assert!(store.outbox(Some(1)).unwrap().is_empty());
            assert!(!this.is_changed(cx));
            this.form.as_ref().unwrap().title.update(cx, |i, cx| i.set_value("Changed", w, cx));
            assert!(this.is_changed(cx));
            this.project.as_mut().unwrap().viewer_can_update = false;
            this.save(cx);
            assert!(store.outbox(Some(1)).unwrap().is_empty());
            this.project.as_mut().unwrap().viewer_can_update = true;
            this.save(cx);
            let answer: ProjectAnswer = store.page_as(1, &want.key()).unwrap().unwrap();
            assert_eq!(answer.project().unwrap().title, "Changed");
        });
    }
    #[test]
    fn clearing_the_readme_preserves_other_settings() {
        let p = Project { title: "Flight".into(), readme: Some("old".into()), ..Default::default() };
        assert_eq!(changes(&p, "Flight", "", "old"), None);
        assert_eq!(changes(&p, "  ", "", ""), None);
        assert_eq!(
            changes(&p, "Flight", "", ""),
            Some(Edit::Update { title: None, short_description: None, readme: Some(String::new()), public: None })
        );
        assert!(valid_repo("acme/rocket"));
        for r in ["a/..", "a/b/c", "a/b?x", "a/b#c", "/repo"] {
            assert!(!valid_repo(r));
        }
    }
}
