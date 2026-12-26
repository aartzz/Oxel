//! Use the keyboard targets, including checked rows. Never redirect a command to a new selection.
use super::*;
use crate::page::action;
use ui::{Notification, WindowExt};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum What {
    Done,
    Read,
    Save,
    Snooze,
    Mute,
    Unsubscribe,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Offer {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: Octicon,
    pub what: What,
}

impl InboxView {
    pub(super) fn mute_label(threads: &[Thread]) -> &'static str {
        if threads.iter().all(|t| t.muted) { "Unmute" } else { "Mute" }
    }
    pub(super) fn offers(threads: &[Thread]) -> Vec<Offer> {
        use What::*;
        let mut all = vec![];
        if threads.is_empty() {
            return all;
        }
        let mut add = |id, name, icon, what| all.push(Offer { id, name, icon, what });
        add("done", "Done", Octicon::Check, Done);
        if threads.iter().any(|t| t.unread) {
            add("read", "Mark as read", Octicon::Read, Read);
        }
        if threads.iter().all(|t| t.saved) {
            add("save", "Unsave", Octicon::BookmarkFill, Save);
        } else {
            add("save", "Save", Octicon::Bookmark, Save);
        }
        add("snooze", "Snooze", Octicon::Clock, Snooze);
        add("unsubscribe", "Unsubscribe", Octicon::BellSlash, Unsubscribe);
        add("mute", Self::mute_label(threads), Octicon::Mute, Mute);
        all
    }
    pub(super) fn take(&mut self, o: Offer, threads: &[Thread], w: &mut Window, cx: &mut Context<Self>) {
        use What::*;
        if self.targets() != threads || !Self::offers(threads).contains(&o) {
            w.push_notification(Notification::warning("The selected notifications have changed."), cx);
            return;
        }
        match o.what {
            Done => self.mark_done(threads, cx),
            Read => self.mark_read(threads, cx),
            Save => self.save(threads, cx),
            Unsubscribe => self.unsubscribe(threads, cx),
            Mute => self.toggle_mute(threads, cx),
            Snooze => {
                let view = cx.weak_entity();
                let menu = PopupMenu::build(w, cx, |menu, _, _| Self::snooze_menu(&view, threads, menu));
                cx.subscribe_in(&menu, w, |this, _, _: &DismissEvent, w, cx| {
                    this.snooze_popup = None;
                    this.focus.clone().focus(w, cx);
                    cx.notify();
                })
                .detach();
                menu.read(cx).focus_handle(cx).focus(w, cx);
                self.snooze_popup = Some(menu);
                cx.notify();
            }
        }
    }
    pub(super) fn page_actions(&self, cx: &mut Context<Self>) -> Vec<crate::PageAction> {
        let threads = Rc::new(self.targets());
        let mut all: Vec<_> = Self::offers(&threads)
            .into_iter()
            .map(|o| {
                let threads = threads.clone();
                action(o.id, o.name, o.icon, cx, move |this, w, cx| this.take(o, &threads, w, cx))
            })
            .collect();
        for (label, scope) in self.read_offers(cx) {
            let (id, name) = match &scope {
                read::Scope::Everything => ("mark-all-read", "Mark all as read…".to_string()),
                read::Scope::Repo(repo) => ("mark-repo-read", format!("Mark everything in {repo} as read…")),
                read::Scope::These { .. } => ("mark-list-read", "Mark this list as read…".into()),
            };
            all.push(action(id, name, Octicon::Read, cx, move |this, w, cx| {
                if this.read_offers(cx).iter().any(|(l, s)| l == &label && s == &scope) {
                    this.ask_to_read(scope.clone(), w, cx);
                } else {
                    w.push_notification(Notification::warning("The unread notifications have changed."), cx);
                }
            }));
        }
        all
    }
}

#[cfg(test)]
mod offer_checks {
    use super::*;
    use crate::{
        Page,
        code::testing::{self, Opened},
    };
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn only_unread_targets_can_be_marked_read(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let store = cx.update(|cx| crate::hub(cx).read(cx).store.clone());

        let page = Opened::new(cx, InboxView::new);
        let select = |p: &mut InboxView, unread| {
            p.entries = vec![Entry {
                thread: Thread { account: 1, id: "42".into(), unread, ..Default::default() },
                effect: Default::default(),
                snoozed: false,
            }];
            p.rows = vec![Row::Thread(0)].into();
            p.selected = Some((1, "42".into()));
        };
        let read = page.update(cx, |p, _, cx| {
            select(p, true);
            assert!(p.actions(cx).iter().any(|a| a.id == "mark-all-read"));
            p.actions(cx).into_iter().find(|a| a.id == "read").unwrap()
        });
        page.update(cx, |p, _, cx| {
            select(p, false);
            assert!(!p.actions(cx).iter().any(|a| matches!(a.id, "read" | "mark-all-read")));
        });
        page.run(cx, &read);
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 0);
        page.update(cx, |p, _, _| select(p, true));
        page.run(cx, &read);
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 1);
    }
}
