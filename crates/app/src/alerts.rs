//! Mac alerts for news in the inbox.

use std::{collections::HashMap, time::Duration};

use github::models::PullRequest;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use store::{Change, Thread};
use sync::{Action, Health, Priority, Want, wants};
use ui::time;
use views::{Hub, Place, Route, hub, rules};

/// More than this at once become a single alert.
const MANY: usize = 3;

const DONE: &str = "done";
const SNOOZE: &str = "snooze";
const OPEN: &str = "open";

/// What an alert is about. macOS keeps it as the alert's tag and gives it back when the alert is clicked, also after a
/// restart. So a button always means the thread that its own alert showed.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct About {
    #[serde(flatten)]
    place: Place,
    /// Not there for alerts about several threads, workflow runs and saved searches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread: Option<String>,
}

/// Alerts that depend on an answer from GitHub, by its key.
#[derive(Default)]
struct Alerts {
    waiting: HashMap<(u64, String), (Thread, &'static str, std::time::Instant)>,
}

/// Keeps the watcher alive.
struct Shared(#[expect(dead_code)] Entity<Alerts>);
impl Global for Shared {}

/// Starts watching the inbox. `open` runs when an alert is clicked.
pub fn watch(cx: &mut App, open: impl Fn(Place, &mut App) + 'static) {
    let alerts = cx.new(|cx| {
        cx.subscribe(&hub(cx).clone(), |this: &mut Alerts, hub, change: &Change, cx| match change {
            Change::Accounts => {
                let live: Vec<u64> = hub.read(cx).accounts.iter().map(|a| a.id).collect();
                this.waiting.retain(|(account, _), _| live.contains(account));
            }
            Change::Status(account) => {
                let status = hub.read(cx).engine.status(*account);
                if !status.syncing && status.health == Health::Fine {
                    this.look(*account, &hub, cx);
                }
            }
            Change::Page(account, key) => {
                if let Some((thread, why, _)) = this.waiting.remove(&(*account, key.clone())) {
                    this.decide(key, thread, why, &hub, cx);
                }
            }
            _ => {}
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                let from = time::now();
                cx.background_executor().timer(Duration::from_secs(60)).await;
                if this.update(cx, |_, cx| wake_up(from, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        Alerts::default()
    });
    cx.set_global(Shared(alerts));
    cx.on_system_notification_response(move |response, cx| {
        if let Some(place) = answer(&response, cx) {
            cx.activate(true);
            open(place, cx);
        }
    });
}

/// Does what was clicked on an alert. Returns where to go, if anywhere.
fn answer(response: &SystemNotificationResponse, cx: &App) -> Option<Place> {
    let about: Option<About> = serde_json::from_str(&response.tag).ok();
    let Some(button) = &response.action_id else {
        return Some(about.map_or(Place { account: 0, route: Route::Inbox }, |about| about.place));
    };
    let About { place: Place { account, .. }, thread } = about?;
    let hub = hub(cx).read(cx);
    hub.account(account)?;
    let thread = thread?;
    // An alert can lie there for days. The thread may be done or gone by now.
    let t = hub.store.inbox(Some(account)).ok()?.into_iter().find(|t| t.id == thread)?;
    match &**button {
        DONE => {
            let _ = hub.engine.act(account, Action::MarkDone { thread });
        }
        SNOOZE => {
            let until = time::next_morning(time::now(), time::local_offset(), false);
            let _ = hub.store.snooze(account, &thread, Some(until as u64));
        }
        OPEN => return Some(Place { account, route: views::page_of(&t) }),
        _ => {}
    }
    None
}

fn route(t: &Thread) -> Route {
    match (t.number, &*t.kind) {
        (Some(number), "PullRequest") => Route::pull(&t.repo, number),
        (Some(number), "Issue") => Route::Issue { repo: t.repo.clone(), number },
        _ => Route::Inbox,
    }
}

fn show(t: &Thread, why: &str, cx: &App) {
    let place = Place { account: t.account, route: route(t) };
    let number = t.number.map(|n| format!(" #{n}")).unwrap_or_default();
    // The same for every alert: macOS forgets the buttons of older alerts when an app names new ones.
    let buttons = [(DONE, "Done"), (SNOOZE, "Snooze until tomorrow"), (OPEN, "Open")];
    let actions = buttons.map(|(id, label)| SystemNotificationAction { id: id.into(), label: label.into() });
    let body = format!("{why} in {}{number}", t.repo);
    post(About { place, thread: Some(t.id.clone()) }, t.title.clone(), body, actions.into(), cx);
}

/// Newer news about the same thing replaces the old alert.
fn post(about: About, title: String, body: String, actions: Vec<SystemNotificationAction>, cx: &App) {
    let tag = serde_json::to_string(&about).unwrap_or_default();
    if about.place.route == Route::Inbox {
        // What has no number shares one alert, so that they don't pile up.
        let store = &hub(cx).read(cx).store;
        let key = format!("inbox_alert:{}", about.place.account);
        if let Some(before) = store.setting::<String>(&key).ok().flatten().filter(|before| *before != tag) {
            cx.dismiss_system_notification(&before).detach();
        }
        let _ = store.set_setting(&key, &tag);
    }
    views::desktop_alert::send(
        SystemNotification { tag: tag.into(), title: title.into(), body: body.into(), actions },
        cx,
    );
}

/// Threads whose snooze ended since `from`.
fn wake_up(from: i64, cx: &mut App) {
    let hub = hub(cx).read(cx);
    if !hub.settings.alerts.enabled {
        return;
    }
    let ended = from + 1..=time::now();
    let threads = hub.store.inbox(None).unwrap_or_default();
    for t in threads.iter().filter(|t| !t.muted && t.snoozed_until.is_some_and(|at| ended.contains(&(at as i64)))) {
        show(t, "Snoozed until now", cx);
    }
}

/// `https://api.github.com/repos/…` without the server.
fn path(url: &str) -> Option<&str> {
    url.find("/repos/").map(|at| &url[at..])
}

impl Alerts {
    /// Looks at what arrived since the last time.
    fn look(&mut self, account: u64, hub: &Entity<Hub>, cx: &mut Context<Self>) {
        let hub = hub.read(cx);
        let threads = hub.store.inbox(Some(account)).unwrap_or_default();
        let Some(newest) = threads.first().map(|t| t.updated_at.clone()) else { return };
        let key = format!("alerted:{account}");
        let seen: Option<String> = hub.store.setting(&key).ok().flatten();
        if seen.as_ref() == Some(&newest) {
            return;
        }
        let _ = hub.store.set_setting(&key, &newest);
        // The first sync brings months of old news.
        let Some(seen) = seen else { return };
        let (settings, now) = (&hub.settings, time::now());
        let mut ready = vec![];
        for t in threads.into_iter().take_while(|t| t.updated_at > seen) {
            let Some(why) = rules::alert(&settings.rules, &settings.alerts, &t, now) else { continue };
            // GitHub keeps the first reason forever, so later news needs a closer look.
            let again = hub.store.alerted(account, &t.id).ok().flatten().as_ref() == Some(&t.reason);
            let want = match (&*t.reason, t.number) {
                ("mention" | "team_mention", _) if again => path(&t.comment_url).map(|p| Want::One(p.into())),
                ("review_requested", Some(number)) if again => Some(wants::pull(&t.repo, number)),
                _ => None,
            };
            match want {
                Some(want) => {
                    let key = want.key();
                    hub.engine.want(account, want, Priority::Background, 0);
                    let now = std::time::Instant::now();
                    self.waiting.retain(|_, (_, _, at)| now.duration_since(*at) < Duration::from_secs(300));
                    self.waiting.insert((account, key), (t, why, now));
                }
                // Nothing to look at closer, and it was alerted before.
                None if again && t.reason != "ci_activity" => {}
                None => ready.push((t, why)),
            }
        }
        for (t, _) in &ready {
            let _ = hub.store.set_alerted(account, &t.id, Some(&t.reason));
        }
        if cx.active_window().is_some() {
            return;
        }
        if ready.len() > MANY {
            let about = About { place: Place { account, route: Route::Inbox }, thread: None };
            let title = format!("{} new notifications", ready.len());
            post(about, title, "Review requests, mentions and failed checks".into(), vec![], cx);
        } else {
            ready.iter().for_each(|(t, why)| show(t, why, cx));
        }
    }

    /// Whether the news in a thread that was alerted before is really for this user.
    fn decide(&mut self, key: &str, t: Thread, why: &'static str, hub: &Entity<Hub>, cx: &mut Context<Self>) {
        let hub = hub.read(cx);
        let Some(me) = hub.account(t.account).map(|a| a.login.clone()) else { return };
        let is_for_me = if t.reason == "review_requested" {
            let pull: Option<PullRequest> = hub.store.page_as(t.account, key).ok().flatten();
            let asked = pull.is_some_and(|p| p.requested_reviewers.iter().any(|u| u.login == me));
            // Once the review is given, being asked again is news.
            let before = format!("asked:{}", t.id);
            let was: bool = hub.store.setting(&before).ok().flatten().unwrap_or(true);
            let _ = hub.store.set_setting(&before, &asked);
            asked && !was
        } else {
            let comment: Option<serde_json::Value> = hub.store.page_as(t.account, key).ok().flatten();
            let text = comment.map(|c| c["body"].to_string().to_lowercase()).unwrap_or_default();
            t.reason == "mention" && mentions(&text, &me)
        };
        // It may have been muted while GitHub was asked.
        let threads = hub.store.inbox(Some(t.account)).unwrap_or_default();
        let muted = threads.iter().any(|now| now.id == t.id && now.muted);
        if is_for_me && !muted && cx.active_window().is_none() {
            show(&t, why, cx);
        }
    }
}

/// Whether lowercase text has `@login` as a whole name.
fn mentions(text: &str, login: &str) -> bool {
    let name = format!("@{}", login.to_lowercase());
    text.match_indices(&name)
        .any(|(at, _)| text[at + name.len()..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric() && c != '-'))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::{path::Path, sync::Arc};

    use super::*;

    #[test]
    fn whole_names_only() {
        assert!(mentions("hey @mona, look", "Mona"));
        assert!(mentions("@mona", "mona"));
        assert!(!mentions("@mona-dev", "mona"));
        assert!(!mentions("mona", "mona"));
        assert_eq!(path("https://api.github.com/repos/a/b/issues/comments/1"), Some("/repos/a/b/issues/comments/1"));
    }

    /// A hub whose GitHub can't be reached, with a pull request and two discussions in the inbox of account 1.
    fn with_threads(cx: &mut TestAppContext, dir: &Path) {
        cx.executor().allow_parking();
        let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
        let user = serde_json::json!({ "id": 1, "login": "mona", "avatar_url": "" });
        store.save_account(&serde_json::from_value(user).unwrap()).unwrap();
        let thread = |id: &str, kind: &str, url: &str| {
            serde_json::json!({
                "id": id, "unread": true, "reason": "mention", "updated_at": format!("2026-12-2{id}T10:00:00Z"),
                "subject": { "title": format!("Thread {id}"), "type": kind, "url": url },
                "repository": { "id": 1, "full_name": "acme/rocket", "owner": { "id": 2, "login": "acme" } },
            })
        };
        let threads = serde_json::json!([
            thread("3", "PullRequest", "https://api.github.com/repos/acme/rocket/pulls/7"),
            thread("2", "Discussion", ""),
            thread("1", "Discussion", ""),
        ]);
        let threads: Vec<github::models::Notification> = serde_json::from_value(threads).unwrap();
        store.save_inbox_page(1, &store::InboxPage { threads: &threads, after: None, is_last: true }).unwrap();
        let mut config = sync::Config::new(dir.into());
        (config.web, config.api) = ("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
        config.hold_changes = true;
        config.gh = Some("/nowhere/gh".into());
        let vault = Arc::new(github::vault::MemoryVault::default());
        let engine = Arc::new(sync::Engine::start(store.clone(), vault, config));
        cx.update(|cx| {
            cx.set_app_identity("dev.oxel.test", "Oxel");
            gpui_kit::init(cx);
            Hub::install(store, engine, settings::SettingsFile::open(dir.join("settings.toml")), cx);
        });
    }

    fn thread(id: &str, cx: &App) -> Option<Thread> {
        hub(cx).read(cx).store.inbox(Some(1)).unwrap().into_iter().find(|t| t.id == id)
    }

    fn alert(id: &str, cx: &mut TestAppContext) -> SharedString {
        cx.update(|cx| show(&thread(id, cx).unwrap(), "Mentioned", cx));
        cx.shown_system_notifications().last().unwrap().tag.clone()
    }

    fn press(tag: &SharedString, button: Option<&'static str>, cx: &mut TestAppContext) -> Option<Place> {
        let response = SystemNotificationResponse { tag: tag.clone(), action_id: button.map(Into::into) };
        cx.update(|cx| answer(&response, cx))
    }

    fn sent(cx: &mut TestAppContext) -> Vec<String> {
        let outbox = cx.update(|cx| hub(cx).read(cx).store.outbox(None).unwrap());
        outbox.into_iter().map(|entry| entry.action).collect()
    }

    #[gpui_kit::test]
    fn a_button_acts_on_the_thread_of_its_own_alert(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        with_threads(cx, dir.path());
        let first = alert("1", cx);
        let second = alert("2", cx);
        let left: Vec<_> = cx.delivered_system_notifications().into_iter().map(|n| n.tag).collect();
        assert_eq!(left, std::slice::from_ref(&second), "discussions share one alert, as before there were buttons");

        // Clicked in the moment in which the second one came.
        assert_eq!(press(&first, Some(DONE), cx), None);
        assert!(cx.update(|cx| thread("1", cx).is_none() && thread("2", cx).is_some()));
        assert_eq!(sent(cx).len(), 1);
        assert!(sent(cx)[0].contains("\"1\""), "{:?}", sent(cx));

        assert_eq!(press(&second, Some(SNOOZE), cx), None);
        assert!(cx.update(|cx| thread("2", cx).unwrap().snoozed_until.is_some()));
        assert!(cx.update(|cx| thread("3", cx).unwrap().snoozed_until.is_none()));
        assert_eq!(sent(cx).len(), 1, "GitHub isn't told about a snooze");

        let pull = alert("3", cx);
        let place = Place { account: 1, route: Route::pull("acme/rocket", 7) };
        assert_eq!(press(&pull, Some(OPEN), cx), Some(place.clone()));
        assert_eq!(press(&pull, None, cx), Some(place));
        assert_eq!(sent(cx).len(), 1);
    }

    #[gpui_kit::test]
    fn a_button_does_nothing_for_what_is_gone(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        with_threads(cx, dir.path());
        let tag = alert("1", cx);
        press(&tag, Some(DONE), cx);
        let signed_out: SharedString = tag.replace("\"account\":1", "\"account\":9").into();
        assert_ne!(signed_out, tag);
        for button in [DONE, SNOOZE, OPEN, "something else"] {
            for tag in [&tag, &signed_out, &"no json".into()] {
                assert_eq!(press(tag, Some(button), cx), None, "{button} on {tag}");
            }
        }
        assert_eq!(sent(cx).len(), 1);
    }

    #[gpui_kit::test]
    fn alerts_without_a_thread_still_lead_to_their_page(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        with_threads(cx, dir.path());
        // As workflow runs, saved searches and earlier versions of Oxel write it.
        let place = Place { account: 1, route: Route::pull("acme/rocket", 7) };
        let tag = serde_json::to_string(&place).unwrap().into();
        assert_eq!(press(&tag, None, cx), Some(place));
        assert_eq!(press(&tag, Some(DONE), cx), None);
        assert!(sent(cx).is_empty());
    }

    #[gpui_kit::test]
    fn hidden_alerts_redact_visible_fields_and_preserve_safe_routing(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        with_threads(cx, dir.path());

        // Full-mode alert posted before toggling keeps its original Done action behavior.
        let old_full = alert("1", cx);
        let before_count = cx.shown_system_notifications().len();

        // Toggling previews off posts no extra alert and does not change unread state.
        cx.update(|cx| {
            hub(cx).clone().update(cx, |h, _| h.settings.alerts.previews = false);
        });
        assert_eq!(cx.shown_system_notifications().len(), before_count);
        assert!(cx.update(|cx| thread("1", cx).is_some() && thread("3", cx).is_some()));

        // New alert hides title/body/actions while keeping the routing tag byte-identical.
        let hidden_pull = alert("3", cx);
        let shown = cx.shown_system_notifications().last().unwrap().clone();
        assert_eq!(shown.title, views::desktop_alert::HIDDEN_TITLE);
        assert_eq!(shown.body, views::desktop_alert::HIDDEN_BODY);
        assert!(shown.actions.is_empty());
        assert_eq!(shown.tag, hidden_pull);

        // Duplicate grouped alert replaces the previous one even when hidden.
        let first_disc = alert("1", cx);
        let second_disc = alert("2", cx);
        let delivered: Vec<_> = cx.delivered_system_notifications().into_iter().map(|n| n.tag).collect();
        assert!(!delivered.contains(&first_disc));
        assert!(delivered.contains(&second_disc));

        // Old full-mode Done still completes its own thread after toggle.
        assert_eq!(press(&old_full, Some(DONE), cx), None);
        assert!(cx.update(|cx| thread("1", cx).is_none()));
        assert_eq!(sent(cx).len(), 1);
        assert!(sent(cx)[0].contains("\"1\""));

        // Clicking hidden alert for a switched/signed-out account performs no cross-account action.
        cx.update(|cx| {
            let other = store::Account { id: 2, login: "bob".into(), name: None, avatar_url: String::new() };
            hub(cx).clone().update(cx, |h, _| h.accounts = vec![other]);
        });
        assert_eq!(press(&hidden_pull, None, cx), Some(Place { account: 1, route: Route::pull("acme/rocket", 7) }));
        assert_eq!(press(&hidden_pull, Some(DONE), cx), None);
        assert_eq!(sent(cx).len(), 1);
        assert!(cx.update(|cx| thread("3", cx).is_some()));

        // Removed thread ignores button presses.
        assert_eq!(press(&old_full, Some(DONE), cx), None);
        assert_eq!(sent(cx).len(), 1);
    }
}
