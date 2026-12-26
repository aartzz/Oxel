//! Changing files on GitHub without a clone: writing, uploading and deleting them. Every change ends
//! as one commit.

mod commit;
mod delete;
mod edit;
pub(crate) mod text;
mod upload;

use std::rc::Rc;

use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, files as wants, files::Editing};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Octicon, color, octicon};

use crate::{
    How, Route,
    bits::{hstack, leads_to, strong, vstack},
    code::state_box,
    hub,
};
use commit::{CommitEvent, CommitForm, Landed, Plan};

pub use delete::DeletePage;
pub use edit::{EditPage, new_file_with};
pub use upload::UploadPage;

gpui_kit::actions!(files, [CommitChanges]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let mut keys = vec![
        key("cmd-s", CommitChanges, Some("ChangeFiles"), "Commit changes", "Files"),
        key("cmd-enter", CommitChanges, Some("ChangeFiles"), "Commit changes", "Files"),
        key("cmd-enter", CommitChanges, Some("ChangeFiles > Input"), "Commit changes", "Files"),
    ];
    keys.extend(commit::keys());
    keys
}

/// What the pages that change files have in common: the branch, what GitHub says about it, and the box
/// for the commit.
struct Desk {
    account: u64,
    repo: String,
    /// `HEAD` until GitHub said what the default branch is called.
    branch: String,
    /// The file. Empty for something new.
    path: String,
    /// The folder whose names come along.
    folder: String,
    about: Option<Rc<Editing>>,
    form: Option<(Entity<CommitForm>, Subscription)>,
}

impl Desk {
    fn new(account: u64, repo: String, rev: String, path: String, folder: String) -> Self {
        let branch = if rev.is_empty() { "HEAD".into() } else { rev };
        Self { account, repo, branch, path, folder, about: None, form: None }
    }

    fn want(&self) -> Want {
        wants::editing_in(&self.repo, &self.branch, &self.path, &self.folder)
    }

    fn ask(&self, max_age: u64, cx: &App) {
        hub(cx).read(cx).engine.want(self.account, self.want(), Priority::Now, max_age);
    }

    /// Whether a change in the store is about this file.
    fn is_about(&self, change: &Change) -> bool {
        matches!(change, Change::Page(account, key) if *account == self.account && *key == self.want().key())
    }

    /// Reads GitHub's answer. An old one only counts while there is no way to get a new one: what is
    /// written on top of it would be refused.
    fn read(&mut self, cx: &App) {
        let hub = hub(cx).read(cx);
        if hub.engine.page_state(self.account, &self.want().key()).loading {
            return;
        }
        self.about = hub.saved(self.account, &self.want());
        let default = self.about.as_ref().and_then(|a| a.default_branch());
        if self.branch == "HEAD"
            && let Some(default) = default
        {
            self.branch = default.into();
            self.about = None;
            self.ask(0, cx);
        }
    }

    /// The branch's last commit, if it takes changes.
    fn head(&self) -> Option<&str> {
        self.about.as_ref().filter(|a| !a.is_archived())?.head()
    }

    /// What to show in place of the page: it's still loading, or nothing can change here.
    fn instead(&self, retry: Rc<dyn Fn(&mut App)>, cx: &App) -> Option<AnyElement> {
        let Some(about) = &self.about else {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.want().key());
            let nothing = "GitHub said nothing about this repository.";
            return Some(state_box(self.account, &state, nothing, retry, cx));
        };
        if about.is_archived() {
            return Some(self.sorry("This repository is archived, so nothing in it can change.", None, cx));
        }
        if about.head().is_some() {
            return None;
        }
        // A repository without a commit has no branch either.
        let Some(default) = about.default_branch() else {
            let text = "This repository has no commit yet. Start it from its page, then add files here.";
            return Some(self.sorry(text, Some(("Go to the repository", Route::Repo(self.repo.clone()))), cx));
        };
        let text = format!("{} isn't a branch. Files can only change on a branch.", self.branch);
        let (repo, rev) = (self.repo.clone(), default.to_string());
        let there = match self.path.is_empty() {
            true => Route::Code { repo, rev, path: self.folder.clone() },
            false => Route::Code { repo, rev, path: self.path.clone() },
        };
        Some(self.sorry(text, Some((&format!("Show it on {default}"), there)), cx))
    }

    /// Why there is nothing to do here, and a way on.
    fn sorry(&self, text: impl Into<SharedString>, way_on: Option<(&str, Route)>, cx: &App) -> AnyElement {
        let p = cx.palette();
        let account = self.account;
        vstack(12.)
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(octicon(Octicon::Info, p.fg_muted).size(px(24.)))
            .child(div().max_w(px(520.)).text_center().text_color(color(p.fg_muted)).child(text.into()))
            .children(way_on.map(|(label, route)| {
                Button::new("way-on").label(label.to_string()).on_click(move |_, _, cx| {
                    let route = route.clone();
                    hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, route, cx));
                })
            }))
            .into_any_element()
    }

    /// Says beforehand where the change will go if the user can't push.
    fn fork_note(&self, cx: &App) -> Option<Div> {
        let about = self.about.as_ref().filter(|a| !a.can_push())?;
        let text = format!(
            "You need a fork to propose changes: you can't commit to {} yourself. Oxel puts your change on a new \
             branch in the fork of {}, and you can suggest it with a pull request.",
            self.repo,
            about.login(),
        );
        Some(note(Octicon::RepoForked, text, cx))
    }

    fn commit(
        &mut self,
        files: Vec<sync::commit::FileChange>,
        says: String,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<CommitForm>> {
        let about = self.about.clone()?;
        let plan = Plan {
            account: self.account,
            repo: self.repo.clone(),
            branch: self.branch.clone(),
            base: self.head()?.into(),
            files,
            says,
        };
        Some(CommitForm::open(plan, &about, window, cx))
    }

    /// Leaves the page after a commit: to what changed, or on to the pull request.
    fn leave(&self, landed: &Landed, path: String, cx: &mut App) {
        let route = if landed.suggested {
            let (owner, _) = landed.repo.split_once('/').unwrap_or_default();
            let head = match landed.repo == self.repo {
                true => landed.branch.clone(),
                false => format!("{owner}:{}", landed.branch),
            };
            Route::NewPull { repo: self.repo.clone(), range: format!("{}...{head}", self.branch) }
        } else {
            Route::Code { repo: landed.repo.clone(), rev: landed.branch.clone(), path }
        };
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, route, cx));
    }

    /// `rocket / docs /`, which leads back to the folders.
    fn crumbs(&self, folder: &str, cx: &App) -> Div {
        let p = cx.palette();
        let to = |path: &str| Route::Code { repo: self.repo.clone(), rev: self.branch.clone(), path: path.into() };
        let link = |name: &str, path: &str, i: usize| {
            let link = div().id(("place", i)).flex_none().aria_label(name.to_string()).hover(|s| s.underline());
            leads_to(link, self.account, to(path)).text_color(color(p.fg_link)).child(name.to_string())
        };
        let slash = || div().text_color(color(p.fg_muted)).child("/");
        let name = self.repo.split('/').next_back().unwrap_or_default();
        let mut row = hstack(4.).text_size(px(16.)).min_w_0();
        row = row.child(link(name, "", 0).font_weight(FontWeight::SEMIBOLD)).child(slash());
        let mut at = String::new();
        for (i, part) in folder.split('/').filter(|part| !part.is_empty()).enumerate() {
            at = if at.is_empty() { part.into() } else { format!("{at}/{part}") };
            row = row.child(link(part, &at, i + 1)).child(slash());
        }
        row
    }

    fn on_branch(&self, cx: &App) -> Div {
        let p = cx.palette();
        hstack(4.)
            .flex_none()
            .text_color(color(p.fg_muted))
            .child("in")
            .child(octicon(Octicon::GitBranch, p.fg_muted))
            .child(strong(self.branch.clone()).text_color(color(p.fg_default)))
    }
}

/// A page with a [`Desk`]. What it does after its commit.
trait Changes: Sized + 'static {
    fn desk(&mut self) -> &mut Desk;
    /// Where Cancel leads.
    fn back(&self) -> Route;
    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn done(&mut self, landed: Landed, window: &mut Window, cx: &mut Context<Self>);
    fn moved_on(&mut self, window: &mut Window, cx: &mut Context<Self>);

    fn cancel(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let (account, back) = (self.desk().account, self.back());
        hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, back, cx));
    }

    fn open_commit(
        &mut self,
        files: Vec<sync::commit::FileChange>,
        says: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.desk().commit(files, says, window, cx) else { return };
        let events = cx.subscribe_in(&form, window, |this, _, event: &CommitEvent, window, cx| match event {
            CommitEvent::Done(landed) => this.done(landed.clone(), window, cx),
            CommitEvent::MovedOn => this.moved_on(window, cx),
        });
        self.desk().form = Some((form, events));
    }
}

/// A quiet box with something to know before going on.
fn note(icon: Octicon, text: impl Into<SharedString>, cx: &App) -> Div {
    let p = cx.palette();
    hstack(8.)
        .items_start()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_accent_muted))
        .bg(color(p.bg_accent_muted))
        .child(octicon(icon, p.fg_accent).mt(px(2.)))
        .child(div().flex_1().min_w_0().child(text.into()))
}

/// Cancel and the green button, on the right of every one of these pages.
fn buttons<V: Changes>(ready: bool, cx: &mut Context<V>) -> Div {
    let commit = Button::new("commit").primary().label("Commit changes…").disabled(!ready);
    hstack(8.)
        .flex_none()
        .child(
            Button::new("leave").label("Cancel").on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
        )
        .child(commit.on_click(cx.listener(|this, _, window, cx| this.commit(window, cx))))
}
