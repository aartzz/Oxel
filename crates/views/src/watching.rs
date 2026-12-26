//! The repositories whose news arrive, and how much of it. Which level each has is in `change`.

mod change;

use gpui_kit::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use store::{Change, OutboxEntry};
use sync::{
    Priority, Watching,
    watching::{Watched, mine},
};
use ui::{
    ActiveLook, Button, Checkbox, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem,
    Scrollbar, color, octicon,
};

use crate::{
    Gap, Page, Route, avatar,
    bits::{EMPTY_LIST, heading, hstack, leads_to, list_box, page_column, row_height, tag, vstack},
    cards::{self, Subject},
    code::state_box,
    hub, outside, refused,
};
use change::{LEVELS, Levels, name};

#[derive(Clone)]
struct Row {
    repo: String,
    level: Watching,
}

fn matches(repo: &Watched, level: Watching, filter: Option<Watching>, words: &str) -> bool {
    if filter.is_some_and(|wanted| wanted != level) {
        return false;
    }
    let full = repo.full_name.to_lowercase();
    let description = repo.description.as_deref().unwrap_or_default().to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| full.contains(w) || description.contains(w))
}

fn to_change(shown: &[Row], selected: &HashSet<String>, level: Watching) -> Vec<String> {
    shown.iter().filter(|r| r.level != level && selected.contains(&r.repo)).map(|r| r.repo.clone()).collect()
}

pub struct WatchingPage {
    account: u64,
    seen: HashMap<String, Watched>,
    levels: Levels,
    rows: Vec<Row>,
    shown: Vec<Row>,
    selected: HashSet<String>,
    count: usize,
    filter: Option<Watching>,
    input: Entity<InputState>,
    list: ListState,
    refused: Vec<(OutboxEntry, String)>,
    focus: FocusHandle,
}

impl WatchingPage {
    pub fn new(account: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let key = mine().key();
        cx.subscribe(&hub(cx).clone(), move |this, _, change: &Change, cx| match change {
            Change::Page(a, k) if *a == account && *k == key => this.reload(cx),
            Change::Outbox(a) if *a == account => this.reload(cx),
            _ => {}
        })
        .detach();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by name or description"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(true, cx)
            }
        })
        .detach();
        let mut this = Self {
            account,
            seen: HashMap::new(),
            levels: Levels::default(),
            rows: vec![],
            shown: vec![],
            selected: HashSet::new(),
            count: 0,
            filter: None,
            input,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            refused: vec![],
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(15, cx);
        this
    }

    fn chose(&mut self, repos: Vec<String>, level: Watching, cx: &mut Context<Self>) {
        self.levels.choose(repos, level);
        self.reload(cx);
    }

    fn ask(&self, age: u64, cx: &App) {
        hub(cx).read(cx).engine.want(self.account, mine(), Priority::Now, age);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = &hub(cx).read(cx).store;
        let repos = store.list::<Watched>(self.account, &mine().key()).ok().flatten().unwrap_or_default();
        self.refused = self.levels.update(store.outbox(Some(self.account)).unwrap_or_default());
        let mut listed = HashSet::new();
        for repo in repos {
            listed.insert(repo.full_name.clone());
            self.seen.insert(repo.full_name.clone(), repo);
        }
        let retained = self.levels.changed().filter(|n| self.seen.contains_key(*n) && !listed.contains(*n));
        self.rows = listed
            .iter()
            .chain(retained)
            .map(|repo| Row { repo: repo.clone(), level: self.levels.of(repo, listed.contains(repo)) })
            .collect();
        self.rows.sort_by_cached_key(|r| r.repo.to_lowercase());
        self.filter(false, cx);
    }

    /// A new filter starts at the top. A change of one row must not move the others.
    fn filter(&mut self, to_top: bool, cx: &mut Context<Self>) {
        let words = self.input.read(cx).value();
        self.shown =
            self.rows.iter().filter(|r| matches(&self.seen[&r.repo], r.level, self.filter, &words)).cloned().collect();
        let at = self.list.logical_scroll_top();
        self.list.splice(0..self.list.item_count(), self.shown.len());
        if !to_top {
            self.list.scroll_to(at);
        }
        self.recount(cx);
    }

    fn recount(&mut self, cx: &mut Context<Self>) {
        self.count = self.shown.iter().filter(|r| self.selected.contains(&r.repo)).count();
        cx.notify();
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let current = self.filter;
        let view = cx.weak_entity();
        let label = |level: Option<Watching>| level.map_or("All levels", name);
        let pick = Button::new("watch-level-filter").label(label(current)).dropdown_caret(true).dropdown_menu(
            move |mut menu, _, _| {
                for level in std::iter::once(None).chain(LEVELS.map(Some)) {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label(level)).checked(level == current).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.filter = level;
                                this.filter(true, cx);
                            });
                        },
                    ));
                }
                menu
            },
        );
        hstack(8.)
            .child(
                div()
                    .id("watch-filter")
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.input).aria_label("Filter watched repositories").cleanable(true)),
            )
            .child(pick)
    }

    fn bar(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let all = Checkbox::new("watch-all")
            .checked(self.count > 0 && self.count == self.shown.len())
            .disabled(self.shown.is_empty())
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                for row in &this.shown {
                    if *on {
                        this.selected.insert(row.repo.clone());
                    } else {
                        this.selected.remove(&row.repo);
                    }
                }
                this.recount(cx);
            }));
        let view = cx.weak_entity();
        let change = Button::new("watch-change")
            .label("Change level")
            .dropdown_caret(true)
            .disabled(self.count == 0)
            .dropdown_menu(move |mut menu, _, _| {
                for level in LEVELS {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(name(level)).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            let repos = to_change(&this.shown, &this.selected, level);
                            if !repos.is_empty() {
                                change::choose(cx.weak_entity(), this.account, repos, level, window, cx);
                            }
                        });
                    }));
                }
                menu
            });
        hstack(12.)
            .flex_none()
            .h(px(49.))
            .px(px(16.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(all)
            .child(div().flex_1().child(format!("{} selected", self.count)))
            .child(change)
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.shown.get(i) else { return div().into_any_element() };
        let p = cx.palette();
        let repo = &self.seen[&row.repo];
        let key = row.repo.clone();
        let pick = Checkbox::new(("watch-pick", i)).checked(self.selected.contains(&key)).on_change(cx.listener(
            move |this, on: &bool, _, cx| {
                if *on {
                    this.selected.insert(key.clone());
                } else {
                    this.selected.remove(&key);
                }
                this.recount(cx);
            },
        ));
        let (account, current, full) = (self.account, row.level, row.repo.clone());
        let page = cx.weak_entity();
        let button = Button::new(("watch-level", i)).label(name(current)).dropdown_caret(true).dropdown_menu(
            move |mut menu, _, _| {
                for level in LEVELS {
                    let (page, full) = (page.clone(), full.clone());
                    menu = menu.item(PopupMenuItem::new(name(level)).checked(level == current).on_click(
                        move |_, window, cx| {
                            if level != current {
                                change::choose(page.clone(), account, vec![full.clone()], level, window, cx);
                            }
                        },
                    ));
                }
                menu
            },
        );
        let link = cards::pointed(
            leads_to(div().id(("watch-repo", i)), account, Route::Repo(row.repo.clone()))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(p.fg_link))
                .child(row.repo.clone()),
            account,
            Subject::Repo { repo: row.repo.clone() },
        );
        let title = hstack(8.)
            .child(link)
            .when(repo.private, |d| d.child(tag("Private", p.fg_muted, p.border_default)))
            .when(repo.archived, |d| d.child(tag("Archived", p.fg_attention, p.border_default)));
        let info = vstack(2.).flex_1().min_w_0().child(title).children(
            repo.description
                .as_ref()
                .map(|s| div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(s.clone())),
        );
        hstack(12.)
            .w_full()
            .h(row_height(68., 54., cx))
            .px(px(16.))
            .when(i + 1 < self.shown.len(), |d| d.border_b_1().border_color(color(p.border_muted)))
            .child(pick)
            .child(avatar(account, &repo.owner.avatar_url, 32., cx))
            .child(info)
            .child(button)
            .into_any_element()
    }
}

impl Focusable for WatchingPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for WatchingPage {
    fn title(&self, _: &App) -> SharedString {
        "Watched repositories".into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Eye, cx.palette().fg_muted)
    }
    fn route(&self) -> Option<Route> {
        Some(Route::Watching)
    }
}

impl Render for WatchingPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let title = hstack(12.)
            .child(octicon(Octicon::Eye, p.fg_muted))
            .child(heading("Watched repositories"))
            .child(tag(self.rows.len().to_string(), p.fg_muted, p.border_default))
            .child(div().flex_1())
            .child(outside("watch-open", "Open on GitHub", Gap::SamePage, Route::Watching.url()));
        let help = "GitHub doesn't tell apps about custom levels, so a repository with one shows as All activity. Ignored repositories are only listed while this page is open.";
        let (height, body) = if self.shown.is_empty() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &mine().key());
            let view = cx.weak_entity();
            let retry = Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            });
            let empty =
                if self.rows.is_empty() { "You aren't watching any repositories." } else { "No repositories match." };
            (EMPTY_LIST, state_box(self.account, &state, empty, retry, cx))
        } else {
            let view = cx.entity();
            let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, cx))).size_full();
            let body = div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list));
            (f32::from(row_height(68., 54., cx)) * self.shown.len() as f32, body.into_any_element())
        };
        div().id("watching").track_focus(&self.focus).size_full().bg(color(p.bg_default)).child(
            page_column(window)
                .h_full()
                .py(px(16.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(title)
                // Many can be refused at once, and the list must stay reachable.
                .children(
                    refused::banners(&self.refused, cx).map(|all| {
                        div().id("watch-refused").flex_none().max_h(px(200.)).overflow_y_scroll().child(all)
                    }),
                )
                .child(div().text_color(color(p.fg_muted)).child(help))
                .child(self.filters(cx))
                .child(list_box(49. + height, p).child(self.bar(cx)).child(body)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Watching::*;
    use core::prelude::v1::test;

    #[test]
    fn all_words_and_the_level_must_match() {
        let repo: Watched =
            serde_json::from_str(r#"{"full_name":"Acme/Rocket","description":"Flight control"}"#).unwrap();
        assert!(matches(&repo, Subscribed, None, " FLIGHT  rocket "));
        assert!(!matches(&repo, Subscribed, None, "rocket missing"));
        assert!(!matches(&repo, Subscribed, Some(Ignored), "acme"));
        assert!(matches(&repo, Ignored, Some(Ignored), ""));
    }

    #[test]
    fn only_selected_visible_repositories_at_another_level_change() {
        let shown = [
            Row { repo: "o/a".into(), level: Subscribed },
            Row { repo: "o/b".into(), level: Ignored },
            Row { repo: "o/c".into(), level: Subscribed },
        ];
        let selected = HashSet::from(["o/a".into(), "o/b".into(), "o/hidden".into()]);
        assert_eq!(to_change(&shown, &selected, Ignored), ["o/a"]);
        assert!(to_change(&shown[1..], &selected, Ignored).is_empty());
    }
}
