//! What a person chose for the repositories they watch, and how it gets to GitHub.
//!
//! GitHub's list only has the repositories whose news arrive, without their level. The rest comes from the outbox, and from
//! what this page saw leave it.

use std::collections::{HashMap, HashSet};

use gpui_kit::*;
use store::{OutboxEntry, OutboxState};
use sync::{Action, Watching};
use ui::WindowExt;

use super::WatchingPage;
use crate::hub;

pub(super) const LEVELS: [Watching; 3] = [Watching::Subscribed, Watching::Unsubscribed, Watching::Ignored];

pub(super) fn name(level: Watching) -> &'static str {
    match level {
        Watching::Subscribed => "All activity",
        Watching::Unsubscribed => "Participating and @mentions",
        Watching::Ignored => "Ignore",
    }
}

/// The level of each repository on the page.
#[derive(Default)]
pub(super) struct Levels {
    /// Chosen while the page is open, and not refused.
    chosen: HashMap<String, Watching>,
    /// Refusals that were already taken into account. One of them says nothing about a later choice.
    known: HashSet<i64>,
}

impl Levels {
    /// The outbox can be empty again before the page looks at it, so what is chosen is remembered here first.
    pub fn choose(&mut self, repos: Vec<String>, level: Watching) {
        self.chosen.extend(repos.into_iter().map(|repo| (repo, level)));
    }

    /// Reads the outbox. Returns what GitHub refused, with words for it.
    pub fn update(&mut self, outbox: Vec<OutboxEntry>) -> Vec<(OutboxEntry, String)> {
        let mut refused = vec![];
        let mut waiting = HashSet::new();
        for entry in outbox {
            let Ok(Action::Watch { repo, watching }) = serde_json::from_str(&entry.action) else { continue };
            if entry.state == OutboxState::Failed {
                refused.push((entry, repo));
            } else {
                self.chosen.insert(repo.clone(), watching);
                waiting.insert(repo);
            }
        }
        for (entry, repo) in &refused {
            if !waiting.contains(repo) && !self.known.contains(&entry.id) {
                self.chosen.remove(repo);
            }
        }
        self.known = refused.iter().map(|(entry, _)| entry.id).collect();
        refused.into_iter().map(|(entry, repo)| (entry, format!("{repo} not changed"))).collect()
    }

    /// `listed` says whether GitHub's list has it.
    pub fn of(&self, repo: &str, listed: bool) -> Watching {
        let otherwise = if listed { Watching::Subscribed } else { Watching::Unsubscribed };
        self.chosen.get(repo).copied().unwrap_or(otherwise)
    }

    /// Repositories that were changed here. They stay on the page when GitHub's list drops them.
    pub fn changed(&self) -> impl Iterator<Item = &String> {
        self.chosen.keys()
    }
}

/// The question before many are changed at once. One is changed right away: its menu is still there to change it back.
fn question(count: usize, level: Watching) -> Option<(String, &'static str, &'static str)> {
    if count < 2 {
        return None;
    }
    Some(match level {
        Watching::Unsubscribed => (
            format!("Unwatch {count} repositories?"),
            "You only get news when you take part or are mentioned. They leave GitHub's list of what you watch.",
            "Unwatch",
        ),
        Watching::Ignored => (
            format!("Ignore {count} repositories?"),
            "You get no news from them, also when you are mentioned.",
            "Ignore",
        ),
        Watching::Subscribed => {
            (format!("Watch {count} repositories?"), "You get news about everything that happens in them.", "Watch")
        }
    })
}

/// Sends `level` once for each of `repos`, which must be those that have another one now. Asks first if they are many.
pub(super) fn choose(
    page: WeakEntity<WatchingPage>,
    account: u64,
    repos: Vec<String>,
    level: Watching,
    window: &mut Window,
    cx: &mut App,
) {
    let send = move |repos: &[String], cx: &mut App| {
        let page = page.clone();
        let mut queued = vec![];
        for repo in repos {
            let action = Action::Watch { repo: repo.clone(), watching: level };
            if hub(cx).read(cx).engine.act(account, action).is_ok() {
                queued.push(repo.clone());
            }
        }
        // Later, because the page itself may be what calls this.
        cx.defer(move |cx| {
            let _ = page.update(cx, |page, cx| page.chose(queued, level, cx));
        });
    };
    let Some((title, says, button)) = question(repos.len(), level) else { return send(&repos, cx) };
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let (repos, send) = (repos.clone(), send.clone());
        dialog.title(title.clone()).description(says).show_cancel(true).ok_text(button).on_ok(move |_, _, cx| {
            send(&repos, cx);
            true
        })
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn entry(id: i64, repo: &str, watching: Watching, state: OutboxState) -> OutboxEntry {
        let action = serde_json::to_string(&Action::Watch { repo: repo.into(), watching }).unwrap();
        OutboxEntry { id, account: 1, action, state, error: None, created_at: 0 }
    }

    #[test]
    fn a_change_stays_after_it_was_sent_and_goes_when_it_was_refused() {
        let mut levels = Levels::default();
        assert_eq!(levels.of("o/a", true), Watching::Subscribed);
        let sent = |repo, state| entry(1, repo, Watching::Ignored, state);
        assert!(levels.update(vec![sent("o/a", OutboxState::Waiting), sent("o/b", OutboxState::Sending)]).is_empty());
        assert_eq!(levels.of("o/a", true), Watching::Ignored);
        let refused = levels.update(vec![sent("o/b", OutboxState::Failed)]);
        assert_eq!(refused[0].1, "o/b not changed");
        assert_eq!((levels.of("o/a", false), levels.of("o/b", true)), (Watching::Ignored, Watching::Subscribed));
    }

    #[test]
    fn a_choice_counts_when_it_was_sent_before_the_page_looked() {
        let mut levels = Levels::default();
        let old = || vec![entry(1, "o/a", Watching::Ignored, OutboxState::Failed)];
        levels.update(old());
        levels.choose(vec!["o/a".into()], Watching::Unsubscribed);
        levels.update(old());
        assert_eq!(levels.of("o/a", true), Watching::Unsubscribed, "the old refusal is still there");
        let new = entry(2, "o/a", Watching::Unsubscribed, OutboxState::Failed);
        levels.update(old().into_iter().chain([new]).collect());
        assert_eq!(levels.of("o/a", true), Watching::Subscribed);
    }

    #[test]
    fn a_new_try_counts_more_than_the_refusal_before_it() {
        let mut levels = Levels::default();
        levels.update(vec![
            entry(1, "o/a", Watching::Ignored, OutboxState::Failed),
            entry(2, "o/a", Watching::Unsubscribed, OutboxState::Waiting),
        ]);
        assert_eq!(levels.of("o/a", true), Watching::Unsubscribed);
    }

    #[test]
    fn only_many_are_asked_about_with_their_number() {
        assert_eq!(question(1, Watching::Unsubscribed), None);
        assert_eq!(question(12, Watching::Unsubscribed).unwrap().0, "Unwatch 12 repositories?");
        assert_eq!(question(2, Watching::Ignored).unwrap().0, "Ignore 2 repositories?");
    }
}
