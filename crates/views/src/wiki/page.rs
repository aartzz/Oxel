//! One page of a wiki: its text, the pages beside it, and what surrounds every page.

use std::{
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

use github::models::User;
use gpui_kit::{prelude::*, *};
use render::html::Block;
use store::Change;
use sync::{
    Priority, Want,
    wiki::{self as wants, Format, Index, Text},
};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, Scrollbar,
    Small, Spinner, TextBetween, color, keep_selection, menu_item, time,
};

use super::{FRESH, OLD};
use crate::{
    Page, Route, SettingsChanged,
    bits::{face, gutter, hstack, leads_to, login, page_column, page_room, strong, vstack},
    code::documents::outline,
    content::{Draw, FindMark, OnFold, OnJump, scan_block, text_between},
    document::Fold,
    find::{self, Find, Findable, LeftOut},
    hub,
    search::Refresh,
};

const SIDE: f32 = 256.;
const SIDE_GAP: f32 = 32.;
/// More pages than this get a field that filters them.
const MANY: usize = 12;

pub struct WikiPage {
    account: u64,
    repo: String,
    /// As in the address. Empty for the first page.
    page: String,
    rev: Option<String>,
    index: Option<Rc<Index>>,
    /// The file that the address means.
    path: Option<String>,
    text: Option<Rc<Text>>,
    /// The HTML the blocks were made from.
    html: String,
    blocks: Vec<Block>,
    footer: Part,
    sidebar: Part,
    folds: HashSet<Fold>,
    keys: HashSet<String>,
    filter: Entity<InputState>,
    list: ListState,
    side_scroll: ScrollHandle,
    find: Find,
    find_hits: Vec<(usize, usize)>,
    closed_folds: Vec<Fold>,
    focus: FocusHandle,
    seen: Instant,
}

/// `_Sidebar` or `_Footer`.
#[derive(Default)]
struct Part {
    html: String,
    blocks: Vec<Block>,
}

impl Part {
    fn set(&mut self, html: String) -> bool {
        let changed = self.html != html;
        if changed {
            self.blocks = render::html::parse(&html);
            self.html = html;
        }
        changed
    }
}

/// GitHub's HTML, or for the moment what this Mac makes of the text.
fn html_of(text: &Text) -> String {
    match &text.html {
        Some(html) => html.clone(),
        None if wants::format(&text.path) == Some(Format::Markdown) => render::preview(&text.text, false),
        None => String::new(),
    }
}

impl WikiPage {
    pub fn new(
        account: u64,
        repo: String,
        page: String,
        rev: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.load(None, cx),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a page…"));
        cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            page,
            rev,
            index: None,
            path: None,
            text: None,
            html: String::new(),
            blocks: vec![],
            footer: Part::default(),
            sidebar: Part::default(),
            folds: HashSet::new(),
            keys: HashSet::new(),
            filter,
            list: ListState::new(0, ListAlignment::Top, px(800.)),
            side_scroll: ScrollHandle::new(),
            find: Find::new("Find in wiki…", window, cx),
            find_hits: vec![],
            closed_folds: vec![],
            focus: cx.focus_handle(),
            seen: Instant::now(),
        };
        this.load(Some(OLD), cx);
        this
    }

    fn read<T: serde::de::DeserializeOwned + 'static>(
        &mut self,
        want: &Want,
        age: Option<u64>,
        cx: &App,
    ) -> Option<Rc<T>> {
        let new = self.keys.insert(want.key());
        if let Some(age) = age.or(new.then_some(OLD)) {
            hub(cx).read(cx).engine.want(self.account, want.clone(), Priority::Now, age);
        }
        hub(cx).read(cx).saved::<T>(self.account, want)
    }

    /// The saved text of a file, which is asked for again if the wiki has changed since.
    fn text(&mut self, path: &str, rev: Option<&str>, head: &str, cx: &App) -> Option<Rc<Text>> {
        let want = wants::page(&self.repo, path, rev);
        let new = !self.keys.contains(&want.key());
        let text = self.read::<Text>(&want, None, cx);
        // An old version stays what it is.
        if new && rev.is_none() && text.as_ref().is_some_and(|text| text.head != head) {
            self.read::<Text>(&want, Some(0), cx);
        }
        text
    }

    fn load(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let before = self.index.as_ref().map(|index| index.head.clone());
        self.index = self.read::<Index>(&wants::index(&self.repo), max_age, cx);
        let Some(index) = self.index.clone() else { return cx.notify() };
        if before.is_some_and(|before| before != index.head) {
            // Everything is asked for again.
            let first = wants::index(&self.repo).key();
            self.keys.retain(|key| *key == first);
        }
        // A page that isn't there any more may still have an old version.
        let old = self.rev.is_some().then(|| format!("{}.md", self.page));
        self.path = index.find(&self.page).map(String::from).or(old);
        if let Some(path) = self.path.clone() {
            let rev = self.rev.clone();
            self.text = self.text(&path, rev.as_deref(), &index.head, cx);
            let part = |this: &mut Self, name| {
                let path = wants::near(&index.pages, &path, name).filter(|found| *found != path)?;
                this.text(path, None, &index.head, cx)
            };
            let sidebar = part(self, "_Sidebar").map(|text| html_of(&text)).unwrap_or_default();
            let footer = part(self, "_Footer").map(|text| html_of(&text)).unwrap_or_default();
            self.sidebar.set(sidebar);
            let html = self.text.as_ref().map(|text| html_of(text)).unwrap_or_default();
            let mut changed = self.footer.set(footer);
            if self.html != html {
                self.blocks = render::html::parse(&html);
                self.html = html;
                changed = true;
            }
            if changed {
                let top = self.list.logical_scroll_top();
                let rows = self.blocks.len() + self.footer.blocks.len();
                self.list.reset(rows);
                if top.item_ix < rows {
                    self.list.scroll_to(top);
                }
                find::refresh(self, cx);
            }
        }
        cx.notify();
    }

    fn on_fold(&self, cx: &Context<Self>) -> OnFold {
        let view = cx.weak_entity();
        Rc::new(move |fold, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if !this.folds.remove(&fold) {
                    this.folds.insert(fold);
                }
                this.list.remeasure();
                find::refresh(this, cx);
                cx.notify();
            });
        })
    }

    fn on_jump(&self, cx: &Context<Self>) -> OnJump {
        let view = cx.weak_entity();
        Rc::new(move |place, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(block) = render::html::place_of(&this.blocks, place) {
                    this.scroll_to(block, cx);
                }
            });
        })
    }

    fn scroll_to(&mut self, block: usize, cx: &mut Context<Self>) {
        self.list.scroll_to(ListOffset { item_ix: block, offset_in_item: px(0.) });
        cx.notify();
    }

    /// The text of the page, and below it the footer.
    fn block(&self, i: usize) -> Option<&Block> {
        self.blocks.get(i).or_else(|| self.footer.blocks.get(i.checked_sub(self.blocks.len())?))
    }

    fn row(&self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(block) = self.block(i) else { return div().into_any_element() };
        let p = cx.palette();
        let beside = beside(window);
        let room = page_room(window) - if beside { SIDE + SIDE_GAP } else { 0. };
        let mark = self.find.active_needle().map(|needle| {
            let current = self.find_hits.get(self.find.current).filter(|(b, _)| *b == i).map(|(_, occ)| *occ);
            FindMark { needle, current }
        });
        let draw = Draw::new(self.account, 1, &self.folds, self.on_fold(cx), room).jumps(self.on_jump(cx)).find(mark);
        let foot = i >= self.blocks.len();
        // What is below every page is smaller, as on github.com.
        let mut draw = if foot { draw } else { draw.document() }.at(i, i as u64);
        let block = draw.block(block, Some(window), cx);
        let first_of_foot = i == self.blocks.len();
        let column = div()
            .when(first_of_foot, |d| d.mt(px(16.)).pt(px(16.)).border_t_1().border_color(color(p.border_muted)))
            .when(foot, |d| d.text_color(color(p.fg_muted)))
            .child(block);
        let last = i + 1 == self.blocks.len() + self.footer.blocks.len();
        div()
            .id(("wiki-block", i))
            .w_full()
            .pt(px(if i == 0 { 24. } else { 0. }))
            .pb(px(if last { 48. } else { 16. }))
            .child(page_column(window).when(beside, |d| d.pr(gutter(window) + px(SIDE + SIDE_GAP))).child(column))
            .into_any_element()
    }

    fn route_to(&self, page: &str) -> Route {
        Route::Wiki { repo: self.repo.clone(), page: page.into(), rev: None }
    }

    /// The name of this page for other addresses, also if this one is the first page.
    fn name(&self) -> String {
        self.path.as_deref().map(|path| wants::slug(path).to_string()).unwrap_or_else(|| self.page.clone())
    }

    fn top(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let title = self.path.as_deref().map(wants::title).unwrap_or_else(|| self.page.replace('-', " "));
        let title = div().text_size(px(26.)).line_height(px(34.)).child(title);
        let history = Route::WikiHistory { repo: self.repo.clone(), page: self.name(), compare: String::new() };
        let history = leads_to(div().id("wiki-history").aria_label("History"), self.account, history)
            .text_color(color(p.fg_link))
            .hover(|s| s.underline())
            .child("History");
        let last = self.text.as_ref().and_then(|text| text.last.as_ref()).map(|last| {
            let who = match last.login() {
                Some(name) => {
                    let avatar_url = format!("https://github.com/{name}.png");
                    let user = User { login: name.into(), avatar_url, ..Default::default() };
                    hstack(6.).child(face(self.account, &user, 20., cx)).child(login(self.account, name))
                }
                None => hstack(0.).child(strong(last.author.clone())),
            };
            let when = time::ago_unix(last.time, time::now());
            hstack(6.).flex_wrap().child(who).child(format!("edited this page {when}")).child("·").child(history)
        });
        let words = vstack(6.)
            .flex_1()
            .min_w_0()
            .child(title)
            .child(div().min_h(px(20.)).text_color(color(p.fg_muted)).children(last));
        let account = self.account;
        let go = |id: &'static str, label: &'static str, route: Route| {
            Button::new(id).small().label(label).on_click(move |event, _, cx| {
                let (route, background) = (route.clone(), event.modifiers().secondary(cx));
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
            })
        };
        let edit = Route::WikiEdit { repo: self.repo.clone(), page: self.name() };
        let markdown = self.path.as_deref().and_then(wants::format) == Some(Format::Markdown);
        let buttons = hstack(8.)
            .flex_none()
            .children((!beside(window)).then(|| self.pages_menu(cx)).flatten())
            .children((self.rev.is_none() && markdown).then(|| go("edit-page", "Edit", edit)))
            .child(
                go("new-page", "New page", Route::WikiEdit { repo: self.repo.clone(), page: String::new() }).primary(),
            );
        let row = div().flex().items_start().gap(px(12.)).child(words).child(buttons);
        let old = self.rev.as_deref().map(|rev| {
            let short = &rev[..rev.len().min(7)];
            let newest =
                leads_to(div().id("newest").aria_label("Go to the newest"), self.account, self.route_to(&self.name()))
                    .text_color(color(p.fg_link))
                    .hover(|s| s.underline())
                    .child("Go to the newest");
            hstack(6.)
                .mt(px(12.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_attention_emphasis))
                .bg(color(p.bg_attention_muted))
                .child(format!("This is an old version of the page, from {short}."))
                .child(newest)
        });
        let line = vstack(0.).py(px(20.)).border_b_1().border_color(color(p.border_muted)).child(row).children(old);
        page_column(window).flex_none().child(line)
    }

    /// All pages, for a window without room for them beside the text.
    fn pages_menu(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let index = self.index.clone()?;
        let (account, repo) = (self.account, self.repo.clone());
        let look = Button::new("pages").small().icon(Octicon::ListUnordered).label("Pages");
        let _ = cx;
        Some(look.dropdown_menu(move |menu, _, _| {
            index.listed().fold(menu.scrollable(true).max_h(px(420.)), |menu, path| {
                let route = Route::Wiki { repo: repo.clone(), page: wants::slug(path).into(), rev: None };
                menu.item(PopupMenuItem::new(wants::title(path)).on_click(move |_, _, cx| {
                    let route = route.clone();
                    hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
                }))
            })
        }))
    }

    fn pages(&self, index: &Index, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let words = self.filter.read(cx).value().to_lowercase();
        let all: Vec<&str> = index.listed().collect();
        let count = all.len();
        let shown = all.into_iter().filter(|path| wants::title(path).to_lowercase().contains(&*words));
        let headings = if self.rev.is_none() && words.is_empty() { outline(&self.blocks) } else { vec![] };
        let mut rows = vec![];
        for (i, path) in shown.enumerate() {
            let here = self.path.as_deref() == Some(path);
            let title = wants::title(path);
            let row = div().id(("wiki-page", i)).aria_label(title.clone());
            let row = leads_to(row, self.account, self.route_to(wants::slug(path)))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .truncate()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .map(|d| if here { d.child(strong(title)) } else { d.text_color(color(p.fg_link)).child(title) });
            rows.push(row.into_any_element());
            // The parts of the page that is open.
            for (block, level, text) in headings.iter().filter(|_| here && headings.len() > 1) {
                let block = *block;
                let row = div()
                    .id(("wiki-part", block))
                    .role(Role::Link)
                    .aria_label(text.clone())
                    .cursor_pointer()
                    .pl(px(8. + 12. * f32::from((*level).clamp(1, 4))))
                    .pr(px(8.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .child(text.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.scroll_to(block, cx)));
                rows.push(row.into_any_element());
            }
        }
        if rows.is_empty() {
            rows.push(div().px(px(8.)).text_color(color(p.fg_muted)).child("No page has this name").into_any_element());
        }
        vstack(8.)
            .child(strong(format!("Pages ({count})")))
            .children((count > MANY).then(|| Input::new(&self.filter).small()))
            .child(vstack(0.).mx(px(-8.)).children(rows))
    }

    fn side(&self, index: &Index, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = cx.palette();
        let own = (!self.sidebar.blocks.is_empty()).then(|| {
            let mut draw = Draw::new(self.account, 3, &self.folds, self.on_fold(cx), SIDE);
            vstack(8.).pb(px(16.)).border_b_1().border_color(color(p.border_muted)).children(draw.blocks(
                &self.sidebar.blocks,
                false,
                Some(window),
                cx,
            ))
        });
        let address = format!("https://github.com/{}.wiki.git", self.repo);
        let clone = Button::new("clone-wiki").small().label("Clone wiki").dropdown_caret(true);
        let clone = clone.dropdown_menu(move |menu, _, _| {
            let (copied, form) = (address.clone(), address.clone());
            menu.item(
                menu_item("Copy clone address", Octicon::Copy)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))),
            )
            .item(menu_item("Clone…", Octicon::Download).on_click(move |_, _, cx| {
                let url = form.clone();
                hub(cx).clone().update(cx, |hub, cx| {
                    hub.clone_prefill = Some(url);
                    hub.open(0, Route::Clones, false, cx);
                });
            }))
        });
        div().id("wiki-side").w(px(SIDE)).h_full().overflow_y_scroll().track_scroll(&self.side_scroll).child(
            vstack(16.)
                .pt(px(24.))
                .pb(px(48.))
                .children(own)
                .child(self.pages(index, cx))
                .child(hstack(0.).child(clone)),
        )
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let middle =
            |inner: AnyElement| div().flex_1().py(px(80.)).flex().justify_center().child(inner).into_any_element();
        let error = |want: Want| hub(cx).read(cx).engine.page_state(self.account, &want.key()).error;
        let failed = |error: String| {
            let again = Button::new("try-again").small().label("Try again");
            vstack(10.)
                .items_center()
                .child(crate::refused::failed(self.account, &error, Octicon::Alert, cx))
                .child(again.on_click(cx.listener(|this, _, _, cx| this.refresh(cx))))
                .into_any_element()
        };
        let Some(index) = self.index.clone() else {
            return middle(match error(wants::index(&self.repo)) {
                Some(error) => failed(error),
                None => Spinner::new().into_any_element(),
            });
        };
        let empty = |title: &str, words: String, button: AnyElement| {
            vstack(12.)
                .items_center()
                .max_w(px(480.))
                .text_center()
                .child(strong(title.to_string()).text_size(px(20.)))
                .child(div().text_color(color(p.fg_muted)).child(words))
                .child(button)
                .into_any_element()
        };
        if index.is_empty() {
            let words = "GitHub only makes the wiki with the first page that is written on github.com. \
                         After that, Oxel can do the rest.";
            let url = format!("{}/_new", wants::address(&self.repo));
            let button = crate::outside("first-page", "Write the first page", crate::Gap::Wiki, url).primary();
            return middle(empty("This wiki has no pages yet", words.into(), button.into_any_element()));
        }
        let Some(path) = &self.path else {
            let (account, repo) = (self.account, self.repo.clone());
            let button = Button::new("back-to-wiki").label("Go to the wiki").on_click(move |_, _, cx| {
                let route = Route::Wiki { repo: repo.clone(), page: String::new(), rev: None };
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
            });
            let words = format!("“{}” may have been renamed or deleted.", self.page.replace('-', " "));
            return middle(empty("There is no such page", words, button.into_any_element()));
        };
        let content = match &self.text {
            None => middle(match error(wants::page(&self.repo, path, self.rev.as_deref())) {
                Some(error) => failed(error),
                None => Spinner::new().into_any_element(),
            }),
            Some(text) if wants::format(path) == Some(Format::Other) => self.source(text, window, cx),
            Some(text) if text.text.trim().is_empty() => {
                middle(div().text_color(color(p.fg_muted)).child("This page is empty").into_any_element())
            }
            Some(_) => {
                let view = cx.entity();
                let rows =
                    list(self.list.clone(), move |i, window, cx| view.update(cx, |this, cx| this.row(i, window, cx)));
                let view = cx.entity();
                let between: TextBetween = Rc::new(move |from, to, cx| {
                    let this = view.read(cx);
                    text_between(from, to, cx, |i| {
                        let draw = Draw::new(this.account, 1, &this.folds, Rc::new(|_, _, _| {}), 0.);
                        Some((draw.at(i as usize, i), this.block(i as usize)?))
                    })
                });
                let name = format!("wiki {}", cx.entity_id());
                keep_selection(name, between, rows.size_full()).into_any_element()
            }
        };
        let side = beside(window).then(|| {
            let column = page_column(window).h_full().flex().justify_end().child(self.side(&index, window, cx));
            div().absolute().top_0().left_0().right_0().bottom_0().child(column)
        });
        let rows = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(div().size_full().flex().flex_col().child(content))
            .children(side)
            .child(Scrollbar::vertical(&self.list));
        vstack(0.).flex_1().min_h_0().child(self.top(window, cx)).child(rows).into_any_element()
    }

    /// A page in a format that GitHub draws only on its own page.
    fn source(&self, text: &Text, window: &Window, cx: &App) -> AnyElement {
        let (p, look) = (cx.palette(), cx.look());
        let url = format!("{}/{}", wants::address(&self.repo), self.name());
        let note = hstack(8.)
            .flex_wrap()
            .text_color(color(p.fg_muted))
            .child("Oxel shows pages in this format as they were written.")
            .child(crate::outside("other-format", "Open on github.com", crate::Gap::Wiki, url).small());
        let lines = vstack(0.)
            .p(px(16.))
            .rounded(px(6.))
            .bg(color(p.bg_muted))
            .font_family(look.code_font.clone())
            .text_size(look.code_size)
            .children(text.text.lines().map(|line| div().min_h(px(20.)).child(line.replace('\t', "    "))));
        let column = page_column(window)
            .when(beside(window), |d| d.pr(gutter(window) + px(SIDE + SIDE_GAP)))
            .child(vstack(16.).py(px(24.)).child(note).child(lines));
        div().id("wiki-source").size_full().overflow_y_scroll().child(column).into_any_element()
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let first = wants::index(&self.repo).key();
        self.keys.retain(|key| *key == first);
        self.load(Some(0), cx);
    }
}

/// Whether there's room for the pages at the right.
fn beside(window: &Window) -> bool {
    window.viewport_size().width >= px(1012.)
}

impl Focusable for WikiPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for WikiPage {
    fn route(&self) -> Option<Route> {
        Some(Route::Wiki { repo: self.repo.clone(), page: self.page.clone(), rev: self.rev.clone() })
    }

    fn title(&self, _: &App) -> SharedString {
        Route::Wiki { repo: self.repo.clone(), page: self.page.clone(), rev: self.rev.clone() }.title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        let name = if self.page.is_empty() { "Wiki".to_string() } else { self.page.replace('-', " ") };
        format!("{} · {name}", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Book, cx.palette().fg_muted)
    }
}

impl Findable for WikiPage {
    fn find(&mut self) -> &mut Find {
        &mut self.find
    }

    fn look(&mut self, needle: &str, _cx: &mut Context<Self>) -> usize {
        let prev = self.find_hits.get(self.find.current).copied();
        self.find_hits.clear();
        self.closed_folds.clear();
        if needle.is_empty() {
            return 0;
        }
        let total = self.blocks.len() + self.footer.blocks.len();
        for i in 0..total {
            if let Some(block) = self.block(i) {
                let scan = scan_block(1, i, block, &self.folds, needle);
                for occ in 0..scan.matches {
                    self.find_hits.push((i, occ));
                }
                self.closed_folds.extend(scan.closed_folds);
            }
        }
        self.find.current = find::keep_current(prev.as_ref(), &self.find_hits);
        self.find_hits.len()
    }

    fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(&(block, _)) = self.find_hits.get(index) {
            self.scroll_to(block, cx);
        }
    }

    fn left_out(&self, cx: &Context<Self>) -> Option<LeftOut> {
        let count = self.closed_folds.len();
        if count == 0 {
            return None;
        }
        let text = if count == 1 {
            "1 folded section isn't searched".into()
        } else {
            format!("{count} folded sections aren't searched").into()
        };
        let view = cx.weak_entity();
        Some(LeftOut {
            text,
            action: "Unfold".into(),
            open: Rc::new(move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    for fold in std::mem::take(&mut this.closed_folds) {
                        if !this.folds.remove(&fold) {
                            this.folds.insert(fold);
                        }
                    }
                    this.list.remeasure();
                    find::refresh(this, cx);
                    cx.notify();
                });
            }),
        })
    }

    fn give_back_focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.clone().focus(window, cx);
    }
}

impl Render for WikiPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.seen.elapsed() > Duration::from_secs(FRESH);
        self.seen = Instant::now();
        if away {
            cx.defer_in(window, |this, _, cx| this.load(Some(OLD), cx));
        }
        let body = self.body(window, cx);
        div()
            .id("wiki-page")
            .key_context("Search Wiki Findable")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &find::Open, window, cx| find::open(this, window, cx)))
            .on_action(cx.listener(|this, _: &find::Next, _, cx| find::step(this, true, cx)))
            .on_action(cx.listener(|this, _: &find::Previous, _, cx| find::step(this, false, cx)))
            .on_action(cx.listener(|this, _: &find::Close, window, cx| {
                find::close(this, window, cx);
            }))
            .when(self.find.open, |d| d.child(find::bar(self, "Find in wiki", cx)))
            .child(body)
    }
}
