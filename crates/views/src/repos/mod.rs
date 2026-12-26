//! Getting repositories onto GitHub: new ones, forks, copies from other servers and folders of this
//! Mac.

pub mod fork;
mod forks;
mod import;
mod name;
mod new;
mod publish;
pub mod setup;
mod work;

use std::path::{Path, PathBuf};

use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use store::OutboxState;
use sync::{Created, code, profile};
use ui::{ActiveLook, Octicon, Radio, WindowExt, color, octicon, time};

use crate::{
    How, Route,
    bits::{hstack, strong, vstack},
    hub, refused,
};

pub use forks::ForksPage;
pub use import::ImportPage;
pub use new::{NewRepoPage, form};
pub use publish::PublishPage;

gpui_kit::actions!(repos, [Submit]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    vec![key("cmd-enter", Submit, Some("RepoForm"), "Submit", "Repositories")]
}

/// The folder for work in progress, empty again, which only the user can read: a repository in there
/// may be private.
pub fn clean_scratch(home: &Path) -> PathBuf {
    let scratch = home.join("scratch");
    let _ = std::fs::remove_dir_all(&scratch);
    let mut folder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    if let Err(e) = folder.recursive(true).create(&scratch) {
        eprintln!("Oxel can't make {}: {e}", scratch.display());
    }
    scratch
}

/// Where git finds a repository of GitHub. With the fake GitHub it's `OXEL_GIT`, a folder on this Mac,
/// so that trying something never reaches the real one.
pub fn git_address(repo: &str, ssh: bool) -> String {
    let fake = std::env::var("OXEL_GITHUB").is_ok_and(|url| url.starts_with("http://127.0.0.1:"));
    match std::env::var("OXEL_GIT") {
        _ if !fake && ssh => format!("git@github.com:{repo}.git"),
        _ if !fake => format!("https://github.com/{repo}.git"),
        Ok(folder) => format!("{folder}/{repo}.git"),
        Err(_) => format!("https://oxel.invalid/{repo}.git"),
    }
}

/// Whether the user wants addresses for SSH. Asked for once, then remembered.
fn uses_ssh(cx: &App) -> bool {
    hub(cx).read(cx).store.setting("git-over-ssh").ok().flatten().unwrap_or(false)
}

fn use_ssh(ssh: bool, cx: &App) {
    let _ = hub(cx).read(cx).store.set_setting("git-over-ssh", &ssh);
}

/// A repository GitHub is still filling.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Making {
    /// What it's a fork of, or the template.
    pub from: String,
    pub fork: bool,
    pub since: i64,
}

impl Making {
    /// GitHub says five minutes are the most a fork should take.
    pub fn is_late(&self) -> bool {
        time::now() - self.since > 5 * 60
    }

    fn key(account: u64, repo: &str) -> String {
        format!("making:{account}:{}", repo.to_lowercase())
    }

    pub fn of(account: u64, repo: &str, cx: &App) -> Option<Self> {
        hub(cx).read(cx).store.setting::<Option<Self>>(&Self::key(account, repo)).ok().flatten().flatten()
    }

    fn save(self, account: u64, repo: &str, cx: &App) {
        let _ = hub(cx).read(cx).store.set_setting(&Self::key(account, repo), &Some(self));
    }

    pub fn is_done(account: u64, repo: &str, cx: &App) {
        let _ = hub(cx).read(cx).store.set_setting(&Self::key(account, repo), &None::<Self>);
    }
}

/// What GitHub made of a change, by its number. `None` while nobody knows.
pub fn outcome(account: u64, id: u64, cx: &App) -> Option<Result<Created, String>> {
    let hub = hub(cx).read(cx);
    if let Ok(Some(created)) = hub.store.setting::<Created>(&format!("created:{id}")) {
        return Some(Ok(created));
    }
    let entries = hub.store.outbox(Some(account)).ok()?;
    let entry = entries.into_iter().find(|e| e.id == id as i64 && e.state == OutboxState::Failed)?;
    let _ = hub.engine.take_back(&entry);
    Some(Err(reason(entry.error.as_deref().unwrap_or("GitHub refused, without saying why"))))
}

/// GitHub's reason as a sentence of its own: `GitHub answered 422: Repository creation failed. (name
/// already exists on this account)`.
fn reason(error: &str) -> String {
    let why = refused::why(error);
    let said = why.strip_prefix("GitHub answered ").and_then(|rest| rest.split_once(": ")).map_or(&*why, |(_, s)| s);
    if said.contains("name already exists") {
        return "This account already has a repository with this name.".into();
    }
    let said = said.trim_start_matches("Repository creation failed.").trim();
    let said = said.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(said);
    let mut letters = said.trim_end_matches('.').chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).chain(['.']).collect()).unwrap_or_default()
}

/// Opens a repository that just came to be, in place of the form it came from.
fn open_new(account: u64, repo: String, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| {
        // What was saved, if anything, is from when there was nothing.
        for want in [code::repository(&repo), profile::repo_head(&repo), profile::my_repos()] {
            hub.engine.renew(account, want);
        }
        hub.open_as(How::Replace, account, Route::Repo(repo), cx);
    });
}

pub fn field_label(text: &'static str, needed: bool, cx: &App) -> Div {
    let star = needed.then(|| div().text_color(color(cx.palette().fg_danger)).child("*"));
    hstack(4.).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(text).children(star)
}

pub fn small_note(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_size(px(12.)).text_color(color(cx.palette().fg_muted)).child(text.into())
}

/// A red line with GitHub's or git's words.
pub fn trouble(text: impl Into<SharedString>, cx: &App) -> Div {
    let p = cx.palette();
    hstack(8.)
        .items_start()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_danger_muted))
        .bg(color(p.bg_danger_muted))
        .child(octicon(Octicon::Alert, p.fg_danger).mt(px(2.)))
        .child(div().flex_1().min_w_0().child(text.into()))
}

/// Public or private, as two choices that say what they mean.
fn visibility<V: 'static>(
    private: bool,
    view: &WeakEntity<V>,
    set: fn(&mut V, bool, &mut Context<V>),
    cx: &App,
) -> impl IntoElement {
    let p = cx.palette();
    let choice = |id: &'static str, icon, name: &'static str, about: &'static str, value: bool| {
        let pick = {
            let view = view.clone();
            move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| set(this, value, cx));
            }
        };
        let also = pick.clone();
        let radio = Radio::new(id).accessibility_label(name).checked(private == value);
        hstack(12.)
            .id(SharedString::from(format!("{id}-row")))
            .py(px(6.))
            .cursor_pointer()
            .on_click(move |_, _, cx| also(cx))
            .child(radio.on_change(move |_, _, cx| pick(cx)))
            .child(octicon(icon, p.fg_muted).size(px(24.)))
            .child(vstack(0.).child(strong(name)).child(small_note(about, cx)))
    };
    vstack(2.)
        .child(choice(
            "public",
            Octicon::Repo,
            "Public",
            "Anyone on the internet can see this repository. You choose who can commit.",
            false,
        ))
        .child(choice(
            "private",
            Octicon::Lock,
            "Private",
            "You choose who can see and commit to this repository.",
            true,
        ))
}

/// Asks before something with a past goes where everyone can read it.
fn confirm_public(name: &str, window: &mut Window, cx: &mut App, go: impl Fn(&mut Window, &mut App) + Clone + 'static) {
    let title = format!("Make {name} public?");
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let go = go.clone();
        dialog
            .title(title.clone())
            .description(
                "Anyone will be able to see all of its history, also files that were deleted since. Making it private \
                 later doesn't take back what others copied.",
            )
            .show_cancel(true)
            .ok_text("Make it public")
            .on_ok(move |_, window, cx| {
                go(window, cx);
                true
            })
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn github_says_why_in_a_sentence() {
        let taken = "GitHub answered 422: Repository creation failed. (name already exists on this account)";
        assert_eq!(reason(taken), "This account already has a repository with this name.");
        let forbidden = "GitHub answered 422: Repository creation failed. (Public repositories are not allowed.)";
        assert_eq!(reason(forbidden), "Public repositories are not allowed.");
        assert_eq!(reason("you can't do this"), "You can't do this.");
    }

    #[test]
    fn scratch_is_emptied_and_private() {
        let home = std::env::temp_dir().join(format!("oxel-scratch-test-{}", std::process::id()));
        std::fs::create_dir_all(home.join("scratch/old")).unwrap();
        let scratch = clean_scratch(&home);
        assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 0);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::MetadataExt::mode(&scratch.metadata().unwrap()) & 0o777, 0o700);
        std::fs::remove_dir_all(home).unwrap();
    }
}
