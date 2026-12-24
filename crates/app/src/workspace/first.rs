//! The first tab, the one that doesn't close, and what the user can choose it to be.
//!
//! It is like a pinned tab in a browser: it keeps to its own page, so what is opened from it
//! gets a tab. Only inside its own repository, profile or list it goes along.

use settings::Start;
use views::{MY_ISSUES, MY_PULLS, Place, Route, hub};

use super::{App, Context, Saved, Tab, Window, Workspace};

/// The one inbox is for all accounts.
pub fn inbox() -> Place {
    Place { account: 0, route: Route::Inbox }
}

/// Where a tab starts, for the current account and its login.
fn place(start: &Start, main: Option<(u64, &str)>) -> Place {
    // Every other page is some account's.
    let Some((account, login)) = main else { return inbox() };
    let route = match start {
        Start::Inbox => return inbox(),
        Start::Home => Route::Home,
        Start::PullRequests => Route::Pulls(MY_PULLS.into()),
        Start::Issues => Route::Issues(MY_ISSUES.into()),
        Start::Profile => Route::profile(login),
        Start::Repository(name) => Route::Repo(name.clone()),
    };
    Place { account, route }
}

/// [`place`] for whoever is signed in. A repository is seen by an account that knows it, and
/// that doesn't change with the account menu.
pub fn start(start: &Start, cx: &App) -> Place {
    let hub = hub(cx).read(cx);
    let mut account = hub.main_account();
    if let (Start::Repository(name), [first, _, ..]) = (start, &*hub.accounts) {
        let mine = |id| hub.my_repos(id).is_some_and(|all| all.iter().any(|r| r.full_name.eq_ignore_ascii_case(name)));
        let been = |id| hub.store.known_repos(id).is_ok_and(|all| all.iter().any(|r| r.eq_ignore_ascii_case(name)));
        let knows = hub.accounts.iter().find(|a| mine(a.id)).or_else(|| hub.accounts.iter().find(|a| been(a.id)));
        account = Some(knows.unwrap_or(first));
    }
    place(start, account.map(|a| (a.id, &*a.login)))
}

/// Whether the first tab goes along to a page, instead of opening a tab for it.
pub fn stays(first: &Route, to: &Route) -> bool {
    match (first, to) {
        (Route::Pulls(_), Route::Pulls(_)) | (Route::Issues(_), Route::Issues(_)) => true,
        (Route::Profile { login, .. }, Route::Profile { login: other, .. }) => login.eq_ignore_ascii_case(other),
        _ => match (first.section(), to.section()) {
            (Some((repo, _)), Some((other, _))) => repo.eq_ignore_ascii_case(&other),
            _ => first == to,
        },
    }
}

/// The tabs after a restart, and which of them is open. There is one inbox at most.
pub fn restored(first: Place, saved: Saved) -> (Vec<Place>, usize) {
    let mut tabs = vec![first];
    let mut active = 0;
    for (index, place) in saved.places.into_iter().enumerate() {
        let again = place.route == Route::Inbox && tabs.iter().any(|t| t.route == Route::Inbox);
        // The first tab isn't saved, but counts.
        let open = saved.active == index + 1;
        if !again {
            tabs.push(place);
        }
        if open {
            let inbox = tabs.iter().position(|t| t.route == Route::Inbox).unwrap_or(0);
            active = if again { inbox } else { tabs.len() - 1 };
        }
    }
    (tabs, active)
}

/// Puts another page into the first tab. A tab that shows it already moves there. The page
/// that was there stays, in a tab like any other, if `keep` says so and the user had gone
/// somewhere with it. Returns where the open tab is now.
fn replace(tabs: &mut Vec<Tab>, open: usize, before: &Place, first: &Place, keep: bool) -> usize {
    let open = tabs[open].id;
    let there = (1..tabs.len()).find(|&i| tabs[i].place == *first);
    let tab = there.map_or_else(|| Tab::new(first.clone()), |i| tabs.remove(i));
    tabs.insert(0, tab);
    if !keep || tabs[1].place == *before {
        tabs.remove(1);
    }
    tabs.iter().position(|t| t.id == open).unwrap_or(0)
}

impl Workspace {
    /// The settings or the accounts changed, and with them maybe what the first tab is.
    pub(super) fn follow_first(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let first = start(&hub(cx).read(cx).settings.tabs.first, cx);
        if first == self.first {
            return;
        }
        let before = std::mem::replace(&mut self.first, first);
        let open = self.tabs[self.active].id;
        self.active = replace(&mut self.tabs, self.active, &before, &self.first, keep);
        if self.sign_in.is_some() {
            // Nothing of it is on screen.
        } else if self.tabs[self.active].id != open {
            self.show(self.active, window, cx);
        } else {
            self.save(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn at(route: Route) -> Place {
        Place { account: 1, route }
    }

    fn repo(name: &str) -> Place {
        at(Route::Repo(name.into()))
    }

    fn routes(tabs: &[Tab]) -> Vec<Place> {
        tabs.iter().map(|t| t.place.clone()).collect()
    }

    #[test]
    fn a_tab_starts_as_the_current_account() {
        let main = Some((7, "ada"));
        assert_eq!(place(&Start::Inbox, main), inbox());
        assert_eq!(place(&Start::Home, main), Place { account: 7, route: Route::Home });
        assert_eq!(place(&Start::PullRequests, main).route, Route::Pulls(MY_PULLS.into()));
        assert_eq!(place(&Start::Profile, main).route, Route::profile("ada"));
        assert_eq!(place(&Start::Repository("acme/rocket".into()), main).route, Route::Repo("acme/rocket".into()));
        // Nobody is signed in yet.
        assert_eq!(place(&Start::Profile, None), inbox());
    }

    #[test]
    fn the_first_tab_moves_only_within_its_own() {
        let rocket = Route::Repo("acme/rocket".into());
        assert!(stays(&rocket, &Route::pull("acme/rocket", 1)));
        assert!(stays(&rocket, &Route::Issues("repo:acme/rocket is:open".into())));
        assert!(!stays(&rocket, &Route::Repo("acme/moon".into())));
        assert!(!stays(&rocket, &Route::Home) && !stays(&rocket, &Route::Pulls(MY_PULLS.into())));
        let mine = Route::Pulls(MY_PULLS.into());
        assert!(stays(&mine, &Route::Pulls("is:closed author:@me".into())));
        assert!(!stays(&mine, &Route::Issues(MY_ISSUES.into())));
        assert!(!stays(&mine, &Route::pull("acme/rocket", 1)));
        assert!(stays(&Route::profile("ada"), &Route::profile("Ada")) && !stays(&Route::profile("ada"), &rocket));
        assert!(!stays(&Route::Home, &rocket) && !stays(&Route::Inbox, &rocket));
    }

    #[test]
    fn a_restart_brings_the_tabs_back_behind_the_chosen_one() {
        let saved = |active| Saved { places: vec![repo("a/a"), inbox(), repo("b/b")], active };
        // The inbox is the first tab again, so the other one goes.
        let (tabs, active) = restored(inbox(), saved(3));
        assert_eq!((tabs, active), (vec![inbox(), repo("a/a"), repo("b/b")], 2));
        assert_eq!(restored(inbox(), saved(2)).1, 0, "it was open");
        let home = at(Route::Home);
        let (tabs, active) = restored(home.clone(), saved(2));
        assert_eq!((tabs, active), (vec![home.clone(), repo("a/a"), inbox(), repo("b/b")], 2));
        // Saved by something that counted differently.
        assert_eq!(restored(home.clone(), saved(9)).1, 0);
        assert_eq!(restored(home.clone(), Saved::default()), (vec![home], 0));
    }

    #[test]
    fn another_first_tab_takes_the_place_of_the_old_one() {
        let new = |places: &[Place]| places.iter().cloned().map(Tab::new).collect::<Vec<_>>();
        let home = at(Route::Home);

        let mut tabs = new(&[inbox(), repo("a/a"), at(Route::Settings(views::AppSettings::General))]);
        assert_eq!(replace(&mut tabs, 2, &inbox(), &home, true), 2, "the settings stay open");
        assert_eq!(routes(&tabs), [home.clone(), repo("a/a"), at(Route::Settings(views::AppSettings::General))]);

        // A tab that shows it already becomes the first.
        let mut tabs = new(&[home.clone(), inbox(), repo("a/a")]);
        assert_eq!(replace(&mut tabs, 1, &home, &inbox(), true), 0);
        assert_eq!(routes(&tabs), [inbox(), repo("a/a")]);

        // The user was reading something there.
        let mut tabs = new(&[at(Route::Issue { repo: "a/a".into(), number: 1 }), repo("b/b")]);
        assert_eq!(replace(&mut tabs, 0, &repo("a/a"), &home, true), 1);
        assert_eq!(routes(&tabs)[..2], [home.clone(), at(Route::Issue { repo: "a/a".into(), number: 1 })]);

        // As another account, with nothing kept of the last one.
        let mut tabs = new(&[at(Route::Issue { repo: "a/a".into(), number: 1 }), repo("b/b")]);
        assert_eq!(replace(&mut tabs, 0, &repo("a/a"), &home, false), 0);
        assert_eq!(routes(&tabs), [home, repo("b/b")]);
    }
}
