//! Marking many threads as read with one request. GitHub can't take it back, so it asks first.

use std::collections::BTreeMap;

use gpui_kit::*;
use settings::GroupBy;
use store::{OutboxEntry, OutboxState, Store};
use sync::Action;
use ui::{Button, ButtonVariants, Disableable, DropdownMenu, Octicon, PopupMenuItem, WindowExt};

use super::{Entry, Filter, Id, InboxView, Row};
use crate::hub;

/// What is marked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Scope {
    Everything,
    Repo(String),
    /// What the list shows below a heading, or in all. GitHub has no request for this.
    These {
        heading: String,
        row: Option<usize>,
    },
}

/// The threads as they were when the dialog opened, each with the time of its newest news.
type Seen = Vec<(Id, String)>;

/// How many are marked, and those among them that the inbox doesn't show as unread.
#[derive(Debug, Default, PartialEq, Eq)]
struct Count {
    all: usize,
    snoozed: usize,
    skipped: usize,
    muted: usize,
}

impl Count {
    fn of<'a>(entries: impl Iterator<Item = &'a Entry>) -> Self {
        let mut count = Self::default();
        for e in entries {
            count.all += 1;
            if e.thread.muted {
                count.muted += 1;
            } else if e.snoozed {
                count.snoozed += 1;
            } else if e.effect.skipped_by.is_some() {
                count.skipped += 1;
            } else if e.effect.muted {
                count.muted += 1;
            }
        }
        count
    }

    fn words(&self) -> String {
        let hidden: Vec<String> =
            [(self.snoozed, "snoozed"), (self.skipped, "skipped by rules"), (self.muted, "muted by rules")]
                .into_iter()
                .filter(|(n, _)| *n > 0)
                .map(|(n, what)| format!("{n} {what}"))
                .collect();
        let among = if hidden.is_empty() { String::new() } else { format!(", also {}", hidden.join(" and ")) };
        let (noun, verb) = if self.all == 1 { ("notification", "is") } else { ("notifications", "are") };
        format!("{} {noun} {verb} marked as read{among}. GitHub can't undo this.", self.all)
    }
}

/// The changes for one account. `seen` is what was unread, `newest` the newest time in the list.
fn plan(scope: &Scope, seen: &[(String, String)], newest: &str) -> Vec<Action> {
    let one = |id: &String| Action::MarkRead { thread: id.clone() };
    let repo = match scope {
        Scope::These { .. } => return seen.iter().map(|(id, _)| one(id)).collect(),
        Scope::Everything => None,
        Scope::Repo(repo) => Some(repo.clone()),
    };
    // Whether GitHub counts that very second is unclear, so those are marked one by one.
    let (last, before): (Vec<_>, Vec<_>) = seen.iter().partition(|(_, at)| at == newest);
    let mut actions = vec![];
    if !before.is_empty() {
        let threads = before.into_iter().map(|(id, _)| id.clone()).collect();
        actions.push(Action::MarkAllRead { repo, up_to: newest.into(), threads });
    }
    actions.extend(last.into_iter().map(|(id, _)| one(id)));
    actions
}

/// Changes to the inbox that GitHub refused, the oldest first.
pub(super) fn refused(store: &Store, scope: Option<u64>, entries: &[Entry]) -> Vec<(OutboxEntry, String)> {
    let failed = store.outbox(scope).unwrap_or_default().into_iter().filter(|e| e.state == OutboxState::Failed);
    let ours = failed.filter_map(|entry| {
        let title = |id: &str| {
            let mut threads = entries.iter().map(|e| &e.thread);
            let found = threads.find(|t| t.account == entry.account && t.id == id);
            found.map_or("A notification".to_string(), |t| format!("\"{}\"", t.title))
        };
        let words = match serde_json::from_str(&entry.action).ok()? {
            Action::MarkRead { thread } => format!("{}: not marked as read", title(&thread)),
            Action::MarkAllRead { repo: None, .. } => "Not everything was marked as read".into(),
            Action::MarkAllRead { repo: Some(repo), .. } => format!("{repo}: not marked as read"),
            Action::MarkDone { thread } => format!("{}: not done", title(&thread)),
            Action::Unsubscribe { thread } => format!("{}: not unsubscribed", title(&thread)),
            _ => return None,
        };
        Some((entry, words))
    });
    ours.collect()
}

impl InboxView {
    fn unread_in<'a>(&'a self, scope: &'a Scope) -> Box<dyn Iterator<Item = &'a Entry> + 'a> {
        let unread = |e: &&Entry| e.thread.unread;
        match scope {
            Scope::Everything => Box::new(self.entries.iter().filter(unread)),
            Scope::Repo(repo) => Box::new(self.entries.iter().filter(move |e| e.thread.repo == *repo).filter(unread)),
            Scope::These { row: at, .. } => {
                let mut inside = at.is_none();
                let rows = self.rows.iter().enumerate().filter_map(move |(i, row)| match row {
                    Row::Heading(_) => {
                        inside = at.is_none_or(|at| at == i);
                        None
                    }
                    Row::Thread(i) => inside.then(|| &self.entries[*i]),
                });
                Box::new(rows.filter(unread))
            }
        }
    }

    /// Whether the list leaves out something that belongs in it.
    fn narrowed(&self, cx: &App) -> bool {
        self.filter != Filter::All || !self.search.read(cx).value().trim().is_empty()
    }

    pub(super) fn ask_to_read(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        let count = Count::of(self.unread_in(&scope));
        if count.all == 0 {
            return;
        }
        let seen: Seen = self
            .unread_in(&scope)
            .map(|e| ((e.thread.account, e.thread.id.clone()), e.thread.updated_at.clone()))
            .collect();
        // Nothing that came after this is marked.
        let mut newest: BTreeMap<u64, String> = BTreeMap::new();
        for t in self.entries.iter().map(|e| &e.thread) {
            if !matches!(&scope, Scope::Repo(repo) if *repo != t.repo) {
                let at = newest.entry(t.account).or_default();
                if *at < t.updated_at {
                    *at = t.updated_at.clone();
                }
            }
        }
        let title = match &scope {
            Scope::Everything => "Mark everything as read?".to_string(),
            Scope::Repo(repo) => format!("Mark everything in {repo} as read?"),
            Scope::These { row: None, .. } => "Mark this list as read?".into(),
            Scope::These { heading, .. } => format!("Mark \"{heading}\" as read?"),
        };
        let (view, words) = (cx.weak_entity(), count.words());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, scope, seen, newest) = (view.clone(), scope.clone(), seen.clone(), newest.clone());
            dialog.title(title.clone()).description(words.clone()).show_cancel(true).ok_text("Mark as read").on_ok(
                move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.read_all(&scope, &seen, &newest, cx));
                    true
                },
            )
        });
    }

    fn read_all(&mut self, scope: &Scope, seen: &Seen, newest: &BTreeMap<u64, String>, cx: &mut Context<Self>) {
        let engine = hub(cx).read(cx).engine.clone();
        for (account, newest) in newest {
            // What was read or had news while the dialog was open isn't touched.
            let still: Vec<(String, String)> = seen
                .iter()
                .filter(|(id, at)| {
                    id.0 == *account
                        && self
                            .entries
                            .iter()
                            .map(|e| &e.thread)
                            .any(|t| t.account == id.0 && t.id == id.1 && t.unread && t.updated_at == *at)
                })
                .map(|(id, at)| (id.1.clone(), at.clone()))
                .collect();
            for action in plan(scope, &still, newest) {
                let _ = engine.act(*account, action);
            }
        }
        cx.notify();
    }

    /// The button in the toolbar, with everything that can be marked at once.
    pub(super) fn read_offers(&self, cx: &App) -> Vec<(String, Scope)> {
        if !self.checked.is_empty() {
            return vec![];
        }
        let mut choices = vec![];
        if self.narrowed(cx) {
            choices.push(("This list".to_string(), Scope::These { heading: String::new(), row: None }));
        }
        if let Some(repo) = &self.repo {
            choices.push((format!("Everything in {repo}"), Scope::Repo(repo.clone())));
        }
        choices.push(("Everything".into(), Scope::Everything));
        choices
            .into_iter()
            .filter_map(|(name, scope)| {
                let n = self.unread_in(&scope).count();
                (n > 0).then(|| (format!("{name} ({n})"), scope))
            })
            .collect()
    }

    pub(super) fn read_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let choices = self.read_offers(cx);
        let view = cx.weak_entity();
        Button::new("mark-all-read")
            .small()
            .label("Mark all as read")
            .disabled(choices.is_empty())
            .icon(Octicon::Read)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (label, scope) in choices.clone() {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| this.ask_to_read(scope.clone(), window, cx));
                    }));
                }
                menu
            })
    }

    /// The button at the end of a heading.
    pub(super) fn read_group(&self, index: usize, name: &SharedString, cx: &mut Context<Self>) -> Option<Button> {
        // Only with everything of a repository in view is its own request the same.
        let whole = hub(cx).read(cx).settings.inbox.group_by == GroupBy::Repository
            && self.entries.iter().any(|e| *e.thread.repo == **name)
            && !self.entries.iter().any(|e| *e.thread.repo == **name && e.effect.group.is_some())
            && !matches!(self.rows.get(index + 1), Some(Row::Thread(i)) if self.entries[*i].effect.group.is_some());
        let scope = match whole && !self.narrowed(cx) {
            true => Scope::Repo(name.to_string()),
            false => Scope::These { heading: name.to_string(), row: Some(index) },
        };
        self.unread_in(&scope).next()?;
        let button = Button::new(("read-group", index)).ghost().small().icon(Octicon::Read);
        Some(
            button
                .tooltip("Mark these as read")
                .on_click(cx.listener(move |this, _, window, cx| this.ask_to_read(scope.clone(), window, cx))),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn the_newest_second_is_marked_one_by_one() {
        let seen = [("1".to_string(), "2026-03".to_string()), ("2".into(), "2026-02".into())];
        let read = |id: &str| Action::MarkRead { thread: id.into() };
        let all = |repo| Action::MarkAllRead { repo, up_to: "2026-03".into(), threads: vec!["2".into()] };
        assert_eq!(plan(&Scope::Everything, &seen, "2026-03"), [all(None), read("1")]);
        assert_eq!(plan(&Scope::Repo("o/r".into()), &seen, "2026-03"), [all(Some("o/r".into())), read("1")]);
        assert_eq!(
            plan(&Scope::These { heading: "Today".into(), row: Some(0) }, &seen, "2026-03"),
            [read("1"), read("2")]
        );
        assert_eq!(plan(&Scope::Everything, &[], "2026-03"), []);
    }

    #[test]
    fn the_dialog_counts_what_is_hidden_too() {
        let count = Count { all: 5, snoozed: 2, skipped: 1, muted: 0 };
        assert_eq!(
            count.words(),
            "5 notifications are marked as read, also 2 snoozed and 1 skipped by rules. GitHub can't undo this."
        );
        let one = Count { all: 1, ..Default::default() };
        assert_eq!(one.words(), "1 notification is marked as read. GitHub can't undo this.");
    }
}
