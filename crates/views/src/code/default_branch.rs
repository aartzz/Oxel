//! After the default branch got another name: says how that goes, and offers to follow in the user's clone.

use std::path::PathBuf;

use git::Repo;
use gpui_kit::{prelude::*, *};
use store::OutboxState;
use sync::{Action, branches::BranchChange};
use ui::{ActiveLook, Button, Octicon, Small, Spinner, color, octicon};

use super::BranchesPage;
use crate::{
    bits::{hstack, icon_button},
    hub,
};

/// What the user's clone has to do with it.
enum Clone {
    /// Nobody looked yet.
    Unknown,
    /// There is none, or it has no branch that follows the old name.
    Fine,
    Behind(PathBuf),
    Working,
    Followed(PathBuf),
    Failed(PathBuf, String),
}

/// A default branch that was renamed on this page.
pub(super) struct Renamed {
    from: String,
    to: String,
    /// Its number in the outbox.
    entry: i64,
    clone: Clone,
}

/// The remote of a clone that is this repository.
fn remote_of(clone: &Repo, repo: &str) -> Option<String> {
    let is_it = |r: &git::Remote| r.github.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(repo));
    clone.remotes().ok()?.into_iter().find(is_it).map(|r| r.name)
}

impl BranchesPage {
    /// Asks GitHub for the new name. The page keeps the old one until GitHub has it: others would
    /// look for files on a branch that isn't there yet.
    pub(super) fn rename_default(&mut self, to: String, cx: &mut Context<Self>) {
        let from = self.default_branch.clone();
        let change = BranchChange::Rename { from: from.clone(), to: to.clone() };
        let action = Action::Branch { repo: self.repo.clone(), base: from.clone(), change };
        if let Ok(entry) = hub(cx).read(cx).engine.create(self.account, action) {
            self.renamed = Some(Renamed { from, to, entry: entry as i64, clone: Clone::Unknown });
        }
        cx.notify();
    }

    /// Looks into the clone once GitHub has the new name.
    pub(super) fn follow_rename(&mut self, cx: &mut Context<Self>) {
        let entries = hub(cx).read(cx).store.outbox(Some(self.account)).unwrap_or_default();
        let Some(renamed) = &mut self.renamed else { return };
        let entry = entries.iter().find(|e| e.id == renamed.entry);
        if entry.is_some_and(|e| e.state == OutboxState::Failed) {
            // The outbox says why.
            self.renamed = None;
            cx.notify();
            return;
        }
        if self.default_branch != renamed.to || !matches!(renamed.clone, Clone::Unknown) {
            return;
        }
        renamed.clone = Clone::Fine;
        let Some(path) = hub(cx).read(cx).clone_of(&self.repo).map(|c| c.path.clone()) else { return };
        let (repo, from) = (self.repo.clone(), renamed.from.clone());
        let work = cx.background_spawn(async move {
            let clone = Repo::open(&path).ok()?;
            let upstream = format!("{}/{from}", remote_of(&clone, &repo)?);
            let follows = |b: &git::Branch| b.remote.is_none() && b.upstream.as_ref() == Some(&upstream);
            clone.branches().ok()?.iter().any(follows).then_some(path)
        });
        cx.spawn(async move |this, cx| {
            let Some(path) = work.await else { return };
            let _ = this.update(cx, |this, cx| this.set_clone(Clone::Behind(path), cx));
        })
        .detach();
    }

    fn set_clone(&mut self, clone: Clone, cx: &mut Context<Self>) {
        if let Some(renamed) = &mut self.renamed {
            renamed.clone = clone;
        }
        cx.notify();
    }

    fn rename_in_clone(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(renamed) = &mut self.renamed else { return };
        renamed.clone = Clone::Working;
        let (repo, from, to) = (self.repo.clone(), renamed.from.clone(), renamed.to.clone());
        let work = cx.background_spawn(async move {
            let done = Repo::open(&path).map_err(|e| e.to_string()).and_then(|clone| {
                let remote =
                    remote_of(&clone, &repo).ok_or("The clone isn't connected to this repository any more.")?;
                clone.follow_rename(&remote, &from, &to).map_err(|e| e.to_string())
            });
            (path, done)
        });
        cx.spawn(async move |this, cx| {
            let (path, done) = work.await;
            let _ = this.update(cx, |this, cx| {
                hub(cx).clone().update(cx, |hub, cx| hub.refresh_clones(cx));
                let clone = match done {
                    Ok(()) => Clone::Followed(path),
                    Err(why) => Clone::Failed(path, why),
                };
                this.set_clone(clone, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// How far the new name is, above the lists.
    pub(super) fn renamed_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let p = cx.palette();
        let renamed = self.renamed.as_ref()?;
        let (from, to) = (&renamed.from, &renamed.to);
        let on_github = self.default_branch == *to;
        let short = |path: &PathBuf| {
            hub(cx).read(cx).clone_at(path).map_or_else(|| path.display().to_string(), |c| c.name.clone())
        };
        let working = !on_github || matches!(renamed.clone, Clone::Working);
        let says = match &renamed.clone {
            _ if !on_github => format!("Renaming {from} to {to} on GitHub…"),
            Clone::Unknown | Clone::Fine => format!("{from} is called {to} now."),
            Clone::Behind(path) => {
                format!("{from} is called {to} now. Your clone {} still has the old name.", short(path))
            }
            Clone::Working => format!("Renaming {from} in your clone…"),
            Clone::Followed(path) => format!("{from} is called {to} now, in your clone {} too.", short(path)),
            Clone::Failed(path, why) => format!("{from} keeps its name in your clone {}: {why}", short(path)),
        };
        let failed = matches!(renamed.clone, Clone::Failed(..));
        let act = match &renamed.clone {
            Clone::Behind(path) if on_github => Some((path.clone(), "Rename it there too")),
            Clone::Failed(path, _) => Some((path.clone(), "Try again")),
            _ => None,
        };
        let act = act.map(|(path, label)| {
            let go = cx.listener(move |this, _, _, cx| this.rename_in_clone(path.clone(), cx));
            Button::new("rename-in-clone").small().label(label).on_click(go)
        });
        let close = (!working).then(|| {
            icon_button("renamed-close", Octicon::X, "Close", p).on_click(cx.listener(|this, _, _, cx| {
                this.renamed = None;
                cx.notify();
            }))
        });
        let mark = match working {
            true => Spinner::new().small().into_any_element(),
            false if failed => octicon(Octicon::Alert, p.fg_danger).into_any_element(),
            false => octicon(Octicon::Check, p.fg_success).into_any_element(),
        };
        let bar = hstack(8.).w_full().mb(px(16.)).px(px(16.)).py(px(8.)).rounded(px(6.)).border_1();
        let bar = bar.border_color(color(p.border_default)).bg(color(p.bg_muted));
        Some(bar.child(mark).child(div().flex_1().min_w_0().child(says)).children(act).children(close))
    }
}
