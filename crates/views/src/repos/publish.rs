//! Puts a folder of this Mac on GitHub: the first commit if there is none, the repository, the push.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
};

use git::{BIG, CommitOptions, FirstCommit, GitError, PushOptions, Repo, look_at_folder, looks_secret};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Action, repos::NewRepo};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Input, InputState, Octicon, Scrollbar, Selectable,
    Spinner, color, octicon,
};

use super::{
    Submit, confirm_public, field_label, git_address,
    name::{NameEvent, RepoName},
    new::{Usual, form},
    open_new, outcome, small_note, trouble, use_ssh, uses_ssh, visibility,
    work::{Work, Works, run},
};
use crate::{
    How, Page, Route,
    bits::{grouped, heading, hstack, vstack},
    code::format_bytes,
    hub,
    local::util::{describe_git_error, display_path},
};

/// GitHub refuses files from here on.
const TOO_BIG: u64 = 100_000_000;
const ROW: f32 = 28.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Commit,
    Create,
    Push,
}

/// What is in the folder now.
#[derive(Debug, Clone, Default)]
struct Found {
    branch: Option<String>,
    /// What the first commit would hold. `None` if there are commits.
    first: Option<FirstCommit>,
    /// Why this folder can't be published, and the folder that could.
    stop: Option<(String, Option<PathBuf>)>,
}

pub struct PublishPage {
    account: u64,
    folder: PathBuf,
    /// The repository to push to. `None` until it's there.
    repo: Option<String>,
    name: Entity<RepoName>,
    about: Entity<InputState>,
    message: Entity<InputState>,
    usual: Usual,
    found: Option<Result<Rc<Found>, String>>,
    /// Files that stay on this Mac.
    left: HashSet<String>,
    plan: Vec<Step>,
    work: Work,
    asked: Option<u64>,
    files: UniformListScrollHandle,
    focus: FocusHandle,
}

/// Asks for a folder, then opens the page that publishes it.
pub fn choose_folder(account: u64, repo: Option<String>, cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Publish this folder".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = chosen.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        cx.update(|cx| {
            let route = Route::Publish { path, repo };
            hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Tab, account, route, cx));
        });
    })
    .detach();
}

/// Whether a remote leads to the repository a folder goes to, over HTTPS or SSH.
fn leads_there(remote: &git::Remote, mine: &Goal) -> bool {
    let same = |name: &String| name.eq_ignore_ascii_case(&mine.repo);
    remote.url == mine.url || remote.github.as_ref().is_some_and(same)
}

/// Where a folder is pushed to.
#[derive(Debug, Clone)]
struct Goal {
    repo: String,
    url: String,
}

/// Reads the folder without changing anything in it. `mine` is where it would be pushed to.
fn look_into(folder: &Path, scratch: &Path, mine: Option<&Goal>) -> Result<Found, GitError> {
    let stop = |why: String, other: Option<PathBuf>| Found { stop: Some((why, other)), ..Found::default() };
    if std::env::home_dir().is_some_and(|home| home.starts_with(folder)) {
        return Ok(stop("This folder holds everything of yours. Choose the folder of one project.".into(), None));
    }
    let Ok(repo) = Repo::open(folder) else {
        if let Ok(around) = Repo::discover(folder) {
            let name = display_path(around.path());
            let why = format!("This folder is a part of the repository in {name}. Publish that one.");
            return Ok(stop(why, Some(around.path().into())));
        }
        return Ok(Found { first: Some(look_at_folder(folder, scratch)?), ..Found::default() });
    };
    let other = |remote: &git::Remote| !mine.is_some_and(|mine| leads_there(remote, mine));
    if let Some(remote) = repo.remotes()?.into_iter().find(other) {
        let to = remote.github.unwrap_or(git::without_passwords(&remote.url));
        return Ok(stop(format!("This folder is connected to {to} already."), Some(folder.into())));
    }
    let head = repo.head()?;
    let first = if head.oid.is_none() { Some(repo.first_commit()?) } else { None };
    Ok(Found { branch: head.branch, first, stop: None })
}

fn open_or_init(folder: &Path, initial_branch: &str) -> Result<Repo, GitError> {
    if let Ok(repo) = Repo::open(folder) {
        return Ok(repo);
    }
    if initial_branch.is_empty() {
        Repo::init_on(folder, &Repo::usual_first_branch())
    } else {
        Repo::init_on(folder, initial_branch)
    }
}

/// The first commit, without the files that stay here.
fn commit(folder: &Path, left: &[String], message: String, initial_branch: &str) -> Result<(), GitError> {
    let repo = open_or_init(folder, initial_branch)?;
    repo.leave_out(left)?;
    repo.stage_all()?;
    repo.commit(&CommitOptions { message, amend: false, sign: None, all: false }).map(drop)
}

fn push(folder: &Path, to: &Goal, progress: &mut dyn FnMut(git::Progress)) -> Result<(), GitError> {
    let repo = Repo::open(folder)?;
    let remote = match repo.remotes()?.into_iter().find(|remote| leads_there(remote, to)) {
        // It was there before, or the last try over HTTPS or SSH added it.
        Some(remote) => {
            if remote.url != to.url {
                repo.set_remote_url(&remote.name, &to.url)?;
            }
            remote.name
        }
        None => {
            repo.add_remote("origin", &to.url)?;
            "origin".into()
        }
    };
    let Some(branch) = repo.head()?.branch else {
        return Err(GitError::InvalidInput("Switch to a branch first: git only publishes branches.".into()));
    };
    repo.push(&PushOptions { remote, branch, set_upstream: true, force_with_lease: false }, progress)
}

impl PublishPage {
    pub fn new(
        account: u64,
        folder: PathBuf,
        repo: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let usual = Usual::of(account, cx);
        let owner = Some(usual.owner.clone()).filter(|o| !o.is_empty());
        let called = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = cx.new(|cx| RepoName::new(account, owner, None, &called, window, cx));
        cx.subscribe_in(&name, window, |this, _, event: &NameEvent, window, cx| match event {
            NameEvent::Change => cx.notify(),
            NameEvent::Enter => this.submit(window, cx),
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Outbox(account) if *account == this.account) {
                this.look(cx);
            }
        })
        .detach();
        let mut this = Self {
            account,
            folder,
            repo,
            name,
            about: cx.new(|cx| InputState::new(window, cx)),
            message: cx.new(|cx| InputState::new(window, cx).default_value("First commit")),
            usual,
            found: None,
            left: HashSet::new(),
            plan: vec![],
            work: Work::default(),
            asked: None,
            files: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.read(cx);
        this
    }

    fn goal(&self, cx: &App) -> Option<Goal> {
        self.repo.as_ref().map(|repo| Goal { repo: repo.clone(), url: git_address(repo, uses_ssh(cx)) })
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        self.found = None;
        let (folder, scratch, mine) = (self.folder.clone(), hub(cx).read(cx).scratch.clone(), self.goal(cx));
        let work = cx.background_spawn(async move { look_into(&folder, &scratch, mine.as_ref()) });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(Found { first: Some(first), .. }) = &found {
                    let stays = |(path, size): &&(String, u64)| looks_secret(path) || *size >= TOO_BIG;
                    this.left = first.files.iter().filter(stays).map(|(path, _)| path.clone()).collect();
                }
                this.found = Some(found.map(Rc::new).map_err(|e| describe_git_error(&e).0));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn ready_folder(&self) -> Option<&Rc<Found>> {
        self.found.as_ref()?.as_ref().ok().filter(|found| found.stop.is_none())
    }

    fn is_ready(&self, cx: &App) -> bool {
        let Some(found) = self.ready_folder() else { return false };
        let something = found.first.as_ref().is_none_or(|first| first.files.len() > self.left.len());
        something && !self.work.is_running() && (self.repo.is_some() || self.name.read(cx).is_ready(cx))
    }

    fn set_private(&mut self, private: bool, cx: &mut Context<Self>) {
        self.usual.private = private;
        self.name.update(cx, RepoName::forgive);
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        if self.repo.is_some() || self.usual.private {
            self.start(cx);
            return;
        }
        let (name, view) = (self.name.read(cx).full(cx), cx.weak_entity());
        confirm_public(&name, window, cx, move |_, cx| {
            let _ = view.update(cx, |this, cx| this.start(cx));
        });
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let first = self.ready_folder().is_some_and(|found| found.first.is_some());
        let steps = [
            (first, Step::Commit, "Saving the first commit"),
            (self.repo.is_none(), Step::Create, "Creating the repository on GitHub"),
            (true, Step::Push, "Pushing it to GitHub"),
        ];
        let steps: Vec<_> = steps.into_iter().filter(|(needed, ..)| *needed).collect();
        self.plan = steps.iter().map(|(_, step, _)| *step).collect();
        self.work.start(&steps.iter().map(|(_, _, name)| *name).collect::<Vec<_>>());
        self.step(0, cx);
    }

    fn step(&mut self, at: usize, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        match self.plan.get(at) {
            Some(Step::Commit) => {
                let message = self.message.read(cx).value().trim().to_string();
                let message = if message.is_empty() { "First commit".into() } else { message };
                let mut left: Vec<_> = self.left.iter().cloned().collect();
                left.sort();
                let branch = hub(cx).read(cx).settings.git.initial_branch.clone();
                run(self, at, move |_| commit(&folder, &left, message, &branch), cx);
            }
            Some(Step::Create) => {
                self.work.begin(at);
                self.create(cx);
            }
            Some(Step::Push) => {
                let Some(to) = self.goal(cx) else { return };
                run(self, at, move |progress| push(&folder, &to, progress), cx);
            }
            None => {
                let Some(repo) = self.repo.clone() else { return };
                let folder = self.folder.clone();
                hub(cx).clone().update(cx, |hub, cx| hub.register_clone(folder, cx));
                open_new(self.account, repo, cx);
            }
        }
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx);
        let new = NewRepo {
            owner: name.owner().login.clone(),
            org: name.owner().org,
            name: name.name(cx),
            description: self.about.read(cx).value().trim().to_string(),
            private: self.usual.private,
            ..NewRepo::default()
        };
        self.usual.owner.clone_from(&new.owner);
        match hub(cx).read(cx).engine.create(self.account, Action::CreateRepo(new)) {
            Ok(id) => self.asked = Some(id),
            Err(e) => self.work.fail(e.to_string(), None),
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        match self.asked.and_then(|id| outcome(self.account, id, cx)) {
            None => return,
            Some(Ok(created)) => {
                (self.asked, self.repo) = (None, Some(created.repo));
                self.usual.save(self.account, cx);
                let next = self.plan.iter().position(|step| *step == Step::Push).unwrap_or_default();
                self.step(next, cx);
            }
            Some(Err(why)) => {
                self.asked = None;
                self.work.fail(why.clone(), None);
                self.name.update(cx, |name, cx| name.refuse(why, cx));
            }
        }
        cx.notify();
    }

    fn press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.work.failed_at() {
            // The commit is there by then, and maybe the repository.
            Some(at) if at > 0 || self.plan.first() != Some(&Step::Commit) => {
                if self.repo.is_some() || self.name.read(cx).is_ready(cx) {
                    self.step(at, cx);
                }
            }
            _ => self.submit(window, cx),
        }
    }

    fn file_row(&self, first: &FirstCommit, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some((path, size)) = first.files.get(i).cloned() else { return div().into_any_element() };
        let goes = !self.left.contains(&path);
        let warning = match () {
            _ if size >= TOO_BIG => Some("GitHub refuses files over 100 MB"),
            _ if size > BIG => Some("Over 50 MB"),
            _ if looks_secret(&path) => Some("May hold a password or a key"),
            _ => None,
        };
        let toggled = path.clone();
        let check =
            Checkbox::new(("goes", i)).accessibility_label(path.clone()).checked(goes).disabled(self.work.began());
        hstack(8.)
            .w_full()
            .h(px(ROW))
            .px(px(12.))
            .child(check.on_change(cx.listener(move |this, on: &bool, _, cx| {
                if *on {
                    this.left.remove(&toggled);
                } else {
                    this.left.insert(toggled.clone());
                }
                cx.notify();
            })))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(!goes, |d| d.text_color(color(p.fg_muted)).line_through())
                    .child(path),
            )
            .children(warning.map(|text| {
                hstack(4.)
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(color(p.fg_attention))
                    .child(octicon(Octicon::Alert, p.fg_attention).size(px(12.)))
                    .child(text)
            }))
            .child(small_note(format_bytes(size), cx).flex_none())
            .into_any_element()
    }

    fn first_commit(&self, found: &Rc<Found>, first: &FirstCommit, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let goes: Vec<_> = first.files.iter().filter(|(path, _)| !self.left.contains(path)).collect();
        let size = format_bytes(goes.iter().map(|(_, size)| size).sum());
        let files = if goes.len() == 1 { "file" } else { "files" };
        let count = format!("{} {files}, {size}", grouped(goes.len() as u64));
        let (found, view) = (found.clone(), cx.entity());
        let rows = uniform_list("files", first.files.len(), move |range, _, cx| {
            let Some(first) = &found.first else { return vec![] };
            view.update(cx, |this, cx| range.map(|i| this.file_row(first, i, cx)).collect())
        });
        let height = ROW * first.files.len().clamp(1, 10) as f32;
        let nested = first.nested.iter().take(5).map(|path| {
            let text = format!("{path} is a repository of its own. Only a pointer to it goes in, not its files.");
            small_note(text, cx)
        });
        let nothing = first.files.is_empty().then(|| small_note("There are no files in this folder yet.", cx));
        let left = (!self.left.is_empty()).then(|| {
            small_note(ui::mac!("Files without a check mark stay on this Mac. They get a line in .gitignore."), cx)
        });
        vstack(8.)
            .child(hstack(8.).child(field_label("First commit", false, cx)).child(small_note(count, cx)))
            .child(Input::new(&self.message).aria_label("Message of the first commit").disabled(self.work.began()))
            .when(!first.files.is_empty(), |d| {
                d.child(
                    div()
                        .relative()
                        .h(px(height + 10.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .child(rows.track_scroll(&self.files).size_full())
                        .child(Scrollbar::vertical(&self.files)),
                )
            })
            .children(nothing)
            .children(left)
            .children(nested)
    }

    fn details(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        match &self.found {
            None => hstack(8.).child(Spinner::new()).child("Looking at the folder…"),
            Some(Err(why)) => trouble(why.clone(), cx),
            Some(Ok(found)) => match (&found.stop, &found.first) {
                (Some((why, other)), _) => {
                    let open = other.clone().map(|path| {
                        Button::new("open-other").label("Open it").on_click(move |_, _, cx| {
                            let route = Route::Local { path: path.clone() };
                            hub(cx).clone().update(cx, |hub, cx| hub.open(0, route, false, cx));
                        })
                    });
                    vstack(12.).items_start().child(why.clone()).children(open)
                }
                (None, Some(first)) => self.first_commit(found, first, cx),
                (None, None) => hstack(8.).child(octicon(Octicon::GitBranch, p.fg_muted)).child(format!(
                    "The branch {} goes up, with its history.",
                    found.branch.as_deref().unwrap_or("main")
                )),
            },
        }
    }
}

/// HTTPS or SSH, for whoever has set up one of them.
pub fn address_choice(cx: &App) -> Div {
    let ssh = uses_ssh(cx);
    let one = |id: &'static str, label: &'static str, value: bool| {
        Button::new(id).label(label).selected(ssh == value).on_click(move |_, window, cx| {
            use_ssh(value, cx);
            window.refresh();
        })
    };
    hstack(4.).flex_none().child(one("https", "HTTPS", false)).child(one("ssh", "SSH", true))
}

impl Works for PublishPage {
    fn work(&mut self) -> &mut Work {
        &mut self.work
    }

    fn done(&mut self, step: usize, cx: &mut Context<Self>) {
        self.step(step + 1, cx);
    }
}

impl Focusable for PublishPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for PublishPage {
    fn title(&self, _: &App) -> SharedString {
        Route::Publish { path: self.folder.clone(), repo: None }.title().into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::RepoPush, cx.palette().fg_muted)
    }
}

impl Render for PublishPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let muted = color(cx.palette().fg_muted);
        let can = self.ready_folder().is_some();
        let running = self.work.is_running();
        let failed = self.work.failed_at();
        let label = if failed.is_some() { "Try again" } else { "Publish" };
        let ready = self.is_ready(cx) || failed.is_some_and(|at| at > 0 && self.repo.is_some());
        let go = Button::new("publish").primary().label(label).loading(running).disabled(!ready || running);
        // Once it's on GitHub, only the push is left.
        let given = self.repo.clone().map(|repo| format!("Goes to {repo}, with git over"));
        let title = vstack(4.)
            .child(heading("Publish a folder"))
            .child(div().text_color(muted).truncate().child(display_path(&self.folder)));
        let inner = vstack(24.)
            .child(title)
            .when(can && self.repo.is_none(), |d| {
                d.child(self.name.clone())
                    .child(vstack(6.).child(field_label("Description", false, cx)).child(Input::new(&self.about)))
                    .child(visibility(self.usual.private, &view, Self::set_private, cx))
            })
            .child(self.details(cx))
            .when(can, |d| {
                let text = given.unwrap_or_else(|| "Pushes with git over".into());
                d.child(hstack(8.).child(text).child(address_choice(cx)))
            })
            .when(self.work.began(), |d| d.child(self.work.draw(cx)))
            .when(can, |d| {
                d.child(hstack(0.).child(go.on_click(cx.listener(|this, _, window, cx| this.press(window, cx)))))
            });
        form("publish-page", &self.focus, window, cx, inner)
            .on_action(cx.listener(|this, _: &Submit, window, cx| this.press(window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let who = ["-c", "user.name=Test", "-c", "user.email=test@oxel.dev", "-c", "commit.gpgsign=false"];
        let out = std::process::Command::new("git").current_dir(dir).args(who).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn a_branch_preference_applies_only_to_new_folders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        assert!(open_or_init(path, "invalid name").is_err());
        assert!(!path.join(".git").exists());
        let repo = open_or_init(path, "trunk").unwrap();
        assert_eq!(repo.head().unwrap().branch.as_deref(), Some("trunk"));
        let existing = open_or_init(path, "main").unwrap();
        assert_eq!(existing.head().unwrap().branch.as_deref(), Some("trunk"));
    }

    #[test]
    fn only_folders_that_make_sense_are_published() {
        let root = std::env::temp_dir().join(format!("oxel-publish-test-{}", std::process::id()));
        let (project, scratch) = (root.join("project"), root.join("scratch"));
        std::fs::create_dir_all(project.join("inside")).unwrap();
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::write(project.join("a.txt"), "a").unwrap();
        let look = |folder: &Path, mine: Option<Goal>| look_into(folder, &scratch, mine.as_ref()).unwrap();

        let plain = look(&project, None);
        assert!(plain.stop.is_none() && plain.first.unwrap().files.len() == 1);
        assert!(look(&std::env::home_dir().unwrap(), None).stop.is_some(), "never everything at once");

        git(&project, &["init", "-q", "-b", "trunk"]);
        let begun = look(&project, None);
        assert_eq!((begun.branch.as_deref(), begun.first.unwrap().files.len()), (Some("trunk"), 1));
        let (why, other) = look(&project.join("inside"), None).stop.unwrap();
        assert!(why.contains("a part of the repository"), "{why}");
        assert_eq!(other.unwrap().canonicalize().unwrap(), project.canonicalize().unwrap());

        git(&project, &["add", "."]);
        git(&project, &["commit", "-qm", "one"]);
        assert!(look(&project, None).first.is_none(), "there is a commit already");
        git(&project, &["remote", "add", "origin", "https://ana:secret@example.com/a.git"]);
        let (why, _) = look(&project, None).stop.unwrap();
        assert!(why.contains("https://example.com/a.git") && !why.contains("secret"), "{why}");
        // After a push that failed, the address is there already.
        let goal = |url: &str| Goal { repo: "ana/a".into(), url: url.into() };
        assert!(look(&project, Some(goal("https://ana:secret@example.com/a.git"))).stop.is_none());
        // Whoever cloned the empty repository over the other one of HTTPS and SSH is right here too.
        git(&project, &["remote", "set-url", "origin", "git@github.com:Ana/a.git"]);
        assert!(look(&project, Some(goal("https://github.com/ana/a.git"))).stop.is_none());
        let other = Goal { repo: "ana/b".into(), url: "https://github.com/ana/b.git".into() };
        assert!(look(&project, Some(other)).stop.is_some());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_goes_into_an_empty_repository() {
        let root = tempfile::tempdir().unwrap();
        let (project, server) = (root.path().join("project"), root.path().join("ana/app.git"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&server).unwrap();
        git(&server, &["init", "-q", "--bare", "-b", "main"]);
        std::fs::write(project.join("a.txt"), "a").unwrap();
        std::fs::write(project.join(".env"), "KEY=1").unwrap();
        git(&project, &["init", "-q", "-b", "main"]);
        for (key, value) in [("user.name", "Test"), ("user.email", "test@oxel.dev"), ("commit.gpgsign", "false")] {
            git(&project, &["config", key, value]);
        }
        let goal = |url: &str| Goal { repo: "ana/app".into(), url: url.into() };
        let remotes = || Repo::open(&project).unwrap().remotes().unwrap();
        commit(&project, &[".env".into()], "First commit".into(), "other").unwrap();

        // The first address leads nowhere, and the remote stays from that try.
        let nowhere = root.path().join("nowhere/ana/app.git").display().to_string();
        assert!(push(&project, &goal(&nowhere), &mut |_| {}).is_err());
        assert_eq!(remotes().len(), 1);
        git(&project, &["remote", "set-url", "origin", "git@github.com:ana/app.git"]);
        git(&project, &["remote", "rename", "origin", "home"]);
        // The other way to the same repository takes its place.
        push(&project, &goal(server.to_str().unwrap()), &mut |_| {}).unwrap();
        let now = remotes();
        assert_eq!((now.len(), &*now[0].name, &*now[0].url), (1, "home", server.to_str().unwrap()));
        let listed = std::process::Command::new("git")
            .current_dir(&server)
            .args(["ls-tree", "-r", "--name-only", "main"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&listed.stdout), ".gitignore\na.txt\n");
    }
}
