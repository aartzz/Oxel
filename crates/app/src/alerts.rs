//! Mac alerts for news in the inbox.

use std::{collections::HashMap, time::Duration};

use github::models::PullRequest;
use gpui_kit::*;
use store::{Change, Thread};
use sync::{Health, Priority, Want, wants};
use ui::time;
use views::{Hub, Place, Route, hub, rules};

/// More than this at once become a single alert.
const MANY: usize = 3;

/// Alerts that depend on an answer from GitHub, by its key.
#[derive(Default)]
struct Alerts {
    waiting: HashMap<(u64, String), (Thread, &'static str)>,
}

/// Keeps the watcher alive.
struct Shared(#[expect(dead_code)] Entity<Alerts>);
impl Global for Shared {}

/// Starts watching the inbox. `open` runs when an alert is clicked.
pub fn watch(cx: &mut App, open: impl Fn(Place, &mut App) + 'static) {
    let alerts = cx.new(|cx| {
        cx.subscribe(&hub(cx).clone(), |this: &mut Alerts, hub, change: &Change, cx| match change {
            Change::Status(account) => {
                let status = hub.read(cx).engine.status(*account);
                if !status.syncing && status.health == Health::Fine {
                    this.look(*account, &hub, cx);
                }
            }
            Change::Page(account, key) => {
                if let Some((thread, why)) = this.waiting.remove(&(*account, key.clone())) {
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
        let place = serde_json::from_str(&response.tag).ok();
        cx.activate(true);
        open(place.unwrap_or(Place { account: 0, route: Route::Inbox }), cx);
    });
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
    cx.show_system_notification(SystemNotification {
        // Newer news about the same thing replaces the old alert.
        tag: serde_json::to_string(&place).unwrap_or_default().into(),
        title: t.title.clone().into(),
        body: format!("{why} in {}{number}", t.repo).into(),
        actions: vec![],
    });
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
                    self.waiting.insert((account, key), (t, why));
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
            cx.show_system_notification(SystemNotification {
                tag: serde_json::to_string(&Place { account, route: Route::Inbox }).unwrap_or_default().into(),
                title: format!("{} new notifications", ready.len()).into(),
                body: "Review requests, mentions and failed checks".into(),
                actions: vec![],
            });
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

    use super::*;

    #[test]
    fn whole_names_only() {
        assert!(mentions("hey @mona, look", "Mona"));
        assert!(mentions("@mona", "mona"));
        assert!(!mentions("@mona-dev", "mona"));
        assert!(!mentions("mona", "mona"));
        assert_eq!(path("https://api.github.com/repos/a/b/issues/comments/1"), Some("/repos/a/b/issues/comments/1"));
    }
}
