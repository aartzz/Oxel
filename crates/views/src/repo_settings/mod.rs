//! The tab "Settings" of a repository, for people who administer it.
//!
//! A page is one module here and one line in [`PAGES`]. Its rows come from `form`, so that all of
//! them save, wait and fail in the same way. What can't be taken back is in `danger`.

mod access;
mod actions;
mod autolinks;
mod danger;
mod delivery;
mod direct;
mod environments;
mod events;
mod form;
mod general;
mod keys;
mod limits;
mod older;
mod pages;
mod properties;
mod rules;
mod ruleset;
mod runners;
mod secrets;
mod values;
mod webhooks;

pub(crate) use rules::in_words;

use github::models::Repository;
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, code};
use ui::{ActiveLook, Octicon, color};

use crate::{
    Gap, Page, Route,
    bits::{hstack, page_column, vstack},
    code::{Refresh, page_heading},
    hub,
    insights::{Entry, Part, Refresher, beside, made},
    outside,
    repos::small_note,
    route::SettingsTab,
};

/// Someone who changes settings wants to see them as they are.
const FRESH: u64 = 30;

type Made = (AnyView, Refresher);
type Make = fn(u64, String, &mut Window, &mut Context<RepoSettingsPage>) -> Made;

struct Entrance {
    tab: SettingsTab,
    icon: Octicon,
    make: Make,
}

const PAGES: &[Entrance] = &[
    Entrance {
        tab: SettingsTab::General,
        icon: Octicon::Gear,
        make: |account, repo, window, cx| made(cx.new(|cx| general::General::new(account, repo, window, cx))),
    },
    Entrance {
        tab: SettingsTab::Access,
        icon: Octicon::People,
        make: |account, repo, window, cx| made(cx.new(|cx| access::Access::new(account, repo, window, cx))),
    },
    Entrance {
        tab: SettingsTab::Limits,
        icon: Octicon::CommentDiscussion,
        make: |account, repo, _, cx| made(cx.new(|cx| limits::Limits::new(account, repo, cx))),
    },
    Entrance {
        tab: SettingsTab::Rules,
        icon: Octicon::Law,
        make: |account, repo, _, cx| made(cx.new(|cx| rules::Rules::new(account, repo, cx))),
    },
    Entrance {
        tab: SettingsTab::Branches,
        icon: Octicon::GitBranch,
        make: |account, repo, _, cx| made(cx.new(|cx| older::Older::new(account, repo, cx))),
    },
    Entrance {
        tab: SettingsTab::Secrets,
        icon: Octicon::KeyAsterisk,
        make: |account, repo, _, cx| made(cx.new(|cx| secrets::Secrets::new(account, repo, cx))),
    },
    Entrance {
        tab: SettingsTab::Environments,
        icon: Octicon::Server,
        make: |account, repo, window, cx| made(cx.new(|cx| environments::Environments::new(account, repo, window, cx))),
    },
    Entrance {
        tab: SettingsTab::Webhooks,
        icon: Octicon::Webhook,
        make: |account, repo, _, cx| made(cx.new(|cx| webhooks::Webhooks::new(account, repo, cx))),
    },
    Entrance {
        tab: SettingsTab::Keys,
        icon: Octicon::Key,
        make: |account, repo, window, cx| made(cx.new(|cx| keys::Keys::new(account, repo, window, cx))),
    },
    Entrance {
        tab: SettingsTab::Actions,
        icon: Octicon::Play,
        make: |account, repo, window, cx| made(cx.new(|cx| actions::Actions::new(account, repo, window, cx))),
    },
    Entrance {
        tab: SettingsTab::Runners,
        icon: Octicon::Server,
        make: |account, repo, _, cx| made(cx.new(|cx| runners::Runners::new(account, repo, cx))),
    },
    Entrance {
        tab: SettingsTab::Pages,
        icon: Octicon::Browser,
        make: |account, repo, window, cx| made(cx.new(|cx| pages::Pages::new(account, repo, window, cx))),
    },
    Entrance {
        tab: SettingsTab::Autolinks,
        icon: Octicon::Link,
        make: |account, repo, window, cx| made(cx.new(|cx| autolinks::Autolinks::new(account, repo, window, cx))),
    },
    Entrance {
        tab: SettingsTab::Properties,
        icon: Octicon::Tag,
        make: |account, repo, _, cx| made(cx.new(|cx| properties::Properties::new(account, repo, cx))),
    },
];

/// Asks for what a part shows since it shows something else.
fn ask_now<P: Part>(part: &P, cx: &App) {
    let engine = &hub(cx).read(cx).engine;
    for want in part.wants(cx) {
        engine.want(part.account(), want, Priority::Now, FRESH);
    }
}

/// The repository, once GitHub said what it's like.
fn meta(account: u64, repo: &str, cx: &App) -> Option<std::rc::Rc<Repository>> {
    hub(cx).read(cx).saved::<Repository>(account, &code::repository(repo))
}

pub struct RepoSettingsPage {
    account: u64,
    repo: String,
    tab: SettingsTab,
    /// The page of one thing below the tab, such as a ruleset.
    one: Option<Route>,
    part: AnyView,
    refresh: Refresher,
    focus: FocusHandle,
}

impl RepoSettingsPage {
    pub fn new(account: u64, repo: String, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let entrance = PAGES.iter().find(|page| page.tab == tab).unwrap_or(&PAGES[0]);
        let made = (entrance.make)(account, repo.clone(), window, cx);
        Self::with(account, repo, tab, None, made, cx)
    }

    /// One ruleset, or a new one.
    pub fn ruleset(account: u64, repo: String, id: Option<u64>, cx: &mut Context<Self>) -> Self {
        let made = made(cx.new(|cx| ruleset::Ruleset::new(account, repo.clone(), id, cx)));
        let one = Route::Ruleset { repo: repo.clone(), id };
        Self::with(account, repo, SettingsTab::Rules, Some(one), made, cx)
    }

    /// One environment.
    pub fn environment(account: u64, repo: String, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let made = made(cx.new(|cx| environments::Environment::new(account, repo.clone(), id, window, cx)));
        let one = Route::Environment { repo: repo.clone(), id };
        Self::with(account, repo, SettingsTab::Environments, Some(one), made, cx)
    }

    /// One webhook, or a new one.
    pub fn webhook(account: u64, repo: String, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let made = made(cx.new(|cx| webhooks::Webhook::new(account, repo.clone(), id, window, cx)));
        let one = Route::Webhook { repo: repo.clone(), id };
        Self::with(account, repo, SettingsTab::Webhooks, Some(one), made, cx)
    }

    fn with(
        account: u64,
        repo: String,
        tab: SettingsTab,
        one: Option<Route>,
        (part, refresh): Made,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Page(account, key) if *account == this.account
                && *key == code::repository(&this.repo).key())
            {
                cx.notify();
            }
        })
        .detach();
        hub(cx).read(cx).engine.want(account, code::repository(&repo), Priority::Now, FRESH);
        Self { account, repo, tab, one, part, refresh, focus: cx.focus_handle() }
    }

    fn place(&self) -> Route {
        let tab = || Route::RepoSettings { repo: self.repo.clone(), page: self.tab };
        self.one.clone().unwrap_or_else(tab)
    }
}

impl Focusable for RepoSettingsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for RepoSettingsPage {
    fn title(&self, _: &App) -> SharedString {
        self.place().title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · {}", self.repo.replace('/', " / "), self.tab.name()).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Gear, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.place())
    }
}

impl Render for RepoSettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = PAGES.iter().map(|page| Entry {
            name: page.tab.name(),
            icon: page.icon,
            count: None,
            active: page.tab == self.tab,
            route: Route::RepoSettings { repo: self.repo.clone(), page: page.tab },
        });
        let entries = entries.collect();
        // Rules concern everyone who pushes, so everyone may read them. A new one is for admins.
        let readable = self.tab == SettingsTab::Rules && !matches!(self.one, Some(Route::Ruleset { id: None, .. }));
        let reader = meta(self.account, &self.repo, cx).is_some_and(|meta| !meta.permissions.admin);
        let refused = !readable && reader;
        let body = if refused {
            let words = "Only people who administer this repository can change its settings.";
            vstack(0.).child(small_note(words, cx)).into_any_element()
        } else {
            self.part.clone().into_any_element()
        };
        let url = format!("https://github.com/{}/settings", self.repo);
        let more = outside("more-settings", "Other settings", Gap::RepoSettings, url).small();
        let more = hstack(8.).flex_none().child(small_note("Apps are on github.com.", cx)).child(more);
        let page = div()
            .id("repo-settings-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh.clone()(cx)));
        if readable && reader {
            // The other pages are nothing for them.
            let body = page_column(window).flex_1().min_h_0().child(body);
            return page.child(page_heading("Rules", "", window, cx)).child(body);
        }
        page.child(page_heading("Settings", self.tab.name(), window, cx))
            .child(crate::bits::page_row(window, more).flex_none().pb(px(12.)))
            .child(beside(self.account, entries, body, window, cx))
    }
}
