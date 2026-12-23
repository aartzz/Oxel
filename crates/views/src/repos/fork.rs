//! The dialog that forks a repository.

use github::profile::MyForks;
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Action, Priority, repos as wants, repos::NewFork};
use ui::{Button, ButtonVariants, Checkbox, Disableable, Octicon, WindowExt, time};

use super::{
    Making,
    name::{NameEvent, RepoName},
    outcome, small_note, trouble,
};
use crate::{
    Route,
    bits::{hstack, vstack},
    hub,
};

struct ForkForm {
    account: u64,
    from: String,
    name: Entity<RepoName>,
    default_branch_only: bool,
    asked: Option<u64>,
    error: Option<String>,
}

/// The user's own fork of a repository, if there is one.
pub fn my_fork(account: u64, repo: &str, cx: &App) -> Option<String> {
    let forks = hub(cx).read(cx).saved::<MyForks>(account, &wants::my_forks())?;
    forks.of(repo).map(String::from)
}

/// Leads to the user's fork, or asks what the new one should be called.
pub fn fork_or_open(account: u64, repo: &str, window: &mut Window, cx: &mut App) {
    match my_fork(account, repo, cx) {
        Some(fork) => hub(cx).clone().update(cx, |hub, cx| hub.open(account, Route::Repo(fork), false, cx)),
        None => open_dialog(account, repo, window, cx),
    }
}

pub fn open_dialog(account: u64, repo: &str, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| ForkForm::new(account, repo.to_string(), window, cx));
    let title = format!("Fork {repo}");
    let name = form.read(cx).name.clone();
    window.open_dialog(cx, move |dialog, _, _| dialog.title(title.clone()).w(px(600.)).child(form.clone()));
    // The dialog takes the focus first.
    window.defer(cx, move |window, cx| name.focus_handle(cx).focus(window, cx));
}

impl ForkForm {
    fn new(account: u64, from: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (owner, called) = from.split_once('/').unwrap_or_default();
        let name = cx.new(|cx| RepoName::new(account, None, Some(owner.into()), called, window, cx));
        cx.subscribe_in(&name, window, |this, _, event: &NameEvent, _, cx| match event {
            NameEvent::Change => cx.notify(),
            NameEvent::Enter => this.submit(cx),
        })
        .detach();
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, change: &Change, window, cx| {
            if matches!(change, Change::Outbox(account) if *account == this.account) {
                this.look(window, cx);
            }
        })
        .detach();
        Self { account, from, name, default_branch_only: true, asked: None, error: None }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx);
        if self.asked.is_some() || !name.is_ready(cx) {
            return;
        }
        let new = NewFork {
            from: self.from.clone(),
            owner: name.owner().login.clone(),
            org: name.owner().org,
            name: name.name(cx),
            default_branch_only: self.default_branch_only,
        };
        match hub(cx).read(cx).engine.create(self.account, Action::Fork(new)) {
            Ok(id) => (self.asked, self.error) = (Some(id), None),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.asked.and_then(|id| outcome(self.account, id, cx)) {
            None => return,
            Some(Ok(created)) => {
                self.asked = None;
                let making = Making { from: self.from.clone(), fork: true, since: time::now() };
                making.save(self.account, &created.repo, cx);
                window.close_dialog(cx);
                hub(cx).clone().update(cx, |hub, cx| {
                    hub.engine.want(self.account, wants::my_forks(), Priority::Now, 0);
                    hub.open(self.account, Route::Repo(created.repo), false, cx);
                });
            }
            Some(Err(why)) => {
                self.asked = None;
                self.name.update(cx, |name, cx| name.refuse(why, cx));
            }
        }
        cx.notify();
    }
}

impl Render for ForkForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nobody = self.name.read(cx).owner().login.is_empty();
        if nobody {
            let text = "This repository is yours, and you're in no organization that could have a fork of it.";
            return vstack(12.).py(px(8.)).child(text);
        }
        let ready = self.name.read(cx).is_ready(cx);
        let busy = self.asked.is_some();
        let only = Checkbox::new("default-branch").label("Copy the default branch only");
        let create = Button::new("create-fork").primary().icon(Octicon::RepoForked).label("Create fork");
        let about = "A fork is a copy of your own. You can try things there, and suggest them with a pull request.";
        vstack(16.)
            .py(px(8.))
            .child(small_note(about, cx))
            .child(self.name.clone())
            .child(only.checked(self.default_branch_only).on_change(cx.listener(|this, on: &bool, _, cx| {
                this.default_branch_only = *on;
                cx.notify();
            })))
            .children(self.error.clone().map(|e| trouble(e, cx)))
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        create
                            .loading(busy)
                            .disabled(!ready || busy)
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}
