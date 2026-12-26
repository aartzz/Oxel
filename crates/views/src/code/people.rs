//! Who starred a repository, and who watches it.

use std::{ops::Range, rc::Rc};

use github::models::User;
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, code as wants, code::PEOPLE_PER_PAGE};
use ui::{ActiveLook, Button, Octicon, Scrollbar, color};

use super::{Refresh, page_heading, state_box};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, has_profile, hstack, leads_to, list_box, page_column, strong},
    cards::{self, Subject},
    hub, picture,
};

const ROW: f32 = 56.;
const FRESH: u64 = 5 * 60;

pub struct PeoplePage {
    account: u64,
    repo: String,
    /// Those who watch, not those who gave a star.
    watching: bool,
    pages: u64,
    people: Vec<User>,
    /// The last page was full, so there may be another.
    more: bool,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl PeoplePage {
    pub fn new(account: u64, repo: String, watching: bool, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key)
                if *account == this.account && (1..=this.pages).any(|n| this.page(n).key() == *key) =>
            {
                this.reload(cx);
            }
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            watching,
            pages: 1,
            people: vec![],
            more: false,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(FRESH, cx);
        this
    }

    fn page(&self, n: u64) -> Want {
        if self.watching { wants::watchers(&self.repo, n) } else { wants::stargazers(&self.repo, n) }
    }

    fn place(&self) -> Route {
        let repo = self.repo.clone();
        if self.watching { Route::Watchers(repo) } else { Route::Stargazers(repo) }
    }

    fn ask(&self, max_age: u64, cx: &App) {
        let engine = &hub(cx).read(cx).engine;
        for n in 1..=self.pages {
            engine.want(self.account, self.page(n), Priority::Now, max_age);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let pages = (1..=self.pages).map_while(|n| hub.saved::<Vec<User>>(self.account, &self.page(n)));
        let pages: Vec<_> = pages.collect();
        self.more = pages.last().is_some_and(|page| page.len() == PEOPLE_PER_PAGE);
        self.people = pages.iter().flat_map(|page| page.iter().cloned()).collect();
        cx.notify();
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(user) = self.people.get(i) else {
            let loading = hub(cx).read(cx).engine.page_state(self.account, &self.page(self.pages).key()).loading;
            let button = Button::new("more-people").label("Show more").loading(loading);
            let button = button.on_click(cx.listener(|this, _, _, cx| {
                this.pages += 1;
                this.ask(FRESH, cx);
                this.reload(cx);
            }));
            let line = hstack(0.).w_full().h(px(ROW)).justify_center().border_t_1().border_color(color(p.border_muted));
            return line.child(button).into_any_element();
        };
        let name = strong(user.login.clone()).truncate();
        let name = if has_profile(&user.login) {
            cards::pointed(name, self.account, Subject::Person { login: user.login.clone() })
        } else {
            name
        };
        let row = hstack(12.).id(i).aria_label(user.login.clone());
        leads_to(row, self.account, Route::profile(&user.login))
            .w_full()
            .h(px(ROW))
            .px(px(16.))
            .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .child(picture(self.account, &user.avatar_url, 32., 16., cx))
            .child(name)
            .into_any_element()
    }
}

impl Focusable for PeoplePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for PeoplePage {
    fn title(&self, _: &App) -> SharedString {
        self.place().title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · {}", self.repo.replace('/', " / "), if self.watching { "Watchers" } else { "Stargazers" }).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (self.place().icon(), cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.place())
    }
}

impl Render for PeoplePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let (title, about, nobody) = if self.watching {
            ("Watchers", "People who hear about everything here", "Nobody watches this yet.")
        } else {
            ("Stargazers", "People who starred this repository", "Nobody has starred this yet.")
        };
        let list = if self.people.is_empty() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.page(1).key());
            let view = cx.weak_entity();
            let retry = move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            };
            list_box(EMPTY_LIST, p).flex().child(state_box(self.account, &state, nobody, Rc::new(retry), cx))
        } else {
            let lines = self.people.len() + usize::from(self.more);
            let rows = uniform_list(
                "people",
                lines,
                cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.row(i, cx)).collect()),
            );
            list_box(ROW * lines as f32, p)
                .relative()
                .child(rows.track_scroll(&self.scroll).size_full())
                .child(Scrollbar::vertical(&self.scroll))
        };
        div()
            .id("people-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(page_heading(title, about, window, cx))
            .child(page_column(window).flex_1().min_h_0().pb(px(24.)).flex().flex_col().child(list))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::testing, *};

    #[gpui_kit::test]
    fn a_full_page_may_have_another(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let save = |want: Want, people: usize, cx: &mut TestAppContext| {
            let people: Vec<_> = (0..people).map(|i| serde_json::json!({ "login": format!("p{i}") })).collect();
            let body = serde_json::to_string(&people).unwrap();
            cx.update(|cx| hub(cx).read(cx).store.save_page(1, &want.key(), &body, None, None).unwrap());
        };
        save(wants::stargazers("acme/rocket", 1), PEOPLE_PER_PAGE, cx);
        save(wants::stargazers("acme/rocket", 2), 3, cx);
        save(wants::watchers("acme/rocket", 1), 2, cx);
        let stars = cx.add_window(|_, cx| PeoplePage::new(1, "acme/rocket".into(), false, cx));
        stars
            .update(cx, |page, _, cx| {
                assert_eq!((page.people.len(), page.more), (PEOPLE_PER_PAGE, true));
                page.pages = 2;
                page.reload(cx);
                assert_eq!((page.people.len(), page.more), (PEOPLE_PER_PAGE + 3, false));
            })
            .unwrap();
        let watchers = cx.add_window(|_, cx| PeoplePage::new(1, "acme/rocket".into(), true, cx));
        watchers.update(cx, |page, _, _| assert_eq!((page.people.len(), page.more), (2, false))).unwrap();
    }
}
