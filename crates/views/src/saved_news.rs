//! What is new in the saved searches: how many results each has, and Mac alerts for new ones.
//!
//! GitHub answers 30 searches a minute per account, and clicks need most of them. So all accounts and
//! searches together ask one after the other, `PACE` apart.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use github::models::{Issue, SearchPage};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use store::Change;
use sync::{Priority, Want, wants};
use ui::time;

use crate::{Hub, Place, Route, hub, hub::SettingsChanged, search, terms};

/// Between two searches in the background.
const PACE: Duration = Duration::from_secs(6);
/// Between two looks when nothing is due.
const IDLE: Duration = Duration::from_secs(30);
/// How old a count may get, in seconds. Without an alert it is only renewed while a window is in front.
const COUNT_AGE: i64 = 600;
const ALERT_AGE: i64 = 300;
/// More new results than this at once become a single alert.
const MANY: usize = 3;
/// How many results a search remembers as seen.
const REMEMBER: usize = 1000;
/// GitHub finds a new issue only some time after it was opened.
const LATE: i64 = 600;
const COUNTS: &str = "search_counts";
const LOOKS: &str = "search_look:";

/// One saved search as one account sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    account: u64,
    /// GitHub's text, with `is:pr` or `is:issue`.
    text: String,
    name: String,
    alert: bool,
}

impl Asked {
    fn want(&self) -> Want {
        if self.alert {
            // What starts to match was nearly always just changed.
            return wants::search(&self.text, "updated", 1);
        }
        let Want::One(path) = wants::search(&self.text, "updated", 1) else { unreachable!() };
        Want::One(path.replace("&per_page=50&", "&per_page=1&"))
    }

    fn id(&self) -> (u64, String) {
        (self.account, self.text.clone())
    }

    fn look_key(&self) -> String {
        format!("{LOOKS}{}:{}", self.account, self.text)
    }
}

/// What a search had when it was last looked at.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Look {
    at: i64,
    /// Whether `seen` had all results. Else an old one can turn up that isn't new.
    complete: bool,
    /// The latest first.
    seen: Vec<u64>,
}

/// The next look, and which results are new. The first look has nothing new.
fn compare(before: Option<&Look>, page: &SearchPage<Issue>, at: i64) -> (Look, Vec<Issue>) {
    let complete = !page.incomplete_results && page.total_count <= page.items.len() as u64;
    let mut seen: Vec<u64> = page.items.iter().map(|i| i.id).collect();
    let Some(before) = before else { return (Look { at, complete, seen }, vec![]) };
    let known: HashSet<u64> = before.seen.iter().copied().collect();
    let new = page.items.iter().filter(|i| {
        let young = || time::parse(&i.created_at).is_some_and(|t| t > before.at - LATE);
        !known.contains(&i.id) && (before.complete || young())
    });
    let new = new.cloned().collect();
    let here: HashSet<u64> = seen.iter().copied().collect();
    // Also what no longer matches, so that coming back isn't news.
    seen.extend(before.seen.iter().filter(|id| !here.contains(id)));
    seen.truncate(REMEMBER);
    (Look { at, complete, seen }, new)
}

/// GitHub's text for a saved search. One that doesn't say its kind belongs to the list that shows it.
fn github_text(query: &str, pulls: bool) -> String {
    let (text, kind) = terms::split_kind(query);
    search::api_query(&text, kind.unwrap_or(pulls))
}

fn all(hub: &Hub) -> Vec<Asked> {
    let mut found: Vec<Asked> = vec![];
    for account in &hub.accounts {
        for (name, search) in &hub.settings.searches {
            let text = github_text(&search.query, false);
            match found.iter_mut().find(|a| a.account == account.id && a.text == text) {
                Some(same) if search.alert && !same.alert => (same.alert, same.name) = (true, name.clone()),
                Some(_) => {}
                None => found.push(Asked { account: account.id, text, name: name.clone(), alert: search.alert }),
            }
        }
    }
    found
}

/// The one that waited longest and is due, and whether another is due as well.
fn next<'a>(all: &'a [Asked], asked: &HashMap<(u64, String), i64>, front: bool, now: i64) -> (Option<&'a Asked>, bool) {
    let last = |a: &Asked| asked.get(&a.id()).copied().unwrap_or(i64::MIN);
    let due = |a: &&Asked| {
        let age = if a.alert { ALERT_AGE } else { COUNT_AGE };
        (a.alert || front) && now.saturating_sub(last(a)) >= age
    };
    (all.iter().filter(due).min_by_key(|a| last(a)), all.iter().filter(due).count() > 1)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Alert {
    place: Place,
    title: String,
    body: String,
}

struct News {
    counts: HashMap<(u64, String), u64>,
    /// When each was last asked for, also in vain.
    asked: HashMap<(u64, String), i64>,
    all: Vec<Asked>,
}

struct Shared(Entity<News>);
impl Global for Shared {}

impl News {
    fn new(cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this: &mut News, _, change: &Change, cx| match change {
            Change::Page(account, key) if key.starts_with("/search/issues?") => {
                let alerts = this.heard(*account, key, cx);
                // Whoever has Oxel in front sees the count.
                if cx.active_window().is_none() && hub_alerts(cx) {
                    alerts.into_iter().for_each(|a| show(a, cx));
                }
            }
            Change::Accounts => this.renew(cx),
            _ => {}
        })
        .detach();
        cx.subscribe(&hub, |this: &mut News, _, _: &SettingsChanged, cx| this.renew(cx)).detach();
        let saved: Vec<(u64, String, u64)> = hub.read(cx).store.setting(COUNTS).ok().flatten().unwrap_or_default();
        let counts = saved.into_iter().map(|(account, text, n)| ((account, text), n)).collect();
        let mut this = Self { counts, asked: HashMap::new(), all: vec![] };
        this.renew(cx);
        this
    }

    /// Follows the settings and the accounts, and forgets what is gone. An alert that is turned on
    /// again starts anew, else it would tell about everything since.
    fn renew(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        // A mistake in the settings file hides the searches for a while. That's no reason to forget them.
        if hub.accounts.is_empty() || !hub.settings_problems.is_empty() {
            return;
        }
        let all = all(hub);
        if all == self.all && !all.is_empty() {
            return;
        }
        for one in &all {
            if one.alert && !self.all.iter().any(|a| a.id() == one.id() && a.alert) {
                self.asked.remove(&one.id());
            }
        }
        let keep: HashSet<String> = all.iter().filter(|a| a.alert).map(Asked::look_key).collect();
        for (key, _) in hub.store.settings_starting_with(LOOKS).unwrap_or_default() {
            if !keep.contains(&key) {
                let _ = hub.store.forget_setting(&key);
            }
        }
        let ids: HashSet<_> = all.iter().map(Asked::id).collect();
        self.counts.retain(|id, _| ids.contains(id));
        self.asked.retain(|id, _| ids.contains(id));
        self.all = all;
        cx.notify();
    }

    /// Asks for the next one that is due. Returns how long to wait for the one after it.
    fn step(&mut self, now: i64, cx: &mut Context<Self>) -> Duration {
        let (one, more) = next(&self.all, &self.asked, cx.active_window().is_some(), now);
        let Some(one) = one else { return IDLE };
        let age = if one.alert { ALERT_AGE } else { COUNT_AGE } as u64;
        self.asked.insert(one.id(), now);
        hub(cx).read(cx).engine.want(one.account, one.want(), Priority::Background, age);
        if more { PACE } else { IDLE }
    }

    /// Reads an answer. The list a search opens has the same count, so it's used as well.
    fn heard(&mut self, account: u64, key: &str, cx: &mut Context<Self>) -> Vec<Alert> {
        let mine = |a: &&Asked| {
            let list = wants::search(&a.text, "created", 1);
            a.account == account && (a.want().key() == key || list.key() == key)
        };
        let Some(one) = self.all.iter().find(mine).cloned() else { return vec![] };
        let store = hub(cx).read(cx).store.clone();
        let Some(saved) = store.page(account, key).ok().flatten() else { return vec![] };
        let Ok(page) = serde_json::from_str::<SearchPage<Issue>>(&saved.body) else { return vec![] };
        if self.counts.insert(one.id(), page.total_count) != Some(page.total_count) {
            let all: Vec<_> = self.counts.iter().map(|((account, text), n)| (account, text, n)).collect();
            let _ = store.set_setting(COUNTS, &all);
            cx.notify();
        }
        if !one.alert || one.want().key() != key {
            return vec![];
        }
        let (before, at): (Option<Look>, _) = (store.setting(&one.look_key()).ok().flatten(), saved.fetched_at as i64);
        // A failed request is told as well, with the old answer still in place.
        if before.as_ref().is_some_and(|b| b.at >= at) {
            return vec![];
        }
        let (look, mut new) = compare(before.as_ref(), &page, at);
        // Saved before the alert shows: rather none than the same again after a crash.
        if store.set_setting(&one.look_key(), &look).is_err() {
            return vec![];
        }
        // Another account may have found the same.
        for other in self.all.iter().filter(|a| a.alert && a.text == one.text && a.account != account) {
            if let Some(look) = store.setting::<Look>(&other.look_key()).ok().flatten() {
                new.retain(|issue| !look.seen.contains(&issue.id));
            }
        }
        alerts(&one, &new)
    }
}

fn alerts(one: &Asked, new: &[Issue]) -> Vec<Alert> {
    let account = one.account;
    if new.len() > MANY {
        return vec![Alert {
            place: Place { account, route: Route::list(&one.text, false) },
            title: format!("{} new results", new.len()),
            body: format!("In your search \"{}\"", one.name),
        }];
    }
    let each = new.iter().map(|issue| {
        let (repo, number) = (search::repo_of(&issue.repository_url), issue.number);
        let route = match issue.pull_request {
            Some(_) => Route::pull(repo, number),
            None => Route::Issue { repo: repo.into(), number },
        };
        Alert {
            place: Place { account, route },
            title: issue.title.clone(),
            body: format!("New in \"{}\": {repo} #{number}", one.name),
        }
    });
    each.collect()
}

fn hub_alerts(cx: &App) -> bool {
    hub(cx).read(cx).settings.alerts.enabled
}

fn show(alert: Alert, cx: &App) {
    crate::desktop_alert::send(
        SystemNotification {
            tag: serde_json::to_string(&alert.place).unwrap_or_default().into(),
            title: alert.title.into(),
            body: alert.body.into(),
            actions: vec![],
        },
        cx,
    );
}

/// Runs as long as the app.
pub fn watch(cx: &mut App) {
    let news = cx.new(News::new);
    cx.set_global(Shared(news.clone()));
    cx.spawn(async move |cx| {
        // The first page on screen goes first.
        let mut wait = PACE;
        loop {
            cx.background_executor().timer(wait).await;
            wait = news.update(cx, |news, cx| news.step(time::now(), cx));
        }
    })
    .detach();
}

/// How many results a saved search has in the list of issues or of pull requests, once it is known.
pub(crate) fn count(account: u64, query: &str, pulls: bool, cx: &App) -> Option<u64> {
    let news = cx.try_global::<Shared>()?.0.read(cx);
    news.counts.get(&(account, github_text(query, pulls))).copied()
}

/// Draws a list again when a count changes.
pub(crate) fn follow<T: 'static>(cx: &mut Context<T>) {
    if let Some(news) = cx.try_global::<Shared>().map(|s| s.0.clone()) {
        cx.observe(&news, |_, _, cx| cx.notify()).detach();
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::code::testing;

    #[gpui_kit::test]
    fn an_alert_starts_silent_tells_once_and_survives_a_restart(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = testing::demo(dir.path(), cx);
        let text = "is:issue is:open label:nothing-has-this";
        let want = wants::search(text, "updated", 1);
        let shared = cx.update(|cx| hub(cx).clone());
        shared.update(cx, |hub, cx| {
            hub.change_settings(|file| file.save_search("Mine", text), cx);
            hub.change_settings(|file| file.style_search("Mine", None, None, Some(true)), cx);
        });
        let answer = |cx: &mut TestAppContext, numbers: &[u64]| {
            // Two answers in the same second count as one.
            std::thread::sleep(Duration::from_millis(1100));
            let items: Vec<_> = numbers
                .iter()
                .map(|n| {
                    let repo = "https://api.github.com/repos/a/b";
                    serde_json::json!({"id": n, "number": n, "title": format!("T{n}"), "repository_url": repo})
                })
                .collect();
            let body = serde_json::json!({"total_count": items.len(), "items": items}).to_string();
            cx.update(|cx| hub(cx).read(cx).store.save_page(1, &want.key(), &body, None, None).unwrap());
        };
        let news = cx.update(|cx| cx.new(News::new));
        let heard = |news: &Entity<News>, cx: &mut TestAppContext| {
            news.update(cx, |news, cx| news.heard(1, &want.key(), cx)).into_iter().map(|a| a.title).collect::<Vec<_>>()
        };
        answer(cx, &[1, 2]);
        assert!(heard(&news, cx).is_empty());
        answer(cx, &[3, 1, 2]);
        cx.update(|cx| cx.set_global(Shared(news.clone())));
        assert_eq!(heard(&news, cx), ["T3"]);
        assert!(heard(&news, cx).is_empty());
        cx.update(|cx| assert_eq!(count(1, text, false, cx), Some(3)));

        let again = cx.update(|cx| cx.new(News::new));
        assert!(heard(&again, cx).is_empty());
        cx.update(|cx| cx.set_global(Shared(again.clone())));
        cx.update(|cx| assert_eq!(count(1, text, false, cx), Some(3)));
        answer(cx, &[3, 4, 5, 6, 7]);
        assert_eq!(heard(&again, cx), ["4 new results"]);

        // Turned off and on, it starts anew.
        for on in [false, true] {
            shared.update(cx, |hub, cx| {
                hub.change_settings(|file| file.style_search("Mine", None, None, Some(on)), cx);
            });
            cx.run_until_parked();
        }
        answer(cx, &[3, 8]);
        assert!(heard(&again, cx).is_empty());

        // One request, in the background, and none again before it is due.
        github.clear_requests();
        std::thread::sleep(Duration::from_millis(1100));
        let later = time::now() + ALERT_AGE;
        assert_eq!(again.update(cx, |news, cx| news.step(later, cx)), IDLE);
        assert_eq!(again.update(cx, |news, cx| news.step(later + 60, cx)), IDLE);
        cx.update(|cx| assert_eq!(again.read(cx).asked.len(), 1));
    }

    fn page(ids: &[u64], total: u64) -> SearchPage<Issue> {
        let made = |id: &u64| Issue { id: *id, created_at: "2026-01-01T00:00:00Z".into(), ..Default::default() };
        SearchPage { total_count: total, items: ids.iter().map(made).collect(), ..Default::default() }
    }

    fn ids(issues: &[Issue]) -> Vec<u64> {
        issues.iter().map(|i| i.id).collect()
    }

    #[test]
    fn the_first_look_has_nothing_new_and_nothing_is_new_twice() {
        let (first, new) = compare(None, &page(&[1, 2], 2), 2_000_000_000);
        assert!(new.is_empty());
        let (second, new) = compare(Some(&first), &page(&[3, 1], 2), 2_000_000_300);
        assert_eq!(ids(&new), [3]);
        // 2 went away and comes back.
        let (_, new) = compare(Some(&second), &page(&[2, 3, 1], 3), 2_000_000_600);
        assert!(new.is_empty());
    }

    #[test]
    fn an_old_result_that_turns_up_in_a_long_list_is_not_new() {
        let created = time::parse("2026-01-01T00:00:00Z").unwrap();
        let (first, _) = compare(None, &page(&[1, 2], 900), created + 86_400);
        assert!(!first.complete);
        assert!(compare(Some(&first), &page(&[7, 1], 900), created + 90_000).1.is_empty());
        let (first, _) = compare(None, &page(&[1, 2], 900), created - 60);
        assert_eq!(ids(&compare(Some(&first), &page(&[7, 1], 900), created + 60).1), [7]);
    }

    #[test]
    fn one_after_the_other_and_counts_only_in_front() {
        let one = |text: &str, alert| Asked { account: 1, text: text.into(), name: text.into(), alert };
        let all = [one("a", false), one("b", true)];
        let mut asked = HashMap::new();
        assert_eq!(next(&all, &asked, true, 1000), (Some(&all[0]), true));
        assert_eq!(next(&all, &asked, false, 1000), (Some(&all[1]), false));
        asked.insert(all[0].id(), 1000);
        assert_eq!(next(&all, &asked, true, 1006), (Some(&all[1]), false));
        asked.insert(all[1].id(), 1006);
        assert_eq!(next(&all, &asked, true, 1012), (None, false));
        assert_eq!(next(&all, &asked, true, 1306).0, Some(&all[1]));
    }

    #[test]
    fn a_search_without_a_kind_belongs_to_the_list_that_shows_it() {
        assert_eq!(github_text("is:open", true), "is:pr is:open");
        assert_eq!(github_text("is:issue is:open sort:comments-desc", true), "is:issue is:open");
    }
}
