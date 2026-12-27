//! List of projects for a repository or a user/organization profile.

mod create;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use github::projects::{ProjectCard, ProjectsAnswer};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, projects as wants};
use ui::{ActiveLook, Button, Input, InputEvent, InputState, Octicon, Scrollbar, Small, Spinner, color, octicon, time};

use super::{needs_project_scope, permission_box, status::status_pill};
use crate::{
    Page, Route, SettingsChanged,
    bits::{counter, grouped, heading, hstack, icon_button, one_line, page_column, tag, vstack},
    hub,
    search::{FocusList, FocusSearch, Next, Open, OpenBackground, Previous, Refresh},
    terms,
};

/// Saved answers younger than this are shown without asking again.
const FRESH: u64 = 30;
const HEAD: f32 = 64.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectListSource {
    Repo(String),
    Owner { login: String, is_org: bool },
}

impl ProjectListSource {
    fn want(&self, closed: bool, words: &str, after: Option<&str>) -> Want {
        match self {
            Self::Repo(repo) => wants::of_repo(repo, closed, words, after),
            Self::Owner { login, .. } => wants::of_owner(login, closed, words, after),
        }
    }

    fn github_url(&self) -> String {
        match self {
            Self::Repo(repo) => format!("https://github.com/{repo}/projects"),
            Self::Owner { login, is_org: true } => format!("https://github.com/orgs/{login}/projects"),
            Self::Owner { login, is_org: false } => format!("https://github.com/{login}?tab=projects"),
        }
    }
}

/// Parses a search box string like `is:closed launch` into `(closed, words)`.
fn parse_query(raw: &str) -> (bool, String) {
    let closed = terms::state(raw) == Some("closed");
    let words = terms::replace(
        raw,
        |t| matches!(t.to_ascii_lowercase().as_str(), "is:open" | "is:closed" | "state:open" | "state:closed"),
        &[],
    );
    (closed, words)
}

fn format_query(closed: bool, words: &str) -> String {
    let state = if closed { "is:closed" } else { "is:open" };
    let words = words.trim();
    if words.is_empty() { state.into() } else { format!("{state} {words}") }
}

pub struct ProjectList {
    account: u64,
    source: ProjectListSource,
    embedded: bool,
    closed: bool,
    words: String,
    input: Entity<InputState>,
    items: Vec<ProjectCard>,
    open: Option<u64>,
    closed_count: Option<u64>,
    pages: usize,
    loaded: usize,
    more: bool,
    keys: HashSet<String>,
    first_key: String,
    last_key: String,
    selected: Option<usize>,
    list: ListState,
    focus: FocusHandle,
    seen: Instant,
    stale: bool,
    creation: create::Creation,
}

impl ProjectList {
    pub fn new_repo(
        account: u64,
        repo: String,
        closed: bool,
        words: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(account, ProjectListSource::Repo(repo), false, closed, words, window, cx)
    }

    pub fn new_owner(account: u64, login: String, is_org: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(account, ProjectListSource::Owner { login, is_org }, true, false, String::new(), window, cx)
    }

    fn new(
        account: u64,
        source: ProjectListSource,
        embedded: bool,
        closed: bool,
        words: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter projects"));
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let typed = input.read(cx).value().trim().to_string();
                this.focus.clone().focus(window, cx);
                let (closed, words) = parse_query(&typed);
                this.show(closed, words, window, cx);
            }
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
            _ => {}
        })
        .detach();
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => {
                this.load(None, cx);
            }
            Change::Outbox(account) if *account == this.account => {
                this.stale = true;
                this.check_creation(cx);
            }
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
            source,
            embedded,
            closed: false,
            words: String::new(),
            input,
            items: vec![],
            open: None,
            closed_count: None,
            pages: 1,
            loaded: 0,
            more: false,
            keys: HashSet::new(),
            first_key: String::new(),
            last_key: String::new(),
            selected: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
            seen: Instant::now(),
            stale: false,
            creation: Default::default(),
        };
        this.show(closed, words, window, cx);
        this.check_creation(cx);
        this
    }

    pub fn set_is_org(&mut self, is_org: bool) {
        if let ProjectListSource::Owner { is_org: current, .. } = &mut self.source {
            *current = is_org;
        }
    }

    fn show(&mut self, closed: bool, words: String, window: &mut Window, cx: &mut Context<Self>) {
        self.closed = closed;
        self.words = words;
        let shown = format_query(self.closed, &self.words);
        self.input.update(cx, |input, cx| input.set_value(shown, window, cx));
        self.pages = 1;
        self.keys.clear();
        self.selected = None;
        self.list.reset(0);
        self.items.clear();
        self.load(Some(FRESH), cx);
    }

    fn ask(&mut self, want: Want, max_age: Option<u64>, cx: &App) {
        let new = self.keys.insert(want.key());
        if let Some(max_age) = max_age.or(new.then_some(FRESH)) {
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
        }
    }

    fn load(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let (mut items, mut seen, mut cursor) = (vec![], HashSet::new(), None::<String>);
        self.loaded = 0;
        self.more = false;
        for page in 0..self.pages {
            let want = self.source.want(self.closed, &self.words, cursor.as_deref());
            self.ask(want.clone(), max_age, cx);
            if page == 0 {
                self.first_key = want.key();
            }
            self.last_key = want.key();
            let Some(answer) = hub(cx).read(cx).saved::<ProjectsAnswer>(self.account, &want) else { break };
            let Some(owner) = &answer.owner else { break };
            self.loaded = page + 1;
            if page == 0 {
                self.open = Some(owner.open_projects.total_count);
                self.closed_count = Some(owner.closed_projects.total_count);
            }
            items.extend(
                owner
                    .projects
                    .nodes
                    .iter()
                    .flatten()
                    .filter(|c| c.closed == self.closed && seen.insert(c.id.clone()))
                    .cloned(),
            );
            cursor = owner.projects.page_info.end_cursor.clone().filter(|_| owner.projects.page_info.has_next_page);
            self.more = cursor.is_some();
            if !self.more {
                break;
            }
        }
        let prev_rows = self.list.item_count();
        let same = self.items.iter().zip(&items).take_while(|(a, b)| a.id == b.id).count().min(prev_rows);
        self.items = items;
        let next_rows = self.row_count();
        self.list.splice(same..prev_rows, next_rows.saturating_sub(same));
        self.list.remeasure();
        self.selected = self.selected.filter(|at| *at < self.items.len());
        cx.notify();
    }

    fn row_count(&self) -> usize {
        self.items.len() + usize::from(self.more)
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.more && self.loaded == self.pages {
            self.pages += 1;
            self.load(None, cx);
        }
    }

    fn maybe_load_more(&mut self, seen_index: usize, cx: &mut Context<Self>) {
        if !self.more || self.loaded < self.pages || seen_index + 5 < self.items.len() {
            return;
        }
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.last_key);
        if state.loading || state.error.is_some() {
            return;
        }
        let view = cx.entity();
        cx.defer(move |cx| view.update(cx, |this, cx| this.load_more(cx)));
    }

    fn route_of(&self, index: usize) -> Option<Route> {
        let card = self.items.get(index)?;
        Some(Route::Project {
            owner: card.owner.login.clone(),
            org: card.owner.is_org(),
            number: card.number,
            view: None,
        })
    }

    fn open_item(&mut self, index: usize, background: bool, cx: &mut Context<Self>) {
        let Some(route) = self.route_of(index) else { return };
        self.selected = Some(index);
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(last) = self.items.len().checked_sub(1) else { return };
        let next = self.selected.map_or(0, |at| at.saturating_add_signed(by).min(last));
        self.selected = Some(next);
        self.list.scroll_to_reveal_item(next);
        cx.notify();
    }

    // Drawing

    fn search_field(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let text = self.input.read(cx).value();
        if text.is_empty() || self.input.focus_handle(cx).is_focused(window) {
            let field = Input::new(&self.input).aria_label("Filter projects").cleanable(true);
            return field.suffix(octicon(Octicon::Search, p.fg_muted)).into_any_element();
        }
        let blue = HighlightStyle {
            color: Some(color(p.fg_accent)),
            background_color: Some(color(p.bg_accent_muted)),
            ..Default::default()
        };
        let marks: Vec<_> = terms::colored(&text).into_iter().map(|at| (at, blue)).collect();
        let input = self.input.clone();
        let clear = (self.closed || !self.words.is_empty()).then(|| {
            icon_button("clear-project-search", Octicon::XCircleFill, "Clear filter", p).size(px(24.)).on_click(
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.show(false, String::new(), window, cx);
                }),
            )
        });
        hstack(8.)
            .id("project-search-text")
            .role(Role::TextInput)
            .aria_label("Filter projects")
            .w_full()
            .h(px(32.))
            .px(px(11.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .cursor_text()
            .on_click(move |_, window, cx| input.update(cx, |input, cx| input.focus(window, cx)))
            .child(div().flex_1().min_w_0().truncate().child(StyledText::new(text).with_highlights(marks)))
            .children(clear)
            .child(octicon(Octicon::Search, p.fg_muted))
            .into_any_element()
    }

    fn box_head(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let tab = |id: &'static str, label: &'static str, count: Option<u64>, closed: bool| {
            let on = self.closed == closed;
            let text = match count {
                Some(n) => format!("{label} {}", grouped(n)),
                None => label.to_string(),
            };
            hstack(6.)
                .id(id)
                .role(Role::Button)
                .aria_label(text)
                .aria_selected(on)
                .h(px(32.))
                .px(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(color(if on { p.fg_default } else { p.fg_muted }))
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let words = this.words.clone();
                    this.show(closed, words, window, cx);
                }))
                .child(label)
                .children(count.map(|n| counter(grouped(n), p).text_color(color(p.fg_default))))
        };
        hstack(4.)
            .flex_none()
            .h(px(HEAD))
            .px(px(12.))
            .bg(color(p.bg_muted))
            .border_1()
            .border_color(color(p.border_default))
            .rounded_t(px(6.))
            .child(tab("projects-open", "Open", self.open, false))
            .child(tab("projects-closed", "Closed", self.closed_count, true))
    }

    fn row(&mut self, index: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        self.maybe_load_more(index, cx);
        if index == self.items.len() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.last_key);
            let loading = self.loaded < self.pages || state.loading;
            let inner = if let Some(err) = state.error {
                hstack(8.)
                    .justify_center()
                    .child(
                        div().text_size(px(12.)).text_color(color(p.fg_danger)).child(crate::refused::sentence(&err)),
                    )
                    .child(
                        Button::new("retry-more-projects")
                            .small()
                            .label("Try again")
                            .on_click(cx.listener(|this, _, _, cx| this.load(Some(0), cx))),
                    )
                    .into_any_element()
            } else if loading {
                hstack(8.)
                    .justify_center()
                    .child(Spinner::new().small())
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Loading more…"))
                    .into_any_element()
            } else {
                Button::new("load-more-projects")
                    .label("Load more")
                    .on_click(cx.listener(|this, _, _, cx| this.load_more(cx)))
                    .into_any_element()
            };
            return div()
                .w_full()
                .px(px(1.))
                .pb(px(1.))
                .child(div().w_full().py(px(16.)).flex().justify_center().child(inner))
                .into_any_element();
        }
        let Some(card) = self.items.get(index) else { return Empty.into_any_element() };
        let selected = self.selected == Some(index);
        let last = index + 1 == self.row_count();
        let icon_color = if card.closed { p.fg_done } else { p.fg_open };
        let desc = card.short_description.as_deref().map(one_line).filter(|d| !d.is_empty());
        let ago = time::ago(&card.updated_at, now);
        let meta = if ago.is_empty() { format!("#{}", card.number) } else { format!("#{} updated {ago}", card.number) };
        let status = card.status().map(|s| status_pill(s, p));
        let row = div()
            .id(("project-item", index))
            .role(Role::ListItem)
            .aria_label(format!("#{} {}", card.number, card.title))
            .aria_selected(selected)
            .relative()
            .w_full()
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(16.))
            .py(px(16.))
            .when(!last, |d| d.border_b_1().border_color(color(p.border_muted)))
            .when(selected, |d| {
                let bar = div().absolute().left_0().top_0().bottom_0().w(px(2.));
                d.bg(color(p.control_transparent_bg_selected)).child(bar.bg(color(p.border_accent_emphasis)))
            })
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.focus.clone().focus(window, cx);
                this.open_item(index, e.modifiers().secondary(cx), cx);
            }))
            .child(div().flex_none().pt(px(4.)).child(octicon(Octicon::Table, icon_color)))
            .child(
                vstack(4.)
                    .flex_1()
                    .min_w_0()
                    .child(
                        hstack(8.)
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(16.))
                                    .line_height(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(card.title.clone()),
                            )
                            .when(!card.public, |d| d.child(tag("Private", p.fg_muted, p.border_default))),
                    )
                    .children(desc.map(|d| {
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(color(p.fg_muted))
                            .child(d)
                    }))
                    .child(
                        div()
                            .pt(px(2.))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(color(p.fg_muted))
                            .child(meta),
                    ),
            )
            .children(status.map(|pill| div().flex_none().pt(px(2.)).child(pill)));
        div().w_full().px(px(1.)).when(last, |d| d.pb(px(1.))).child(row).into_any_element()
    }

    fn frame(&self, line: Hsla) -> impl IntoElement + use<> {
        let (list, last) = (self.list.clone(), self.row_count().saturating_sub(1));
        let draw = move |mut bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            if list.max_offset_for_scrollbar().y <= px(0.)
                && let Some(row) = list.bounds_for_item(last)
            {
                bounds.size.height = (row.bottom() - bounds.top()).min(bounds.size.height);
            }
            let round = Corners { bottom_left: px(6.), bottom_right: px(6.), ..Default::default() };
            let sides = Edges { top: px(0.), left: px(1.), right: px(1.), bottom: px(1.) };
            window.paint_quad(quad(bounds, round, transparent_black(), sides, line, BorderStyle::Solid));
        };
        canvas(|_, _, _| (), draw).absolute().inset_0()
    }

    fn blank(&self, inner: impl IntoElement, cx: &App) -> Div {
        let p = cx.palette();
        div()
            .flex_none()
            .min_h(px(240.))
            .py(px(32.))
            .px(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .border_x_1()
            .border_b_1()
            .border_color(color(p.border_default))
            .rounded_b(px(6.))
            .child(inner)
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if !self.items.is_empty() {
            let (now, view) = (time::now(), cx.entity());
            let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, now, cx)));
            return div()
                .id("project-items")
                .role(Role::List)
                .aria_label("Projects")
                .relative()
                .flex_1()
                .min_h_0()
                .rounded_b(px(6.))
                .overflow_hidden()
                .child(rows.size_full())
                .child(self.frame(color(p.border_default)))
                .child(Scrollbar::vertical(&self.list))
                .into_any_element();
        }
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.first_key);
        let inner = if needs_project_scope(self.account, &state, cx) {
            permission_box(self.source.github_url(), cx)
        } else if let Some(error) = state.error {
            let again = Button::new("try-again").small().label("Try again");
            vstack(10.)
                .items_center()
                .child(crate::refused::failed(self.account, &error, Octicon::Alert, cx))
                .child(again.on_click(cx.listener(|this, _, _, cx| this.load(Some(0), cx))))
                .into_any_element()
        } else if self.loaded == 0 || state.loading {
            Spinner::new().into_any_element()
        } else if !self.words.trim().is_empty() {
            vstack(4.)
                .items_center()
                .child(heading("No results"))
                .child(div().text_color(color(p.fg_muted)).child("No projects match your search."))
                .into_any_element()
        } else {
            let text = if self.closed { "No closed projects." } else { "No projects yet" };
            vstack(4.)
                .items_center()
                .child(octicon(Octicon::Table, p.fg_muted).size(px(24.)))
                .child(heading(text))
                .into_any_element()
        };
        self.blank(inner, cx).into_any_element()
    }
}

impl Focusable for ProjectList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ProjectList {
    fn route(&self) -> Option<Route> {
        match &self.source {
            ProjectListSource::Repo(repo) => {
                Some(Route::Projects { repo: repo.clone(), closed: self.closed, words: self.words.clone() })
            }
            ProjectListSource::Owner { .. } => None,
        }
    }

    fn go(&mut self, route: &Route, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Route::Projects { repo, closed, words } = route else { return false };
        let ProjectListSource::Repo(own) = &self.source else { return false };
        if !own.eq_ignore_ascii_case(repo) {
            return false;
        }
        self.show(*closed, words.clone(), window, cx);
        true
    }

    fn title(&self, _: &App) -> SharedString {
        self.route().map_or_else(SharedString::default, |r| r.title().into())
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Table, cx.palette().fg_muted)
    }
}

impl Render for ProjectList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.seen.elapsed() > Duration::from_secs(FRESH);
        self.seen = Instant::now();
        if std::mem::take(&mut self.stale) || away {
            cx.defer_in(window, |this, _, cx| this.load(Some(FRESH), cx));
        }
        let p = cx.palette();
        let top = vstack(16.)
            .flex_none()
            .when(!self.embedded, |d| d.pt(px(24.)).child(heading("Projects")))
            .children(self.new_project(cx))
            .child(self.search_field(window, cx))
            .child(self.box_head(cx));
        let body = self.body(cx);
        let content = if self.embedded {
            vstack(0.).flex_1().min_h_0().w_full().pb(px(24.)).child(top).child(body)
        } else {
            vstack(0.)
                .flex_1()
                .min_h_0()
                .w_full()
                .child(page_column(window).flex_none().flex().flex_col().child(top))
                .child(page_column(window).flex_1().min_h_0().pb(px(24.)).flex().flex_col().child(body))
        };
        div()
            .id("project-list")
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
                    this.open_item(at, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenBackground, _, cx| {
                if let Some(at) = this.selected {
                    this.open_item(at, true, cx);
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
            .child(content)
    }
}
