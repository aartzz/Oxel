//! "Create a branch" for an issue: made on GitHub, and then checked out here if the user wants that.

use std::path::{Path, PathBuf};

use github::{editing::Branch, models::Repository};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxState};
use sync::{Action, Edit, Priority, Want, code, editing, issue_links::LinkChange};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Radio, WindowExt, color};

use super::ThreadPage;
use crate::{
    Route,
    bits::{hstack, vstack},
    hub,
    local::util::describe_git_error,
    repos::field_label,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    Nothing,
    Switch,
    Worktree,
}

/// What happens here once the branch is on GitHub.
#[derive(Debug, Clone)]
pub(super) struct After {
    repo: String,
    branch: String,
    clone: PathBuf,
    /// A new working tree goes there. Otherwise the clone switches to the branch.
    worktree: Option<PathBuf>,
}

impl After {
    fn run(&self) -> Result<PathBuf, git::GitError> {
        let repo = git::Repo::open(&self.clone)?;
        let remotes = repo.remotes()?;
        let ours = |r: &&git::Remote| r.github.as_deref().is_some_and(|g| g.eq_ignore_ascii_case(&self.repo));
        let remote = remotes.iter().find(ours).map_or("origin", |r| r.name.as_str());
        repo.fetch(remote, &mut |_| {})?;
        match &self.worktree {
            Some(path) => repo.add_worktree(path, &git::WorktreeFrom::Branch(self.branch.clone()))?,
            None => repo.switch_to_remote(remote, &self.branch)?,
        }
        Ok(self.worktree.clone().unwrap_or_else(|| self.clone.clone()))
    }
}

/// The name that github.com suggests.
fn suggested(number: u64, title: &str) -> String {
    let title = title.to_lowercase();
    let words: Vec<&str> = title.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    let mut name = number.to_string();
    for word in words {
        if name.len() + word.len() > 100 {
            break;
        }
        name = format!("{name}-{word}");
    }
    name
}

/// Whether git takes this as the name of a branch.
fn is_name(name: &str) -> bool {
    let bad = |c: char| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c);
    let part = |part: &str| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock");
    !name.contains(bad)
        && !name.contains("..")
        && !name.contains("@{")
        && !name.starts_with('-')
        && !name.ends_with('.')
        && name.split('/').all(part)
}

pub(super) fn beside(clone: &Path, branch: &str) -> PathBuf {
    let folder = clone.file_name().unwrap_or_default().to_string_lossy();
    clone.with_file_name(format!("{folder}-{}", branch.replace('/', "-")))
}

struct BranchForm {
    page: WeakEntity<ThreadPage>,
    account: u64,
    name: Entity<InputState>,
    repo: Entity<InputState>,
    /// Empty stands for the default branch.
    from: Entity<InputState>,
    then: Then,
}

/// Where the branch would start.
struct Start {
    repo: String,
    repo_id: String,
    from: String,
    oid: String,
}

impl BranchForm {
    fn text(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().trim().to_string()
    }

    fn wants(&self, cx: &App) -> Option<(Want, Want)> {
        let repo = Self::text(&self.repo, cx);
        let (owner, name) = repo.split_once('/')?;
        let fine = !owner.is_empty() && !name.is_empty() && !name.contains(['/', ' ', '?', '#']);
        fine.then(|| (code::repository(&repo), editing::branches(&repo)))
    }

    fn ask(&self, cx: &App) {
        if let Some((repo, branches)) = self.wants(cx) {
            let engine = &hub(cx).read(cx).engine;
            engine.want(self.account, repo, Priority::Now, 60);
            engine.want(self.account, branches, Priority::Now, 60);
        }
    }

    /// Where the branch starts, or why that isn't known.
    fn start(&self, cx: &App) -> Result<Start, String> {
        let Some((about, branches)) = self.wants(cx) else {
            return Err("Enter a repository as owner/name.".into());
        };
        let hub = hub(cx).read(cx);
        let repo: Option<Repository> = hub.store.page_as(self.account, &about.key()).ok().flatten();
        let list: Option<Vec<Branch>> = hub.store.list(self.account, &branches.key()).ok().flatten();
        let asked = Self::text(&self.repo, cx);
        let (Some(repo), Some(list)) = (repo, list) else {
            let failed = [about, branches].iter().find_map(|w| hub.engine.page_state(self.account, &w.key()).error);
            return Err(failed.unwrap_or_else(|| format!("Looking at {asked}…")));
        };
        let from = match Self::text(&self.from, cx) {
            typed if typed.is_empty() => repo.default_branch.clone(),
            typed => typed,
        };
        let name = Self::text(&self.name, cx);
        if list.iter().any(|branch| branch.name == name) {
            return Err(format!("{asked} already has a branch {name}."));
        }
        match list.into_iter().find(|branch| branch.name == from) {
            Some(branch) => Ok(Start { repo: repo.full_name, repo_id: repo.node_id, from, oid: branch.commit.sha }),
            None => Err(format!("{asked} has no branch {from}.")),
        }
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = Self::text(&self.name, cx);
        let Ok(start) = self.start(cx) else { return };
        if !is_name(&name) {
            return;
        }
        let clone = hub(cx).read(cx).clone_of(&start.repo).map(|clone| clone.path.clone());
        let after = clone.filter(|_| self.then != Then::Nothing).map(|clone| After {
            repo: start.repo.clone(),
            branch: name.clone(),
            worktree: (self.then == Then::Worktree).then(|| beside(&clone, &name)),
            clone,
        });
        let change = LinkChange::Branch { name, oid: start.oid, repo: start.repo, repo_id: start.repo_id };
        window.close_dialog(cx);
        let _ = self.page.update(cx, |page, cx| page.make_branch(change, after, cx));
    }
}

impl Render for BranchForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let name = Self::text(&self.name, cx);
        let start = self.start(cx);
        let clone = hub(cx).read(cx).clone_of(&Self::text(&self.repo, cx)).map(|clone| clone.path.clone());
        let then = if clone.is_some() { self.then } else { Then::Nothing };
        let ready = start.is_ok() && is_name(&name);
        let about = match &start {
            _ if !is_name(&name) => "This can't be the name of a branch.".to_string(),
            Err(why) => why.clone(),
            Ok(start) => {
                let place = match (then, &clone) {
                    (Then::Worktree, Some(clone)) => format!(" Its files go to {}.", beside(clone, &name).display()),
                    _ => String::new(),
                };
                format!("GitHub makes the branch in {}, from {}.{place}", start.repo, start.from)
            }
        };
        let field = |label: &'static str, input: &Entity<InputState>, cx: &App| {
            vstack(6.).child(field_label(label, false, cx)).child(Input::new(input).aria_label(label))
        };
        let choice = |id: &'static str, label: &'static str, value: Then| {
            Radio::new(id).label(label).checked(then == value).on_change(cx.listener(move |this, _, _, cx| {
                this.then = value;
                cx.notify();
            }))
        };
        let choices = vstack(8.)
            .child(field_label("And then", false, cx))
            .child(choice("then-nothing", "Nothing", Then::Nothing))
            .when(clone.is_some(), |d| {
                d.child(choice("then-switch", "Check it out in the clone", Then::Switch)).child(choice(
                    "then-worktree",
                    "Check it out in a new worktree",
                    Then::Worktree,
                ))
            })
            .when(clone.is_none(), |d| {
                let why = ui::mac!("There is no clone of this repository on this Mac.");
                d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(why))
            });
        let buttons = hstack(8.)
            .justify_end()
            .child(Button::new("no-branch").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(
                Button::new("make-branch")
                    .primary()
                    .label("Create branch")
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
            );
        vstack(16.)
            .py(px(8.))
            .child(field("Name", &self.name, cx))
            .child(field("Repository", &self.repo, cx))
            .child(field("From the branch", &self.from, cx))
            .child(choices)
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(about))
            .child(buttons)
    }
}

impl ThreadPage {
    pub(super) fn ask_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (account, repo) = (self.subject.account, self.subject.repo.clone());
        let name = suggested(self.subject.number, self.model.title());
        let page = cx.weak_entity();
        let form = cx.new(|cx| {
            let form = BranchForm {
                page,
                account,
                name: cx.new(|cx| InputState::new(window, cx).default_value(name)),
                repo: cx.new(|cx| InputState::new(window, cx).default_value(repo)),
                from: cx.new(|cx| InputState::new(window, cx).placeholder("The default branch")),
                then: Then::Nothing,
            };
            for field in [&form.name, &form.repo, &form.from] {
                cx.subscribe(field, |this: &mut BranchForm, field, event: &InputEvent, cx| {
                    match event {
                        InputEvent::Blur if field == this.repo => this.ask(cx),
                        _ => {}
                    }
                    cx.notify();
                })
                .detach();
            }
            cx.subscribe(&hub(cx).clone(), |_, _, change: &Change, cx| {
                if matches!(change, Change::Page(..)) {
                    cx.notify();
                }
            })
            .detach();
            form.ask(cx);
            form.name.update(cx, |name, cx| name.focus(window, cx));
            form
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title("Create a branch for this issue").w(px(480.)).child(form.clone())
        });
    }

    fn make_branch(&mut self, change: LinkChange, after: Option<After>, cx: &mut Context<Self>) {
        let action = Action::edit(&self.subject.repo, self.subject.number, Edit::Link(change));
        if let Ok(id) = hub(cx).read(cx).engine.create(self.subject.account, action) {
            self.after_branch = after.map(|after| (id, after));
        }
    }

    /// Goes on in the clone when GitHub has the branch.
    pub(super) fn check_new_branch(&mut self, cx: &mut Context<Self>) {
        let Some((id, _)) = &self.after_branch else { return };
        let Ok(outbox) = hub(cx).read(cx).store.outbox(Some(self.subject.account)) else { return };
        let entry = outbox.iter().find(|entry| entry.id as u64 == *id);
        if entry.is_some_and(|entry| entry.state != OutboxState::Failed) {
            return;
        }
        let refused = entry.is_some();
        let Some((_, after)) = self.after_branch.take().filter(|_| !refused) else { return };
        self.checkout_error = None;
        let work = cx.background_spawn(async move { after.run() });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(path) => hub(cx).clone().update(cx, |hub, cx| hub.open(0, Route::Local { path }, false, cx)),
                    Err(err) => {
                        let why = describe_git_error(&err).0;
                        this.checkout_error = Some(format!("The branch is on GitHub, but not checked out: {why}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_branch_is_named_after_the_issue() {
        assert_eq!(suggested(12, "Title of: the `issue`!"), "12-title-of-the-issue");
        assert_eq!(suggested(7, "…"), "7");
        assert!(suggested(7, &"word ".repeat(80)).len() <= 101);
    }

    #[test]
    fn git_refuses_some_names() {
        for good in ["12-a", "me/fix", "v1.2"] {
            assert!(is_name(good), "{good}");
        }
        for bad in ["", "a b", "a..b", "a/", "/a", "a:b", "-a", "a.lock", "a/.b", "a.", "x@{1}"] {
            assert!(!is_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_worktree_goes_beside_the_clone() {
        assert_eq!(beside(Path::new("/code/rocket"), "me/12-a"), Path::new("/code/rocket-me-12-a"));
    }
}
