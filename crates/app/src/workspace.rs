//! The window: tabs in the title bar, a header like github.com's, and the open page.

use std::{rc::Rc, time::Duration};

use gpui_kit::{component::TitleBar, prelude::*, *};
use serde::{Deserialize, Serialize};
use store::Change;
use sync::Health;
use ui::{
    ActiveLook, ButtonVariants, Disableable, DropdownMenu, Octicon, PopupMenuItem, RecentImages, Sizable, Tooltip,
    color, octicon,
};
use views::{
    ActionsPage, AnyPage, BlamePage, BranchesPage, ClonesPage, CodePage, CodeSearchPage, CommitPage, CommitsPage,
    ComparePage, InboxView, LocalPage, NewIssuePage, NewPullPage, Open, Page, Place, ReleasesPage, Route, RunPage,
    SearchView, SettingsChanged, SettingsPage, SignInView, SignedIn, TagsPage, ThreadPage, avatar, hub,
};

use crate::palette::{Palette, PaletteEvent};

gpui_kit::actions!(
    oxel,
    [
        Quit,
        Hide,
        HideOthers,
        Minimize,
        CloseTab,
        CloseWindow,
        NextTab,
        PreviousTab,
        Back,
        Forward,
        GoToInbox,
        ReopenTab,
        CopyLink,
        OpenInBrowser,
        OpenSettings,
        TogglePalette,
        AddAccount
    ]
);

/// Decoded pictures kept in memory.
const IMAGE_LIMIT: usize = 48 << 20;

pub fn handle_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    // The menus still work with the window closed. With a window, these never get here.
    fn reopen<A: Action>(_: &A, cx: &mut App) {
        come_back(cx, |_, _| {});
    }
    cx.on_action(reopen::<GoToInbox>);
    // Straight to the workspace: an action the window doesn't handle would come back here.
    cx.on_action(|_: &OpenSettings, cx| in_workspace(cx, |this, window, cx| this.go(Route::Settings, window, cx)));
    cx.on_action(|_: &TogglePalette, cx| in_workspace(cx, |this, window, cx| this.toggle_palette(window, cx)));
}

/// The workspace of the window, for actions from outside of it.
struct Shown(WeakEntity<Workspace>);

impl Global for Shown {}

fn in_workspace(cx: &mut App, then: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static) {
    come_back(cx, |window, cx| {
        let shown = cx.try_global::<Shown>().map(|shown| shown.0.clone());
        let _ = shown.map(|shown| shown.update(cx, |this, cx| then(this, window, cx)));
    });
}

/// Brings Oxel to the front, with its window even if that was closed, then does `then` there.
pub fn come_back(cx: &mut App, then: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.activate(true);
    let here = cx.windows().first().copied();
    let opening = here.is_none().then(|| open(cx));
    cx.spawn(async move |cx| {
        let window = match opening {
            Some(opening) => opening.await.ok().map(|(window, _)| window),
            None => here,
        };
        if let Some(window) = window {
            let _ = window.update(cx, |_, window, cx| {
                window.activate_window();
                then(window, cx);
            });
        }
    })
    .detach();
}

struct Tab {
    place: Place,
    /// Built when the tab is first shown, so restoring many tabs costs nothing.
    page: Option<Rc<dyn AnyPage>>,
    _observe: Option<Subscription>,
    back: Vec<Visit>,
    forward: Vec<Visit>,
}

/// A page that was left inside a tab.
struct Visit {
    place: Place,
    page: Option<(Rc<dyn AnyPage>, Option<Subscription>)>,
}

/// Visits remembered per tab, and how many of them keep their page in memory.
const VISITS: usize = 50;
const PAGES_KEPT: usize = 3;

impl Tab {
    fn new(place: Place) -> Self {
        Self { place, page: None, _observe: None, back: vec![], forward: vec![] }
    }

    fn build(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        if self.page.is_none() {
            let (page, observe) = Workspace::build(&self.place, window, cx);
            (self.page, self._observe) = (Some(page), Some(observe));
        }
    }

    fn visit(&mut self, place: Place, page: Option<(Rc<dyn AnyPage>, Option<Subscription>)>) -> Visit {
        let observe = self._observe.take();
        let left = self.page.take().map(|page| (page, observe));
        (self.page, self._observe) = page.map_or((None, None), |(page, observe)| (Some(page), observe));
        Visit { place: std::mem::replace(&mut self.place, place), page: left }
    }

    /// Goes to another place in the same tab.
    fn go(&mut self, place: Place) {
        let left = self.visit(place, None);
        self.remember(left);
    }

    fn remember(&mut self, left: Visit) {
        self.forward.clear();
        self.back.push(left);
        if self.back.len() > VISITS {
            self.back.remove(0);
        }
        let old = self.back.len().saturating_sub(PAGES_KEPT);
        self.back[..old].iter_mut().for_each(|v| v.page = None);
    }

    fn step(&mut self, forward: bool) -> bool {
        let Some(next) = (if forward { &mut self.forward } else { &mut self.back }).pop() else { return false };
        let left = self.visit(next.place, next.page);
        if forward { &mut self.back } else { &mut self.forward }.push(left);
        true
    }
}

/// What comes back after a restart.
#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(deserialize_with = "readable")]
    places: Vec<Place>,
    active: usize,
}

/// Another version may have saved a page this one doesn't know. That costs one tab, not all.
fn readable<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<Place>, D::Error> {
    let places = Vec::<serde_json::Value>::deserialize(from)?;
    Ok(places.into_iter().filter_map(|place| serde_json::from_value(place).ok()).collect())
}

pub struct Workspace {
    /// The first one is always the inbox.
    tabs: Vec<Tab>,
    active: usize,
    closed: Vec<Place>,
    images: Entity<RecentImages>,
    /// Shown instead of the page while signing in.
    sign_in: Option<Entity<SignInView>>,
    /// The user asked for another account, as opposed to having none.
    adding: bool,
    palette: Option<Entity<Palette>>,
    /// Has the keyboard when nothing on the page does, so shortcuts always work.
    focus: FocusHandle,
    measured: bool,
}

pub fn open(cx: &mut App) -> Task<Result<(AnyWindowHandle, Entity<Workspace>)>> {
    let (bounds, display_id) = crate::frame::restore(&hub(cx).read(cx).store, cx);
    let options = WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: Some(size(px(crate::frame::SMALLEST.0), px(crate::frame::SMALLEST.1))),
        titlebar: Some(TitlebarOptions {
            title: Some("Oxel".into()),
            traffic_light_position: Some(point(px(12.), px(13.))),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx)))
}

impl Workspace {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        ui::theme::follow_system(window);
        cx.set_global(Shown(cx.weak_entity()));
        // The focused field went away, for example with its popover.
        cx.on_focus_lost(window, |this, window, cx| {
            let lost = window.focused(cx);
            if let (Some(page), None) = (&this.tabs[this.active].page, &this.sign_in) {
                page.focus(window, cx);
            }
            if window.focused(cx) == lost {
                this.focus.focus(window, cx);
            }
        })
        .detach();
        let hub = hub(cx).clone();
        let store = hub.read(cx).store.clone();
        crate::frame::remember(store.clone(), window, cx);
        let saved: Saved = store.setting("tabs").ok().flatten().unwrap_or_default();
        let inbox = Place { account: 0, route: Route::Inbox };
        let places = std::iter::once(inbox).chain(saved.places.into_iter().filter(|p| p.route != Route::Inbox));
        let mut tabs: Vec<_> = places.map(Tab::new).collect();
        let mut active = saved.active.min(tabs.len() - 1);
        let forced_local = std::env::var_os("OXEL_LOCAL").filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
        if let Some(path) = forced_local.clone() {
            let place = Place { account: 0, route: Route::Local { path } };
            if let Some(ix) = tabs.iter().position(|t| t.place == place) {
                active = ix;
            } else {
                tabs.push(Tab::new(place));
                active = tabs.len() - 1;
            }
        }

        cx.subscribe_in(&hub, window, |this, _, open: &Open, window, cx| {
            if open.replace {
                this.replace_active(open.place.clone(), window, cx);
            } else {
                this.open(open.place.clone(), open.background, window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&hub, window, |this, _, change: &Change, window, cx| match change {
            Change::Accounts => this.accounts_changed(window, cx),
            Change::Status(_) | Change::Image(_) | Change::Inbox(_) => cx.notify(),
            _ => {}
        })
        .detach();
        cx.subscribe_in(&hub, window, |_, hub, _: &SettingsChanged, window, cx| {
            let settings = hub.read(cx).settings.clone();
            ui::theme::apply(crate::look(&settings), window.appearance(), cx);
            cx.notify();
        })
        .detach();
        // "3 minutes ago" has to keep moving.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                if this.update(cx, |_, cx| cx.refresh_windows()).is_err() {
                    return;
                }
            }
        })
        .detach();

        let images = cx.new(|_| RecentImages::new(IMAGE_LIMIT));
        let mut this = Self {
            tabs,
            active,
            closed: vec![],
            images,
            sign_in: None,
            adding: false,
            palette: None,
            focus: cx.focus_handle(),
            measured: false,
        };
        if forced_local.is_none() {
            this.accounts_changed(window, cx);
        }
        this.show(active, window, cx);
        // The inbox tab counts what's unread, also before it's opened. After the first frame.
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.tabs[0].build(window, cx);
                cx.notify();
            });
        })
        .detach();
        this
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            self.show(self.active, window, cx);
            return;
        }
        let palette = cx.new(|cx| Palette::new(window, cx));
        cx.subscribe_in(&palette, window, |this, _, event: &PaletteEvent, window, cx| {
            this.palette = None;
            this.show(this.active, window, cx);
            match event {
                PaletteEvent::Close => {}
                PaletteEvent::Go(route) => this.go(route.clone(), window, cx),
                PaletteEvent::Run(action) => window.dispatch_action(action.boxed_clone(), cx),
            }
        })
        .detach();
        palette.update(cx, |palette, cx| palette.focus(window, cx));
        self.palette = Some(palette);
        cx.notify();
    }

    /// Opens a page as the current account.
    fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        let account = match route {
            Route::Inbox | Route::Settings | Route::Clones | Route::Local { .. } => 0,
            _ => hub(cx).read(cx).main_account().map_or(0, |a| a.id),
        };
        self.open(Place { account, route }, false, window, cx);
    }

    fn accounts_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let accounts = hub(cx).read(cx).accounts.clone();
        match (&self.sign_in, accounts.is_empty()) {
            (None, true) => self.start_sign_in(window, cx),
            // Not asked for: it was only there because no account was.
            (Some(_), false) if !self.adding => {
                self.sign_in = None;
                self.show(self.active, window, cx);
            }
            _ => {}
        }
        let mut i = 0;
        while i < self.tabs.len() {
            let account = self.tabs[i].place.account;
            if i > 0 && account != 0 && !accounts.iter().any(|a| a.id == account) {
                self.close(i, window, cx);
            } else {
                i += 1;
            }
        }
        cx.notify();
    }

    fn start_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(SignInView::new);
        cx.subscribe_in(&view, window, |this, _, _: &SignedIn, window, cx| {
            this.sign_in = None;
            this.show(0, window, cx);
        })
        .detach();
        self.sign_in = Some(view);
        self.adding = !hub(cx).read(cx).accounts.is_empty();
        cx.notify();
    }

    // Tabs

    fn build(place: &Place, window: &mut Window, cx: &mut Context<Self>) -> (Rc<dyn AnyPage>, Subscription) {
        fn wrap<V: Page>(page: Entity<V>, cx: &mut Context<Workspace>) -> (Rc<dyn AnyPage>, Subscription) {
            let observe = cx.observe(&page, |this, _, cx| this.follow(cx));
            (Rc::new(page), observe)
        }
        match &place.route {
            Route::Settings => wrap(cx.new(|cx| SettingsPage::new(window, cx)), cx),
            Route::Pull { repo, number } => {
                wrap(cx.new(|cx| ThreadPage::new(place.account, repo.clone(), *number, true, window, cx)), cx)
            }
            Route::Issue { repo, number } => {
                wrap(cx.new(|cx| ThreadPage::new(place.account, repo.clone(), *number, false, window, cx)), cx)
            }
            Route::NewIssue(repo) => wrap(cx.new(|cx| NewIssuePage::new(place.account, repo.clone(), window, cx)), cx),
            Route::NewPull { repo, range } => {
                wrap(cx.new(|cx| NewPullPage::new(place.account, repo.clone(), range.clone(), window, cx)), cx)
            }
            Route::Pulls(query) => {
                wrap(cx.new(|cx| SearchView::new(place.account, query.clone(), true, window, cx)), cx)
            }
            Route::Issues(query) => {
                wrap(cx.new(|cx| SearchView::new(place.account, query.clone(), false, window, cx)), cx)
            }
            Route::Repo(repo) => wrap(
                cx.new(|cx| CodePage::new(place.account, repo.clone(), String::new(), String::new(), None, window, cx)),
                cx,
            ),
            Route::Code { repo, rev, path } => {
                let (repo, rev, path) = (repo.clone(), rev.clone(), path.clone());
                wrap(cx.new(|cx| CodePage::new(place.account, repo, rev, path, None, window, cx)), cx)
            }
            Route::Lines { repo, rev, path, from, to } => {
                let (repo, rev, path, lines) = (repo.clone(), rev.clone(), path.clone(), Some((*from, *to)));
                wrap(cx.new(|cx| CodePage::new(place.account, repo, rev, path, lines, window, cx)), cx)
            }
            Route::Blame { repo, rev, path } => {
                wrap(cx.new(|cx| BlamePage::new(place.account, repo.clone(), rev.clone(), path.clone(), cx)), cx)
            }
            Route::Commits { repo, rev, path } => {
                wrap(cx.new(|cx| CommitsPage::new(place.account, repo.clone(), rev.clone(), path.clone(), cx)), cx)
            }
            Route::Commit { repo, sha } => {
                wrap(cx.new(|cx| CommitPage::new(place.account, repo.clone(), sha.clone(), cx)), cx)
            }
            Route::Branches(repo) => wrap(cx.new(|cx| BranchesPage::new(place.account, repo.clone(), window, cx)), cx),
            Route::Tags(repo) => wrap(cx.new(|cx| TagsPage::new(place.account, repo.clone(), window, cx)), cx),
            Route::Releases(repo) => wrap(cx.new(|cx| ReleasesPage::new(place.account, repo.clone(), cx)), cx),
            Route::Compare { repo, range } => {
                wrap(cx.new(|cx| ComparePage::new(place.account, repo.clone(), range.clone(), cx)), cx)
            }
            Route::CodeSearch { repo, query } => {
                wrap(cx.new(|cx| CodeSearchPage::new(place.account, repo.clone(), query.clone(), window, cx)), cx)
            }
            Route::Actions { repo, workflow, query } => {
                let (repo, workflow, query) = (repo.clone(), workflow.clone(), query.clone());
                wrap(cx.new(|cx| ActionsPage::new(place.account, repo, workflow, query, window, cx)), cx)
            }
            Route::Run { repo, id, attempt, job } => {
                wrap(cx.new(|cx| RunPage::new(place.account, repo.clone(), *id, *attempt, *job, window, cx)), cx)
            }
            Route::Clones => wrap(cx.new(|cx| ClonesPage::new(window, cx)), cx),
            Route::Local { path } => wrap(cx.new(|cx| LocalPage::new(path.clone(), window, cx)), cx),
            Route::Inbox => wrap(cx.new(|cx| InboxView::new(window, cx)), cx),
        }
    }

    /// A page can move in place, for example to other search results.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let mut moved = None;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if let Some(route) = tab.page.as_ref().and_then(|p| p.route(cx)).filter(|r| *r != tab.place.route) {
                let old = std::mem::replace(&mut tab.place.route, route);
                // A branch name with slashes is worked out later, at the same address.
                if old.url() != tab.place.route.url() {
                    let place = Place { account: tab.place.account, route: old };
                    tab.remember(Visit { place, page: None });
                }
                moved = Some(i);
            }
        }
        if let Some(moved) = moved {
            // It may have moved to where another tab already is.
            let same = |i: usize| i > 0 && i != moved && self.tabs[i].place == self.tabs[moved].place;
            if let Some(other) = (0..self.tabs.len()).find(|&i| same(i)) {
                self.tabs.remove(other);
                self.active = if self.active == other { moved } else { self.active };
                self.active -= usize::from(self.active > other);
            }
            self.save(cx);
        }
        cx.notify();
    }

    /// For `tools/measure.py`: shows every open tab once and prints how long each took to draw.
    fn tour(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            for index in 1.. {
                cx.background_executor().timer(Duration::from_millis(1200)).await;
                let more = this.update_in(cx, |this, window, cx| {
                    if index >= this.tabs.len() {
                        return false;
                    }
                    let start = std::time::Instant::now();
                    this.show(index, window, cx);
                    // The first of these runs before the page is drawn, the second after.
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |_, _| {
                            println!("tab {index} after {} ms", start.elapsed().as_millis())
                        });
                    });
                    true
                });
                if !more.unwrap_or(false) {
                    println!("tabs done");
                    return;
                }
            }
        })
        .detach();
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index.min(self.tabs.len() - 1);
        let tab = &mut self.tabs[self.active];
        tab.build(window, cx);
        if let Some(page) = &tab.page {
            page.focus(window, cx);
        }
        self.save(cx);
        cx.notify();
    }

    fn open(&mut self, place: Place, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Browsing one repository stays in its tab. Issues and pull requests get their own.
        let here = &mut self.tabs[self.active];
        let same_repo = here.place.route.browses().is_some_and(|repo| place.route.browses() == Some(repo));
        if same_repo && !background && here.place.account == place.account {
            if here.place != place {
                here.go(place);
            }
            self.show(self.active, window, cx);
            return;
        }
        let existing = self.tabs.iter().position(|t| t.place == place);
        let index = existing.unwrap_or_else(|| {
            // Next to where it came from, like a browser.
            let at = if background { self.tabs.len() } else { self.active + 1 };
            self.tabs.insert(at, Tab::new(place));
            at
        });
        if background {
            self.save(cx);
            cx.notify();
        } else {
            self.show(index, window, cx);
        }
    }

    fn replace_active(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if self.active == 0 {
            self.open(place, false, window, cx);
            return;
        }
        if let Some(existing) = self.tabs.iter().position(|t| t.place == place)
            && existing != self.active
        {
            let active = self.active;
            self.tabs.remove(active);
            let target = if existing > active { existing - 1 } else { existing };
            self.show(target, window, cx);
            return;
        }
        let tab = &mut self.tabs[self.active];
        *tab = Tab::new(place);
        self.show(self.active, window, cx);
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs[self.active].step(forward) {
            self.show(self.active, window, cx);
        }
    }

    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // The inbox stays, but closing the last tab closes the window, as everywhere on a Mac.
        if index == 0 && self.tabs.len() == 1 {
            window.remove_window();
        }
        if index == 0 || index >= self.tabs.len() {
            return;
        }
        self.closed.push(self.tabs.remove(index).place);
        if self.active >= index {
            self.show(self.active - 1, window, cx);
        } else {
            self.save(cx);
            cx.notify();
        }
    }

    fn cycle(&mut self, by: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.show((self.active + by) % self.tabs.len(), window, cx);
    }

    fn save(&self, cx: &App) {
        let places = self.tabs.iter().skip(1).map(|t| t.place.clone()).collect();
        let _ = hub(cx).read(cx).store.set_setting("tabs", &Saved { places, active: self.active });
    }

    // Drawing

    fn tab(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let tab = &self.tabs[index];
        let active = index == self.active;
        let title = tab.page.as_ref().map_or_else(|| tab.place.route.title().into(), |page| page.title(cx));
        let (icon, tint) = tab.page.as_ref().map_or((tab.place.route.icon(), p.fg_muted), |page| page.icon(cx));
        let group = SharedString::from(format!("tab-{index}"));
        let tip = title.clone();
        div()
            .id(("tab", index))
            .group(group.clone())
            .role(Role::Tab)
            .aria_label(title.clone())
            .aria_selected(active)
            .h_full()
            .max_w(px(220.))
            .min_w(px(if index == 0 { 0. } else { 72. }))
            .flex_shrink(1.)
            .pl(px(12.))
            .pr(px(if index == 0 { 12. } else { 6. }))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .border_l_1()
            .border_r_1()
            .border_color(transparent_black())
            .text_color(color(if active { p.fg_default } else { p.fg_muted }))
            .map(|d| match active {
                true => d.bg(color(p.bg_default)).border_color(color(p.border_default)),
                false => d.hover(|s| s.bg(color(p.control_transparent_bg_hover))),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.show(index, window, cx);
                }),
            )
            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _, window, cx| this.close(index, window, cx)))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(octicon(icon, tint))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(index > 0, |d| {
                d.child(
                    div()
                        .id("close")
                        .role(Role::Button)
                        .aria_label("Close tab")
                        .size(px(20.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .when(!active, |d| d.invisible().group_hover(group, |s| s.visible()))
                        .hover(|s| s.bg(color(p.control_transparent_bg_active)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| this.close(index, window, cx)))
                        .child(octicon(Octicon::X, p.fg_muted).size(px(12.))),
                )
            })
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let tabs: Vec<_> = if self.sign_in.is_some() {
            vec![]
        } else {
            (0..self.tabs.len()).map(|i| self.tab(i, cx).into_any_element()).collect()
        };
        TitleBar::new().h(px(40.)).bg(color(p.bg_inset)).border_color(color(p.border_default)).child(
            div().id("tabs").role(Role::TabList).h_full().flex_1().min_w_0().flex().items_center().children(tabs),
        )
    }

    /// One line about the connection, only when there is something to say.
    fn trouble(&self, cx: &App) -> Option<(Octicon, u32, String)> {
        let p = cx.palette();
        let hub = hub(cx).read(cx);
        hub.accounts.iter().find_map(|a| {
            let status = hub.engine.status(a.id);
            let text = match status.health {
                Health::Starting | Health::Fine => return None,
                Health::Offline => {
                    return Some((Octicon::CloudOffline, p.fg_muted, "Offline. Showing what's saved".into()));
                }
                Health::RateLimited { until } => {
                    let minutes = until.saturating_sub(store::now()).div_ceil(60);
                    format!("GitHub's hourly limit is used up. Back in {minutes} min")
                }
                Health::SignedOut => format!("{} is signed out. Sign in again from the account menu", a.login),
                Health::Trouble(why) => format!("Couldn't sync: {why}"),
            };
            Some((Octicon::Alert, p.fg_attention, text))
        })
    }

    fn header_link(
        &self,
        id: &'static str,
        tip: &'static str,
        route: Route,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = cx.palette();
        let icon = route.icon();
        div()
            .id(id)
            .role(Role::Link)
            .aria_label(tip)
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.go(route.clone(), window, cx)))
            .child(octicon(icon, p.fg_muted))
    }

    /// The back and forward buttons, once there is somewhere to go.
    fn steps(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let tab = &self.tabs[self.active];
        let (back, forward) = (tab.back.is_empty(), tab.forward.is_empty());
        let button =
            |id, icon, tip, off: bool| ui::Button::new(id).ghost().small().icon(icon).tooltip(tip).disabled(off);
        (!back || !forward).then(|| {
            div()
                .flex()
                .child(
                    button("back", Octicon::ArrowLeft, "Back", back)
                        .on_click(cx.listener(|this, _, window, cx| this.step(false, window, cx))),
                )
                .child(
                    button("forward", Octicon::ArrowRight, "Forward", forward)
                        .on_click(cx.listener(|this, _, window, cx| this.step(true, window, cx))),
                )
        })
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let hub_ref = hub(cx).read(cx);
        let scope = hub_ref.scope;
        let accounts = hub_ref.accounts.clone();
        let main = hub_ref.main_account().cloned();
        let title = self.tabs[self.active].page.as_ref().map(|page| page.heading(cx)).unwrap_or_default();
        let view = cx.entity();
        let picture = match &main {
            Some(a) => avatar(a.id, &a.avatar_url, 28., cx),
            None => div().size(px(28.)).into_any_element(),
        };
        let name = main.as_ref().map(|a| a.login.clone()).unwrap_or_default();
        div()
            .h(px(56.))
            .flex_none()
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .bg(color(p.bg_default))
            .border_b_1()
            .border_color(color(p.border_default))
            .children(self.steps(cx))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(self.trouble(cx).map(|(icon, tint, text)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(octicon(icon, tint))
                    .child(text)
            }))
            .children(hub(cx).read(cx).update().map(|version| {
                ui::Button::new("update")
                    .small()
                    .icon(Octicon::Download)
                    .label(format!("Oxel {version} is out"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go(Route::Releases(views::updates::HOME.into()), window, cx);
                    }))
            }))
            .child(
                div()
                    .id("search")
                    .role(Role::Button)
                    .aria_label("Search or jump to")
                    .w(px(260.))
                    .h(px(32.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .text_size(px(13.))
                    .text_color(color(p.fg_muted))
                    .cursor_pointer()
                    .hover(|s| s.border_color(color(p.border_emphasis)))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx)))
                    .child(octicon(Octicon::Search, p.fg_muted))
                    .child(div().flex_1().child("Search or jump to"))
                    .child(div().text_size(px(12.)).child("⌘K")),
            )
            .child(self.header_link("clones", "Local repositories", Route::Clones, cx))
            .child(self.header_link("pulls", "My pull requests", Route::Pulls(views::MY_PULLS.into()), cx))
            .child(self.header_link("issues", "Issues assigned to me", Route::Issues(views::MY_ISSUES.into()), cx))
            .child(
                ui::Button::new("account")
                    .accessibility_label(format!("Account: {name}"))
                    .ghost()
                    .size(px(32.))
                    .p_0()
                    .rounded(px(999.))
                    .child(picture)
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = menu.min_w(px(240.));
                        if accounts.len() > 1 {
                            menu = menu.item(
                                PopupMenuItem::new("All accounts")
                                    .checked(scope.is_none())
                                    .on_click(|_, _, cx| set_scope(None, cx)),
                            );
                        }
                        for a in &accounts {
                            let id = a.id;
                            menu = menu.item(
                                PopupMenuItem::new(a.login.clone())
                                    .checked(scope == Some(id) || accounts.len() == 1)
                                    .on_click(move |_, _, cx| set_scope(Some(id), cx)),
                            );
                        }
                        let add = view.clone();
                        menu =
                            menu.separator().item(PopupMenuItem::new("Add account…").icon(Octicon::Plus).on_click(
                                move |_, window, cx| add.update(cx, |this, cx| this.start_sign_in(window, cx)),
                            ));
                        for a in &accounts {
                            let (id, login) = (a.id, a.login.clone());
                            menu = menu.item(
                                PopupMenuItem::new(format!("Sign out of {login}…"))
                                    .icon(Octicon::SignOut)
                                    .on_click(move |_, window, cx| confirm_sign_out(id, &login, window, cx)),
                            );
                        }
                        menu
                    }),
            )
    }
}

fn route_url(route: &Route, cx: &App) -> String {
    if let Route::Local { path } = route
        && let Some(repo) = hub(cx).read(cx).clone_at(path).and_then(|c| c.github.as_deref())
    {
        return format!("https://github.com/{repo}");
    }
    route.url()
}

fn set_scope(scope: Option<u64>, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| {
        hub.scope = scope;
        cx.emit(Change::Accounts);
    });
}

fn confirm_sign_out(account: u64, login: &str, window: &mut Window, cx: &mut App) {
    use ui::WindowExt;
    let title = format!("Sign out of {login}?");
    window.open_alert_dialog(cx, move |dialog, _, _| {
        dialog
            .title(title.clone())
            .description("This deletes everything Oxel saved for this account on this Mac. Nothing changes on GitHub.")
            .show_cancel(true)
            .ok_text("Sign out")
            .on_ok(move |_, _, cx| {
                hub(cx).read(cx).engine.clone().sign_out(account);
                true
            })
    });
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.measured, true) && std::env::var_os("OXEL_TIMING").is_some() {
            let threads = hub(cx).read(cx).store.inbox(None).map_or(0, |t| t.len());
            window.on_next_frame(move |_, _| {
                println!("first frame after {:.0} ms with {threads} threads", crate::since_launch());
            });
            if std::env::var("OXEL_TIMING").is_ok_and(|v| v == "tabs") {
                Self::tour(window, cx);
            }
        }
        let p = cx.palette();
        let look = cx.look().clone();
        let content = match &self.sign_in {
            Some(view) => div()
                .relative()
                .size_full()
                .child(view.clone())
                .when(!hub(cx).read(cx).accounts.is_empty(), |d| {
                    d.child(div().absolute().top(px(16.)).right(px(16.)).child(
                        ui::Button::new("cancel").label("Cancel").on_click(cx.listener(|this, _, window, cx| {
                            this.sign_in = None;
                            this.show(this.active, window, cx);
                        })),
                    ))
                })
                .into_any_element(),
            None => div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.header(cx))
                .child(div().flex_1().min_h_0().children(self.tabs[self.active].page.as_ref().map(|page| page.view())))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Oxel")
            .track_focus(&self.focus)
            .bg(color(p.bg_default))
            .text_color(color(p.fg_default))
            .font_family(look.ui_font)
            .text_size(look.text_size)
            .line_height(relative(1.5))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close(this.active, window, cx)))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.cycle(this.tabs.len() - 1, window, cx)))
            .on_action(cx.listener(|this, _: &Back, window, cx| this.step(false, window, cx)))
            .on_action(cx.listener(|this, _: &Forward, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &GoToInbox, window, cx| this.show(0, window, cx)))
            .on_action(cx.listener(|this, _: &ReopenTab, window, cx| {
                if let Some(place) = this.closed.pop() {
                    this.open(place, false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.go(Route::Settings, window, cx)))
            .on_action(cx.listener(|this, _: &AddAccount, window, cx| this.start_sign_in(window, cx)))
            .on_action(cx.listener(|this, _: &TogglePalette, window, cx| this.toggle_palette(window, cx)))
            .on_action(cx.listener(|this, _: &CopyLink, _, cx| {
                let url = route_url(&this.tabs[this.active].place.route, cx);
                cx.write_to_clipboard(ClipboardItem::new_string(url));
            }))
            .on_action(cx.listener(|this, _: &OpenInBrowser, _, cx| {
                cx.open_url(&route_url(&this.tabs[this.active].place.route, cx));
            }))
            .child(self.title_bar(cx))
            .child(image_cache(self.images.clone()).flex_1().min_h_0().w_full().child(content))
            .children(self.palette.clone().map(|palette| {
                deferred(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(color(p.overlay_backdrop_bg))
                        .flex()
                        .justify_center()
                        .child(div().mt(px(96.)).child(palette)),
                )
                .with_priority(1)
            }))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn an_unknown_page_costs_only_its_own_tab() {
        let saved = r#"{"places": [
            {"account": 1, "route": {"Repo": "acme/rocket"}},
            {"account": 1, "route": {"Hologram": "acme/rocket"}},
            {"account": 1, "route": "Clones"}
        ], "active": 2}"#;
        let saved: Saved = serde_json::from_str(saved).unwrap();
        let routes: Vec<_> = saved.places.into_iter().map(|p| p.route).collect();
        assert_eq!(routes, [Route::Repo("acme/rocket".into()), Route::Clones]);
    }
}
