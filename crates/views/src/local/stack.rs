use super::LocalPage;
use crate::{
    Route,
    bits::{hstack, vstack},
    hub,
};
use git::{Repo, stack::Layer};
use github::models::{PullRequest, Repository};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;
use store::{Change, OutboxState};
use sync::{
    Action, Created, Priority,
    stacks::{StackChange, parent_pull},
};
use ui::{Button, ButtonVariants, Disableable, Input, InputState, WindowExt};

impl LocalPage {
    pub(super) fn read_stack_permissions(&mut self, cx: &App) {
        let h = hub(cx).read(cx);
        self.refs.stack_bases.clear();
        let Some(a) = h.main_account() else { return };
        for slug in self.remotes.iter().filter_map(|r| r.github.as_ref()) {
            let Some(info) = h.saved::<Repository>(a.id, &sync::code::repository(slug)) else { continue };
            if info.permissions.push && !info.archived && !info.default_branch.is_empty() {
                self.refs.stack_bases.insert((a.id, slug.clone()), info.default_branch.clone());
            }
        }
    }
    pub(super) fn ask_stack_permissions(&mut self, cx: &App) {
        self.read_stack_permissions(cx);
        let h = hub(cx).read(cx);
        if let Some(a) = h.main_account() {
            for slug in self.remotes.iter().filter_map(|r| r.github.as_ref()) {
                h.engine.want(a.id, sync::code::repository(slug), Priority::Now, 60);
            }
        }
    }
    pub(super) fn stack_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut buttons = vec![];
        let h = hub(cx).read(cx);
        let Some(account) = h.main_account().map(|a| a.id) else { return buttons };
        for (i, r) in self.remotes.iter().enumerate() {
            let Some(slug) = r.github.clone() else { continue };
            let Some(base) = self.refs.stack_bases.get(&(account, slug.clone())).cloned() else { continue };
            if r.push_url.as_ref().is_some_and(|url| url != &r.url) {
                continue;
            }
            let remote = r.name.clone();
            buttons.push(
                Button::new(("make-stack", i))
                    .label(if self.remotes.len() > 1 {
                        format!("Make a stack… ({remote})")
                    } else {
                        "Make a stack…".into()
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let Some(repo) = this.repo.clone() else { return };
                        let builder = if let Some(b) = &this.refs.stack
                            && b.read(cx).remote == remote
                            && b.read(cx).account == account
                            && b.read(cx).slug == slug
                            && !b.read(cx).done
                        {
                            b.clone()
                        } else {
                            cx.new(|cx| {
                                cx.subscribe(
                                    &hub(cx).clone(),
                                    |this: &mut Builder, _, change: &Change, cx| match change {
                                        Change::Page(a, k) if *a == this.account && this.lookup.as_ref() == Some(k) => {
                                            this.looked_up(cx)
                                        }
                                        Change::Outbox(a) if *a == this.account => this.sent(cx),
                                        _ => {}
                                    },
                                )
                                .detach();
                                let mut b = Builder {
                                    account,
                                    repo,
                                    remote: remote.clone(),
                                    slug: slug.clone(),
                                    base: base.clone(),
                                    choices: vec![],
                                    layers: vec![],
                                    pushed: 0,
                                    pulls: vec![],
                                    draft: false,
                                    started: false,
                                    done: false,
                                    verifying: false,
                                    status: String::new(),
                                    error: None,
                                    lookup: None,
                                    entry: None,
                                    failed: None,
                                };
                                b.search(cx);
                                b
                            })
                        };
                        this.refs.stack = Some(builder.clone());
                        window.open_dialog(cx, move |d, _, _| d.title("Make a stack").child(builder.clone()));
                    }))
                    .into_any_element(),
            );
        }
        buttons
    }
}
pub(super) struct Builder {
    account: u64,
    repo: Arc<Repo>,
    remote: String,
    slug: String,
    base: String,
    choices: Vec<Layer>,
    layers: Vec<(Layer, Entity<InputState>)>,
    pushed: usize,
    pulls: Vec<u64>,
    draft: bool,
    started: bool,
    done: bool,
    verifying: bool,
    status: String,
    error: Option<String>,
    lookup: Option<String>,
    entry: Option<u64>,
    failed: Option<store::OutboxEntry>,
}

fn commits(count: usize) -> String {
    if count == 1 { "1 commit".into() } else { format!("{count} commits") }
}

fn existing(items: &[PullRequest], slug: &str, head: &str, base: &str) -> Result<Option<u64>, String> {
    match items {
        [] => Ok(None),
        [p] if p.number > 0
            && p.is_open()
            && p.head.name == head
            && p.head.repo.as_ref().is_some_and(|r| r.full_name.eq_ignore_ascii_case(slug)) =>
        {
            if p.base.name != base {
                return Err(format!(
                    "#{number} for {head} targets {current}, expected {base}.",
                    number = p.number,
                    current = p.base.name
                ));
            }
            Ok(Some(p.number))
        }
        _ => Err(format!("Could not identify a unique open pull request for {head}.")),
    }
}
impl Builder {
    fn search(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.status = "Looking for branches…".into();
        self.choices.clear();
        cx.notify();
        let base = self
            .layers
            .last()
            .map_or_else(|| format!("refs/remotes/{}/{}", self.remote, self.base), |l| l.0.oid.clone());
        let repo = self.repo.clone();
        let job = cx.background_spawn(async move { repo.stack_choices(&base) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.status.clear();
                match result {
                    Ok(choices) => this.choices = choices,
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn advance(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
        if let Some((layer, _)) = self.layers.get(self.pushed) {
            self.status = format!("Pushing {}…", layer.name);
            let (repo, remote, layer) = (self.repo.clone(), self.remote.clone(), layer.clone());
            let slug = self.slug.clone();
            let job = cx.background_spawn(async move { repo.push_layer(&remote, &slug, &layer) });
            cx.spawn(async move |this, cx| {
                let result = job.await;
                let _ = this.update(cx, |this, cx| match result {
                    Ok(()) => {
                        this.pushed += 1;
                        this.advance(cx)
                    }
                    Err(e) => {
                        this.error = Some(e.to_string());
                        cx.notify()
                    }
                });
            })
            .detach()
        } else if let Some((layer, _)) = self.layers.get(self.pulls.len()) {
            self.status = format!("Checking {}…", layer.name);
            let want = parent_pull(&self.slug, &layer.name);
            self.lookup = Some(want.key());
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, 0);
        } else {
            self.status = "Checking stack membership…".into();
            let want = sync::stacks::stacks_for(&self.slug, self.pulls[0]);
            self.lookup = Some(want.key());
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, 0);
        }
    }
    fn looked_up(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.lookup.clone() else { return };
        cx.notify();
        let h = hub(cx).read(cx);
        let state = h.engine.page_state(self.account, &key);
        if state.loading {
            return;
        }
        self.lookup = None;
        if let Some(error) = state.error {
            self.error = Some(error);
            return;
        }
        if self.pulls.len() == self.layers.len() {
            let Ok(Some(stacks)) = h.store.page_as::<Vec<github::stacks::RestStack>>(self.account, &key) else {
                self.error = Some("Could not read stack membership.".into());
                return;
            };
            if let Some(stack) = stacks.iter().find(|s| s.open) {
                if stack.pull_requests.iter().map(|p| p.number).eq(self.pulls.iter().copied()) {
                    self.done = true;
                    self.status = format!("Stack #{} created", stack.number);
                } else {
                    self.error = Some(format!("The bottom pull request belongs to stack #{}.", stack.number))
                }
            } else if self.verifying {
                self.verifying = false;
                self.error = Some("The stack could not be confirmed. Check again before retrying.".into());
            } else {
                self.status = "Creating the stack…".into();
                self.queue(
                    Action::Stack {
                        repo: self.slug.clone(),
                        change: StackChange::Create { pull_requests: self.pulls.clone() },
                    },
                    cx,
                )
            }
            return;
        }
        let Ok(Some(items)) = h.store.page_as::<Vec<PullRequest>>(self.account, &key) else {
            self.error = Some("Could not read open pull requests.".into());
            return;
        };
        let i = self.pulls.len();
        let base = if i == 0 { self.base.clone() } else { self.layers[i - 1].0.name.clone() };
        let (layer, title) = &self.layers[i];
        let head = layer.name.clone();
        match existing(&items, &self.slug, &head, &base) {
            Err(e) => self.error = Some(e),
            Ok(Some(n)) => {
                self.pulls.push(n);
                self.advance(cx)
            }
            Ok(None) => {
                let Ok(entries) = h.store.outbox(Some(self.account)) else {
                    self.error = Some("Could not check pending pull requests.".into());
                    return;
                };
                let pending = entries.into_iter().find(|entry| {
                    matches!(serde_json::from_str::<Action>(&entry.action),
                        Ok(Action::CreatePull { repo, head: other, .. })
                        if repo.eq_ignore_ascii_case(&self.slug) && other == head)
                });
                if let Some(entry) = pending {
                    self.error = Some(
                        entry.error.unwrap_or_else(|| format!("A pull request for {head} is still in the outbox.")),
                    );
                    return;
                }
                self.status = format!("Creating pull request for {head}…");
                self.queue(
                    Action::CreatePull {
                        on_top: None,
                        repo: self.slug.clone(),
                        head,
                        base,
                        title: title.read(cx).value().trim().into(),
                        body: String::new(),
                        draft: self.draft,
                        reviewers: vec![],
                        projects: vec![],
                    },
                    cx,
                )
            }
        }
    }
    fn queue(&mut self, action: Action, cx: &mut Context<Self>) {
        match hub(cx).read(cx).engine.create(self.account, action) {
            Ok(id) => self.entry = Some(id),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify()
    }
    fn sent(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.entry else { return };
        let store = hub(cx).read(cx).store.clone();
        let Ok(entries) = store.outbox(Some(self.account)) else { return };
        if let Some(entry) = entries.into_iter().find(|e| e.id as u64 == id) {
            if entry.state == OutboxState::Failed {
                self.error = Some(entry.error.clone().unwrap_or_else(|| "Change refused.".into()));
                self.failed = Some(entry);
                cx.notify()
            }
            return;
        }
        self.entry = None;
        self.failed = None;
        if self.pulls.len() == self.layers.len() {
            self.verifying = true;
            self.advance(cx)
        } else if let Ok(Some(created)) = store.setting::<Created>(&format!("created:{id}"))
            && created.number > 0
        {
            self.pulls.push(created.number);
            self.advance(cx)
        } else {
            self.error = Some("Check whether the pull request arrived.".into());
            cx.notify()
        }
    }
}
impl Render for Builder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = vstack(8.).child(format!("{} · {} / {}", self.slug, self.remote, self.base));
        for (i, (layer, title)) in self.layers.iter().enumerate() {
            let mut row = hstack(8.).child(format!(
                "{} · {}{}",
                layer.name,
                commits(layer.count),
                if i < self.pushed { " · pushed" } else { "" }
            ));
            if i < self.pushed {
                let rev = layer.name.clone();
                row = row.child(Button::new(("stack-branch", i)).label("View branch").on_click(cx.listener(
                    move |this, _, window, cx| {
                        window.close_dialog(cx);
                        hub(cx).clone().update(cx, |h, cx| {
                            h.open(
                                this.account,
                                Route::Code { repo: this.slug.clone(), rev: rev.clone(), path: String::new() },
                                true,
                                cx,
                            )
                        });
                    },
                )));
            }
            if let Some(&number) = self.pulls.get(i) {
                row = row.child(Button::new(("stack-pr", i)).label(format!("#{number}")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        window.close_dialog(cx);
                        hub(cx).clone().update(cx, |h, cx| {
                            h.open(
                                this.account,
                                Route::Pull { repo: this.slug.clone(), number, tab: Default::default() },
                                true,
                                cx,
                            )
                        });
                    },
                )))
            }
            body = body.child(row);
            if !self.started {
                body = body.child(Input::new(title).aria_label(format!("Title for {}", layer.name)))
            }
        }
        if let Some(err) = &self.error {
            body = body.child(err.clone()).child(Button::new("resume").label("Go on").on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(entry) = this.failed.take() {
                        this.entry = None;
                        if hub(cx).read(cx).engine.discard(&entry).is_err() {
                            this.failed = Some(entry);
                            return;
                        }
                    }
                    if this.started { this.advance(cx) } else { this.search(cx) }
                },
            )))
        } else if self.started || !self.status.is_empty() {
            body = body.child(self.status.clone())
        } else {
            if self.choices.is_empty() {
                body = body.child("No further descendant branches.")
            }
            for (i, l) in self.choices.iter().enumerate() {
                let l = l.clone();
                body = body.child(
                    Button::new(("choose", i)).label(format!("Next · {} ({})", l.name, commits(l.count))).on_click(
                        cx.listener(move |this, _, window, cx| {
                            let field = cx.new(|cx| InputState::new(window, cx).default_value(l.title.clone()));
                            this.layers.push((l.clone(), field));
                            this.search(cx)
                        }),
                    ),
                )
            }
            body = body.child(
                hstack(8.)
                    .child(Button::new("back").label("Back").disabled(self.layers.is_empty()).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.layers.pop();
                            this.search(cx)
                        },
                    )))
                    .child(ui::Switch::new("draft").accessibility_label("Draft all").checked(self.draft).on_click(
                        cx.listener(|this, checked: &bool, _, cx| {
                            this.draft = *checked;
                            cx.notify()
                        }),
                    ))
                    .child("Draft all")
                    .child(
                        Button::new("create-stack").primary().label("Create").disabled(self.layers.len() < 2).on_click(
                            cx.listener(|this, _, _, cx| {
                                if this.layers.iter().any(|(_, t)| t.read(cx).value().trim().is_empty()) {
                                    this.error = Some("Each pull request needs a title.".into());
                                    cx.notify();
                                    return;
                                }
                                this.started = true;
                                this.advance(cx)
                            }),
                        ),
                    ),
            );
        }
        div().id("stack-steps").overflow_y_scroll().max_h(px(480.)).child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{PullRequest, existing};
    #[test]
    fn resume_reuses_the_right_pull_and_stops_at_a_wrong_base() {
        let pulls: Vec<PullRequest> = serde_json::from_str(
            r#"[{"number":12,"state":"open","head":{"ref":"topic","repo":{"full_name":"o/r"}},"base":{"ref":"main"}}]"#,
        )
        .unwrap();
        assert_eq!(existing(&[], "o/r", "topic", "main"), Ok(None));
        assert_eq!(existing(&pulls, "o/r", "topic", "main"), Ok(Some(12)));
        assert!(existing(&pulls, "o/r", "topic", "other").is_err());
    }
}
