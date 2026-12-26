//! News about the pull request on screen as it happens, through `gh event listen`.
//!
//! It is a preview that GitHub switches on for some accounts. Comments aren't among the events, so
//! a page still looks for those by itself, and for everything else only now and then.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use ::gh::{EVENTS, Event, EventKind, GhError, Heard, Lines};
use github::models::PullRequest;
use store::now;

use crate::{Engine, Inner, Priority, State, Want, wants};

/// Whoever goes through tabs doesn't start anything.
const SETTLE: Duration = Duration::from_secs(2);
/// GitHub allows an account only some subscriptions.
const MOST: usize = 3;
/// The shortest time between two refreshes for the same reason.
const APART: Duration = Duration::from_secs(2);
/// How long an account that doesn't have this isn't asked again, in seconds.
const NOT_FOR: u64 = 7 * 24 * 3600;
/// How often to look whether anybody still listens.
const PATIENCE: Duration = Duration::from_millis(300);
/// Tries after `gh` ended by itself, each after twice the time of the one before.
const TRIES: u32 = 4;

#[derive(Default)]
pub(crate) struct Watches {
    /// The user wants it. Listening makes a subscription on their account.
    on: bool,
    last: u64,
    /// The oldest first.
    all: Vec<Watch>,
    /// Goes up when the Mac wakes up, which ends every listener's connection.
    woken: u64,
    /// Processes of `gh` right now.
    running: usize,
}

struct Watch {
    id: u64,
    place: (u64, String, u64),
    /// `gh` said that it listens.
    attached: bool,
}

/// While this exists, the pull request is listened to.
pub struct LiveGuard {
    inner: Arc<Inner>,
    id: u64,
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.inner.state().live.all.retain(|w| w.id != self.id);
        self.inner.wake.notify_all();
    }
}

/// After this many seconds `gh` ends by itself and is started again. If Oxel crashed, nobody else would end it.
const AT_MOST: &str = "3600";
/// How `gh` ends then.
const TIME_IS_UP: Option<i32> = Some(8);

/// Why a listener stopped.
enum Over {
    /// Nobody needs it any more.
    Unwanted,
    /// The connection is as old as the Mac's sleep, or the time is up.
    Again,
    NotSwitchedOn,
    Broken,
}

fn key(account: u64) -> String {
    format!("live_events:{account}")
}

/// Everything a kind of event may have changed. `sha` is the commit whose checks are shown.
fn about(kind: EventKind, repo: &str, number: u64, sha: Option<&str>) -> Vec<Want> {
    let pull = || vec![wants::pull_extra(repo, number), wants::pull(repo, number)];
    let checks = || sha.map_or(vec![], |sha| vec![wants::statuses(repo, sha), wants::check_runs(repo, sha)]);
    let talk = || vec![wants::review_comments(repo, number), wants::timeline(repo, number)];
    let code = || vec![wants::commits(repo, number), wants::files(repo, number)];
    let issue = || vec![wants::issue(repo, number)];
    match kind {
        EventKind::Review => [pull(), talk()].concat(),
        EventKind::State => [issue(), pull(), vec![wants::timeline(repo, number)]].concat(),
        EventKind::Head => [code(), pull(), talk()].concat(),
        EventKind::Conflict => pull(),
        EventKind::Checks => [checks(), pull()].concat(),
        EventKind::Other => [issue(), checks(), code(), pull(), talk()].concat(),
    }
}

/// Events that wait to be acted on, each kind once however often it came.
#[derive(Default)]
struct Pending {
    waiting: Vec<EventKind>,
    done: HashMap<EventKind, Instant>,
}

impl Pending {
    fn add(&mut self, kind: EventKind) {
        if !self.waiting.contains(&kind) {
            self.waiting.push(kind);
        }
    }

    /// What may be refreshed at `now`. The rest stays.
    fn due(&mut self, now: Instant) -> Vec<EventKind> {
        let early = |kind: &EventKind| self.done.get(kind).is_some_and(|at| now.duration_since(*at) < APART);
        let (wait, due): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting).into_iter().partition(early);
        self.waiting = wait;
        self.done.extend(due.iter().map(|kind| (*kind, now)));
        due
    }
}

impl Engine {
    /// Follows the settings: whether Oxel may listen at all. Without that no `gh` starts, and
    /// those that run end.
    pub fn set_live(&self, on: bool) {
        let mut state = self.inner.state();
        state.live.on = on;
        if !on {
            state.live.all.clear();
        }
        drop(state);
        self.inner.wake.notify_all();
    }

    /// Listens to a pull request until the guard is dropped, if the user wants that and their
    /// `gh` can.
    pub fn watch_live(&self, account: u64, repo: &str, number: u64) -> LiveGuard {
        let mut state = self.inner.state();
        let live = &mut state.live;
        live.last += 1;
        let id = live.last;
        if !live.on {
            drop(state);
            return LiveGuard { inner: self.inner.clone(), id };
        }
        live.all.push(Watch { id, place: (account, repo.into(), number), attached: false });
        if live.all.len() > MOST {
            live.all.remove(0);
        }
        drop(state);
        self.inner.wake.notify_all();
        let repo = repo.to_string();
        self.spawn(move |inner| inner.watch_live(id, account, &repo, number));
        LiveGuard { inner: self.inner.clone(), id }
    }

    /// Whether news about this pull request comes by itself right now.
    pub fn is_live(&self, account: u64, repo: &str, number: u64) -> bool {
        let is = |w: &Watch| w.attached && (w.place.0, &*w.place.1, w.place.2) == (account, repo, number);
        self.inner.state().live.all.iter().any(is)
    }

    /// Ends all listeners before Oxel quits. A process ends without dropping what it holds, and `gh`
    /// would go on without it.
    pub fn stop_live(&self) {
        self.inner.state().live.all.clear();
        self.inner.wake.notify_all();
        let _ = self.inner.wait(Some(PATIENCE * 3), |state| (state.live.running == 0).then_some(()));
    }

    /// The Mac was asleep, so old connections lead nowhere.
    pub fn woke_up(&self) {
        self.inner.state().live.woken += 1;
        self.inner.wake.notify_all();
    }
}

impl State {
    /// Whether someone still wants this listener. It ends with its page, its account and Oxel.
    fn listens(&self, id: u64, account: u64) -> bool {
        let signed_in = self.accounts.get(&account).is_some_and(|live| !live.stop);
        !self.stop && signed_in && self.live.all.iter().any(|w| w.id == id)
    }
}

impl Inner {
    fn attached(&self, id: u64, to: bool) {
        if let Some(watch) = self.state().live.all.iter_mut().find(|w| w.id == id) {
            watch.attached = to;
        }
    }

    /// Waits, and says whether the listener is still wanted then.
    fn rest(&self, id: u64, account: u64, time: Duration) -> bool {
        self.wait(Some(time), |state| (!state.listens(id, account)).then_some(())).is_none()
    }

    fn watch_live(&self, id: u64, account: u64, repo: &str, number: u64) {
        if !self.rest(id, account, SETTLE) {
            return;
        }
        let not_since: Option<u64> = self.store.setting(&key(account)).ok().flatten();
        if not_since.is_some_and(|at| now().saturating_sub(at) < NOT_FOR) {
            return;
        }
        let mut tries = 0;
        loop {
            let start = Instant::now();
            self.state().live.running += 1;
            report::log::line("Event listener started", &[]);
            let over = self.listen(id, account, repo, number);
            report::log::line("Event listener stopped", &[]);
            self.state().live.running -= 1;
            self.wake.notify_all();
            self.attached(id, false);
            match over {
                // It may come back later, by itself or in the settings. The page asks again then.
                Err(_) | Ok(Over::Unwanted) => return,
                Ok(Over::Again) => tries = 0,
                Ok(Over::NotSwitchedOn) => {
                    let _ = self.store.set_account_setting(account, &key(account), &now());
                    return;
                }
                Ok(Over::Broken) => {
                    tries = if start.elapsed() > Duration::from_secs(600) { 1 } else { tries + 1 };
                    if tries >= TRIES || !self.rest(id, account, Duration::from_secs(30 << tries)) {
                        return;
                    }
                }
            }
        }
    }

    fn listen(&self, id: u64, account: u64, repo: &str, number: u64) -> Result<Over, GhError> {
        let login = self.desk.login(account).ok_or_else(|| GhError::NotSignedIn("this account".into()))?;
        let page = format!("https://github.com/{repo}/pull/{number}");
        let types = EVENTS.join(",");
        let woken = self.state().live.woken;
        let args = ["event", "listen", "--resource", &page, "--event", &types, "--follow", "--timeout", AT_MOST];
        let mut lines: Lines = self.desk.find()?.lines(&args, &login)?;
        let mut pending = Pending::default();
        loop {
            let heard = lines.next(PATIENCE);
            {
                let state = self.state();
                if !state.listens(id, account) {
                    return Ok(Over::Unwanted);
                }
                if state.live.woken != woken {
                    return Ok(Over::Again);
                }
            }
            // The last thing it said counts: it connects again by itself, and what happened
            // meanwhile is never told.
            for said in lines.said().lines() {
                let attached = said.starts_with("Listening for events");
                self.attached(id, attached);
                if attached {
                    pending.add(EventKind::Other);
                }
            }
            match heard {
                Heard::Line(line) => _ = Event::read(&line).map(|e| pending.add(e.kind)),
                Heard::Nothing => {}
                Heard::End(end) if end.code == TIME_IS_UP => return Ok(Over::Again),
                Heard::End(end) => {
                    let said = end.stderr.as_str();
                    let never = said.contains("not enabled for this account") || said.contains("unknown command");
                    return Ok(if never { Over::NotSwitchedOn } else { Over::Broken });
                }
            }
            for kind in pending.due(Instant::now()) {
                if !self.refresh_about(kind, account, repo, number) {
                    pending.add(kind);
                }
            }
        }
    }

    /// False if some of it is being fetched right now, which may still bring the old state.
    fn refresh_about(&self, kind: EventKind, account: u64, repo: &str, number: u64) -> bool {
        let pull: Option<PullRequest> = self.store.page_as(account, &wants::pull(repo, number).key()).ok().flatten();
        let wants = about(kind, repo, number, pull.as_ref().map(|pull| pull.head.sha.as_str()));
        let state = self.state();
        let busy = wants.iter().any(|want| state.busy.contains(&(account, want.key())));
        drop(state);
        for want in wants {
            // What nobody looked at yet is fetched when someone does.
            if self.store.page(account, &want.key()).ok().flatten().is_some() {
                self.want(account, want, Priority::Now, 0);
            }
        }
        !busy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_refreshes_only_what_it_is_about() {
        let keys = |kind| about(kind, "o/r", 5, Some("abc")).iter().map(Want::key).collect::<Vec<_>>();
        let has = |kind, part: &str| keys(kind).iter().any(|key| key.contains(part));
        assert!(has(EventKind::Checks, "abc/check-runs") && !has(EventKind::Checks, "/timeline"));
        assert!(has(EventKind::Review, "/timeline") && !has(EventKind::Review, "/files"));
        assert!(has(EventKind::Head, "/files") && has(EventKind::Head, "/commits?"));
        assert!(has(EventKind::State, "/issues/5") && !has(EventKind::State, "check-runs"));
        assert!(!has(EventKind::Conflict, "/timeline"));
        assert!(about(EventKind::Checks, "o/r", 5, None).iter().all(|want| !want.key().contains("commits")));
    }

    #[test]
    fn many_events_of_a_kind_refresh_once_in_two_seconds() {
        let (mut pending, start) = (Pending::default(), Instant::now());
        for kind in [EventKind::Checks, EventKind::Checks, EventKind::Review] {
            pending.add(kind);
        }
        assert_eq!(pending.due(start), [EventKind::Checks, EventKind::Review]);
        pending.add(EventKind::Checks);
        assert_eq!(pending.due(start + Duration::from_secs(1)), []);
        assert_eq!(pending.due(start + APART), [EventKind::Checks]);
        assert_eq!(pending.due(start + APART * 2), []);
    }
}
