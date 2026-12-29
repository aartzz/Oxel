//! The discussions of a repository: pinned ones, categories, a search and the rows.

use std::{
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

use github::{
    discussions::{About, Category, List, Pinned, Row},
    models::Label,
};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use store::Change;
use sync::{
    Action, Priority, Want,
    discussions::{self as wants, DiscussionChange, Sort},
    editing,
};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, Scrollbar,
    Small, Spinner, color, octicon, time,
};

use super::{FRESH, NARROW_AT, emoji_tile, filter, with};
use crate::{
    Page, Route, SettingsChanged,
    bits::{
        grouped, heading, hstack, icon_button, label_chip, leads_to, login, page_column, strong, subheading, tag,
        vstack,
    },
    cards::{self, Subject},
    hub,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    route::OPEN_DISCUSSIONS,
    search::{FocusList, FocusSearch, Next, Open, OpenBackground, Previous, Refresh},
    terms,
};

const SIDEBAR: f32 = 256.;
const STATES: [(&str, &str); 2] = [("is:open", "Open"), ("is:closed", "Closed")];
const ANSWERS: [(&str, &str); 2] = [("is:answered", "Answered"), ("is:unanswered", "Unanswered")];
const SORTS: [(&str, &str, Sort); 3] = [
    ("sort:latest", "Latest activity", Sort::Active),
    ("sort:date_created", "Newest", Sort::Newest),
    ("sort:top", "Top", Sort::Top),
];

pub struct DiscussionsPage {
    account: u64,
    repo: String,
    category: String,
    query: String,
    input: Entity<InputState>,
    about: Option<Rc<About>>,
    rows: Vec<Row>,
    total: Option<u64>,
    pages: usize,
    loaded: usize,
    more: bool,
    keys: HashSet<String>,
    /// Of the first page of rows, once the category is known.
    first_key: Option<String>,
    selected: Option<usize>,
    labels: Option<Entity<Picker>>,
    list: ListState,
    focus: FocusHandle,
    seen: Instant,
}

impl DiscussionsPage {
    pub fn new(
        account: u64,
        repo: String,
        category: String,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search all discussions"));
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let typed = input.read(cx).value().trim().to_string();
                this.focus.clone().focus(window, cx);
                this.show(this.category.clone(), typed, window, cx);
            }
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
            _ => {}
        })
        .detach();
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.load(None, cx),
            _ => {}
        })
        .detach();
        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            category: String::new(),
            query: String::new(),
            input,
            about: None,
            rows: vec![],
            total: None,
            pages: 1,
            loaded: 0,
            more: false,
            keys: HashSet::new(),
            first_key: None,
            selected: None,
            labels: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
            seen: Instant::now(),
        };
        this.show(category, query, window, cx);
        this
    }

    fn show(&mut self, category: String, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_value(query.clone(), window, cx));
        (self.category, self.query) = (category, query);
        self.pages = 1;
        self.keys.clear();
        self.selected = None;
        self.rows.clear();
        self.total = None;
        self.list.reset(0);
        self.load(Some(FRESH), cx);
    }

    fn ask(&mut self, want: &Want, max_age: Option<u64>, cx: &App) {
        let new = self.keys.insert(want.key());
        if let Some(max_age) = max_age.or(new.then_some(FRESH)) {
            hub(cx).read(cx).engine.want(self.account, want.clone(), Priority::Now, max_age);
        }
    }

    fn load(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let about = wants::about(&self.repo);
        self.ask(&about, max_age, cx);
        let answer = hub(cx).read(cx).saved::<Value>(self.account, &about);
        self.about = answer.and_then(|a| About::read(&a)).map(Rc::new);
        self.first_key = None;
        let category = self.chosen().map(|c| (c.id.clone(), c.name.clone()));
        // An address has the short name, GitHub wants the id.
        let known = self.category.is_empty() || category.is_some();
        let filter = filter(&self.query, category);
        let (mut rows, mut seen, mut cursor) = (vec![], HashSet::new(), None::<String>);
        self.loaded = 0;
        self.more = false;
        for page in 0..if known { self.pages } else { 0 } {
            let want = wants::list(&self.repo, &filter, cursor.as_deref());
            self.ask(&want, max_age, cx);
            if page == 0 {
                self.first_key = Some(want.key());
            }
            let answer = hub(cx).read(cx).saved::<Value>(self.account, &want);
            let Some(list) = answer.and_then(|a| List::read(&a)) else { break };
            self.loaded = page + 1;
            self.total = Some(list.total);
            rows.extend(list.rows.into_iter().filter(|row| seen.insert(row.number)));
            cursor = list.next;
            self.more = cursor.is_some();
            if !self.more {
                break;
            }
        }
        let old = self.list.item_count();
        let same = self.rows.iter().zip(&rows).take_while(|(a, b)| a.number == b.number).count();
        self.rows = rows;
        let new = self.lines();
        // The first line has the pinned ones.
        let same = (same + 1).min(old).min(new);
        self.list.splice(same..old, new - same);
        self.list.remeasure();
        self.selected = self.selected.filter(|at| *at < self.rows.len());
        cx.notify();
    }

    fn chosen(&self) -> Option<&Category> {
        let about = self.about.as_ref()?;
        about.discussion_categories.iter().find(|c| !self.category.is_empty() && c.slug == self.category)
    }

    /// The pinned ones, the rows, and the button for more.
    fn lines(&self) -> usize {
        if self.rows.is_empty() { 0 } else { 1 + self.rows.len() + usize::from(self.more) }
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.more && self.loaded == self.pages {
            self.pages += 1;
            self.load(None, cx);
        }
    }

    fn open_row(&mut self, at: usize, background: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(at) else { return };
        let route = Route::Discussion { repo: self.repo.clone(), number: row.number };
        self.selected = Some(at);
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else { return };
        let next = self.selected.map_or(0, |at| at.saturating_add_signed(by).min(last));
        self.selected = Some(next);
        self.list.scroll_to_reveal_item(next + 1);
        cx.notify();
    }

    fn change(&mut self, group: &[&str], new: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let query = with(&self.query, group, new);
        self.show(self.category.clone(), query, window, cx);
    }

    fn label_items(&self, cx: &App) -> Option<Vec<PickerItem>> {
        let labels = hub(cx).read(cx).saved::<Vec<Label>>(self.account, &editing::labels(&self.repo))?;
        let item = |l: &Label| PickerItem {
            id: l.name.clone(),
            title: l.name.clone(),
            detail: l.description.clone().filter(|d| !d.is_empty()),
            visual: PickerVisual::Color(u32::from_str_radix(&l.color, 16).unwrap_or(0x00ed_eded)),
        };
        Some(labels.iter().map(item).collect())
    }

    fn open_labels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.labels.take().is_some() {
            cx.notify();
            return;
        }
        let want = editing::labels(&self.repo);
        hub(cx).read(cx).engine.want(self.account, want.clone(), Priority::Now, 600);
        let (known, now) = (self.label_items(cx), terms::values(&self.query, "label"));
        let loading = known.is_none();
        let hub = hub(cx).clone();
        let picker = cx.new(|cx| {
            if loading {
                let (account, repo, key) = (self.account, self.repo.clone(), want.key());
                cx.subscribe(&hub, move |picker: &mut Picker, h, change: &Change, cx| {
                    if !matches!(change, Change::Page(a, k) if *a == account && *k == key) {
                        return;
                    }
                    let items = h
                        .read(cx)
                        .saved::<Vec<Label>>(account, &editing::labels(&repo))
                        .map(|labels| {
                            labels
                                .iter()
                                .map(|l| PickerItem {
                                    id: l.name.clone(),
                                    title: l.name.clone(),
                                    detail: l.description.clone().filter(|d| !d.is_empty()),
                                    visual: PickerVisual::Color(
                                        u32::from_str_radix(&l.color, 16).unwrap_or(0x00ed_eded),
                                    ),
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    picker.set_items(items, false, cx);
                })
                .detach();
            }
            Picker::new("Filter by label", "Filter labels", true, known.unwrap_or_default(), now, window, cx)
                .with_loading(loading)
        });
        cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| {
            this.labels = None;
            if let PickerEvent::Close(chosen) = event
                && *chosen != terms::values(&this.query, "label")
            {
                let new: Vec<_> = chosen.iter().map(|name| terms::term("label", name)).collect();
                this.show(this.category.clone(), terms::set(&this.query, "label", &new), window, cx);
            }
            cx.notify();
        })
        .detach();
        self.labels = Some(picker);
        cx.notify();
    }

    // Drawing

    /// A menu that puts one of a few terms into the search.
    fn menu(
        &self,
        id: &'static str,
        label: String,
        title: &'static str,
        choices: &'static [(&'static str, &'static str)],
        now: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.weak_entity();
        Button::new(id)
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.label(title);
                for &(term, name) in choices {
                    let (view, on) = (view.clone(), now == Some(term));
                    menu = menu.item(PopupMenuItem::new(name).checked(on).on_click(move |_, window, cx| {
                        let group: Vec<_> = choices.iter().map(|c| c.0).collect();
                        let _ = view.update(cx, |this, cx| this.change(&group, (!on).then_some(term), window, cx));
                    }));
                }
                menu
            })
            .into_any_element()
    }

    fn toolbar(&self, narrow: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let now = filter(&self.query, None);
        let text = self.input.read(cx).value();
        let typing = self.input.focus_handle(cx).is_focused(window);
        let clear = (self.query != OPEN_DISCUSSIONS && !typing && !text.is_empty()).then(|| {
            icon_button("clear-discussion-search", Octicon::XCircleFill, "Clear filter", p).size(px(24.)).on_click(
                cx.listener(|this, _, window, cx| {
                    this.show(this.category.clone(), OPEN_DISCUSSIONS.into(), window, cx);
                }),
            )
        });
        let field = Input::new(&self.input).aria_label("Search all discussions");
        let field = field.prefix(octicon(Octicon::Search, p.fg_muted)).suffix(hstack(0.).children(clear));
        const SORT_TERMS: [(&str, &str); 3] =
            [(SORTS[0].0, SORTS[0].1), (SORTS[1].0, SORTS[1].1), (SORTS[2].0, SORTS[2].1)];
        let sort = SORTS.iter().find(|s| s.2 == now.sort).unwrap_or(&SORTS[0]);
        let view = cx.weak_entity();
        let sort = Button::new("sort-discussions")
            .label(format!("Sort by: {}", sort.1))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (term, name) in SORT_TERMS {
                    let (view, on) = (view.clone(), SORTS.iter().any(|s| s.0 == term && s.2 == now.sort));
                    menu = menu.item(PopupMenuItem::new(name).checked(on).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            let new = (term != SORTS[0].0).then(|| term.to_string());
                            let query = terms::set(&this.query, "sort", new.as_slice());
                            this.show(this.category.clone(), query, window, cx);
                        });
                    }));
                }
                menu
            });
        let labels = terms::values(&self.query, "label").len();
        let label = if labels == 0 { "Label".into() } else { format!("Label: {labels}") };
        let label = Button::new("filter-labels").label(label).dropdown_caret(true);
        let label = label.on_click(cx.listener(|this, _, window, cx| this.open_labels(window, cx)));
        let picker = self
            .labels
            .as_ref()
            .map(|picker| deferred(div().absolute().top(px(36.)).right_0().child(picker.clone())).with_priority(2));
        let state = STATES.iter().find(|s| now.open == Some(s.0 == "is:open"));
        let answer = ANSWERS.iter().find(|a| now.answered == Some(a.0 == "is:answered"));
        let shown = |name: &str, now: Option<&(&str, &str)>| {
            now.map_or_else(|| format!("{name}: All"), |(_, label)| format!("{name}: {label}"))
        };
        let state =
            self.menu("filter-state", shown("State", state), "Filter by state", &STATES, state.map(|s| s.0), cx);
        let answers = self.menu(
            "filter-answers",
            shown("Answers", answer),
            "Filter by answer",
            &ANSWERS,
            answer.map(|a| a.0),
            cx,
        );
        let filters = hstack(8.)
            .flex_wrap()
            .child(sort)
            .child(div().relative().flex_none().child(label).children(picker))
            .child(state)
            .child(answers);
        if narrow {
            vstack(8.).flex_none().child(field).child(filters)
        } else {
            hstack(8.).flex_none().child(div().flex_1().min_w_0().child(field)).child(filters.flex_none())
        }
    }

    fn sidebar(&self, narrow: bool, cx: &App) -> Div {
        let p = cx.palette();
        let item = |id: ElementId, icon: AnyElement, label: String, slug: String| {
            let active = self.category == slug;
            let route = Route::Discussions { repo: self.repo.clone(), category: slug, query: self.query.clone() };
            let el = hstack(8.)
                .id(id)
                .aria_label(label.clone())
                .aria_selected(active)
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .when(!narrow, |d| d.w_full())
                .when(active, |d| d.bg(color(p.control_transparent_bg_selected)).font_weight(FontWeight::SEMIBOLD))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .child(icon)
                .child(div().min_w_0().truncate().child(label));
            leads_to(el, self.account, route)
        };
        let all = octicon(Octicon::CommentDiscussion, p.fg_muted);
        let all = div().w(px(20.)).flex().flex_none().justify_center().child(all).into_any_element();
        let all = item("all-discussions".into(), all, "View all discussions".into(), String::new());
        let categories = self.about.iter().flat_map(|about| about.discussion_categories.iter());
        let categories: Vec<_> = categories
            .enumerate()
            .map(|(i, c)| {
                let emoji = c.emoji();
                let emoji = if emoji.is_empty() { "💬".to_string() } else { emoji };
                let icon = div().w(px(20.)).flex_none().flex().justify_center().child(emoji).into_any_element();
                item(("category", i).into(), icon, c.name.clone(), c.slug.clone())
            })
            .collect();
        let items = [all].into_iter().chain(categories);
        if narrow {
            return div().flex().flex_none().flex_wrap().gap(px(4.)).children(items);
        }
        vstack(2.).flex_none().w(px(SIDEBAR)).child(subheading("Categories").px(px(8.)).pb(px(6.))).children(items)
    }

    fn card(&self, at: usize, pinned: &Pinned, cx: &App) -> Stateful<Div> {
        let p = cx.palette();
        let row = &pinned.discussion;
        let stop = |i: usize, usual: u32| {
            let own = pinned.gradient_stop_colors.get(i).and_then(|c| u32::from_str_radix(c, 16).ok());
            own.map_or(color(usual), |own| rgb(own).into())
        };
        let (from, to) = (stop(0, p.fg_accent), stop(1, p.fg_done));
        let stripe = linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.));
        let emoji = row.category.emoji();
        let about = hstack(6.)
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child(div().min_w_0().truncate().child(format!("{emoji} {}", row.category.name)))
            .child(div().flex_1())
            .child(octicon(Octicon::Comment, p.fg_muted).size(px(12.)))
            .child(grouped(row.comments.total_count));
        let card = vstack(0.)
            .id(("pinned", at))
            .aria_label(row.title.clone())
            .flex_1()
            .min_w(px(200.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .overflow_hidden()
            .hover(|s| s.border_color(color(p.border_accent_emphasis)))
            .child(div().h(px(6.)).w_full().bg(stripe))
            .child(vstack(8.).p(px(16.)).flex_1().child(strong(row.title.clone()).line_clamp(2).flex_1()).child(about));
        leads_to(card, self.account, Route::Discussion { repo: self.repo.clone(), number: row.number })
    }

    /// The pinned discussions, and what the rows below them are.
    fn head(&self, cx: &App) -> AnyElement {
        let p = cx.palette();
        let everything = self.category.is_empty() && matches!(self.query.as_str(), "" | OPEN_DISCUSSIONS);
        let pinned: Vec<_> = self.about.iter().flat_map(|a| a.pinned_discussions.iter()).collect();
        let cards = (everything && !pinned.is_empty()).then(|| {
            let cards = pinned.iter().enumerate().map(|(i, pinned)| self.card(i, pinned, cx));
            let title = hstack(6.).child(octicon(Octicon::Pin, p.fg_muted)).child(subheading("Pinned discussions"));
            vstack(12.).pb(px(24.)).child(title).child(div().flex().flex_wrap().gap(px(12.)).children(cards))
        });
        let about = self.chosen().map(|c| c.description.clone()).filter(|d| !d.is_empty());
        let count =
            self.total.map(|n| if n == 1 { "1 discussion".into() } else { format!("{} discussions", grouped(n)) });
        let title = self.chosen().map_or("Discussions".to_string(), |c| c.name.clone());
        let line = hstack(8.)
            .pb(px(8.))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(subheading(title).flex_none())
            .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).children(about))
            .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).children(count));
        vstack(0.).w_full().children(cards).child(line).into_any_element()
    }

    fn votes(&self, at: usize, row: &Row, cx: &App) -> Stateful<Div> {
        let p = cx.palette();
        let on = row.viewer_has_upvoted;
        let change = DiscussionChange::Upvote { on: row.id.clone(), up: !on };
        let action = Action::Discussion { repo: self.repo.clone(), number: row.number, change };
        let account = self.account;
        let what = if on { "Remove upvote" } else { "Upvote" };
        hstack(4.)
            .id(("votes", at))
            .role(Role::Button)
            .aria_label(format!("{what}, {} so far", row.upvote_count))
            .flex_none()
            .w(px(56.))
            .h(px(28.))
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(color(if on { p.border_accent_emphasis } else { p.border_default }))
            .when(on, |d| d.bg(color(p.bg_accent_muted)))
            .text_size(px(12.))
            .text_color(color(if on { p.fg_accent } else { p.fg_muted }))
            .child(octicon(Octicon::ArrowUp, if on { p.fg_accent } else { p.fg_muted }))
            .child(grouped(row.upvote_count))
            .when(row.viewer_can_upvote, |d| {
                d.cursor_pointer().hover(|s| s.bg(color(p.bg_neutral_muted))).on_click(move |_, _, cx| {
                    // The row below opens the discussion.
                    cx.stop_propagation();
                    let _ = hub(cx).read(cx).engine.act(account, action.clone());
                })
            })
    }

    fn row(&self, at: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if at == 0 {
            return self.head(cx);
        }
        let at = at - 1;
        let Some(row) = self.rows.get(at) else {
            let inner = if self.loaded < self.pages {
                Spinner::new().small().into_any_element()
            } else {
                let more = Button::new("more-discussions").label("Load more");
                more.on_click(cx.listener(|this, _, _, cx| this.load_more(cx))).into_any_element()
            };
            return hstack(0.).w_full().py(px(16.)).justify_center().child(inner).into_any_element();
        };
        let selected = self.selected == Some(at);
        let muted = || div().flex_none().text_color(color(p.fg_muted));
        let who = match &row.author {
            Some(author) => login(self.account, &author.login),
            None => strong("ghost").into_any_element(),
        };
        let verb = match row.is_answered {
            Some(_) => "asked",
            None if row.category.slug == "announcements" => "announced",
            None => "started",
        };
        let answer = row.is_answered.filter(|_| row.category.is_answerable).map(|answered| {
            let (icon, text, hex) = match answered {
                true => (Some(Octicon::CheckCircleFill), "Answered", p.fg_success),
                false => (None, "Unanswered", p.fg_muted),
            };
            let icon = icon.map(|icon| octicon(icon, hex).size(px(12.)));
            hstack(4.).flex_none().text_color(color(hex)).child("·").children(icon).child(text)
        });
        let meta = hstack(4.)
            .flex_wrap()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child(who)
            .child(muted().child(format!("{verb} {} in {}", time::ago(&row.created_at, now), row.category.name)))
            .children(answer);
        let state = if row.closed {
            let duplicate = matches!(row.state_reason.as_deref(), Some("OUTDATED" | "DUPLICATE"));
            Some(tag("Closed", if duplicate { p.fg_muted } else { p.fg_done }, p.border_default))
        } else {
            None
        };
        let title = div().min_w_0().text_size(px(16.)).line_height(px(22.)).font_weight(FontWeight::SEMIBOLD).child(
            crate::bits::code_title_rich(
                ("discussion-title", row.number as usize),
                row.number,
                &row.title,
                None,
                None,
                None,
                cx,
            ),
        );
        let labels = row.labels.iter().map(|label| {
            cards::pointed(
                label_chip(label, p),
                self.account,
                Subject::Label { repo: self.repo.clone(), name: label.name.clone() },
            )
        });
        let comments = hstack(4.)
            .flex_none()
            .w(px(56.))
            .pt(px(4.))
            .justify_end()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child(octicon(Octicon::Comment, p.fg_muted))
            .child(grouped(row.comments.total_count));
        div()
            .id(("discussion", at))
            .role(Role::ListItem)
            .aria_label(format!("#{} {}", row.number, row.title))
            .aria_selected(selected)
            .relative()
            .w_full()
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(8.))
            .py(px(14.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .when(selected, |d| {
                let bar = div().absolute().left_0().top_0().bottom_0().w(px(2.));
                d.bg(color(p.control_transparent_bg_selected)).child(bar.bg(color(p.border_accent_emphasis)))
            })
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.focus.clone().focus(window, cx);
                this.open_row(at, e.modifiers().secondary(cx), cx);
            }))
            .child(div().pt(px(6.)).child(self.votes(at, row, cx)))
            .child(emoji_tile(&row.category.emoji(), 40., p))
            .child(
                vstack(4.)
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .child(title)
                            .children(row.locked.then(|| octicon(Octicon::Lock, p.fg_muted).size(px(12.))))
                            .children(state)
                            .children(labels),
                    )
                    .child(meta),
            )
            .child(comments)
            .into_any_element()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if !self.rows.is_empty() {
            let (now, view) = (time::now(), cx.entity());
            let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, now, cx)));
            return div()
                .id("discussion-rows")
                .role(Role::List)
                .aria_label("Discussions")
                .relative()
                .flex_1()
                .min_h_0()
                .child(rows.size_full())
                .child(Scrollbar::vertical(&self.list))
                .into_any_element();
        }
        let key = self.first_key.clone().unwrap_or_else(|| wants::about(&self.repo).key());
        let state = hub(cx).read(cx).engine.page_state(self.account, &key);
        let off = self.about.as_ref().is_some_and(|a| !a.has_discussions_enabled);
        let nowhere = !self.category.is_empty() && self.about.is_some() && self.chosen().is_none();
        let says = |title: &'static str, text: &'static str| {
            vstack(4.)
                .items_center()
                .child(octicon(Octicon::CommentDiscussion, p.fg_muted).size(px(24.)))
                .child(heading(title))
                .child(div().text_color(color(p.fg_muted)).child(text))
                .into_any_element()
        };
        let inner = if off {
            says("No discussions here", "This repository has discussions switched off.")
        } else if nowhere {
            says("No such category", "It may have been renamed or deleted.")
        } else if let Some(error) = state.error {
            let again = Button::new("try-again").small().label("Try again");
            vstack(10.)
                .items_center()
                .child(crate::refused::failed(self.account, &error, Octicon::Alert, cx))
                .child(again.on_click(cx.listener(|this, _, _, cx| this.load(Some(0), cx))))
                .into_any_element()
        } else if self.loaded == 0 || state.loading {
            Spinner::new().into_any_element()
        } else {
            says("There are no matching discussions", "Try another category or fewer words.")
        };
        div().flex_1().py(px(48.)).flex().justify_center().child(inner).into_any_element()
    }
}

impl Focusable for DiscussionsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for DiscussionsPage {
    fn route(&self) -> Option<Route> {
        Some(Route::Discussions { repo: self.repo.clone(), category: self.category.clone(), query: self.query.clone() })
    }

    fn go(&mut self, route: &Route, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Route::Discussions { repo, category, query } = route else { return false };
        if !self.repo.eq_ignore_ascii_case(repo) {
            return false;
        }
        self.show(category.clone(), query.clone(), window, cx);
        true
    }

    fn title(&self, _: &App) -> SharedString {
        Route::discussions(&self.repo).title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Discussions", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::CommentDiscussion, cx.palette().fg_muted)
    }
}

impl Render for DiscussionsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.seen.elapsed() > Duration::from_secs(FRESH);
        self.seen = Instant::now();
        if away {
            cx.defer_in(window, |this, _, cx| this.load(Some(FRESH), cx));
        }
        let p = cx.palette();
        let narrow = window.viewport_size().width < px(NARROW_AT);
        let (account, repo, category) =
            (self.account, self.repo.clone(), self.chosen().map(|c| c.slug.clone()).unwrap_or_default());
        let new = Button::new("new-discussion").primary().label("New discussion").on_click(move |e, _, cx| {
            let route = Route::NewDiscussion { repo: repo.clone(), category: category.clone() };
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, e.modifiers().secondary(cx), cx));
        });
        let top = hstack(12.).flex_none().child(heading("Discussions").flex_1()).child(new);
        let sidebar = self.sidebar(narrow, cx);
        let main =
            vstack(16.).flex_1().min_w_0().min_h_0().child(self.toolbar(narrow, window, cx)).child(self.body(cx));
        let body = if narrow {
            vstack(16.).flex_1().min_h_0().child(sidebar).child(main)
        } else {
            div().flex().flex_1().min_h_0().gap(px(24.)).child(sidebar).child(main)
        };
        div()
            .id("discussions-page")
            .key_context("Search Filterable")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| {
                if let Some(at) = this.selected {
                    this.open_row(at, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenBackground, _, cx| {
                if let Some(at) = this.selected {
                    this.open_row(at, true, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.input.update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusList, window, cx| {
                this.focus.clone().focus(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.load(Some(0), cx)))
            .child(
                page_column(window)
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .pt(px(24.))
                    .child(top)
                    .child(body),
            )
    }
}
