//! Copies a repository from any git server to GitHub. GitHub's own import can't be asked for by apps
//! any more, so this Mac fetches everything and pushes it.

use git::{Repo, is_server_address};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Action, repos::NewRepo};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, color, time};

use super::{
    Submit, confirm_public, field_label, git_address,
    name::{NameEvent, RepoName},
    new::{Usual, form, new_or_import},
    open_new, outcome, small_note, uses_ssh, visibility,
    work::{Work, Works, run},
};
use crate::{
    Page,
    bits::{heading, hstack, vstack},
    hub,
    local::repo_name_from_url,
};

const COPY: usize = 0;
const CREATE: usize = 1;
const PUSH: usize = 2;

pub struct ImportPage {
    account: u64,
    from: Entity<InputState>,
    name: Entity<RepoName>,
    /// The name that was filled in from the address, until the user writes another.
    guessed: String,
    usual: Usual,
    work: Work,
    /// The copy on this Mac, while there is one.
    copy: Option<std::path::PathBuf>,
    asked: Option<u64>,
    /// The new repository, once there is one.
    made: Option<String>,
    focus: FocusHandle,
}

impl ImportPage {
    pub fn new(account: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let usual = Usual::of(account, cx);
        let owner = Some(usual.owner.clone()).filter(|o| !o.is_empty());
        let from = cx.new(|cx| InputState::new(window, cx).placeholder("https://gitlab.com/you/project.git"));
        cx.subscribe_in(&from, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.guess_name(window, cx),
            InputEvent::PressEnter { .. } => this.submit(window, cx),
            _ => {}
        })
        .detach();
        let name = cx.new(|cx| RepoName::new(account, owner, None, "", window, cx));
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
        Self {
            account,
            from,
            name,
            guessed: String::new(),
            usual,
            work: Work::default(),
            copy: None,
            asked: None,
            made: None,
            focus: cx.focus_handle(),
        }
    }

    fn guess_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.from.read(cx).value().trim().to_string();
        let guess = repo_name_from_url(&address).filter(|_| is_server_address(&address)).unwrap_or_default();
        if self.name.read(cx).name(cx) == self.guessed && guess != self.guessed {
            self.name.update(cx, |name, cx| name.set_name(&guess, window, cx));
            self.guessed = self.name.read(cx).name(cx);
        }
        cx.notify();
    }

    fn is_ready(&self, cx: &App) -> bool {
        is_server_address(&self.from.read(cx).value()) && self.name.read(cx).is_ready(cx) && !self.work.is_running()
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
        if self.usual.private {
            self.start(cx);
            return;
        }
        let (name, view) = (self.name.read(cx).full(cx), cx.weak_entity());
        confirm_public(&name, window, cx, move |_, cx| {
            let _ = view.update(cx, |this, cx| this.start(cx));
        });
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.work.start(&[
            ui::mac!("Copying it to this Mac"),
            "Creating the repository on GitHub",
            "Pushing it to GitHub",
        ]);
        self.drop_copy(cx);
        let from = self.from.read(cx).value().trim().to_string();
        let copy = hub(cx).read(cx).scratch.join(format!("import-{}", time::now()));
        self.copy = Some(copy.clone());
        run(self, COPY, move |progress| Repo::copy_from(&from, &copy, progress).map(drop), cx);
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        self.work.begin(CREATE);
        let name = self.name.read(cx);
        let new = NewRepo {
            owner: name.owner().login.clone(),
            org: name.owner().org,
            name: name.name(cx),
            private: self.usual.private,
            ..NewRepo::default()
        };
        self.usual.owner.clone_from(&new.owner);
        match hub(cx).read(cx).engine.create(self.account, Action::CreateRepo(new)) {
            Ok(id) => self.asked = Some(id),
            Err(e) => self.work.fail(e.to_string(), None),
        }
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        match self.asked.and_then(|id| outcome(self.account, id, cx)) {
            None => return,
            Some(Ok(created)) => {
                (self.asked, self.made) = (None, Some(created.repo));
                self.usual.save(self.account, cx);
                self.push(cx);
            }
            Some(Err(why)) => {
                self.asked = None;
                self.work.fail(why.clone(), None);
                self.name.update(cx, |name, cx| name.refuse(why, cx));
            }
        }
        cx.notify();
    }

    fn push(&mut self, cx: &mut Context<Self>) {
        let (Some(repo), Some(copy)) = (&self.made, self.copy.clone()) else { return };
        let to = git_address(repo, uses_ssh(cx));
        run(self, PUSH, move |progress| Repo::open(&copy)?.push_all(&to, progress), cx);
    }

    /// Goes on where it stopped.
    fn again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.work.failed_at() {
            Some(PUSH) => self.push(cx),
            Some(CREATE) if self.name.read(cx).is_ready(cx) => self.create(cx),
            _ => self.submit(window, cx),
        }
    }

    fn drop_copy(&mut self, cx: &mut Context<Self>) {
        if let Some(copy) = self.copy.take() {
            cx.background_spawn(async move {
                let _ = std::fs::remove_dir_all(copy);
            })
            .detach();
        }
    }
}

impl Works for ImportPage {
    fn work(&mut self) -> &mut Work {
        &mut self.work
    }

    fn done(&mut self, step: usize, cx: &mut Context<Self>) {
        if step == COPY {
            return self.create(cx);
        }
        self.drop_copy(cx);
        if let Some(repo) = self.made.take() {
            open_new(self.account, repo, cx);
        }
    }
}

impl Focusable for ImportPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.from.focus_handle(cx)
    }
}

impl Page for ImportPage {
    fn title(&self, _: &App) -> SharedString {
        "Import a repository".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::RepoPush, cx.palette().fg_muted)
    }
}

impl Render for ImportPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let running = self.work.is_running();
        let address = self.from.read(cx).value();
        let wrong = !address.trim().is_empty() && !is_server_address(&address);
        let note = if wrong {
            let text = "Oxel copies from addresses that start with https://, ssh:// or git://, or look like \
                        git@host:path.";
            small_note(text, cx).text_color(color(cx.palette().fg_danger))
        } else {
            small_note("If it's private, git signs in as it does in the Terminal: with your keychain or SSH key.", cx)
        };
        let failed = self.work.failed_at().is_some();
        let go = if failed { "Try again" } else { "Import" };
        let ready = self.is_ready(cx) || self.work.failed_at() == Some(PUSH);
        let go = Button::new("start").primary().label(go).loading(running).disabled(!ready || running);
        let inner = vstack(24.)
            .child(new_or_import(self.account, true))
            .child(
                vstack(4.).child(heading("Import a repository")).child(
                    div()
                        .text_color(color(cx.palette().fg_muted))
                        .child("Brings all branches and tags of a repository on another server to GitHub."),
                ),
            )
            .child(
                vstack(6.)
                    .child(field_label("Address of the repository", true, cx))
                    .child(Input::new(&self.from).aria_label("Address of the repository").disabled(running))
                    .child(note),
            )
            .child(self.name.clone())
            .child(visibility(self.usual.private, &view, Self::set_private, cx))
            .when(self.work.began(), |d| d.child(self.work.draw(cx)))
            .child(
                hstack(12.)
                    .child(go.on_click(cx.listener(|this, _, window, cx| this.again(window, cx))))
                    .child(small_note("Keep this page open until it's done.", cx)),
            );
        form("import-page", &self.focus, window, cx, inner)
            .on_action(cx.listener(|this, _: &Submit, window, cx| this.submit(window, cx)))
    }
}
