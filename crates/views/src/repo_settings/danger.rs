//! What can't be taken back: the danger zone and its dialog.
//!
//! The dialog says what is lost and wants the repository's full name typed in. Only a click on its
//! button does it. Return does nothing there, so nobody deletes a repository by pressing it twice.

use std::path::PathBuf;

use gpui_kit::{prelude::*, *};
use sync::{
    Priority, code, editing, profile,
    repo_fate::{Fate, Outcome},
    repos::clean_name,
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, WindowExt, color};

use crate::{
    Gap,
    bits::{hstack, strong, vstack},
    hub,
    hub::RepoMoved,
    outside, refused,
    repos::{field_label, small_note, trouble},
    sign_in::SignInAgain,
};

const DELETE: &str = "delete_repo";

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Ask {
    Rename { to: String },
    Branch { from: String },
    Transfer,
    Show { public: bool },
    Archive { on: bool },
    Delete,
}

impl Ask {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Rename { .. } => "Rename this repository",
            Self::Branch { .. } => "Rename the default branch",
            Self::Transfer => "Transfer this repository",
            Self::Show { public: true } => "Make this repository public",
            Self::Show { public: false } => "Make this repository private",
            Self::Archive { on: true } => "Archive this repository",
            Self::Archive { on: false } => "Unarchive this repository",
            Self::Delete => "Delete this repository",
        }
    }

    fn button(&self) -> &'static str {
        match self {
            Self::Rename { .. } | Self::Branch { .. } => "Rename",
            Self::Transfer => "Transfer",
            Self::Show { public: true } => "Make public",
            Self::Show { public: false } => "Make private",
            Self::Archive { on: true } => "Archive",
            Self::Archive { on: false } => "Unarchive",
            Self::Delete => "Delete",
        }
    }

    /// One line for the danger zone.
    fn short(&self) -> &'static str {
        match self {
            Self::Transfer => "Give it to another person, or to an organization where you may create repositories.",
            Self::Show { public: true } => "Everybody will be able to see it.",
            Self::Show { public: false } => "Only people you choose will be able to see it.",
            Self::Archive { on: true } => "Nobody can change it anymore, until it's unarchived.",
            Self::Archive { on: false } => "People can change it again.",
            Self::Delete => "It's gone for good, with everything in it.",
            Self::Rename { .. } | Self::Branch { .. } => "",
        }
    }

    /// What is lost or breaks.
    fn costs(&self) -> &'static [&'static str] {
        match self {
            Self::Rename { .. } => &[
                "GitHub sends visitors and git from the old address to the new one, until someone makes a repository with the old name.",
                "Its GitHub Pages site moves to another address, and the old one stops working.",
                "Workflows elsewhere that use an action from this repository stop working.",
            ],
            Self::Branch { .. } => &[
                "Open pull requests and branch protection follow to the new name.",
                "Everybody with a clone has to switch to the new branch by hand.",
                "Workflows and links that name the old branch may stop working.",
            ],
            Self::Transfer => &[
                "The new owner decides about it. You may lose the right to change or even see it.",
                "Its GitHub Pages site moves to another address, and secrets of the old organization no longer reach it.",
                "A person has to accept it first. An organization gets it at once.",
            ],
            Self::Show { public: true } => &[
                "Everybody can see the code with its whole history, and fork it.",
                "Everybody can see all issues, pull requests, and the history and logs of its workflows.",
                "Look for passwords and keys in old commits first: they are public from then on.",
            ],
            Self::Show { public: false } => &[
                "All stars and watchers are lost for good.",
                "Public forks stay public, and are no longer connected to this repository.",
                "Its GitHub Pages site may go offline, and some security features may stop, depending on the plan.",
            ],
            Self::Archive { on: true } => &[
                "Code, issues, pull requests, releases and settings can only be read.",
                "Scheduled workflows no longer run.",
                "You can unarchive it later.",
            ],
            Self::Archive { on: false } => &["Issues, pull requests and pushes work again for everybody who had them."],
            Self::Delete => &[
                "The code, wiki, issues, comments, releases and packages of the repository are deleted for good.",
                "Everybody loses access. Forks of a private repository are deleted too.",
                "Clones on your Mac stay, but have nowhere to push to.",
            ],
        }
    }

    fn needs_name(&self) -> bool {
        !matches!(self, Self::Rename { .. } | Self::Branch { .. } | Self::Archive { on: false })
    }
}

enum Step {
    Ask,
    Busy,
    Refused(String),
    /// No answer came. It isn't offered again, because it may have worked.
    Unknown,
    /// A new owner has to accept.
    Accept(String),
    /// Folders on this Mac that still lead to the old name.
    Clones {
        from: String,
        to: String,
        folders: Vec<PathBuf>,
        error: Option<String>,
    },
}

pub(super) struct Decide {
    account: u64,
    repo: String,
    ask: Ask,
    /// The new branch name or owner.
    to: Option<Entity<InputState>>,
    /// The full name of the repository, typed in.
    typed: Option<Entity<InputState>>,
    step: Step,
}

/// The remote's address after its repository moved from `from` to `to`.
fn moved_url(url: &str, from: &str, to: &str) -> Option<String> {
    let at = url.to_ascii_lowercase().rfind(&from.to_ascii_lowercase())?;
    let (before, after) = (&url[..at], &url[at + from.len()..]);
    let whole = before.ends_with(['/', ':']) && matches!(after, "" | "/" | ".git" | ".git/");
    whole.then(|| format!("{before}{to}{after}"))
}

fn change_remotes(folders: &[PathBuf], from: &str, to: &str) -> Result<(), git::GitError> {
    for folder in folders {
        let repo = git::Repo::open(folder)?;
        for remote in repo.remotes()? {
            if remote.github.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(from))
                && let Some(url) = moved_url(&remote.url, from, to)
            {
                repo.set_remote_url(&remote.name, &url)?;
            }
        }
    }
    Ok(())
}

pub(super) fn open(account: u64, repo: &str, ask: Ask, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Decide::new(account, repo.into(), ask, window, cx));
    show(view, window, cx);
}

fn show(view: Entity<Decide>, window: &mut Window, cx: &mut App) {
    let title = view.read(cx).ask.title();
    window.open_dialog(cx, move |dialog, _, cx| {
        let busy = matches!(view.read(cx).step, Step::Busy);
        // Return in a field confirms a dialog, which has to do nothing here.
        let dialog = dialog.on_ok(|_, _, _| false).close_button(!busy).overlay_closable(false).keyboard(!busy);
        dialog.title(title).w(px(540.)).child(view.clone())
    });
}

impl Decide {
    fn new(account: u64, repo: String, ask: Ask, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |hint: String, window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input
        };
        let to = match &ask {
            Ask::Branch { from } => Some(field(from.clone(), window, cx)),
            Ask::Transfer => Some(field("Person or organization".into(), window, cx)),
            _ => None,
        };
        let typed = ask.needs_name().then(|| field(repo.clone(), window, cx));
        if let Some(first) = to.as_ref().or(typed.as_ref()) {
            first.update(cx, |input, cx| input.focus(window, cx));
        }
        Self { account, repo, ask, to, typed, step: Step::Ask }
    }

    /// What to do, once everything it needs is typed in.
    fn fate(&self, cx: &App) -> Option<Fate> {
        if self.typed.as_ref().is_some_and(|typed| typed.read(cx).value().trim() != self.repo) {
            return None;
        }
        let to = self.to.as_ref().map(|to| to.read(cx).value().trim().to_string()).unwrap_or_default();
        match &self.ask {
            Ask::Rename { to } => Some(Fate::Rename { to: to.clone() }),
            Ask::Branch { from } => (!to.is_empty() && to != *from && !to.contains(char::is_whitespace))
                .then(|| Fate::RenameDefaultBranch { from: from.clone(), to }),
            Ask::Transfer => {
                let owner = to.trim_start_matches('@').to_string();
                let same = self.repo.split('/').next().is_some_and(|now| now.eq_ignore_ascii_case(&owner));
                (!owner.is_empty() && !same && !owner.contains(['/', ' '])).then_some(Fate::Transfer { owner })
            }
            Ask::Show { public } => Some(Fate::Show { public: *public }),
            Ask::Archive { on } => Some(Fate::Archive { on: *on }),
            Ask::Delete => Some(Fate::Delete),
        }
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ready = matches!(self.step, Step::Ask | Step::Refused(_));
        let Some(fate) = self.fate(cx).filter(|_| ready) else { return };
        let answer = hub(cx).read(cx).engine.decide(self.account, &self.repo, fate);
        self.step = Step::Busy;
        cx.notify();
        let (account, repo) = (self.account, self.repo.clone());
        cx.spawn_in(window, async move |this, cx| {
            // Without an answer nobody knows.
            let outcome = answer.recv().await.unwrap_or(Outcome::Unknown);
            // The rest of the app has to know, also when the dialog is gone.
            let _ = cx.update(|_, cx| tell(account, &repo, &outcome, cx));
            let _ = this.update_in(cx, |this, window, cx| {
                this.step = match outcome {
                    Outcome::Refused(why) => Step::Refused(why),
                    Outcome::Unknown => Step::Unknown,
                    Outcome::Asked => {
                        Step::Accept(this.to.as_ref().map_or_else(String::new, |to| to.read(cx).value().to_string()))
                    }
                    Outcome::Done(Some(now)) if now != repo => {
                        let clones = &hub(cx).read(cx).clones;
                        let old = clones
                            .iter()
                            .filter(|c| c.github.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(&repo)));
                        let folders: Vec<_> = old.map(|c| c.path.clone()).collect();
                        if folders.is_empty() {
                            return window.close_dialog(cx);
                        }
                        Step::Clones { from: repo.clone(), to: now, folders, error: None }
                    }
                    Outcome::Done(_) => return window.close_dialog(cx),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Clones { from, to, folders, .. } = &self.step else { return };
        let (from, to, folders) = (from.clone(), to.clone(), folders.clone());
        let work = cx.background_spawn(async move { change_remotes(&folders, &from, &to) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                hub(cx).clone().update(cx, |hub, cx| hub.refresh_clones(cx));
                match (result, &mut this.step) {
                    (Err(why), Step::Clones { error, .. }) => *error = Some(why.to_string()),
                    _ => window.close_dialog(cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Lets tabs follow, and asks GitHub what the repository is like now.
fn tell(account: u64, repo: &str, outcome: &Outcome, cx: &mut App) {
    let moved = match outcome {
        Outcome::Done(Some(now)) if now != repo => Some(RepoMoved { from: repo.into(), to: Some(now.clone()) }),
        Outcome::Done(None) => Some(RepoMoved { from: repo.into(), to: None }),
        _ => None,
    };
    match moved {
        Some(moved) => hub(cx).clone().update(cx, |_, cx| cx.emit(moved)),
        None if !matches!(outcome, Outcome::Refused(_)) => {
            let engine = &hub(cx).read(cx).engine;
            for want in [code::repository(repo), profile::repo_head(repo), editing::branches(repo)] {
                engine.want(account, want, Priority::Now, 0);
            }
        }
        None => {}
    }
}

fn close(label: &'static str) -> Button {
    Button::new("fate-close").label(label).on_click(|_, window, cx| window.close_dialog(cx))
}

impl Render for Decide {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = vstack(16.).py(px(8.));
        let buttons = hstack(8.).justify_end();
        let look =
            || outside("fate-look", "Look on github.com", Gap::SamePage, format!("https://github.com/{}", self.repo));
        match &self.step {
            Step::Unknown => {
                let words = format!(
                    "No answer came from GitHub, so it isn't known whether this was done: {}. Look at the \
                     repository on github.com before you try again.",
                    self.ask.button().to_lowercase()
                );
                return body.child(trouble(words, cx)).child(buttons.child(look()).child(close("Close")));
            }
            Step::Accept(owner) => {
                let words = format!(
                    "GitHub took the request, but the repository isn't at {owner} yet. A person has to accept it \
                     first, and gets an email about it. Until then it stays here."
                );
                return body.child(words).child(buttons.child(look()).child(close("Close")));
            }
            Step::Clones { from, to, folders, error } => {
                let words =
                    format!("It's {to} now. These folders on your Mac still lead to {from}. Change their address?");
                let list = folders.iter().map(|f| small_note(crate::local::util::display_path(f), cx));
                let yes = Button::new("clones-follow").primary().label("Change the address");
                let yes = yes.on_click(cx.listener(|this, _, window, cx| this.follow(window, cx)));
                return body
                    .child(words)
                    .child(vstack(4.).children(list))
                    .children(error.as_ref().map(|why| trouble(refused::sentence(why), cx)))
                    .child(buttons.child(close("Leave them")).child(yes));
            }
            Step::Ask | Step::Busy | Step::Refused(_) => {}
        }

        let busy = matches!(self.step, Step::Busy);
        let costs = self
            .ask
            .costs()
            .iter()
            .map(|cost| hstack(8.).items_start().child("•").child(div().flex_1().min_w_0().child(*cost)));
        let body = match &self.ask {
            Ask::Rename { to } => body.child(format!("{} becomes {to}.", self.repo)),
            _ => body,
        };
        let body = body.child(vstack(6.).children(costs));
        // Asked for only when it's needed, and before anything is typed.
        let may = hub(cx).read(cx).engine.has_scope(self.account, DELETE);
        if self.ask == Ask::Delete && may == Some(false) {
            let account = self.account;
            let words =
                "Oxel may not delete repositories yet. GitHub asks you for that permission when you sign in again.";
            let ask = Button::new("fate-permission").primary().label("Sign in again").on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let ask = SignInAgain { account: Some(account), add: vec![DELETE.into()], give_up: vec![] };
                window.dispatch_action(Box::new(ask), cx);
            });
            return body.child(words).child(buttons.child(close("Cancel")).child(ask));
        }
        let label = if matches!(self.ask, Ask::Transfer) { "New owner" } else { "New name" };
        let to = self.to.as_ref().map(|to| {
            let field = Input::new(to).aria_label(label).disabled(busy);
            vstack(6.).child(field_label(label, true, cx)).child(field)
        });
        let typed = self.typed.as_ref().map(|typed| {
            let words = hstack(4.).flex_wrap().child("Type").child(strong(self.repo.clone())).child("to confirm");
            vstack(6.).child(words).child(Input::new(typed).aria_label("Name of the repository").disabled(busy))
        });
        let why = if let Step::Refused(why) = &self.step {
            Some(trouble(refused::sentence(&refused::why(why)), cx))
        } else {
            None
        };
        let yes = Button::new("fate-do")
            .label(self.ask.button())
            .loading(busy)
            .disabled(busy || self.fate(cx).is_none())
            .on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        let yes = if self.ask.needs_name() { yes.danger() } else { yes.primary() };
        body.children(to).children(typed).children(why).child(buttons.child(close("Cancel").disabled(busy)).child(yes))
    }
}

/// The danger zone. An archived repository can only come back, move or go.
pub(super) fn zone(account: u64, repo: &str, public: bool, archived: bool, cx: &App) -> Div {
    let p = cx.palette();
    let all = [
        (!archived).then_some(Ask::Show { public: !public }),
        Some(Ask::Transfer),
        Some(Ask::Archive { on: !archived }),
        Some(Ask::Delete),
    ];
    let rows = all.into_iter().flatten().enumerate().map(|(i, ask)| {
        let repo = repo.to_string();
        let words = vstack(2.).flex_1().min_w_0().child(strong(ask.title())).child(small_note(ask.short(), cx));
        let button = Button::new(("fate", i)).danger().label(ask.button());
        hstack(16.)
            .p(px(16.))
            .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .child(words)
            .child(button.on_click(move |_, window, cx| open(account, &repo, ask.clone(), window, cx)))
    });
    let rows: Vec<_> = rows.collect();
    let zone = vstack(0.).rounded(px(6.)).border_1().border_color(color(p.border_danger_muted)).overflow_hidden();
    vstack(8.).child(crate::bits::subheading("Danger zone")).child(zone.children(rows))
}

/// The name as GitHub would write it, if it's another one.
pub(super) fn new_name(typed: &str, now: &str) -> Option<String> {
    let name = clean_name(typed);
    (!name.is_empty() && name != now).then_some(name)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::sync::Arc;

    use super::*;

    #[test]
    fn only_the_repository_in_an_address_changes() {
        let moved = |url| moved_url(url, "acme/rocket", "acme/ship");
        assert_eq!(moved("git@github.com:acme/rocket.git").as_deref(), Some("git@github.com:acme/ship.git"));
        assert_eq!(moved("https://github.com/Acme/Rocket").as_deref(), Some("https://github.com/acme/ship"));
        assert_eq!(moved("https://github.com/acme/rocket-2.git"), None);
        assert_eq!(moved("https://github.com/big-acme/rocket.git"), None);
    }

    #[test]
    fn only_remotes_of_the_moved_repository_change() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, remotes: &[(&str, &str)]| {
            let path = dir.path().join(name);
            std::fs::create_dir(&path).unwrap();
            let repo = git::Repo::init(&path).unwrap();
            remotes.iter().for_each(|(name, url)| repo.add_remote(name, url).unwrap());
            path
        };
        let urls = |path: &PathBuf| {
            let mut all: Vec<_> =
                git::Repo::open(path).unwrap().remotes().unwrap().into_iter().map(|r| (r.name, r.url)).collect();
            all.sort();
            all
        };
        let own = make(
            "own",
            &[
                ("fork", "https://github.com/mona/rocket.git"),
                ("mirror", "https://example.com/acme/rocket.git"),
                ("origin", "git@github.com:Acme/Rocket.git"),
                ("second", "https://github.com/acme/rocket-2"),
            ],
        );
        let not_asked = make("not-asked", &[("origin", "https://github.com/acme/rocket.git")]);
        let before = urls(&not_asked);

        change_remotes(std::slice::from_ref(&own), "acme/rocket", "moon/ship").unwrap();
        let now = [
            ("fork", "https://github.com/mona/rocket.git"),
            ("mirror", "https://example.com/acme/rocket.git"),
            ("origin", "git@github.com:moon/ship.git"),
            ("second", "https://github.com/acme/rocket-2"),
        ];
        assert_eq!(urls(&own), now.map(|(name, url)| (name.to_string(), url.to_string())));
        assert_eq!(urls(&not_asked), before);
        assert!(change_remotes(&[dir.path().join("gone")], "acme/rocket", "moon/ship").is_err());
    }

    #[test]
    fn everything_dangerous_says_what_it_costs_and_wants_the_name() {
        let on = true;
        for ask in
            [Ask::Transfer, Ask::Show { public: true }, Ask::Show { public: false }, Ask::Archive { on }, Ask::Delete]
        {
            assert!(ask.needs_name() && ask.costs().len() > 2 && !ask.short().is_empty(), "{ask:?}");
        }
    }

    struct Nothing;

    impl Render for Nothing {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    /// The real dialog, with an engine that reaches nothing.
    #[gpui_kit::test]
    fn return_never_confirms(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
        let mut config = sync::Config::new(dir.path().into());
        (config.web, config.api) = ("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
        let vault = Arc::new(github::vault::MemoryVault::default());
        let engine = Arc::new(sync::Engine::start(store.clone(), vault, config));
        cx.update(|cx| {
            gpui_kit::init(cx);
            ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
            crate::Hub::install(store, engine, settings::SettingsFile::open(dir.path().join("settings.toml")), cx);
        });
        let window = cx.add_window(|window, cx| {
            let nothing = cx.new(|_| Nothing);
            gpui_kit::component::Root::new(nothing, window, cx)
        });
        let view = window
            .update(cx, |_, window, cx| {
                let ask = Ask::Archive { on: true };
                let view = cx.new(|cx| Decide::new(1, "acme/rocket".into(), ask, window, cx));
                show(view.clone(), window, cx);
                view
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_input(window.into(), "acme/rocke");
        assert!(cx.read(|cx| view.read(cx).fate(cx)).is_none());
        cx.simulate_input(window.into(), "t");
        assert_eq!(cx.read(|cx| view.read(cx).fate(cx)), Some(Fate::Archive { on: true }));
        cx.simulate_keystrokes(window.into(), "enter enter");
        cx.run_until_parked();
        assert!(cx.read(|cx| matches!(view.read(cx).step, Step::Ask)));
        // Still open, and a click does it.
        window.update(cx, |_, window, cx| assert!(window.has_active_dialog(cx))).unwrap();
        window.update(cx, |_, window, cx| view.update(cx, |this, cx| this.go(window, cx))).unwrap();
        assert!(cx.read(|cx| matches!(view.read(cx).step, Step::Busy)));
    }
}
